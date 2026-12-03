use crate::db::{Category, ChecklistItem, Product, Status};
use crate::llm::{Llm, ToolSpec};
use crate::required::{RequiredItems, PRODUCT_TYPES};
use crate::search::{hs_exists, search, tariff_row, upcoming_change, Source};
use crate::verify::{ai_check, clip, mechanical, DraftItem};
use anyhow::{anyhow, Result};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, PartialEq)]
pub struct Classification {
    pub types: Vec<String>,
    pub hs_candidates: Vec<String>,
}

pub struct Llms<'a> {
    pub local: &'a dyn Llm,
    pub claude: &'a dyn Llm,
}

fn str_list(v: &Value, key: &str) -> Vec<String> {
    v[key].as_array().into_iter().flatten().filter_map(|x| x.as_str().map(str::to_string)).collect()
}

fn product_info(p: &Product) -> String {
    format!(
        "제품명: {}\n설명: {}\n재질: {}\n전원 사용: {}\n무선 기능: {}\n사용 연령: {}",
        p.name,
        p.description,
        p.material,
        if p.powered { "예" } else { "아니오" },
        if p.wireless { "예" } else { "아니오" },
        p.target_age.as_deref().unwrap_or("해당 없음")
    )
}

fn classify(llm: &dyn Llm, conn: &Connection, p: &Product) -> Result<Classification> {
    let tool = ToolSpec {
        name: "classify_product",
        description: "제품을 유형과 HS 코드 후보로 분류한다",
        input_schema: json!({"type": "object", "properties": {
            "types": {"type": "array", "items": {"type": "string", "enum": PRODUCT_TYPES}},
            "hs_candidates": {"type": "array", "items": {"type": "string"}},
            "reason": {"type": "string"}}, "required": ["types", "hs_candidates", "reason"]}),
    };
    let sys = "일본에서 수입해 판매할 일반 소비재를 분류하라. types는 해당하는 것을 모두, hs_candidates는 HS 10자리 후보(숫자)를 적어라. 섬유제품은 타월·양말·타이츠·레깅스·섬유 가방처럼 섬유로 만든 제품이다. 건강·미용 효능을 내세우는 제품은 의약외품·의료기기 의심도 함께 고려하라.";
    let v = llm.call_tool(sys, &product_info(p), &tool).map_err(|e| anyhow!("제품 분류 실패: {e}"))?;
    let mut types: Vec<String> = vec![];
    for t in str_list(&v, "types") {
        if PRODUCT_TYPES.contains(&t.as_str()) && !types.contains(&t) {
            types.push(t);
        }
    }
    if types.is_empty() {
        types.push("생활용품".into());
    }
    let mut hs_candidates: Vec<String> = vec![];
    for h in str_list(&v, "hs_candidates") {
        let d: String = h.chars().filter(|c| c.is_ascii_digit()).collect();
        if d.len() != 10 {
            continue;
        }
        if hs_exists(conn, &d)? && !hs_candidates.contains(&d) {
            hs_candidates.push(d);
        }
    }
    Ok(Classification { types, hs_candidates })
}

fn search_terms(llm: &dyn Llm, p: &Product) -> Vec<String> {
    let tool = ToolSpec {
        name: "search_terms",
        description: "법령 검색어를 만든다",
        input_schema: json!({"type": "object", "properties": {"terms": {"type": "array", "items": {"type": "string"}}}, "required": ["terms"]}),
    };
    let sys = "제품 정보를 보고 한국 법령에서 찾아볼 만한 한국어 검색어를 최대 10개 만들어라.";
    // 실패하면 이 단계만 건너뛴다.
    llm.call_tool(sys, &product_info(p), &tool).map(|v| str_list(&v, "terms").into_iter().take(10).collect()).unwrap_or_default()
}

const SYSTEM_GEN: &str = "주어진 근거 원문만 사용하라. 각 항목에 source_id와 원문에서 그대로 복사한 quote(15자 이상)를 넣어라. 근거가 없으면 source_id를 비워라. 필수 항목에 해당하면 required_key를 넣어라. explanation은 물류·법을 모르는 사람이 이해할 쉬운 말로 2~3문장.";

