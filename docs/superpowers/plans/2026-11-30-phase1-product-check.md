# 1단계: 제품 체크 구현 계획

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** 일본산 일반 상품 하나를 입력하면, 공식 법령에 근거해 검증한 법적·세무·물류 체크리스트를 보여주는 로컬 프로그램을 만든다.

**Architecture:** Python(`ingest/`)이 국가법령정보센터·UNI-PASS·해설 자료를 조문 단위로 받아 `data.db`(SQLite)에 넣는다. Rust(`app/`)는 같은 DB를 읽어 검색 → Claude 생성 → 기계 검증 + AI 검증 → 필수 항목표 대조를 거친 체크리스트를 만들고, `127.0.0.1` 웹 화면으로 보여준다. 두 언어는 DB 스키마 파일 `schema.sql` 하나를 공유하고 서로 통신하지 않는다.

**Tech Stack:** Python 3.13 (stdlib `sqlite3`, `urllib`, `xml.etree`, `html.parser` + `pypdf`, `pytest`), Rust stable (axum 0.8, tokio, rusqlite 0.32 `bundled`, reqwest 0.12 `blocking`+`json`, serde/serde_json, toml, anyhow, maud 0.26 `axum`, chrono), SQLite FTS5 `trigram` 토크나이저, Claude Messages API.

**Spec:** `docs/superpowers/specs/2026-11-23-logistics-sales-assistant-design.md`

## Global Constraints

- 사용자 1명, Windows 로컬 실행. 웹서버는 `127.0.0.1`에만 바인딩한다.
- 사업 형태: 법인(법인세, 일반과세자 부가세). 수입 방식: 회사가 직접 수입자로 정식 통관. 구매대행·목록통관·식품은 범위 밖.
- 출처 없는 항목은 단정하지 않는다. 근거를 못 찾거나 검증에 실패한 항목은 지우지 않고 `확인 필요`로 둔다.
- 필수 항목표에 있는데 결과에 없는 항목은 `누락 가능`으로 추가한다.
- 모든 근거에 시행일(해설 자료는 게시일)과 링크를 표시한다. 시행 전 개정이 있으면 `YYYY-MM-DD부터 바뀜` 경고를 붙인다.
- 화면 상단에 항상 "이 결과는 확인을 돕는 자료입니다. 최종 판단은 관세사·세무사에게 확인하세요."를 표시한다.
- API 키는 `config.toml`(git 제외)에만 둔다. `config.example.toml`만 커밋한다.
- Claude 모델 기본값 `claude-sonnet-5-5` (config로 변경 가능). 검증 호출은 생성 호출과 별도여야 한다.
- 로컬 LLM(Ollama)은 분류와 검색어 만들기만 맡는다. 생성과 검증은 항상 Claude가 한다. 기본값: `ollama_url = "http://127.0.0.1:11434"`, `local_model = "qwen3:4b-instruct-2507-q4_K_M"`.
- 테스트는 네트워크 없이 돈다(픽스처와 가짜 LLM). 실제 API는 명시된 스모크 단계에서만 쓴다.
- 1단계 범위 밖: 제품 사진 입력(스펙에서 선택 사항), 재고·물류 화면(2단계), 사업기획서(3단계), 임베딩 검색(평가에서 키워드 검색이 부족하다고 나올 때).

## Review Focus

1. **법령 응답의 삭제 조문·빈 조문** (`삭제 <2020. 1. 1.>`, 장·절 제목만 있는 줄): 현행 근거로 색인되면 안 된다. → Task 2 테스트
2. **Claude가 이상한 JSON을 돌려주거나 검색 결과에 없는 `source_id`를 댐**: 프로그램이 죽거나 항목이 사라지면 안 되고 `확인 필요`가 돼야 한다. → Task 8, 9 테스트
3. **인용문 공백·줄바꿈이 원문과 다름 / 너무 짧은 인용문**: 정당한 인용은 통과하고, 몇 글자짜리 인용은 무엇이든 맞아떨어지므로 거부해야 한다. → Task 8 테스트
4. **검색어에 따옴표·괄호 등 FTS 특수문자, 3글자 미만 한국어 단어(`수입`)**: SQL 오류 없이 결과가 나와야 한다. → Task 6 테스트
5. **수집 도중 한 자료가 실패**: 기존 DB 내용이 지워지지 않고 나머지 자료는 계속 수집돼야 한다. API 키 없음·네트워크 오류 시 화면은 오류를 보여주고 제품은 저장돼 다시 실행할 수 있어야 한다. → Task 4, 10 테스트

---

## 파일 구조

```
schema.sql                     공유 DB 스키마 (유일한 정의)
config.example.toml            키·모델·DB 경로 예시
.gitignore                     config.toml, data.db, target/, __pycache__/
ingest/                        Python 수집기
  __init__.py
  __main__.py                  python -m ingest refresh [--only 이름]
  db.py                        connect, upsert_source, Row
  lawgo.py                     국가법령정보센터: fetch/parse 법령·행정규칙
  docs.py                      PDF·HTML → 텍스트
  unipass.py                   관세율 fetch/parse
  sources.toml                 수집 대상 목록 (스펙 7절)
  requirements.txt             pypdf, pytest
  tests/                       pytest + fixtures/
app/                           Rust 앱
  Cargo.toml
  src/main.rs                  serve | eval 서브커맨드
  src/config.rs                config.toml 읽기
  src/db.rs                    DB 열기, 제품·체크리스트 저장
  src/search.rs                FTS 검색, 현행 버전, 시행 예정 개정
  src/llm.rs                   Llm 트레이트, Claude HTTP 구현
  src/required.rs              필수 항목표 로드·누락 대조
  src/verify.rs                기계 검증, AI 검증
  src/pipeline.rs              분류→검색→생성→검증→조립
  src/web.rs                   화면
  src/eval.rs                  예시 제품 세트 평가
data/required_items.toml       필수 항목표 (검토 전 표시)
eval/products.toml             예시 제품 6개 + 기대 정답
```

---

### Task 1: 공유 스키마와 Python DB 모듈

