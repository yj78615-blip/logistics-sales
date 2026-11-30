from ingest.db import Row, connect, upsert_source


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

def test_upsert_leaves_transaction_to_caller(tmp_path):
    conn = connect(str(tmp_path / "t.db"))
    upsert_source(conn, Row(id="r", kind="법률", title="관세법", article="제1조", text="본문",
                            effective_date=None, published_date=None, url="u"))
    conn.rollback()
    assert conn.execute("select count(*) from sources").fetchone()[0] == 0
