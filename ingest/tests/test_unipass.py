from datetime import date
from pathlib import Path

import pytest

from ingest.unipass import parse_hs, parse_tariff

FIX = Path(__file__).parent / "fixtures"


def test_parse_hs_dedupes_codes_with_names():
    assert parse_hs((FIX / "hs_sample.xml").read_text(encoding="utf-8")) == {
        "6601910000": "대가 절첩식(折疊式)인 것", "6601990000": "기타"}


def test_parse_tariff_one_row_with_basic_wto_rcep_japan():
    r = parse_tariff((FIX / "tariff_sample.xml").read_text(encoding="utf-8"), "6601910000", "대가 절첩식(折疊式)인 것")
    assert r.kind == "관세율" and r.article == "6601910000" and r.effective_date is None
    assert r.published_date == date.today().isoformat()
    assert r.id == f"관세율:6601910000:{r.published_date}"
    assert r.text == "대가 절첩식(折疊式)인 것 / 기본세율 13% / WTO협정세율 13% / RCEP협정세율_일본(선택1) 6.5%"


def test_no_result_is_none_and_api_error_raises():
    empty = '<trrtQryRtnVo><ntceInfo>조회된 관세율 정보가 없습니다.</ntceInfo><tCnt>0</tCnt></trrtQryRtnVo>'
    assert parse_tariff(empty, "6601911000", "x") is None
    bad = '<hsSgnSrchRtnVo><ntceInfo>요청하신 API와 인증키상의 API가 불일치합니다.</ntceInfo><tCnt>-1</tCnt></hsSgnSrchRtnVo>'
    with pytest.raises(RuntimeError, match="불일치"):
        parse_hs(bad)
