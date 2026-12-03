//! 예시 제품 평가: 필수 key가 모두 있고 모든 인용이 기계 검증을 통과해야 통과.
use crate::db::{ChecklistItem, Status};
use crate::pipeline::Classification;
use crate::required::RequiredItems;
use crate::search::get_source;
use crate::verify::{mechanical, DraftItem};
use rusqlite::Connection;
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub name: String,
    pub description: String,
    pub material: String,
    pub powered: bool,
    pub wireless: bool,
    pub target_age: Option<String>,
    pub expected_types: Vec<String>,
}

#[derive(Deserialize)]
struct CaseFile {
    case: Vec<Case>,
}

pub fn load_cases(path: &std::path::Path) -> anyhow::Result<Vec<Case>> {
    Ok(toml::from_str::<CaseFile>(&std::fs::read_to_string(path)?)?.case)
}

#[derive(Debug, Clone, PartialEq)]
pub struct CaseReport {
    pub missing_keys: Vec<String>,
    pub type_mismatch: bool,
    pub unverified_quotes: usize,
}

impl CaseReport {
    pub fn passed(&self) -> bool {
        self.missing_keys.is_empty() && self.unverified_quotes == 0
    }
}

pub fn score(conn: &Connection, case: &Case, cls: &Classification, items: &[ChecklistItem], req: &RequiredItems) -> CaseReport {
    let missing_keys = req
        .for_types(&case.expected_types)
        .iter()
        // 누락 가능 항목만 있는 key는 누락으로 센다 (spec 7-1).
        .filter(|r| !items.iter().any(|i| i.status != Status::PossiblyMissing && i.required_key.as_deref() == Some(r.key.as_str())))
        .map(|r| r.key.clone())
        .collect();
    let mut a = cls.types.clone();
    let mut b = case.expected_types.clone();
    a.sort();
    b.sort();
    // source_id가 있는 항목을 mechanical과 같은 규칙으로 다시 검증. 조문을 못 찾으면 미검증.
    let unverified_quotes = items
        .iter()
        .filter(|i| i.source_id.is_some())
        .filter(|i| {
            let id = i.source_id.clone().unwrap();
            let Ok(Some(src)) = get_source(conn, &id) else { return true };
            let d = DraftItem {
                category: String::new(),
                action: i.action.clone(),
                explanation: i.explanation.clone(),
                source_id: i.source_id.clone(),
                quote: i.quote.clone(),
                required_key: None,
            };
            mechanical(&d, &HashMap::from([(id, src)])).is_err()
        })
        .count();
    CaseReport { missing_keys, type_mismatch: a != b, unverified_quotes }
}

