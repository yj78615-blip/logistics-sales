"""국가법령정보센터(law.go.kr) 법령·행정규칙 파서/수집기."""
import re
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET

from ingest.db import Row

BASE = "http://www.law.go.kr/DRF"
_DELETED = re.compile(r"^(제\d+조(의\d+)?\s*)?삭제")
_ARTICLE = re.compile(r"^\s*(제\d+조(?:의\d+)?)")


def _d(s: str | None) -> str | None:
    s = (s or "").strip()
    return f"{s[:4]}-{s[4:6]}-{s[6:8]}" if len(s) == 8 and s.isdigit() else None


def _t(el, path: str) -> str:
    return (el.findtext(path) or "").strip()


def parse_law(xml: str, kind: str) -> list[Row]:
    root = ET.fromstring(xml)
    law_id = _t(root, "기본정보/법령ID")
    title = _t(root, "기본정보/법령명_한글")
    base_eff = _d(_t(root, "기본정보/시행일자"))
    pub = _d(_t(root, "기본정보/공포일자"))
    rows: list[Row] = []
    for u in root.iterfind("조문/조문단위"):
        if _t(u, "조문여부") != "조문":
            continue
        parts = [_t(u, "조문내용")]
        for hang in u.iterfind("항"):
            parts.append(_t(hang, "항내용"))
            parts += [_t(ho, "호내용") for ho in hang.iterfind("호")]
        text = "\n".join(p for p in parts if p)
        if _DELETED.match(text):
            continue
        article = f"제{_t(u, '조문번호')}조"
        if branch := _t(u, "조문가지번호"):
            article += f"의{branch}"
        eff = _d(_t(u, "조문시행일자")) or base_eff
        rows.append(Row(f"{kind}:{law_id}:{article}:{eff}", kind, title, article, text, eff, pub,
                        f"https://www.law.go.kr/법령/{title}/{article}"))
    for b in root.iterfind("별표/별표단위"):
        if _t(b, "별표구분") == "서식":  # 신청서 등 양식. 같은 번호의 별표를 덮어쓰지 않도록 뺀다
            continue
        num, branch = _t(b, "별표번호"), _t(b, "별표가지번호")
        if not num.isdigit() or (branch and not branch.isdigit()):
            continue
        article = f"별표 {int(num)}" + (f"의{int(branch)}" if branch and int(branch) else "")
        link = _t(b, "별표서식PDF파일링크")
        url = ("https://www.law.go.kr" + link if link.startswith("/")
               else link or f"https://www.law.go.kr/법령/{title}/{article}")
        rows.append(Row(f"별표:{law_id}:{article}:{base_eff}", "별표", title, article,
                        _t(b, "별표제목"), base_eff, pub, url))
    return rows


def parse_admrul(xml: str) -> list[Row]:
    # Assumed element names (unverified against a live response; fix with the smoke test):
    #   행정규칙기본정보/{행정규칙ID, 행정규칙명, 시행일자, 발령일자}; 조문 text in repeated
    #   <조문내용> elements directly under the root, each starting with "제N조(제목)".
    root = ET.fromstring(xml)
    info = "행정규칙기본정보/"
    rid, title = _t(root, info + "행정규칙ID"), _t(root, info + "행정규칙명")
    eff, pub = _d(_t(root, info + "시행일자")), _d(_t(root, info + "발령일자"))
    rows = []
    for el in root.iter("조문내용"):
        text = (el.text or "").strip()
        m = _ARTICLE.match(text)
        if not m or _DELETED.match(text):
            continue
        article = m.group(1)
        rows.append(Row(f"행정규칙:{rid}:{article}:{eff}", "행정규칙", title, article, text, eff, pub,
                        f"https://www.law.go.kr/행정규칙/{title}"))
    return rows


def _get(endpoint: str, **params) -> str:
    url = f"{BASE}/{endpoint}?" + urllib.parse.urlencode(params)
    with urllib.request.urlopen(url, timeout=30) as r:
        return r.read().decode("utf-8")


def _fetch(target: str, name_tag: str, id_tag: str, name: str, oc: str) -> str:
    found = ET.fromstring(_get("lawSearch.do", OC=oc, target=target, type="XML", query=name))
    for el in found.iter(target):
        if _t(el, name_tag) == name:
            return _get("lawService.do", OC=oc, target=target, type="XML", ID=_t(el, id_tag))
    raise LookupError(f"{target} not found: {name}")


def fetch_law(name: str, oc: str) -> str:
    return _fetch("law", "법령명한글", "법령ID", name, oc)


def fetch_admrul(name: str, oc: str) -> str:
    # ponytail: search-result tag names assumed (행정규칙명/행정규칙ID); verify with live key
    return _fetch("admrul", "행정규칙명", "행정규칙ID", name, oc)
