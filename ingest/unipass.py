"""관세청 UNI-PASS 관세율 수집/파서.

두 API 모두 HS 10자리 완전 일치로만 조회된다(앞자리 조회 불가, 연계가이드 v4.2 p.51·p.78).
그래서 물품명 키워드로 HS부호(API018)를 찾고, 찾은 10자리마다 관세율(API030)을 받는다.
인증키는 API마다 따로 발급된다.
"""
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET
from datetime import date

from ingest.db import Row

BASE = "https://unipass.customs.go.kr:38010/ext/rest"
HS_URL = f"{BASE}/hsSgnQry/searchHsSgn"      # API018 HS부호
TARIFF_URL = f"{BASE}/trrtQry/retrieveTrrt"  # API030 관세율 기본 조회
# 일본 수입 기준으로 볼 세율만 남긴다(응답에는 FTA별 세율이 30여 종 온다).
KEEP_RATES = ("기본세율", "WTO협정세율", "RCEP협정세율_일본")


def _root(xml: str) -> ET.Element:
    root = ET.fromstring(xml)
    if (root.findtext("tCnt") or "").strip() == "-1":  # 키 불일치·시스템 장애
        raise RuntimeError((root.findtext("ntceInfo") or "UNI-PASS 오류").strip())
    return root


def parse_hs(xml: str) -> dict[str, str]:
    """HS부호 검색 응답 → {HS 10자리: 한글품명}. 같은 HS가 세종별로 반복되므로 묶는다."""
    out = {}
    for el in _root(xml).iter("hsSgnSrchRsltVo"):
        hs = (el.findtext("hsSgn") or "").strip()
        if len(hs) == 10 and hs.isdigit():
            out.setdefault(hs, (el.findtext("korePrnm") or "").strip())
    return out


def parse_tariff(xml: str, hs: str, name: str) -> Row | None:
    """관세율 조회 응답 → HS 하나의 관세율 행. 결과가 없으면 None."""
    parts = [name]
    for el in _root(xml).iter("trrtQryRsltVo"):
        tp = (el.findtext("trrtTpNm") or "").strip()
        if tp.startswith(KEEP_RATES):
            parts.append(f"{tp} {(el.findtext('trrt') or '').strip()}%")
    if len(parts) == 1:
        return None
    # R1: published_date = fetch date, effective_date None -> passes the app's current-version filter.
    today = date.today().isoformat()
    return Row(f"관세율:{hs}:{today}", "관세율", name, hs, " / ".join(parts), None, today,
               "https://unipass.customs.go.kr")


def _get(url: str, **params) -> str:
    with urllib.request.urlopen(url + "?" + urllib.parse.urlencode(params), timeout=30) as r:
        return r.read().decode("utf-8")


def fetch_hs(query: str, key: str) -> str:
    """query가 HS 10자리면 코드로, 아니면 한글 물품명으로 검색한다."""
    by = {"hsSgn": query} if len(query) == 10 and query.isdigit() else {"prnm": query}
    return _get(HS_URL, crkyCn=key, koenTp="1", **by)


def fetch_tariff(hs: str, key: str) -> str:
    return _get(TARIFF_URL, crkyCn=key, hsSgn=hs)