/// 사례를 실제 DB에 제품으로 넣고 돌려 표를 출력한다. 실패가 하나라도 있으면 false.
pub fn run(conn: &Connection, llms: &crate::pipeline::Llms, req: &RequiredItems, cases: &[Case]) -> anyhow::Result<bool> {
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    println!("제품 | 기대 유형 | 분류 유형 | 누락 key | 미검증 인용 | 결과");
    let mut all_ok = true;
    for c in cases {
        let id = crate::db::insert_product(
            conn,
            &crate::db::NewProduct {
                name: c.name.clone(),
                description: c.description.clone(),
                material: c.material.clone(),
                powered: c.powered,
                wireless: c.wireless,
                target_age: c.target_age.clone(),
            },
        )?;
        let expected = c.expected_types.join(",");
        let p = crate::db::get_product(conn, id)?.ok_or_else(|| anyhow::anyhow!("제품 저장 실패"))?;
        match crate::pipeline::check_product(conn, llms, req, &p, &today) {
            Ok((cl, items)) => {
                crate::db::set_classification(conn, id, &cl.types, &cl.hs_candidates)?;
                crate::db::save_checklist(conn, id, &items)?;
                let r = score(conn, c, &cl, &items, req);
                let ok = r.passed();
                all_ok &= ok;
                let mark = if r.type_mismatch { " (유형 불일치)" } else { "" };
                println!(
                    "{} | {} | {}{} | {} | {} | {}",
                    c.name,
                    expected,
                    cl.types.join(","),
                    mark,
                    if r.missing_keys.is_empty() { "-".into() } else { r.missing_keys.join(",") },
                    r.unverified_quotes,
                    if ok { "통과" } else { "실패" }
                );
            }
            Err(e) => {
                all_ok = false;
                crate::db::set_error(conn, id, Some(&e.to_string()))?;
                println!("{} | {} | - | - | - | 실패: {e}", c.name, expected);
            }
        }
    }
    Ok(all_ok)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Category;
    use crate::search::seeded;

    fn dummy() -> Case {
        Case { name: "t".into(), description: "d".into(), material: "m".into(), powered: false, wireless: false, target_age: None, expected_types: vec![] }
    }
    fn cls(t: &[&str]) -> Classification {
        Classification { types: t.iter().map(|s| s.to_string()).collect(), hs_candidates: vec![] }
    }
    fn req() -> RequiredItems {
        crate::required::load(std::path::Path::new("../data/required_items.toml")).unwrap()
    }
    fn item(key: Option<&str>, src: Option<&str>, quote: Option<&str>) -> ChecklistItem {
        ChecklistItem {
            category: Category::Legal,
            action: "a".into(),
            explanation: "e".into(),
            source_id: src.map(Into::into),
            quote: quote.map(Into::into),
            required_key: key.map(Into::into),
            status: Status::NeedsCheck,
            status_reason: String::new(),
            upcoming_change: None,
        }
    }

    #[test]
    fn score_reports_missing_keys() {
        let case = Case { expected_types: vec!["전기용품".into()], ..dummy() };
        let items = vec![item(Some("customs.declaration"), None, None)];
        let rep = score(&seeded(), &case, &cls(&["전기용품"]), &items, &req());
        assert!(rep.missing_keys.contains(&"elec.kc".to_string()));
        assert!(!rep.missing_keys.contains(&"customs.declaration".to_string()));
        assert!(!rep.type_mismatch);
        assert!(!rep.passed());
    }

    #[test]
    fn key_covered_only_by_possibly_missing_counts_as_missing() {
        let case = Case { expected_types: vec!["전기용품".into()], ..dummy() };
        let mut miss = item(Some("customs.declaration"), None, None);
        miss.status = Status::PossiblyMissing;
        let rep = score(&seeded(), &case, &cls(&["전기용품"]), &[miss], &req());
        assert!(rep.missing_keys.contains(&"customs.declaration".to_string()));
    }

    #[test]
    fn score_counts_unverified_quotes() {
        let c = seeded();
        let id = "법률:관세법:제241조:2020-01-01";
        let items = vec![
            item(None, Some(id), Some("옛 수입신고 규정")), // 8자라 너무 짧음 -> 미검증
            item(None, Some(id), Some("원문에 전혀 없는 인용문입니다 정말로")),
            item(None, Some("없는:id"), Some("원문에 전혀 없는 인용문입니다 정말로")),
            item(None, None, None), // source_id 없음은 대상 아님
        ];
        let rep = score(&c, &dummy(), &cls(&[]), &items, &req());
        assert_eq!(rep.unverified_quotes, 3);
    }

    #[test]
    fn example_cases_use_known_types() {
        let cases = load_cases(std::path::Path::new("../eval/products.toml")).unwrap();
        assert!(cases.len() >= 13);
        for c in &cases {
            assert!(!c.expected_types.is_empty(), "{}", c.name);
            for t in &c.expected_types {
                assert!(crate::required::PRODUCT_TYPES.contains(&t.as_str()), "{}: {t}", c.name);
            }
        }
    }

    #[test]
    fn score_flags_type_mismatch_without_failing() {
        let case = Case { expected_types: vec!["화장품".into()], ..dummy() };
        let rep = score(&seeded(), &case, &cls(&["생활용품"]), &[], &req());
        assert!(rep.type_mismatch);
    }
}
