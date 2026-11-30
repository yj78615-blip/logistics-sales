use anyhow::Result;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension};

#[derive(Debug, Clone)]
pub struct Source {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub article: String,
    pub text: String,
    pub url: String,
    pub effective_date: Option<String>,
    pub published_date: Option<String>,
}

const COLS: &str = "id,kind,title,article,text,url,effective_date,published_date";
const QCOLS: &str = "cur.id,cur.kind,cur.title,cur.article,cur.text,cur.url,cur.effective_date,cur.published_date";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Source> {
    Ok(Source {
        id: r.get(0)?,
        kind: r.get(1)?,
        title: r.get(2)?,
        article: r.get(3)?,
        text: r.get(4)?,
        url: r.get(5)?,
        effective_date: r.get(6)?,
        published_date: r.get(7)?,
    })
}

/// Current versions only (latest per kind/title/article with date <= today) that match the query.
pub fn search(c: &Connection, query: &str, limit: usize, today: &str) -> Result<Vec<Source>> {
    let terms: Vec<&str> = query.split_whitespace().collect();
    let long: Vec<String> = terms
        .iter()
        .filter(|t| t.chars().count() >= 3)
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    let cur = "WITH cur AS (SELECT rowid AS rid, *, ROW_NUMBER() OVER (
                 PARTITION BY kind,title,article ORDER BY COALESCE(effective_date,published_date) DESC) AS rn
               FROM sources WHERE COALESCE(effective_date,published_date) <= ?1)";
    let (sql, args): (String, Vec<String>) = if !long.is_empty() {
        (
            format!("{cur} SELECT {QCOLS} FROM cur JOIN sources_fts f ON f.rowid=cur.rid
                     WHERE rn=1 AND sources_fts MATCH ?2 ORDER BY bm25(sources_fts) LIMIT ?3"),
            vec![today.into(), long.join(" OR "), limit.to_string()],
        )
    } else if !terms.is_empty() {
        // ponytail: trigram can't index <3-char terms; LIKE full scan is fine at this corpus size.
        let like = vec!["text LIKE ? ESCAPE '\\'"; terms.len()].join(" OR ");
        let mut a: Vec<String> = vec![today.into()];
        a.extend(terms.iter().map(|t| format!("%{}%", t.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"))));
        a.push(limit.to_string());
        (
            format!("{cur} SELECT {COLS} FROM cur WHERE rn=1 AND ({like}) ORDER BY id LIMIT ?{}", terms.len() + 2),
            a,
        )
    } else {
        return Ok(vec![]);
    };
    let mut st = c.prepare(&sql)?;
    let rows = st.query_map(params_from_iter(args), row)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

pub fn get_source(c: &Connection, id: &str) -> Result<Option<Source>> {
    Ok(c.query_row(&format!("SELECT {COLS} FROM sources WHERE id=?"), [id], row).optional()?)
}

pub fn upcoming_change(c: &Connection, s: &Source, today: &str) -> Result<Option<String>> {
    let d: Option<String> = c.query_row(
        "SELECT MIN(effective_date) FROM sources WHERE kind=? AND title=? AND article=? AND effective_date > ?",
        params![s.kind, s.title, s.article, today],
        |r| r.get(0),
    )?;
    Ok(d.map(|d| format!("{d}부터 바뀜")))
}

/// HS 코드의 현재 관세율 행 (search와 같은 현재 버전 규칙: 날짜 <= today 중 최신).
pub fn tariff_row(c: &Connection, code: &str, today: &str) -> Result<Option<Source>> {
    Ok(c.query_row(
        &format!("SELECT {COLS} FROM sources WHERE kind='관세율' AND article=?1 AND COALESCE(effective_date,published_date) <= ?2
                  ORDER BY COALESCE(effective_date,published_date) DESC LIMIT 1"),
        params![code, today],
        row,
    )
    .optional()?)
}

pub fn hs_exists(c: &Connection, code: &str) -> Result<bool> {
    Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM sources WHERE kind='관세율' AND article=?)", [code], |r| r.get(0))?)
}

pub fn grade_label(s: &Source) -> String {
    if s.kind == "해설" {
        format!("해설 자료 (게시일 {})", s.published_date.as_deref().unwrap_or(""))
    } else {
        format!("{} (시행 {})", s.kind, s.effective_date.as_deref().or(s.published_date.as_deref()).unwrap_or(""))
    }
}

#[cfg(test)]
pub(crate) fn seeded() -> Connection {
    let c = crate::db::open_memory().unwrap();
    let rows = [
        ("법률:관세법:제241조:2020-01-01", "법률", "관세법", "제241조", "옛 수입신고 규정", Some("2020-01-01"), None),
        ("법률:관세법:제241조:2027-01-01", "법률", "관세법", "제241조", "새 수입신고 규정", Some("2027-01-01"), None),
        ("관세율:8509809000:2026-01-01", "관세율", "관세율표", "8509809000", "기타 전기기기 가정용", None, Some("2026-01-01")),
        ("해설:품목분류해설:가습기:2025-06-01", "해설", "품목분류해설", "가습기", "전기 가습기 분류 해설", None, Some("2025-06-01")),
    ];
    for (id, kind, title, article, text, eff, publ) in rows {
        c.execute(
            "INSERT INTO sources(id,kind,title,article,text,effective_date,published_date,url,fetched_at)
             VALUES(?,?,?,?,?,?,?,'http://x','now')",
            params![id, kind, title, article, text, eff, publ],
        )
        .unwrap();
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_only_current_version_and_warns_upcoming() {
        let c = seeded();
        let hits = search(&c, "수입신고 규정", 10, "2026-11-30").unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits[0].text.contains("옛"));
        assert_eq!(upcoming_change(&c, &hits[0], "2026-11-30").unwrap().as_deref(), Some("2027-01-01부터 바뀜"));
    }
    #[test]
    fn special_chars_do_not_error() {
        let c = seeded();
        assert!(search(&c, "\"(전기)* 용품 OR", 10, "2026-11-30").is_ok());
    }
    #[test]
    fn short_korean_terms_fall_back_to_like() {
        let c = seeded();
        assert!(!search(&c, "수입", 10, "2026-11-30").unwrap().is_empty());
    }
    #[test]
    fn hs_and_grade_label() {
        let c = seeded();
        assert!(hs_exists(&c, "8509809000").unwrap());
        assert!(!hs_exists(&c, "0000.00.0000").unwrap());
        assert_eq!(tariff_row(&c, "8509809000", "2026-11-30").unwrap().unwrap().id, "관세율:8509809000:2026-01-01");
        assert!(tariff_row(&c, "8509809000", "2025-01-01").unwrap().is_none());
        let h = get_source(&c, "해설:품목분류해설:가습기:2025-06-01").unwrap().unwrap();
        assert_eq!(grade_label(&h), "해설 자료 (게시일 2025-06-01)");
        let l = get_source(&c, "법률:관세법:제241조:2020-01-01").unwrap().unwrap();
        assert_eq!(grade_label(&l), "법률 (시행 2020-01-01)");
        assert!(get_source(&c, "nope").unwrap().is_none());
    }
}
