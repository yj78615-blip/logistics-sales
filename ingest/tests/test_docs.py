from pathlib import Path

from ingest.docs import html_text, pdf_text, split_sections

FIX = Path(__file__).parent / "fixtures"


def test_pdf_text_extracts_korean():
    assert "안전확인" in pdf_text((FIX / "sample.pdf").read_bytes())


def test_html_sections_have_no_effective_date():
    html = (FIX / "nts_guide.html").read_text(encoding="utf-8")
    rows = split_sections(html_text(html), "수입 부가세 안내", "u", "2025-03-01")
    assert len(rows) >= 2
    assert all(r.kind == "해설" and r.effective_date is None and r.published_date == "2025-03-01" for r in rows)
    assert all("<" not in r.text and "var a" not in r.text for r in rows)
    assert len({r.id for r in rows}) == len(rows)


def test_duplicate_article_ids_disambiguated():
    rows = split_sections("같은 제목\n내용1\n\n\n같은 제목\n내용2", "t", "u", "2025-03-01")
    assert len({r.id for r in rows}) == 2