**Files:**
- Create: `schema.sql`, `config.example.toml`, `.gitignore`, `ingest/__init__.py`, `ingest/db.py`, `ingest/requirements.txt`
- Test: `ingest/tests/test_db.py`

**Interfaces:**
- Produces: `schema.sql`(아래 그대로), `ingest.db.Row`, `ingest.db.connect(path: str) -> sqlite3.Connection`, `ingest.db.upsert_source(conn, row: Row) -> None`

`schema.sql` (이 내용 그대로. Rust도 `include_str!`로 같은 파일을 쓴다):

```sql
CREATE TABLE IF NOT EXISTS sources (
  id TEXT PRIMARY KEY,            -- '{kind}:{doc_id}:{article}:{effective_date or published_date}'
  kind TEXT NOT NULL,             -- 법률|시행령|시행규칙|별표|행정규칙|해설|관세율
  title TEXT NOT NULL,            -- 법령명/고시명/자료명
  article TEXT NOT NULL,          -- '제12조', '제12조의2', '별표 1', HS 10자리, 해설은 절 제목
  text TEXT NOT NULL,
  effective_date TEXT,            -- YYYY-MM-DD, 해설은 NULL
  published_date TEXT,            -- YYYY-MM-DD
  url TEXT NOT NULL,
  fetched_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS sources_group ON sources(kind, title, article, effective_date);
CREATE VIRTUAL TABLE IF NOT EXISTS sources_fts USING fts5(
  title, article, text, content='sources', content_rowid='rowid', tokenize='trigram');
CREATE TRIGGER IF NOT EXISTS sources_ai AFTER INSERT ON sources BEGIN
  INSERT INTO sources_fts(rowid, title, article, text) VALUES (new.rowid, new.title, new.article, new.text); END;
CREATE TRIGGER IF NOT EXISTS sources_ad AFTER DELETE ON sources BEGIN
  INSERT INTO sources_fts(sources_fts, rowid, title, article, text) VALUES ('delete', old.rowid, old.title, old.article, old.text); END;
CREATE TRIGGER IF NOT EXISTS sources_au AFTER UPDATE ON sources BEGIN
  INSERT INTO sources_fts(sources_fts, rowid, title, article, text) VALUES ('delete', old.rowid, old.title, old.article, old.text);
  INSERT INTO sources_fts(rowid, title, article, text) VALUES (new.rowid, new.title, new.article, new.text); END;

CREATE TABLE IF NOT EXISTS products (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL, description TEXT NOT NULL, material TEXT NOT NULL DEFAULT '',
  powered INTEGER NOT NULL DEFAULT 0, wireless INTEGER NOT NULL DEFAULT 0,
  target_age TEXT, created_at TEXT NOT NULL,
  types_json TEXT, hs_json TEXT, last_error TEXT
);
CREATE TABLE IF NOT EXISTS checklist_items (
  id INTEGER PRIMARY KEY,
  product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
  category TEXT NOT NULL,          -- 법적|세무|물류
  action TEXT NOT NULL, explanation TEXT NOT NULL,
  source_id TEXT, quote TEXT, required_key TEXT,
  status TEXT NOT NULL,            -- 확인됨|확인 필요|누락 가능
  status_reason TEXT NOT NULL DEFAULT '',
  upcoming_change TEXT
);
```

`config.example.toml`:

```toml
db_path = "data.db"
anthropic_api_key = ""
model = "claude-sonnet-5-5"
law_oc = ""        # 국가법령정보센터 Open API OC 값
unipass_key = ""   # 관세청 UNI-PASS 인증키
```

- [ ] **Step 1: Write the failing test** — `ingest/tests/test_db.py`

```python
def test_upsert_is_idempotent_and_searchable(tmp_path):
    conn = connect(str(tmp_path / "t.db"))
    row = Row(id="법률:001:제1조:2024-01-01", kind="법률", title="관세법", article="제1조",
              text="이 법은 관세의 부과·징수 및 수출입물품의 통관을 적정하게 한다.",
              effective_date="2024-01-01", published_date="2023-12-01", url="https://law.go.kr/x")
    upsert_source(conn, row); upsert_source(conn, row)
    assert conn.execute("select count(*) from sources").fetchone()[0] == 1
    hits = conn.execute("select rowid from sources_fts where sources_fts match '\"수출입물품\"'").fetchall()
    assert len(hits) == 1

def test_new_effective_date_keeps_old_version(tmp_path):
    conn = connect(str(tmp_path / "t.db"))
    base = dict(kind="법률", title="관세법", article="제1조", published_date=None, url="u")
    upsert_source(conn, Row(id="a", text="옛 내용", effective_date="2020-01-01", **base))
    upsert_source(conn, Row(id="b", text="새 내용", effective_date="2025-01-01", **base))
    assert conn.execute("select count(*) from sources").fetchone()[0] == 2
```

- [ ] **Step 2:** `cd ingest && python -m pytest tests/test_db.py -v` → FAIL (`ImportError`)
- [ ] **Step 3:** `ingest/db.py`에 `@dataclass Row(id, kind, title, article, text, effective_date, published_date, url)`, `connect`(스키마 실행, `PRAGMA foreign_keys=ON`), `upsert_source`(`INSERT ... ON CONFLICT(id) DO UPDATE`, `fetched_at`은 현재 UTC ISO)를 구현한다. `schema.sql` 경로는 `Path(__file__).parent.parent / "schema.sql"`.
- [ ] **Step 4:** 같은 명령 → PASS
- [ ] **Step 5:** Commit `feat(ingest): shared schema and db module`

---

### Task 2: 국가법령정보센터 법령·행정규칙 파서

**Files:**
- Create: `ingest/lawgo.py`, `ingest/tests/fixtures/law_sample.xml`, `ingest/tests/fixtures/admrul_sample.xml`
- Test: `ingest/tests/test_lawgo.py`

**Interfaces:**
- Consumes: `Row`
- Produces: `parse_law(xml: str, kind: str) -> list[Row]` (kind: 법률|시행령|시행규칙), `parse_admrul(xml: str) -> list[Row]`, `fetch_law(name: str, oc: str) -> str`, `fetch_admrul(name: str, oc: str) -> str`

