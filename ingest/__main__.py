import argparse
import json
import sys
import tomllib
import urllib.request
from dataclasses import replace
from pathlib import Path

from ingest import docs, lawgo, unipass
from ingest.db import connect, upsert_source

ROOT = Path(__file__).resolve().parent.parent


def fetch_bytes(url: str) -> bytes:
    req = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return r.read()


DEFAULT_FETCHERS = {"law": lawgo.fetch_law, "admrul": lawgo.fetch_admrul,
                    "doc": fetch_bytes, "hs": unipass.fetch_hs, "tariff": unipass.fetch_tariff, "pdf": fetch_bytes}


def _tariff_rows(src, cfg, f):
    codes = {}
    # 키워드 검색은 HS 품명과 거의 그대로 일치해야 걸려서(우산 → 알팔파 종자) 상품별 10자리 코드도 직접 둔다.
    for q in src.get("keywords", []) + src.get("codes", []):
        codes.update(unipass.parse_hs(f["hs"](q, cfg["unipass_hs_key"])))
    rows = (unipass.parse_tariff(f["tariff"](hs, cfg["unipass_key"]), hs, name) for hs, name in codes.items())
    return [r for r in rows if r]


def _doc_rows(src, f):
    data = Path(src["path"]).read_bytes() if "path" in src else f["doc"](src["url"])
    text = docs.pdf_text(data) if data[:5] == b"%PDF-" else docs.html_text(data.decode("utf-8", "replace"))
    return docs.split_sections(text, src["name"], src.get("url") or src["path"], src["published_date"])


def _law_rows(src, cfg, f):
    rows = lawgo.parse_law(f["law"](src["name"], cfg["law_oc"]), src["kind"])
    out = []
    for r in rows:
        if r.kind == "별표":
            try:
                r = replace(r, text=docs.pdf_text(f["pdf"](r.url)) or r.text)
            except Exception:
                pass  # keep title-only row
        out.append(r)
    return out


def _rows(src, cfg, f):
    t = src["type"]
    if t == "law":
        return _law_rows(src, cfg, f)
    if t == "admrul":
        return lawgo.parse_admrul(f["admrul"](src["name"], cfg["law_oc"]))
    if t == "doc":
        return _doc_rows(src, f)
    if t == "tariff":
        return _tariff_rows(src, cfg, f)
    raise ValueError(f"unknown type {t}")


def _prune(conn, src, rows):
    """Drop rows that vanished from the source (removed articles/sections/HS codes)."""
    t = src["type"]
    if t == "tariff":  # 관세율 출처는 하나뿐이라 이번에 받은 코드만 남긴다
        conn.execute("DELETE FROM sources WHERE kind='관세율' AND article NOT IN (SELECT value FROM json_each(?))",
                     (json.dumps([r.article for r in rows]),))
        return
    title = rows[0].title
    kinds = {r.kind for r in rows} | ({"별표"} if t == "law" else set())
    col = "id" if t == "doc" else "article"  # doc: drop every previous row of that title
    for k in kinds:
        keep = json.dumps([getattr(r, col) for r in rows if r.kind == k])
        conn.execute(f"DELETE FROM sources WHERE kind=? AND title=? AND {col} NOT IN (SELECT value FROM json_each(?))",
                     (k, title, keep))


def refresh(conn, sources, cfg, fetchers=None):
    f = {**DEFAULT_FETCHERS, **(fetchers or {})}
    result = {}
    for src in sources:
        try:
            rows = _rows(src, cfg, f)
            if not rows:
                raise ValueError("no rows")
            for r in rows:
                upsert_source(conn, r)
            _prune(conn, src, rows)
            conn.commit()
            result[src["name"]] = f"ok:{len(rows)}"
        except Exception as e:
            conn.rollback()
            result[src["name"]] = f"error:{e}"
    return result


def main(argv=None):
    ap = argparse.ArgumentParser(prog="ingest")
    sub = ap.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("refresh")
    p.add_argument("--only")
    p.add_argument("--config", default=str(ROOT / "config.toml"))
    a = ap.parse_args(argv)
    cfg = tomllib.loads(Path(a.config).read_text(encoding="utf-8"))
    sources = tomllib.loads((Path(__file__).parent / "sources.toml").read_text(encoding="utf-8"))["source"]
    if a.only:
        sources = [s for s in sources if s["name"] == a.only]
    db = Path(cfg.get("db_path", "data.db"))
    conn = connect(str(db if db.is_absolute() else ROOT / db))
    result = refresh(conn, sources, cfg)
    for name, status in result.items():
        print(f"{name}: {status}")
    return 1 if any(v.startswith("error:") for v in result.values()) else 0


if __name__ == "__main__":
    sys.exit(main())
