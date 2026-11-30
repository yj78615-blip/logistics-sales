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
