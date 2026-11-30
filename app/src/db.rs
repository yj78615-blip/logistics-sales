use rusqlite::{params, Connection, OptionalExtension, Result};
use std::path::Path;

const SCHEMA: &str = include_str!("../../schema.sql");

fn init(conn: Connection) -> Result<Connection> {
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    conn.execute_batch(SCHEMA)?;
    Ok(conn)
}

#[allow(dead_code)]
pub fn open(path: &Path) -> Result<Connection> {
    init(Connection::open(path)?)
}

#[allow(dead_code)]
pub fn open_memory() -> Result<Connection> {
    init(Connection::open_in_memory()?)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Category {
    Legal,
    Tax,
    Logistics,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Verified,
    NeedsCheck,
    PossiblyMissing,
}

impl Category {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Legal => "법적",
            Self::Tax => "세무",
            Self::Logistics => "물류",
        }
    }
    pub(crate) fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "법적" => Self::Legal,
            "세무" => Self::Tax,
            "물류" => Self::Logistics,
            _ => return None,
        })
    }
}

impl Status {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Verified => "확인됨",
            Self::NeedsCheck => "확인 필요",
            Self::PossiblyMissing => "누락 가능",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "확인됨" => Self::Verified,
            "확인 필요" => Self::NeedsCheck,
            "누락 가능" => Self::PossiblyMissing,
            _ => return None,
        })
    }
}

fn bad(col: usize, s: String) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, format!("unknown value {s}").into())
}

#[allow(dead_code)]
pub struct NewProduct {
    pub name: String,
    pub description: String,
    pub material: String,
    pub powered: bool,
    pub wireless: bool,
    pub target_age: Option<String>,
}

#[allow(dead_code)]
pub struct Product {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub material: String,
    pub powered: bool,
    pub wireless: bool,
    pub target_age: Option<String>,
    pub types: Vec<String>,
    pub hs: Vec<String>,
    pub last_error: Option<String>,
}

#[allow(dead_code)]
#[derive(Clone)]
pub struct ChecklistItem {
    pub category: Category,
    pub action: String,
    pub explanation: String,
    pub source_id: Option<String>,
    pub quote: Option<String>,
    pub required_key: Option<String>,
    pub status: Status,
    pub status_reason: String,
    pub upcoming_change: Option<String>,
}

#[allow(dead_code)]
pub fn insert_product(c: &Connection, p: &NewProduct) -> Result<i64> {
    c.execute(
        "INSERT INTO products(name,description,material,powered,wireless,target_age,created_at)
         VALUES(?,?,?,?,?,?,datetime('now'))",
        params![p.name, p.description, p.material, p.powered, p.wireless, p.target_age],
    )?;
    Ok(c.last_insert_rowid())
}

fn json_list(s: Option<String>) -> Vec<String> {
    s.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

const PRODUCT_COLS: &str = "id,name,description,material,powered,wireless,target_age,types_json,hs_json,last_error";

fn product_row(r: &rusqlite::Row) -> Result<Product> {
    Ok(Product {
        id: r.get(0)?,
        name: r.get(1)?,
        description: r.get(2)?,
        material: r.get(3)?,
        powered: r.get(4)?,
        wireless: r.get(5)?,
        target_age: r.get(6)?,
        types: json_list(r.get(7)?),
        hs: json_list(r.get(8)?),
        last_error: r.get(9)?,
    })
}

#[allow(dead_code)]
pub fn get_product(c: &Connection, id: i64) -> Result<Option<Product>> {
    c.query_row(&format!("SELECT {PRODUCT_COLS} FROM products WHERE id=?"), [id], product_row)
        .optional()
}

#[allow(dead_code)]
pub fn list_products(c: &Connection) -> Result<Vec<Product>> {
    c.prepare(&format!("SELECT {PRODUCT_COLS} FROM products ORDER BY id DESC"))?
        .query_map([], product_row)?
        .collect()
}

#[allow(dead_code)]
pub fn set_classification(c: &Connection, id: i64, types: &[String], hs: &[String]) -> Result<()> {
    c.execute(
        "UPDATE products SET types_json=?, hs_json=? WHERE id=?",
        params![serde_json::to_string(types).unwrap(), serde_json::to_string(hs).unwrap(), id],
    )?;
    Ok(())
}

#[allow(dead_code)]
pub fn set_error(c: &Connection, id: i64, err: Option<&str>) -> Result<()> {
    c.execute("UPDATE products SET last_error=? WHERE id=?", params![err, id])?;
    Ok(())
}

#[allow(dead_code)]
pub fn save_checklist(c: &Connection, product_id: i64, items: &[ChecklistItem]) -> Result<()> {
    let tx = c.unchecked_transaction()?;
    tx.execute("DELETE FROM checklist_items WHERE product_id=?", [product_id])?;
    for i in items {
        tx.execute(
            "INSERT INTO checklist_items(product_id,category,action,explanation,source_id,quote,required_key,status,status_reason,upcoming_change)
             VALUES(?,?,?,?,?,?,?,?,?,?)",
            params![
                product_id,
                i.category.as_str(),
                i.action,
                i.explanation,
                i.source_id,
                i.quote,
                i.required_key,
                i.status.as_str(),
                i.status_reason,
                i.upcoming_change
            ],
        )?;
    }
    tx.commit()
}

#[allow(dead_code)]
pub fn load_checklist(c: &Connection, product_id: i64) -> Result<Vec<ChecklistItem>> {
    c.prepare(
        "SELECT category,action,explanation,source_id,quote,required_key,status,status_reason,upcoming_change
         FROM checklist_items WHERE product_id=? ORDER BY id",
    )?
    .query_map([product_id], |r| {
        let (cat, st): (String, String) = (r.get(0)?, r.get(6)?);
        Ok(ChecklistItem {
            category: Category::parse(&cat).ok_or_else(|| bad(0, cat))?,
            action: r.get(1)?,
            explanation: r.get(2)?,
            source_id: r.get(3)?,
            quote: r.get(4)?,
            required_key: r.get(5)?,
            status: Status::parse(&st).ok_or_else(|| bad(6, st))?,
            status_reason: r.get(7)?,
            upcoming_change: r.get(8)?,
        })
    })?
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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

        set_classification(&conn, id, &["전기".into()], &["8509.80".into()]).unwrap();
        set_error(&conn, id, Some("x")).unwrap();
        let p = list_products(&conn).unwrap().remove(0);
        assert_eq!((p.types, p.hs, p.last_error),
            (vec!["전기".to_string()], vec!["8509.80".to_string()], Some("x".to_string())));
    }
}
