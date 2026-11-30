from datetime import date
from pathlib import Path

from ingest.unipass import parse_tariff


def test_parse_tariff_hs10():
    rows = parse_tariff((Path(__file__).parent / "fixtures" / "tariff_sample.xml").read_text(encoding="utf-8"))
    assert len(rows) == 2
    assert all(len(r.article) == 10 and r.article.isdigit() for r in rows)
    r = rows[0]
    assert r.kind == "관세율" and r.effective_date is None
    assert r.published_date == date.today().isoformat()
    assert r.id == f"관세율:8517130000:{r.published_date}"
    assert "기본세율 8%" in r.text and "RCEP 0%" in r.text
