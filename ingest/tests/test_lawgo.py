from pathlib import Path

from ingest.lawgo import parse_admrul, parse_law

FIX = Path(__file__).parent / "fixtures"


def read_fixture(name: str) -> str:
    return (FIX / name).read_text(encoding="utf-8")


def test_parse_law_articles():
    rows = parse_law(read_fixture("law_sample.xml"), kind="법률")
    arts = {r.article: r for r in rows if r.kind == "법률"}
    assert "제241조" in arts and "제12조의2" in arts
    assert arts["제241조"].effective_date == "2025-01-01"
    assert arts["제12조의2"].effective_date == "2024-01-01"
    assert "수입하려면" in arts["제241조"].text
    assert arts["제241조"].id == "법률:001556:제241조:2025-01-01"
    assert arts["제241조"].url == "https://www.law.go.kr/법령/관세법/제241조"
    assert all(not r.text.startswith("삭제") for r in rows)
    assert "제1장" not in "".join(r.article + r.text for r in rows)


def test_parse_law_appendix_rows():
    rows = parse_law(read_fixture("law_sample.xml"), kind="시행규칙")
    apx = [r for r in rows if r.kind == "별표"]
    assert apx[0].article == "별표 1" and apx[0].url.endswith(".pdf")
    assert apx[0].url.startswith("https://")
    assert apx[0].id == "별표:001556:별표 1:2024-01-01"


def test_parse_admrul():
    rows = parse_admrul(read_fixture("admrul_sample.xml"))
    assert rows and all(r.kind == "행정규칙" for r in rows)
    assert rows[0].effective_date and rows[0].title
    assert [r.article for r in rows] == ["제1조", "제2조"]
    assert rows[0].id == "행정규칙:2100000123456:제1조:2024-08-01"


def test_appendix_empty_link_falls_back():
    xml = read_fixture("law_sample.xml").replace(
        "/LSW/flDownload.do?flSeq=1&amp;flNm=sample.pdf", "")
    apx = [r for r in parse_law(xml, kind="시행규칙") if r.kind == "별표"]
    assert apx[0].url == "https://www.law.go.kr/법령/관세법/별표 1"


def test_appendix_branch_number_and_non_numeric_skipped():
    extra = ("<별표단위><별표번호>0001</별표번호><별표가지번호>02</별표가지번호><별표제목>가지 별표</별표제목></별표단위>"
             "<별표단위><별표번호>가</별표번호><별표제목>이상한 별표</별표제목></별표단위></별표>")
    xml = read_fixture("law_sample.xml").replace("</별표>", extra)
    apx = {r.article: r for r in parse_law(xml, kind="시행규칙") if r.kind == "별표"}
    assert set(apx) == {"별표 1", "별표 1의2"}
    assert apx["별표 1의2"].id == "별표:001556:별표 1의2:2024-01-01"


def test_appendix_forms_do_not_overwrite_tables():
    # 실제 응답은 별표와 서식(신청서 등)을 같은 번호로 함께 준다. 서식이 별표를 덮어쓰면 안 된다.
    form = ("<별표단위><별표번호>0001</별표번호><별표가지번호>00</별표가지번호><별표구분>서식</별표구분>"
            "<별표제목>지정신청서</별표제목></별표단위></별표>")
    xml = read_fixture("law_sample.xml").replace("</별표>", form)
    apx = [r for r in parse_law(xml, kind="시행규칙") if r.kind == "별표"]
    assert [r.article for r in apx] == ["별표 1"]
    assert apx[0].text != "지정신청서"
