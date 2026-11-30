"""별표 PDF·HTML 해설 자료 텍스트 추출 및 절 분리."""
import io
import re
from html.parser import HTMLParser

from pypdf import PdfReader

from ingest.db import Row

_SKIP = {"script", "style"}
_BLOCK = {"p", "div", "br", "li", "tr", "table", "ul", "ol"}


def pdf_text(data: bytes) -> str:
    return "\n".join(p.extract_text() or "" for p in PdfReader(io.BytesIO(data)).pages)


class _Text(HTMLParser):
    def __init__(self):
        super().__init__()
        self.out: list[str] = []
        self.skip = 0

    def handle_starttag(self, tag, attrs):
        if tag in _SKIP:
            self.skip += 1
        elif tag in ("h2", "h3"):
            self.out.append("\n\n\n")
        elif tag in _BLOCK:
            self.out.append("\n")

    def handle_endtag(self, tag):
        if tag in _SKIP:
            self.skip -= 1
        elif tag in _BLOCK:
            self.out.append("\n")

    def handle_data(self, data):
        if not self.skip:
            self.out.append(data)


def html_text(html: str) -> str:
    p = _Text()
    p.feed(html)
    # <h2>/<h3> 앞의 빈 줄 2개가 절 경계; 일반 문단 사이 빈 줄은 하나로 접는다.
    return re.sub(r"\n{3,}", "\n\n\n", re.sub(r"[ \t]+\n", "\n", "".join(p.out))).strip()


def split_sections(text: str, title: str, url: str, published_date: str) -> list[Row]:
    rows: list[Row] = []
    seen: dict[str, int] = {}
    for sec in re.split(r"\n\s*\n\s*\n", text):
        sec = sec.strip()
        if not sec:
            continue
        article = sec.splitlines()[0].strip()[:40]
        seen[article] = n = seen.get(article, 0) + 1
        if n > 1:
            article += f" ({n})"
        rows.append(Row(f"해설:{title}:{article}:{published_date}", "해설", title, article, sec,
                        None, published_date, url))
    return rows
