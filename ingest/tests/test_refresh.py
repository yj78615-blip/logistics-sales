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
    f = {"doc": lambda u: read_fixture("nts_guide.html").encode(), **TARIFF_FETCHERS}
    r = refresh(conn, [{"name": "국세청", "type": "doc", "url": "http://x/a.html", "published_date": "2025-01-01"},
                       {"name": "local", "type": "doc", "path": str(FIX / "nts_guide.html"), "published_date": "2025-01-01"},
                       TARIFF_SRC], TARIFF_CFG, f)
    assert all(v.startswith("ok:") and v != "ok:0" for v in r.values()), r


# 키워드 → HS부호검색(hs) → 코드별 관세율(tariff). 6601990000은 관세율 결과가 없는 경우.
TARIFF_SRC = {"name": "관세율", "type": "tariff", "keywords": ["양산"], "codes": ["6601910000"]}
TARIFF_CFG = {"unipass_key": "tk", "unipass_hs_key": "hk"}
EMPTY_TARIFF = '<trrtQryRtnVo><ntceInfo>조회된 관세율 정보가 없습니다.</ntceInfo><tCnt>0</tCnt></trrtQryRtnVo>'
EMPTY_HS = '<hsSgnSrchRtnVo><ntceInfo/><tCnt>0</tCnt></hsSgnSrchRtnVo>'
TARIFF_FETCHERS = {  # 코드(6601910000)로 찾아야만 우산 코드가 나온다. 키워드 '양산'은 결과 없음으로 둔다
    "hs": lambda q, k: read_fixture("hs_sample.xml") if (q, k) == ("6601910000", "hk") else EMPTY_HS,
    "tariff": lambda hs, k: read_fixture("tariff_sample.xml") if (hs, k) == ("6601910000", "tk") else EMPTY_TARIFF,
}


def test_reingest_removes_deleted_article(tmp_path):
    conn = connect(str(tmp_path / "t.db"))
    src = [{"name": "관세법", "type": "law", "kind": "법률"}]
    xml = read_fixture("law_sample.xml")
    pdf = lambda u: b""
    assert refresh(conn, src, {"law_oc": "x"}, {"law": lambda n, oc: xml, "pdf": pdf})["관세법"].startswith("ok:")
    assert conn.execute("select count(*) from sources where article='제241조'").fetchone()[0] == 1
    deleted = xml.replace("<조문내용>제241조(수출입의 신고)</조문내용>", "<조문내용>제241조 삭제 &lt;2025. 1. 1.&gt;</조문내용>")
    assert refresh(conn, src, {"law_oc": "x"}, {"law": lambda n, oc: deleted, "pdf": pdf})["관세법"].startswith("ok:")
    assert conn.execute("select count(*) from sources where article='제241조'").fetchone()[0] == 0
    assert conn.execute("select count(*) from sources where article='제12조의2'").fetchone()[0] == 1


def test_reingest_tariff_keeps_only_fetched_codes(tmp_path):
    conn = connect(str(tmp_path / "t.db"))
    upsert_source(conn, Row("관세율:8500000000:2020-01-01", "관세율", "x", "8500000000", "t", None, "2020-01-01", "u"))
    upsert_source(conn, Row("old", "법률", "관세법", "제1조", "t", "2020-01-01", None, "u"))
    conn.commit()
    assert refresh(conn, [TARIFF_SRC], TARIFF_CFG, TARIFF_FETCHERS)["관세율"] == "ok:1"
    arts = {a for (a,) in conn.execute("select article from sources")}
    assert arts == {"6601910000", "제1조"}


def test_source_with_no_rows_is_error(tmp_path):
    conn = connect(str(tmp_path / "t.db"))
    empty = "<법령><기본정보><법령ID>1</법령ID><법령명_한글>관세법</법령명_한글></기본정보></법령>"
    r = refresh(conn, [{"name": "관세법", "type": "law", "kind": "법률"}], {"law_oc": "x"}, {"law": lambda n, oc: empty})
    assert r["관세법"] == "error:no rows"