API: `http://www.law.go.kr/DRF/lawSearch.do?OC={oc}&target=law&type=XML&query={name}`로 ID를 찾고 `lawService.do?OC={oc}&target=law&type=XML&ID={id}`로 본문을 받는다. 행정규칙은 `target=admrul`. 법령 본문 XML에서 쓰는 요소: `기본정보/법령ID, 법령명_한글, 시행일자, 공포일자`, `조문/조문단위/{조문번호, 조문가지번호, 조문여부, 조문제목, 조문내용, 조문시행일자, 항/항내용, 항/호/호내용}`, `별표/별표단위/{별표번호, 별표제목, 별표서식PDF파일링크}`. 픽스처는 이 구조로 직접 만들고, Step 6에서 실제 응답과 대조한다.

규칙:
- `조문여부 != "조문"`(장·절 제목)은 건너뛴다.
- 본문(조문내용+항내용+호내용 이어붙임)이 `삭제`로 시작하면 건너뛴다.
- article: `제{조문번호}조` + 가지번호가 있으면 `의{가지번호}`.
- effective_date: `조문시행일자`가 있으면 그것, 없으면 `시행일자`. `YYYYMMDD` → `YYYY-MM-DD`.
- url: `https://www.law.go.kr/법령/{법령명_한글}/{article}`.
- 별표는 kind=`별표`, article=`별표 {번호}`, text는 일단 `별표제목`, url은 PDF 링크(Task 3이 본문을 채운다).

- [ ] **Step 1: Write the failing test**

```python
def test_parse_law_articles():
    rows = parse_law(read_fixture("law_sample.xml"), kind="법률")
    arts = {r.article: r for r in rows if r.kind == "법률"}
    assert "제241조" in arts and "제12조의2" in arts
    assert arts["제241조"].effective_date == "2025-01-01"
    assert "수입하려면" in arts["제241조"].text      # 항 내용까지 이어붙임
    assert all(not r.text.startswith("삭제") for r in rows)
    assert "제1장" not in "".join(r.article for r in rows)

def test_parse_law_appendix_rows():
    rows = parse_law(read_fixture("law_sample.xml"), kind="시행규칙")
    apx = [r for r in rows if r.kind == "별표"]
    assert apx[0].article == "별표 1" and apx[0].url.endswith(".pdf")

def test_parse_admrul():
    rows = parse_admrul(read_fixture("admrul_sample.xml"))
    assert rows and all(r.kind == "행정규칙" for r in rows)
    assert rows[0].effective_date and rows[0].title
```

픽스처 `law_sample.xml`에는 장 제목 1개, 정상 조문 `제241조`(항 2개, 조문시행일자 20250101), 가지 조문 `제12조의2`, `삭제 <2020. 1. 1.>` 조문 1개, 별표 1개(PDF 링크 `.pdf`)를 넣는다.

- [ ] **Step 2:** `python -m pytest tests/test_lawgo.py -v` → FAIL
- [ ] **Step 3:** `xml.etree.ElementTree`로 위 규칙대로 구현. fetch는 `urllib.request` + 타임아웃 30초, 검색 결과에서 `법령명한글`이 정확히 일치하는 첫 항목의 ID를 쓴다(없으면 `LookupError`).
- [ ] **Step 4:** → PASS
- [ ] **Step 5:** Commit `feat(ingest): law.go.kr parser`
- [ ] **Step 6 (스모크, OC 값 필요):** `python -c "from ingest.lawgo import *; print(len(parse_law(fetch_law('관세법', OC), '법률')))"` → 수백 개. 요소 이름이 픽스처와 다르면 파서와 픽스처를 실제 응답에 맞춰 고치고 다시 커밋한다.

---

### Task 3: 별표 PDF·해설 자료·관세율

**Files:**
- Create: `ingest/docs.py`, `ingest/unipass.py`, `ingest/tests/fixtures/sample.pdf`, `ingest/tests/fixtures/nts_guide.html`, `ingest/tests/fixtures/tariff_sample.xml`
- Test: `ingest/tests/test_docs.py`, `ingest/tests/test_unipass.py`

**Interfaces:**
- Produces: `pdf_text(data: bytes) -> str`, `html_text(html: str) -> str`, `split_sections(text: str, title: str, url: str, published_date: str) -> list[Row]` (kind=`해설`, effective_date=None, 빈 줄 2개 또는 `<h2>/<h3>` 경계로 절 분리, article=절 첫 줄 앞 40자), `parse_tariff(xml: str) -> list[Row]` (kind=`관세율`, article=HS 10자리 숫자, text=`품명 / 기본세율 x% / 협정세율(RCEP 등) …`), `fetch_tariff(hs_prefix: str, key: str) -> str`

UNI-PASS 관세율 API의 엔드포인트와 응답 요소 이름은 관세청 오픈API 문서(unipass.customs.go.kr → 오픈API)에서 확인해 픽스처를 만든다. 인터페이스는 위대로 고정.

- [ ] **Step 1: Write the failing tests**

```python
def test_pdf_text_extracts_korean():
    assert "안전확인" in pdf_text(read_bytes("sample.pdf"))

def test_html_sections_have_no_effective_date():
    rows = split_sections(html_text(read_fixture("nts_guide.html")), "수입 부가세 안내", "u", "2025-03-01")
    assert len(rows) >= 2
    assert all(r.kind == "해설" and r.effective_date is None and r.published_date == "2025-03-01" for r in rows)
    assert all("<" not in r.text for r in rows)

def test_parse_tariff_hs10():
    rows = parse_tariff(read_fixture("tariff_sample.xml"))
    assert all(len(r.article) == 10 and r.article.isdigit() for r in rows)
```

`sample.pdf`는 "안전확인" 문구가 든 한 쪽짜리 PDF.

- [ ] **Step 2:** → FAIL
- [ ] **Step 3:** `pypdf.PdfReader(io.BytesIO(data))`, `html.parser.HTMLParser` 서브클래스(script/style 무시)로 구현.
- [ ] **Step 4:** → PASS
- [ ] **Step 5:** Commit `feat(ingest): pdf/html docs and tariff parser`

---

### Task 4: 수집 명령과 수집 대상 목록