pub fn check_product(
    conn: &Connection,
    llms: &Llms,
    req: &RequiredItems,
    p: &Product,
    today: &str,
) -> Result<(Classification, Vec<ChecklistItem>)> {
    let cl = classify(llms.local, conn, p)?;
    let required = req.for_types(&cl.types);

    // 2. 검색
    let mut queries: Vec<String> = required.iter().flat_map(|r| r.search.clone()).collect();
    queries.extend(search_terms(llms.local, p));
    queries.push(p.name.clone());
    let mut sources: Vec<Source> = vec![];
    let mut seen = HashSet::new();
    for q in &queries {
        for s in search(conn, q, 8, today)? {
            if sources.len() < 60 && seen.insert(s.id.clone()) {
                sources.push(s);
            }
        }
    }
    for code in &cl.hs_candidates {
        if let Some(s) = tariff_row(conn, code, today)? {
            if seen.insert(s.id.clone()) {
                sources.push(s);
            }
        }
    }
    let by_id: HashMap<String, Source> = sources.iter().map(|s| (s.id.clone(), s.clone())).collect();

    // 3. 생성
    let needles: Vec<&str> = queries.iter().flat_map(|q| q.split_whitespace()).collect();
    let user = format!(
        "[제품]\n{}\n\n[분류] {}\nHS 후보: {}\n\n[전제] 법인, 일반과세자, 회사가 직접 수입자로 정식 통관, 온라인·오프라인 동시 판매\n\n[필수 항목 key]\n{}\n\n[근거]\n{}",
        product_info(p),
        cl.types.join(", "),
        cl.hs_candidates.join(", "),
        required.iter().map(|r| format!("{}: {}", r.key, r.action)).collect::<Vec<_>>().join("\n"),
        sources
            .iter()
            .map(|s| format!("[{}] {} {} ({})\n{}", s.id, s.title, s.article, s.effective_date.as_deref().or(s.published_date.as_deref()).unwrap_or(""), clip(&s.text, &needles)))
            .collect::<Vec<_>>()
            .join("\n\n")
    );
    let draft_schema = json!({"type": "object", "properties": {
        "category": {"type": "string", "enum": ["법적", "세무", "물류"]}, "action": {"type": "string"}, "explanation": {"type": "string"},
        "source_id": {"type": ["string", "null"]}, "quote": {"type": ["string", "null"]}, "required_key": {"type": ["string", "null"]}},
        "required": ["category", "action", "explanation"]});
    let tool = ToolSpec {
        name: "make_checklist",
        description: "제품 체크리스트를 만든다",
        input_schema: json!({"type": "object", "properties": {"items": {"type": "array", "items": draft_schema}}, "required": ["items"]}),
    };
    let v = llms.claude.call_tool(SYSTEM_GEN, &user, &tool).map_err(|e| anyhow!("체크리스트 생성 실패: {e}"))?;
    let keys: HashSet<&str> = required.iter().map(|r| r.key.as_str()).collect();
    // 깨진 항목은 건너뛴다 (아래 누락 대조가 필수 항목을 다시 잡는다).
    let raw = v["items"].as_array().ok_or_else(|| anyhow!("체크리스트 생성 실패: 응답에 items 목록 없음"))?;
    let mut drafts: Vec<DraftItem> = raw.iter().filter_map(|x| serde_json::from_value(x.clone()).ok()).collect();
    for d in &mut drafts {
        if d.required_key.as_deref().is_some_and(|k| !keys.contains(k)) {
            d.required_key = None;
        }
    }

    // 4. 검증
    let mut verdict: Vec<Result<(), String>> = drafts.iter().map(|d| mechanical(d, &by_id)).collect();
    let pass: Vec<usize> = (0..drafts.len()).filter(|&i| verdict[i].is_ok()).collect();
    if !pass.is_empty() {
        let pairs: Vec<(&DraftItem, &Source)> = pass.iter().map(|&i| (&drafts[i], &by_id[drafts[i].source_id.as_deref().unwrap()])).collect();
        for (&i, r) in pass.iter().zip(ai_check(llms.claude, &pairs)) {
            verdict[i] = r;
        }
    }

    // 5. 시행 예정 개정 + 변환
    let mut items = vec![];
    for (d, v) in drafts.into_iter().zip(verdict) {
        let (category, cat_note) = match Category::parse(&d.category) {
            Some(c) => (c, None),
            None => (Category::Legal, Some(format!("알 수 없는 분류 '{}'", d.category))),
        };
        let upcoming = match d.source_id.as_ref().and_then(|id| by_id.get(id)) {
            Some(s) => upcoming_change(conn, s, today)?,
            None => None,
        };
        let (status, mut reason) = match v {
            Ok(()) => (Status::Verified, String::new()),
            Err(r) => (Status::NeedsCheck, r),
        };
        if let Some(n) = cat_note {
            reason = if reason.is_empty() { n } else { format!("{reason}; {n}") };
        }
        items.push(ChecklistItem {
            category,
            action: d.action,
            explanation: d.explanation,
            source_id: d.source_id,
            quote: d.quote,
            required_key: d.required_key,
            status,
            status_reason: reason,
            upcoming_change: upcoming,
        });
    }

    // 6. 누락 대조
    let covered: HashSet<String> = items.iter().filter_map(|i| i.required_key.clone()).collect();
    for r in required.iter().filter(|r| !covered.contains(&r.key)) {
        items.push(ChecklistItem {
            category: Category::parse(&r.category).unwrap_or(Category::Legal),
            action: r.action.clone(),
            explanation: format!("필수 확인 항목인데 근거 자료에서 찾지 못했습니다. 기준: {}", r.basis),
            source_id: None,
            quote: None,
            required_key: Some(r.key.clone()),
            status: Status::PossiblyMissing,
            status_reason: if r.reviewed { String::new() } else { "필수 항목표 검토 전".into() },
            upcoming_change: None,
        });
    }
    Ok((cl, items))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::FakeLlm;
    use crate::required::load;
    use std::path::Path;

    const DECL: &str = "수입신고. 수입하려는 자는 세관장에게 해당 물품의 품명·규격·수량 및 가격을 신고하여야 한다.";
    const DECL_ID: &str = "법률:관세법:제241조:2026-01-01";

    fn db() -> Connection {
        let c = crate::search::seeded();
        c.execute(
            "INSERT INTO sources(id,kind,title,article,text,effective_date,url,fetched_at)
             VALUES(?,?,?,?,?,?,'http://x','now')",
            rusqlite::params![DECL_ID, "법률", "관세법", "제241조", DECL, "2026-01-01"],
        )
        .unwrap();
        c
    }
    fn product() -> Product {
        Product { id: 1, name: "가습기".into(), description: "전기 가습기".into(), material: "플라스틱".into(), powered: true, wireless: false, target_age: None, types: vec![], hs: vec![], last_error: None }
    }
    fn req() -> RequiredItems {
        load(Path::new("../data/required_items.toml")).unwrap()
    }
    fn classify(types: Value, hs: Value) -> Result<Value> {
        Ok(json!({"types": types, "hs_candidates": hs, "reason": "r"}))
    }
    fn terms() -> Result<Value> {
        Ok(json!({"terms": ["수입신고"]}))
    }
    fn good_gen() -> Result<Value> {
        Ok(json!({"items": [
            {"category": "법적", "action": "수입신고", "explanation": "e", "source_id": DECL_ID,
             "quote": "세관장에게 해당 물품의 품명·규격·수량 및 가격을 신고하여야 한다", "required_key": "customs.declaration"},
            {"category": "법적", "action": "엉뚱", "explanation": "e", "source_id": "nope", "quote": "아무 인용문이나 열다섯 글자 넘게 적었다", "required_key": null}
        ]}))
    }
    fn verdicts() -> Result<Value> {
        Ok(json!({"verdicts": [{"index": 0, "supported": true, "reason": "ok"}]}))
    }
    fn run(local: Vec<Result<Value>>, claude: Vec<Result<Value>>) -> Result<(Classification, Vec<ChecklistItem>)> {
        let (l, c) = (FakeLlm::new(local), FakeLlm::new(claude));
        check_product(&db(), &Llms { local: &l, claude: &c }, &req(), &product(), "2026-11-30")
    }

    #[test]
    fn bad_source_becomes_needs_check_and_missing_required_added() {
        let (cl, items) = run(vec![classify(json!(["전기용품"]), json!(["8509.80-9000", "0000000000", "85098090"])), terms()], vec![good_gen(), verdicts()]).unwrap();
        assert_eq!(cl.types, vec!["전기용품"]);
        assert_eq!(cl.hs_candidates, vec!["8509809000"]);
        let decl = items.iter().find(|i| i.required_key.as_deref() == Some("customs.declaration")).unwrap();
        assert_eq!(decl.status, Status::Verified);
        assert!(items.iter().any(|i| i.status == Status::NeedsCheck && i.status_reason == "검색된 근거가 아닌 조문"));
        let miss = items.iter().find(|i| i.status == Status::PossiblyMissing && i.required_key.as_deref() == Some("vat.invoice")).unwrap();
        assert_eq!(miss.status_reason, "필수 항목표 검토 전");
        assert_eq!(miss.explanation, "필수 확인 항목인데 근거 자료에서 찾지 못했습니다. 기준: 부가가치세법");
        assert!(items.iter().any(|i| i.required_key.as_deref() == Some("elec.kc")));
    }
    #[test]
    fn unknown_types_dropped_and_fallback() {
        let (cl, _) = run(vec![classify(json!(["우주선"]), json!([])), terms()], vec![good_gen(), verdicts()]).unwrap();
        assert_eq!(cl.types, vec!["생활용품"]);
        let (cl, _) = run(vec![classify(json!(["우주선", "화장품"]), json!([])), terms()], vec![good_gen(), verdicts()]).unwrap();
        assert_eq!(cl.types, vec!["화장품"]);
    }
    #[test]
    fn generation_failure_is_error() {
        assert!(run(vec![classify(json!([]), json!([])), terms()], vec![Err(anyhow!("429"))]).is_err());
    }
    #[test]
    fn classification_failure_is_error() {
        assert!(run(vec![Err(anyhow!("down"))], vec![good_gen(), verdicts()]).is_err());
    }
    #[test]
    fn search_terms_failure_is_skipped() {
        let (_, items) = run(vec![classify(json!([]), json!([])), Err(anyhow!("bad json"))], vec![good_gen(), verdicts()]).unwrap();
        assert!(!items.is_empty());
    }
    #[test]
    fn no_mechanical_pass_skips_verify_and_bad_items_are_lenient() {
        // verify response absent: calling ai_check would turn into an error reason, but must not be called
        let gen = Ok(json!({"items": [{"bogus": 1}, {"category": "엉뚱", "action": "a", "explanation": "e", "source_id": null, "quote": null, "required_key": "not.a.key"}]}));
        let (_, items) = run(vec![classify(json!([]), json!([])), terms()], vec![gen]).unwrap();
        let it = items.iter().find(|i| i.action == "a").unwrap();
        assert_eq!(it.category, Category::Legal);
        assert_eq!(it.required_key, None);
        assert_eq!(it.status, Status::NeedsCheck);
        assert!(it.status_reason.contains("근거 조문 없음") && it.status_reason.contains("엉뚱"));
        assert!(items.iter().any(|i| i.required_key.as_deref() == Some("customs.declaration") && i.status == Status::PossiblyMissing));
    }
    #[test]
    fn generation_without_items_is_error() {
        assert!(run(vec![classify(json!([]), json!([])), terms()], vec![Ok(json!({"foo": 1}))]).is_err());
    }
    #[test]
    fn classified_hs_tariff_row_reaches_generation_prompt() {
        let c = db();
        c.execute("INSERT INTO sources(id,kind,title,article,text,published_date,url,fetched_at)
                   VALUES('관세율:8516790000:2026-01-01','관세율','전열기기','8516790000','전열기기 / 기본세율 8%','2026-01-01','u','now')", []).unwrap();
        let (l, cl) = (FakeLlm::new(vec![classify(json!([]), json!(["8516790000"])), terms()]), FakeLlm::new(vec![good_gen(), verdicts()]));
        check_product(&c, &Llms { local: &l, claude: &cl }, &req(), &product(), "2026-11-30").unwrap();
        assert!(cl.prompts.lock().unwrap()[0].contains("[관세율:8516790000:2026-01-01]"));
    }
    #[test]
    fn upcoming_change_filled() {
        let c = db();
        let (l, cl) = (FakeLlm::new(vec![classify(json!([]), json!([])), terms()]), FakeLlm::new(vec![good_gen(), verdicts()]));
        let (_, items) = check_product(&c, &Llms { local: &l, claude: &cl }, &req(), &product(), "2026-11-30").unwrap();
        let decl = items.iter().find(|i| i.required_key.as_deref() == Some("customs.declaration")).unwrap();
        assert_eq!(decl.upcoming_change.as_deref(), Some("2027-01-01부터 바뀜"));
    }
}
