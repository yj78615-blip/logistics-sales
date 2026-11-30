from pathlib import Path

from ingest.__main__ import refresh
from ingest.db import Row, connect, upsert_source

FIX = Path(__file__).parent / "fixtures"


def read_fixture(name: str) -> str:
    return (FIX / name).read_text(encoding="utf-8")


def test_one_failing_source_does_not_wipe_or_stop(tmp_path):
    conn = connect(str(tmp_path / "t.db"))
    upsert_source(conn, Row(id="old", kind="법률", title="관세법", article="제1조", text="기존",
                            effective_date="2020-01-01", published_date=None, url="u")); conn.commit()
    def boom(*a): raise RuntimeError("network down")
    fetchers = {"law": boom, "admrul": lambda n, oc: read_fixture("admrul_sample.xml")}
    result = refresh(conn, [{"name": "관세법", "type": "law", "kind": "법률"},
                            {"name": "원산지표시고시", "type": "admrul"}], {"law_oc": "x"}, fetchers)
    assert result["관세법"].startswith("error:")
    assert result["원산지표시고시"].startswith("ok:")
    assert conn.execute("select text from sources where id='old'").fetchone()[0] == "기존"


def test_appendix_pdf_filled_and_failure_keeps_title(tmp_path):
    conn = connect(str(tmp_path / "t.db"))
    law = lambda n, oc: read_fixture("law_sample.xml")
    src = [{"name": "관세법시행규칙", "type": "law", "kind": "시행규칙"}]
    pdf = (FIX / "sample.pdf").read_bytes()
    assert refresh(conn, src, {"law_oc": "x"}, {"law": law, "pdf": lambda u: pdf})["관세법시행규칙"].startswith("ok:")
    filled = conn.execute("select text, title from sources where kind='별표' limit 1").fetchone()
    assert len(filled[0]) > len(filled[1])
    conn.execute("delete from sources"); conn.commit()
    def boom(u): raise OSError("down")
    assert refresh(conn, src, {"law_oc": "x"}, {"law": law, "pdf": boom})["관세법시행규칙"].startswith("ok:")
    assert conn.execute("select count(*) from sources where kind='별표'").fetchone()[0] >= 1


def test_doc_and_tariff(tmp_path):
    conn = connect(str(tmp_path / "t.db"))
    f = {"doc": lambda u: read_fixture("nts_guide.html").encode(),
         "tariff": lambda p, k: read_fixture("tariff_sample.xml")}
    r = refresh(conn, [{"name": "국세청", "type": "doc", "url": "http://x/a.html", "published_date": "2025-01-01"},
                       {"name": "local", "type": "doc", "path": str(FIX / "nts_guide.html"), "published_date": "2025-01-01"},
                       {"name": "관세율", "type": "tariff", "hs_prefixes": ["84"]}], {"unipass_key": "k"}, f)
    assert all(v.startswith("ok:") and v != "ok:0" for v in r.values()), r