**Files:**
- Create: `ingest/__main__.py`, `ingest/sources.toml`
- Test: `ingest/tests/test_refresh.py`

**Interfaces:**
- Consumes: Task 1–3 전부
- Produces: `refresh(conn, sources: list[dict], cfg: dict, fetchers: dict | None = None) -> dict[str, str]` (자료 이름 → `"ok:{n}"` 또는 `"error:{메시지}"`), CLI `python -m ingest refresh [--only 이름] [--config ../config.toml]`

`sources.toml` 항목 형식: `[[source]] name, type(law|admrul|doc|tariff), kind(법률|시행령|시행규칙 — law일 때), url/path/published_date(doc일 때), hs_prefixes(tariff일 때)`. 스펙 7절 목록을 그대로 넣는다: 관세법·시행령·시행규칙, 대외무역법·시행령, 원산지표시 관련 고시, 관세법 제226조에 따른 세관장확인물품 및 확인방법 지정고시, 전자상거래 등에서의 소비자보호에 관한 법률·시행령, 가격표시제 실시요령, 부가가치세법·시행령, 법인세법·시행령, 전기용품 및 생활용품 안전관리법·시행령·시행규칙, 전파법·시행령, 어린이제품 안전 특별법·시행령·시행규칙, 화장품법·시행규칙, 생활화학제품 및 살생물제의 안전관리에 관한 법률(화학제품안전법)·시행령, 약사법·의료기기법(분류 경계 판단용 정의 조문), 국세청 수입 부가세·세금계산서 해설 페이지, 관세율(eval 제품들의 HS 2단위 `84 85 95 33 34 69`).

규칙: 자료 하나당 트랜잭션 하나. 실패하면 그 자료만 롤백하고 기록한 뒤 다음으로 넘어간다. 별표 행은 PDF를 받아 `pdf_text`로 text를 채우고, 실패하면 제목만 남긴다.

- [ ] **Step 1: Write the failing test**

```python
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
```

- [ ] **Step 2:** → FAIL
- [ ] **Step 3:** 구현. `fetchers` 기본값은 실제 fetch 함수들. CLI는 결과를 한 줄씩 출력하고, 하나라도 error면 종료코드 1.
- [ ] **Step 4:** → PASS
- [ ] **Step 5:** Commit `feat(ingest): refresh command and source list`
- [ ] **Step 6 (스모크, 키 필요):** `python -m ingest refresh` → 대부분 `ok:`, `data.db` 생성. 실패 항목은 이름이나 경로를 고쳐 다시 실행한다.

---

### Task 5: Rust 프로젝트, 설정, DB

**Files:**
- Create: `app/Cargo.toml`, `app/src/main.rs`, `app/src/config.rs`, `app/src/db.rs`
- Test: `app/src/db.rs` 안의 `#[cfg(test)]`

**Interfaces:**
- Produces:
  - `config::Config { db_path: PathBuf, anthropic_api_key: String, model: String, ollama_url: String, local_model: String }`, `config::load(path: &Path) -> anyhow::Result<Config>`. `ollama_url`과 `local_model`은 config에 없으면 Global Constraints의 기본값을 쓴다. `config.example.toml`에도 이 두 줄을 추가한다(Modify).
  - `db::open(path: &Path) -> rusqlite::Result<Connection>` (`include_str!("../../schema.sql")` 실행, foreign_keys ON). 테스트용 `db::open_memory()`.
  - `db::NewProduct { name, description, material: String, powered: bool, wireless: bool, target_age: Option<String> }`, `db::Product { id: i64, ..NewProduct 필드, types: Vec<String>, hs: Vec<String>, last_error: Option<String> }`
  - `db::insert_product(&Connection, &NewProduct) -> Result<i64>`, `get_product(&Connection, i64) -> Result<Option<Product>>`, `list_products(&Connection) -> Result<Vec<Product>>`, `set_classification(&Connection, id, &[String], &[String])`, `set_error(&Connection, id, Option<&str>)`
  - `db::Category`(`Legal|Tax|Logistics`, 저장값 `법적|세무|물류`), `db::Status`(`Verified|NeedsCheck|PossiblyMissing`, 저장값 `확인됨|확인 필요|누락 가능`)
  - `db::ChecklistItem { category, action: String, explanation: String, source_id: Option<String>, quote: Option<String>, required_key: Option<String>, status, status_reason: String, upcoming_change: Option<String> }`
  - `db::save_checklist(&Connection, product_id, &[ChecklistItem]) -> Result<()>` (기존 항목 삭제 후 삽입, 한 트랜잭션), `load_checklist(&Connection, product_id) -> Result<Vec<ChecklistItem>>`

- [ ] **Step 1: 툴체인 설치** — `winget install Rustlang.Rustup`, 그리고 안내에 따라 Visual Studio Build Tools(C++ 워크로드)를 설치한다. `cargo --version`이 출력되면 완료.
- [ ] **Step 2: Write the failing test**

```rust
#[test]
fn product_and_checklist_roundtrip() {
    let conn = open_memory().unwrap();
    let id = insert_product(&conn, &NewProduct { name: "USB 가습기".into(), description: "책상용".into(),
        material: "ABS".into(), powered: true, wireless: false, target_age: None }).unwrap();
    let item = ChecklistItem { category: Category::Legal, action: "KC 안전확인".into(), explanation: "쉬운 설명".into(),
        source_id: None, quote: None, required_key: Some("elec.kc".into()), status: Status::NeedsCheck,
        status_reason: "근거 없음".into(), upcoming_change: None };
    save_checklist(&conn, id, &[item.clone(), item.clone()]).unwrap();
    save_checklist(&conn, id, &[item.clone()]).unwrap();            // 교체
    let got = load_checklist(&conn, id).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].status, Status::NeedsCheck);
    assert_eq!(get_product(&conn, id).unwrap().unwrap().name, "USB 가습기");
}
```

- [ ] **Step 3:** `cd app && cargo test db::` → FAIL (컴파일 오류)
- [ ] **Step 4:** 구현. `main.rs`는 `serve`/`eval` 서브커맨드 자리만 두고(`std::env::args`), 내용은 Task 10, 11에서 채운다.
- [ ] **Step 5:** → PASS
- [ ] **Step 6:** Commit `feat(app): rust skeleton, config, db`

