import sqlite3
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path

SCHEMA_PATH = Path(__file__).parent.parent / "schema.sql"


@dataclass
class Row:
    id: str
    kind: str
    title: str
    article: str
    text: str
    effective_date: str | None
    published_date: str | None
    url: str


def connect(path: str) -> sqlite3.Connection:
    conn = sqlite3.connect(path)
    conn.execute("PRAGMA foreign_keys=ON")
    conn.executescript(SCHEMA_PATH.read_text(encoding="utf-8"))
    return conn


def upsert_source(conn: sqlite3.Connection, row: Row) -> None:
    # ponytail: commit per row, batch into one transaction if ingest gets slow.
    conn.execute(
        """INSERT INTO sources (id, kind, title, article, text, effective_date, published_date, url, fetched_at)
           VALUES (:id, :kind, :title, :article, :text, :effective_date, :published_date, :url, :fetched_at)
           ON CONFLICT(id) DO UPDATE SET
             kind=excluded.kind, title=excluded.title, article=excluded.article, text=excluded.text,
             effective_date=excluded.effective_date, published_date=excluded.published_date,
             url=excluded.url, fetched_at=excluded.fetched_at""",
        {**row.__dict__, "fetched_at": datetime.now(timezone.utc).isoformat()},
    )
    conn.commit()
