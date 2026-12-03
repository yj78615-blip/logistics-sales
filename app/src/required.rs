use anyhow::Result;
use serde::Deserialize;
use std::path::Path;

pub const PRODUCT_TYPES: &[&str] = &["생활용품", "전기용품", "무선기기", "어린이제품", "화장품", "생활화학제품", "섬유제품", "의약외품·의료기기 의심"];

#[derive(Debug, Clone, Deserialize)]
pub struct RequiredItem {
    pub key: String,
    pub types: Vec<String>,
    pub category: String,
    pub action: String,
    pub basis: String,
    pub search: Vec<String>,
    pub reviewed: bool,
}

#[derive(Debug, Deserialize)]
pub struct RequiredItems {
    pub items: Vec<RequiredItem>,
}

pub fn load(path: &Path) -> Result<RequiredItems> {
    Ok(toml::from_str(&std::fs::read_to_string(path)?)?)
}

impl RequiredItems {
    /// "공통" 항목은 항상 포함.
    pub fn for_types(&self, types: &[String]) -> Vec<&RequiredItem> {
        self.items.iter().filter(|i| i.types.iter().any(|t| t == "공통" || types.contains(t))).collect()
    }
}

#[cfg(test)]
mod tests {
use super::*;

#[test]
fn common_items_always_included_and_types_valid() {
    let r = load(Path::new("../data/required_items.toml")).unwrap();
    let keys: Vec<_> = r.for_types(&["전기용품".into()]).iter().map(|i| i.key.clone()).collect();
    assert!(keys.contains(&"customs.declaration".to_string()) && keys.contains(&"elec.kc".to_string()));
    assert!(!keys.contains(&"cosmetic.labeling".to_string()));
    for i in &r.items { for t in &i.types { assert!(t == "공통" || PRODUCT_TYPES.contains(&t.as_str()), "{t}"); } }
    let textile: Vec<_> = r.for_types(&["섬유제품".into()]).iter().map(|i| i.key.clone()).collect();
    assert!(textile.contains(&"textile.labeling".to_string()) && textile.contains(&"ad.claims".to_string()));
    assert!(!keys.contains(&"textile.labeling".to_string()) && keys.contains(&"ad.claims".to_string()));
    assert!(r.items.iter().all(|i| !i.reviewed && !i.search.is_empty() && i.search.iter().all(|s| s.chars().count() >= 3)));
}
}