---

### Task 6: 근거 검색

**Files:**
- Create: `app/src/search.rs`

**Interfaces:**
- Consumes: `db::open_memory`
- Produces:
  - `search::Source { id, kind, title, article, text, url: String, effective_date: Option<String>, published_date: Option<String> }`
  - `search::search(&Connection, query: &str, limit: usize, today: &str) -> Result<Vec<Source>>`
  - `search::get_source(&Connection, id: &str) -> Result<Option<Source>>`
  - `search::upcoming_change(&Connection, &Source, today: &str) -> Result<Option<String>>` (같은 kind·title·article에 effective_date > today인 버전이 있으면 `"YYYY-MM-DD부터 바뀜"`)
  - `search::hs_exists(&Connection, code: &str) -> Result<bool>` (kind=관세율, article=code)
  - `search::grade_label(&Source) -> String` (해설: `"해설 자료 (게시일 YYYY-MM-DD)"`, 그 외: `"{kind} (시행 YYYY-MM-DD)"`)

규칙:
- 검색어는 공백으로 나눈다. 3글자 이상 단어는 각각 큰따옴표로 감싸(내부 `"`는 `""`) `OR`로 묶어 FTS `MATCH`에 넣고 `bm25` 순으로 정렬한다. 3글자 미만 단어만 있으면 `text LIKE '%단어%'`로 대체한다.
- 현행 버전만 돌려준다: 같은 (kind, title, article) 중 `COALESCE(effective_date, published_date) <= today`인 것 가운데 가장 최신. 해설처럼 effective_date가 없으면 게시일 기준.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn returns_only_current_version_and_warns_upcoming() {
    let c = seeded(); // 관세법 제241조: 2020-01-01 "옛 수입신고 규정", 2027-01-01 "새 수입신고 규정"
    let hits = search(&c, "수입신고 규정", 10, "2026-11-30").unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].text.contains("옛"));
    assert_eq!(upcoming_change(&c, &hits[0], "2026-11-30").unwrap().as_deref(), Some("2027-01-01부터 바뀜"));
}
#[test] fn special_chars_do_not_error() {
    let c = seeded();
    assert!(search(&c, "\"(전기)* 용품 OR", 10, "2026-11-30").is_ok());
}
#[test] fn short_korean_terms_fall_back_to_like() {
    let c = seeded();
    assert!(!search(&c, "수입", 10, "2026-11-30").unwrap().is_empty());
}
```

`seeded()`는 `open_memory()` 후 `sources`에 INSERT하는 헬퍼다. Task 9도 쓰므로 `#[cfg(test)] pub(crate) fn seeded()`로 모듈 수준에 둔다.

- [ ] **Step 2:** `cargo test search::` → FAIL
- [ ] **Step 3:** 구현 (윈도 함수 `ROW_NUMBER() OVER (PARTITION BY kind,title,article ORDER BY COALESCE(effective_date,published_date) DESC)`로 현행 버전 선택)
- [ ] **Step 4:** → PASS
- [ ] **Step 5:** Commit `feat(app): source search with versioning`

---

### Task 7: Claude 호출과 필수 항목표

**Files:**
- Create: `app/src/llm.rs`, `app/src/required.rs`, `data/required_items.toml`

**Interfaces:**
- Produces:
  - `llm::ToolSpec { name: &'static str, description: &'static str, input_schema: serde_json::Value }`
  - `trait llm::Llm { fn call_tool(&self, system: &str, user: &str, tool: &ToolSpec) -> anyhow::Result<serde_json::Value>; }`
  - `llm::Claude { api_key: String, model: String }`가 `Llm` 구현: `reqwest::blocking`으로 `POST https://api.anthropic.com/v1/messages`, 헤더 `x-api-key`, `anthropic-version: 2023-06-01`, `max_tokens: 8000`, `tools: [tool]`, `tool_choice: {"type":"tool","name": tool.name}`. 응답 `content`에서 `type=="tool_use"` 블록의 `input`을 돌려준다. HTTP 오류, 429, tool_use 없음은 모두 `Err`(본문 앞 300자 포함). 타임아웃 120초.
  - `llm::Ollama { url: String, model: String }`가 `Llm` 구현: `POST {url}/api/chat`에 `{model, stream: false, format: tool.input_schema, messages: [{role:"system",content:system},{role:"user",content:user}], options: {temperature: 0}}`을 보내고, `message.content`를 JSON으로 파싱해 돌려준다. 연결이 실패하면 `Err("로컬 LLM(Ollama)에 연결할 수 없습니다. Ollama가 실행 중인지 확인하세요: …")`를 돌려준다. 타임아웃은 120초. 요청 본문은 `Ollama::body(&self, system, user, tool) -> Value`로, 응답 해석은 `Ollama::parse(resp: &str) -> anyhow::Result<Value>`로 분리해서 네트워크 없이 테스트한다.
  - `llm::FakeLlm(Mutex<VecDeque<anyhow::Result<Value>>>)` — `#[cfg(test)]`, `FakeLlm::new(Vec<anyhow::Result<Value>>)`, 호출마다 앞에서 하나씩 꺼낸다(비면 `Err`). `Mutex`라서 `Send + Sync`이므로 웹 테스트의 `AppState`에도 넣을 수 있다.
  - `required::RequiredItem { key: String, types: Vec<String>, category: String, action: String, basis: String, search: Vec<String>, reviewed: bool }`
  - `required::RequiredItems { items: Vec<RequiredItem> }`, `required::load(path) -> Result<RequiredItems>`, `RequiredItems::for_types(&self, types: &[String]) -> Vec<&RequiredItem>` (`"공통"` 항목은 항상 포함), `required::PRODUCT_TYPES: &[&str] = &["생활용품","전기용품","무선기기","어린이제품","화장품","생활화학제품","의약외품·의료기기 의심"]`

`data/required_items.toml` 초안. 모든 항목은 `reviewed = false`로 둔다. `basis`의 조문 번호는 수집된 DB에서 실제 조문을 찾아 확인한 뒤 적는다(못 찾으면 법령명만).

