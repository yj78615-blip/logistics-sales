"""관세청 UNI-PASS 관세율 수집/파서."""
import re
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET
from datetime import date

from ingest.db import Row

# verify against 관세청 오픈API 문서 (unipass.customs.go.kr -> 오픈API); no key yet, unverified
TARIFF_URL = "https://unipass.customs.go.kr:38010/ext/rest/tariffInfoQry/retrieveTariffInfo"


def parse_tariff(xml: str) -> list[Row]:
    # Assumed element names (unverified; fix with live smoke test):
    #   <tariffInfoQryRsltVo> repeated, each with hsSgn (HS code, may contain . or -),
    #   korePrnm (품명), basicRate (기본세율 %), and optional
    #   agreementRates/agreementRate/{name, rate} (협정세율).
    # R1: published_date = fetch date, effective_date None -> passes the app's current-version filter.
    today = date.today().isoformat()
    rows = []
    for el in ET.fromstring(xml).iter("tariffInfoQryRsltVo"):
        hs = re.sub(r"\D", "", el.findtext("hsSgn") or "")
        if len(hs) != 10:
            continue
        name = (el.findtext("korePrnm") or "").strip()
        parts = [name, f"기본세율 {(el.findtext('basicRate') or '').strip()}%"]
        for a in el.iterfind("agreementRates/agreementRate"):
            parts.append(f"{(a.findtext('name') or '').strip()} {(a.findtext('rate') or '').strip()}%")
        rows.append(Row(f"관세율:{hs}:{today}", "관세율", name, hs, " / ".join(parts), None, today,
                        "https://unipass.customs.go.kr"))
    return rows


def fetch_tariff(hs_prefix: str, key: str) -> str:
    url = TARIFF_URL + "?" + urllib.parse.urlencode({"crkyCn": key, "hsSgn": hs_prefix})
    with urllib.request.urlopen(url, timeout=30) as r:
        return r.read().decode("utf-8")
