use crate::llm::{Llm, ToolSpec};
use crate::search::Source;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;

pub const MIN_QUOTE_CHARS: usize = 15;

#[derive(Debug, Clone, Deserialize)]
pub struct DraftItem {
    pub category: String,
    pub action: String,
    pub explanation: String,
    pub source_id: Option<String>,
    pub quote: Option<String>,
    pub required_key: Option<String>,
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

pub fn mechanical(item: &DraftItem, sources: &HashMap<String, Source>) -> Result<(), String> {
    let (Some(id), Some(quote)) = (item.source_id.as_deref(), item.quote.as_deref()) else {
        return Err("근거 조문 없음".into());
    };
    let src = sources.get(id).ok_or("검색된 근거가 아닌 조문")?;
    let q = squash(quote);
    if q.chars().count() < MIN_QUOTE_CHARS {
        return Err("인용문이 너무 짧음".into());
    }
    if !squash(&src.text).contains(&q) {
        return Err("인용문이 원문에 없음".into());
    }
    Ok(())
}

/// 프롬프트에 넣는 근거 원문 한 건의 최대 글자 수. mechanical은 항상 전체 원문으로 검사한다.
pub const MAX_SOURCE_CHARS: usize = 4000;

/// 원문을 MAX_SOURCE_CHARS 글자로 자른다(글자 단위). 검색어가 있으면 처음 나온 위치 주변, 없으면 앞부분.
pub fn clip(text: &str, needles: &[&str]) -> String {
    let total = text.chars().count();
    if total <= MAX_SOURCE_CHARS {
        return text.to_string();
    }
    let hit = needles.iter().filter(|n| !n.is_empty()).filter_map(|n| text.find(n)).min().unwrap_or(0);
    let start = text[..hit].chars().count().saturating_sub(MAX_SOURCE_CHARS / 4).min(total - MAX_SOURCE_CHARS);
    text.chars().skip(start).take(MAX_SOURCE_CHARS).collect()
}

const SYSTEM: &str = "당신은 한국 법령 검토자다. 각 항목에 대해, 주어진 조문 원문만으로 항목의 '해야 할 일'이 뒷받침되는지 판정하라. 조문이 다른 상황을 말하거나 내용이 일부만 맞으면 supported=false. 추측하지 말라.";

pub fn ai_check(llm: &dyn Llm, pairs: &[(&DraftItem, &Source)]) -> Vec<Result<(), String>> {
    let tool = ToolSpec {
        name: "record_verdicts",
        description: "각 항목의 근거 뒷받침 여부를 기록한다",
        input_schema: json!({
            "type": "object",
            "properties": {"verdicts": {"type": "array", "items": {"type": "object",
                "properties": {"index": {"type": "integer"}, "supported": {"type": "boolean"}, "reason": {"type": "string"}},
                "required": ["index", "supported", "reason"]}}},
            "required": ["verdicts"]
        }),
    };
    let user = pairs
        .iter()
        .enumerate()
        .map(|(i, (it, s))| {
            format!("[항목 {i}]
해야 할 일: {}
설명: {}
[조문 원문] {} {}
{}
", it.action, it.explanation, s.title, s.article, clip(&s.text, &[it.quote.as_deref().unwrap_or("")]))
        })
        .collect::<Vec<_>>()
        .join("
");
    let fail = |m: String| vec![Err(format!("AI 검증 실패: {m}")); pairs.len()];
    let v: Value = match llm.call_tool(SYSTEM, &user, &tool) {
        Ok(v) => v,
        Err(e) => return fail(e.to_string()),
    };
    let mut out: Vec<Option<Result<(), String>>> = vec![None; pairs.len()];
    for d in v["verdicts"].as_array().into_iter().flatten() {
        let (Some(i), Some(ok)) = (d["index"].as_u64().map(|i| i as usize), d["supported"].as_bool()) else { continue };
        if let Some(slot @ None) = out.get_mut(i) {
            *slot = Some(if ok { Ok(()) } else { Err(format!("AI 검증 실패: {}", d["reason"].as_str().unwrap_or("근거가 항목을 뒷받침하지 않음"))) });
        }
    }
    out.into_iter().map(|r| r.unwrap_or_else(|| Err("AI 검증 실패: 판정 누락".into()))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::FakeLlm;
    use anyhow::anyhow;

    fn source(id: &str, text: &str) -> Source {
        Source { id: id.into(), kind: "law".into(), title: "t".into(), article: "a".into(), text: text.into(), url: String::new(), effective_date: None, published_date: None }
    }
    fn draft(source_id: Option<&str>, quote: Option<&str>) -> DraftItem {
        DraftItem { category: "c".into(), action: "a".into(), explanation: "e".into(), source_id: source_id.map(Into::into), quote: quote.map(Into::into), required_key: None }
    }

    #[test] fn quote_whitespace_is_normalized_but_short_quote_rejected() {
        let src = source("s1", "수입하려는 자는 세관장에게\n해당 물품의 품명·규격·수량 및 가격을 신고하여야 한다.");
        let map = HashMap::from([("s1".to_string(), src)]);
        assert!(mechanical(&draft(Some("s1"), Some("세관장에게 해당 물품의 품명·규격·수량")), &map).is_ok());
        assert_eq!(mechanical(&draft(Some("s1"), Some("세관장")), &map).unwrap_err(), "인용문이 너무 짧음");
        assert_eq!(mechanical(&draft(Some("zz"), Some("세관장에게 해당 물품의 품명·규격·수량")), &map).unwrap_err(), "검색된 근거가 아닌 조문");
        assert_eq!(mechanical(&draft(None, None), &map).unwrap_err(), "근거 조문 없음");
    }
    #[test] fn quote_not_in_source_rejected() {
        let map = HashMap::from([("s1".to_string(), source("s1", "가나다라마바사아자차카타파하거너더러머버서어저처커터퍼허"))]);
        assert_eq!(mechanical(&draft(Some("s1"), Some("전혀 다른 문장이 여기에 들어간다 정말로")), &map).unwrap_err(), "인용문이 원문에 없음");
    }
    #[test] fn ai_check_missing_verdict_and_call_failure_become_errors() {
        let (a, b, s) = (draft(Some("s1"), None), draft(Some("s1"), None), source("s1", "x"));
        let llm = FakeLlm::new(vec![Ok(json!({"verdicts":[{"index":0,"supported":true,"reason":"ok"}]}))]);
        let r = ai_check(&llm, &[(&a, &s), (&b, &s)]);
        assert!(r[0].is_ok() && r[1].is_err());
        let llm = FakeLlm::new(vec![Err(anyhow!("429"))]);
        assert!(ai_check(&llm, &[(&a, &s)])[0].as_ref().unwrap_err().starts_with("AI 검증 실패"));
    }
    #[test] fn clip_caps_chars_multibyte_safe_and_windows_on_term() {
        let short = "가".repeat(10);
        assert_eq!(clip(&short, &["x"]), short);
        let long = format!("{}목표문장{}", "가".repeat(6000), "나".repeat(3000));
        let head = clip(&long, &["없는말"]);
        assert_eq!(head.chars().count(), MAX_SOURCE_CHARS);
        assert!(head.starts_with("가가"));
        let win = clip(&long, &["없는말", "목표문장"]);
        assert_eq!(win.chars().count(), MAX_SOURCE_CHARS);
        assert!(win.contains("목표문장"));
        let tail = clip(&format!("{}끝", "다".repeat(5000)), &["끝"]);
        assert_eq!(tail.chars().count(), MAX_SOURCE_CHARS);
        assert!(tail.ends_with('끝'));
    }
    #[test] fn ai_check_unsupported_and_bad_indexes() {
        let (a, s) = (draft(Some("s1"), None), source("s1", "x"));
        let llm = FakeLlm::new(vec![Ok(json!({"verdicts":[
            {"index":9,"supported":true,"reason":"?"},
            {"index":0,"supported":false,"reason":"다른 상황"},
            {"index":0,"supported":true,"reason":"dup"}]}))]);
        let r = ai_check(&llm, &[(&a, &s)]);
        assert!(r[0].as_ref().unwrap_err().contains("다른 상황"));
    }
}