| key | types | category | action |
|---|---|---|---|
| customs.declaration | 공통 | 법적 | 수입신고 |
| customs.confirm_items | 공통 | 법적 | 세관장확인대상 여부 확인 |
| customs.tariff | 공통 | 세무 | 관세율 확인(기본·RCEP 협정세율, 원산지증명 필요 여부) |
| vat.import | 공통 | 세무 | 수입부가세 납부·매입세액 공제 |
| vat.invoice | 공통 | 세무 | 세금계산서 발급 |
| vat.return | 공통 | 세무 | 부가세 신고·납부 |
| origin.marking | 공통 | 법적 | 원산지 표시 |
| ecommerce.registration | 공통 | 법적 | 통신판매업 신고 |
| ecommerce.withdrawal | 공통 | 법적 | 청약철회 안내 |
| ecommerce.display | 공통 | 법적 | 사업자·상품 정보 표시 |
| price.display | 공통 | 법적 | 오프라인 가격 표시 |
| logistics.flow | 공통 | 물류 | 통관 후 입고·채널별 재고 배분 기록 |
| elec.kc | 전기용품, 생활용품 | 법적 | KC 안전인증·안전확인·공급자적합성확인 대상 여부와 표시 |
| radio.conformity | 무선기기 | 법적 | 전파법 적합성평가 |
| child.kc | 어린이제품 | 법적 | 어린이제품 안전인증 등과 표시 |
| cosmetic.registration | 화장품 | 법적 | 화장품책임판매업 등록 |
| cosmetic.labeling | 화장품 | 법적 | 화장품 표시·기재 사항 |
| chem.safety | 생활화학제품 | 법적 | 안전확인대상생활화학제품 신고·승인과 표시 |
| boundary.expert | 의약외품·의료기기 의심 | 법적 | 별도 허가 체계 해당 여부 전문가 확인 |

- [ ] **Step 1: Write the failing test** (`required.rs`)

```rust
#[test] fn common_items_always_included_and_types_valid() {
    let r = load(Path::new("../data/required_items.toml")).unwrap();
    let keys: Vec<_> = r.for_types(&["전기용품".into()]).iter().map(|i| i.key.clone()).collect();
    assert!(keys.contains(&"customs.declaration".to_string()) && keys.contains(&"elec.kc".to_string()));
    assert!(!keys.contains(&"cosmetic.labeling".to_string()));
    for i in &r.items { for t in &i.types { assert!(t == "공통" || PRODUCT_TYPES.contains(&t.as_str()), "{t}"); } }
}
```

`llm.rs` 테스트:

```rust
#[test] fn ollama_body_uses_schema_as_format() {
    let o = Ollama { url: "http://x".into(), model: "m".into() };
    let b = o.body("sys", "usr", &ToolSpec { name: "t", description: "d", input_schema: json!({"type":"object"}) });
    assert_eq!(b["format"], json!({"type":"object"}));
    assert_eq!(b["stream"], json!(false));
    assert_eq!(b["messages"][0]["role"], "system");
}
#[test] fn ollama_parse_reads_content_json_and_rejects_garbage() {
    assert_eq!(Ollama::parse(r#"{"message":{"content":"{\"a\":1}"}}"#).unwrap(), json!({"a":1}));
    assert!(Ollama::parse(r#"{"message":{"content":"not json"}}"#).is_err());
}
```

- [ ] **Step 2:** `cargo test required::` → FAIL
- [ ] **Step 3:** 두 파일 구현 + TOML 작성
- [ ] **Step 4:** → PASS
- [ ] **Step 5:** Commit `feat(app): claude client and required items table`

---

### Task 8: 검증

**Files:**
- Create: `app/src/verify.rs`

**Interfaces:**
- Consumes: `search::Source`, `llm::{Llm, ToolSpec}`
- Produces:
  - `verify::DraftItem { category: String, action: String, explanation: String, source_id: Option<String>, quote: Option<String>, required_key: Option<String> }` (serde Deserialize)
  - `verify::MIN_QUOTE_CHARS: usize = 15`
  - `verify::mechanical(item: &DraftItem, sources: &HashMap<String, Source>) -> Result<(), String>` — 실패 사유(한국어): `"근거 조문 없음"`, `"검색된 근거가 아닌 조문"`, `"인용문이 너무 짧음"`, `"인용문이 원문에 없음"`. 비교 전에 양쪽 모두 공백 문자를 전부 제거한다.
  - `verify::ai_check(llm: &dyn Llm, pairs: &[(&DraftItem, &Source)]) -> Vec<Result<(), String>>` — 한 번의 호출로 전부 판정. tool `record_verdicts` 입력 `{verdicts: [{index, supported: bool, reason}]}`. 호출 자체가 실패하거나 어떤 index의 판정이 빠지면 그 항목은 `Err("AI 검증 실패: …")`.

검증 프롬프트(system): "당신은 한국 법령 검토자다. 각 항목에 대해, 주어진 조문 원문만으로 항목의 '해야 할 일'이 뒷받침되는지 판정하라. 조문이 다른 상황을 말하거나 내용이 일부만 맞으면 supported=false. 추측하지 말라."

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn quote_whitespace_is_normalized_but_short_quote_rejected() {
    let src = source("s1", "수입하려는 자는 세관장에게\n해당 물품의 품명·규격·수량 및 가격을 신고하여야 한다.");
    let map = HashMap::from([("s1".to_string(), src)]);
    assert!(mechanical(&draft(Some("s1"), Some("세관장에게 해당 물품의 품명·규격·수량")), &map).is_ok());
    assert_eq!(mechanical(&draft(Some("s1"), Some("세관장")), &map).unwrap_err(), "인용문이 너무 짧음");
    assert_eq!(mechanical(&draft(Some("zz"), Some("세관장에게 해당 물품의 품명·규격·수량")), &map).unwrap_err(), "검색된 근거가 아닌 조문");
    assert_eq!(mechanical(&draft(None, None), &map).unwrap_err(), "근거 조문 없음");
}
#[test] fn ai_check_missing_verdict_and_call_failure_become_errors() {
    let (a, b, s) = (draft(Some("s1"), None), draft(Some("s1"), None), source("s1", "x"));
    let llm = FakeLlm::new(vec![Ok(json!({"verdicts":[{"index":0,"supported":true,"reason":"ok"}]}))]);
    let r = ai_check(&llm, &[(&a, &s), (&b, &s)]);
    assert!(r[0].is_ok() && r[1].is_err());
    let llm = FakeLlm::new(vec![Err(anyhow!("429"))]);
    assert!(ai_check(&llm, &[(&a, &s)])[0].as_ref().unwrap_err().starts_with("AI 검증 실패"));
}
```

- [ ] **Step 2:** `cargo test verify::` → FAIL
- [ ] **Step 3:** 구현
- [ ] **Step 4:** → PASS
- [ ] **Step 5:** Commit `feat(app): mechanical and ai verification`

---

### Task 9: 체크 파이프라인

**Files:**
- Create: `app/src/pipeline.rs`

**Interfaces:**
- Consumes: `db::*`, `search::*`, `llm::*`, `required::*`, `verify::*`
- Produces:
  - `pipeline::Classification { types: Vec<String>, hs_candidates: Vec<String> }`
  - `pipeline::Llms<'a> { pub local: &'a dyn Llm, pub claude: &'a dyn Llm }`
  - `pipeline::check_product(conn: &Connection, llms: &Llms, req: &RequiredItems, p: &Product, today: &str) -> anyhow::Result<(Classification, Vec<ChecklistItem>)>`

순서와 결정 사항 (1과 2a는 `llms.local`, 3과 4는 `llms.claude`):
1. **분류** (`local`) — tool `classify_product` `{types: [string], hs_candidates: [string], reason}`. `PRODUCT_TYPES`에 없는 type은 버린다. type이 하나도 안 남으면 `["생활용품"]`. HS 후보는 숫자만 남겨 10자리인 것 중 `hs_exists`가 참인 것만 남긴다. 분류 호출이 실패하면 `Err`를 돌려준다(R4).
2. **검색**
   - 2a. (`local`) tool `search_terms` `{terms: [string]}`로, 제품 정보를 보고 법령에서 찾을 만한 한국어 검색어를 최대 10개 만든다. 이 호출이 실패하거나 JSON이 깨지면 2a만 건너뛰고 계속한다.
   - 2b. `req.for_types(types)`의 각 항목 `search` 단어들, 2a 검색어, 제품명으로 `search(.., limit=8, today)`를 돌린다. id로 중복을 제거하고 최대 60개까지만 쓴다.
3. **생성** — tool `make_checklist` `{items: [DraftItem]}`. user 메시지에는 제품 정보, 분류, 전제("법인, 일반과세자, 회사가 직접 수입자로 정식 통관, 온라인·오프라인 동시 판매"), 필수 항목 key 목록(`key: action`), 검색된 근거(`[id] title article (시행일)\n원문`)를 넣는다. system: "주어진 근거 원문만 사용하라. 각 항목에 source_id와 원문에서 그대로 복사한 quote(15자 이상)를 넣어라. 근거가 없으면 source_id를 비워라. 필수 항목에 해당하면 required_key를 넣어라. explanation은 물류·법을 모르는 사람이 이해할 쉬운 말로 2~3문장." 생성 호출이 실패하면 `Err`를 돌려준다(Task 10이 화면에 표시).
4. **검증** — `mechanical`을 통과한 항목만 `ai_check`에 보낸다. 둘 다 통과하면 `Verified`, 하나라도 실패하면 `NeedsCheck` + 사유.
5. **시행 예정 개정** — source가 있는 항목마다 `upcoming_change`를 채운다.
6. **누락 대조** — `for_types`의 key 중 어떤 항목의 `required_key`에도 없는 것은 `PossiblyMissing` 항목으로 추가한다(action=표의 action, explanation=`"필수 확인 항목인데 근거 자료에서 찾지 못했습니다. 기준: {basis}"`, status_reason=`reviewed`가 false면 `"필수 항목표 검토 전"`).
7. 알 수 없는 category 문자열은 `Legal`로 처리하고, status_reason에 원래 값을 남긴다.

- [ ] **Step 1: Write the failing tests** — 로컬용 `FakeLlm`에는 분류와 검색어 응답 2개를, Claude용 `FakeLlm`에는 생성과 검증 응답 2개를 넣는다. 시드 DB는 `search` 테스트의 `seeded()`를 쓴다. 다음 테스트를 추가한다: 검색어 응답이 `Err`여도 `check_product`는 성공해야 한다(`search_terms_failure_is_skipped`).

```rust
#[test] fn bad_source_becomes_needs_check_and_missing_required_added() {
    // 생성 응답: (1) 올바른 인용 + required_key customs.declaration, (2) 검색에 없는 source_id "nope"
    let (_, items) = check_product(&c, &llm, &req, &p, "2026-11-30").unwrap();
    let decl = items.iter().find(|i| i.required_key.as_deref() == Some("customs.declaration")).unwrap();
    assert_eq!(decl.status, Status::Verified);
    assert!(items.iter().any(|i| i.status == Status::NeedsCheck && i.status_reason == "검색된 근거가 아닌 조문"));
    assert!(items.iter().any(|i| i.status == Status::PossiblyMissing && i.required_key.as_deref() == Some("vat.invoice")));
}
#[test] fn unknown_types_dropped_and_fallback() {
    // 분류 응답 types: ["우주선"] → types == ["생활용품"]
}
#[test] fn generation_failure_is_error() {
    // 생성 응답 Err → check_product가 Err
}
```

- [ ] **Step 2:** `cargo test pipeline::` → FAIL
- [ ] **Step 3:** 구현
- [ ] **Step 4:** → PASS
- [ ] **Step 5:** Commit `feat(app): product check pipeline`

---

### Task 10: 웹 화면

**Files:**
- Create: `app/src/web.rs`
- Modify: `app/src/main.rs` (`serve`)

**Interfaces:**
- Consumes: `config::load`, `db::*`, `pipeline::check_product`, `search::{get_source, grade_label}`, `required::load`, `llm::Claude`
- Produces: `web::router(state: AppState) -> axum::Router`, `AppState { db_path: PathBuf, local: Arc<dyn Llm + Send + Sync>, claude: Arc<dyn Llm + Send + Sync>, req: Arc<RequiredItems> }` (`main serve`는 config로 `Ollama`와 `Claude`를 만든다). `main serve`는 `127.0.0.1:8787`에 바인딩하고 주소를 출력한다.

라우트:
- `GET /` — 제품 목록(이름, 등록일, 항목 상태별 개수) + "새 제품" 링크
- `GET /products/new` — 폼: 제품명(필수), 설명(필수), 재질, 전원 사용(체크), 무선 기능(체크), 대상 연령
- `POST /products` — 빈 제품명·설명은 폼을 다시 보여주며 오류 표시. 정상 입력이면 먼저 제품을 저장한 뒤 `spawn_blocking`으로 `check_product`를 실행한다. 성공하면 분류와 체크리스트를 저장하고 `last_error=None`, 실패하면 `last_error`에 메시지를 저장한다. 그 뒤 `/products/{id}`로 리다이렉트한다.
- `POST /products/{id}/recheck` — 같은 실행을 다시 한다.
- `GET /products/{id}` — 상단 안내 문구(Global Constraints의 문장 그대로). `last_error`가 있으면 오류 상자와 "다시 실행" 버튼. 분류 결과와 HS 후보에는 "확정은 관세사가 합니다"를 붙인다. 체크리스트는 법적·세무·물류로 묶고, 항목마다 상태 배지, 해야 할 일, 쉬운 설명, 근거(`grade_label`, 법령명 조문, 링크, 인용문), `upcoming_change` 경고, `확인 필요`·`누락 가능`일 때 사유를 보여준다.

maud는 기본으로 HTML 이스케이프를 한다. 요청마다 `db::open`으로 연결을 새로 연다(동시성 단순화).

- [ ] **Step 1: Write the failing test** (`tower::ServiceExt::oneshot`)

```rust
#[tokio::test] async fn failed_check_keeps_product_and_shows_error() {
    let state = test_state(FakeLlm::new(vec![Err(anyhow!("API 키 없음"))]));   // 임시 파일 DB
    let res = router(state.clone()).oneshot(post_form("/products", "name=가습기&description=책상용")).await.unwrap();
    assert_eq!(res.status(), StatusCode::SEE_OTHER);
    let page = get_body(router(state), "/products/1").await;
    assert!(page.contains("API 키 없음") && page.contains("다시 실행") && page.contains("관세사·세무사"));
}
#[tokio::test] async fn empty_name_rejected() {
    let res = router(test_state(FakeLlm::new(vec![]))).oneshot(post_form("/products", "name=&description=x")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);   // 폼 재표시
}
#[tokio::test] async fn html_is_escaped() {
    // 제품명 "<script>" 저장 후 목록에 "&lt;script&gt;"
}
```

- [ ] **Step 2:** `cargo test web::` → FAIL
- [ ] **Step 3:** 구현
- [ ] **Step 4:** → PASS
- [ ] **Step 5:** Commit `feat(app): web ui`
- [ ] **Step 6 (스모크):** `cargo run -- serve` → 브라우저로 `http://127.0.0.1:8787`에서 "USB 가습기"를 등록하고, 체크리스트와 근거 링크가 나오는지 확인한다.

---

### Task 11: 예시 제품 세트 평가 (1단계 완료 기준)

**Files:**
- Create: `eval/products.toml`, `app/src/eval.rs`
- Modify: `app/src/main.rs` (`eval`)

**Interfaces:**
- Consumes: `pipeline::check_product`, `required::RequiredItems::for_types`
- Produces: `eval::Case { name, description, material: String, powered: bool, wireless: bool, target_age: Option<String>, expected_types: Vec<String> }`, `eval::score(case: &Case, cls: &Classification, items: &[ChecklistItem], req: &RequiredItems) -> CaseReport`, `CaseReport { missing_keys: Vec<String>, type_mismatch: bool, unverified_quotes: usize }`. `main eval`은 실제 Claude로 6개 제품을 돌린 뒤 표를 출력하고, 실패가 하나라도 있으면 종료코드 1.

`eval/products.toml`의 6개 제품과 `expected_types`:
- 책상용 USB 가습기 (전원 있음): 전기용품
- 블루투스 스피커 (전원 있음, 무선): 전기용품, 무선기기
- 만 3세 이상 원목 블록 장난감: 어린이제품
- 스킨케어 로션: 화장품
- 주방세제: 생활화학제품
- 도자기 밥그릇: 생활용품

**완료 기준(스펙 7-1):** 제품마다 기대 필수 key(`req.for_types(expected_types)`)가 모두 결과에 있어야 한다. 상태는 확인됨, 확인 필요, 누락 가능 중 무엇이든 괜찮다. 그리고 `source_id`가 있는 모든 항목이 기계 검증을 통과해야 한다(`unverified_quotes == 0`). 분류 불일치는 보고만 하고 실패로 치지는 않는다.

- [ ] **Step 1: Write the failing test**

```rust
#[test] fn score_reports_missing_keys() {
    let case = Case { expected_types: vec!["전기용품".into()], ..dummy() };
    let items = vec![item_with_key("customs.declaration")];
    let rep = score(&case, &cls(&["전기용품"]), &items, &req());
    assert!(rep.missing_keys.contains(&"elec.kc".to_string()));
    assert!(!rep.type_mismatch);
}
```

- [ ] **Step 2:** `cargo test eval::` → FAIL
- [ ] **Step 3:** 구현
- [ ] **Step 4:** → PASS
- [ ] **Step 5:** Commit `feat(app): eval set and runner`
- [ ] **Step 6 (완료 판정, 키와 data.db 필요):** `cargo run -- eval` → 6개 모두 통과. 실패하면 원인을 분류한다. 자료가 없으면 sources.toml을 고치고, 검색 실패면 required_items의 `search` 단어를 고치고, 생성 실패면 프롬프트를 고친다. 키워드 검색으로 계속 실패하면 임베딩 도입을 별도로 제안한다. 결과 표는 `eval/RESULTS.md`에 커밋한다.
