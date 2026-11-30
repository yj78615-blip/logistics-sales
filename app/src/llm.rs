use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use std::time::Duration;

pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
}

pub trait Llm {
    fn call_tool(&self, system: &str, user: &str, tool: &ToolSpec) -> Result<Value>;
}

fn client(secs: u64) -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder().timeout(Duration::from_secs(secs)).build()?)
}

fn head300(s: &str) -> String {
    s.chars().take(300).collect()
}

pub struct Claude {
    pub api_key: String,
    pub model: String,
}

impl Llm for Claude {
    fn call_tool(&self, system: &str, user: &str, tool: &ToolSpec) -> Result<Value> {
        let body = json!({
            "model": self.model,
            "max_tokens": 8000,
            "system": system,
            "messages": [{"role": "user", "content": user}],
            "tools": [{"name": tool.name, "description": tool.description, "input_schema": tool.input_schema}],
            "tool_choice": {"type": "tool", "name": tool.name},
        });
        let resp = client(300)?
            .post("https://api.anthropic.com/v1/messages")
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", "2023-06-01")
            .json(&body)
            .send()
            .map_err(|e| anyhow!("Claude API 호출 실패: {e}"))?;
        let status = resp.status();
        let text = resp.text()?;
        if !status.is_success() {
            bail!("Claude API 오류 {status}: {}", head300(&text));
        }
        Self::parse(&text)
    }
}

impl Claude {
    /// 잘린 응답(max_tokens)이나 객체가 아닌 tool 입력은 오류로 본다.
    pub fn parse(resp: &str) -> Result<Value> {
        let v: Value = serde_json::from_str(resp).map_err(|_| anyhow!("Claude 응답 해석 실패: {}", head300(resp)))?;
        if v["stop_reason"] == "max_tokens" {
            bail!("Claude 응답이 길이 제한(max_tokens)으로 잘림");
        }
        let input = v["content"]
            .as_array()
            .and_then(|a| a.iter().find(|b| b["type"] == "tool_use"))
            .map(|b| b["input"].clone())
            .ok_or_else(|| anyhow!("Claude 응답에 tool_use 없음: {}", head300(resp)))?;
        if !input.is_object() {
            bail!("Claude tool 입력이 객체가 아님: {}", head300(resp));
        }
        Ok(input)
    }
}

pub struct Ollama {
    pub url: String,
    pub model: String,
}

impl Ollama {
    pub fn body(&self, system: &str, user: &str, tool: &ToolSpec) -> Value {
        json!({
            "model": self.model,
            "stream": false,
            "format": tool.input_schema,
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
            "options": {"temperature": 0},
        })
    }

    pub fn parse(resp: &str) -> Result<Value> {
        let v: Value = serde_json::from_str(resp).map_err(|_| anyhow!("Ollama 응답 해석 실패: {}", head300(resp)))?;
        let content = v["message"]["content"].as_str().ok_or_else(|| anyhow!("Ollama 응답에 message.content 없음: {}", head300(resp)))?;
        serde_json::from_str(content).map_err(|_| anyhow!("Ollama 출력이 JSON이 아님: {}", head300(content)))
    }
}

impl Llm for Ollama {
    fn call_tool(&self, system: &str, user: &str, tool: &ToolSpec) -> Result<Value> {
        let url = format!("{}/api/chat", self.url.trim_end_matches('/'));
        let resp = client(120)?.post(&url).json(&self.body(system, user, tool)).send().map_err(|e| {
            anyhow!("로컬 LLM(Ollama)에 연결할 수 없습니다. Ollama가 실행 중인지 확인하세요: {e}")
        })?;
        let status = resp.status();
        let text = resp.text()?;
        if !status.is_success() {
            bail!("Ollama 오류 {status}: {}", head300(&text));
        }
        Self::parse(&text)
    }
}

#[cfg(test)]
pub struct FakeLlm {
    pub replies: std::sync::Mutex<std::collections::VecDeque<Result<Value>>>,
    /// 받은 user 메시지 (호출 순서대로)
    pub prompts: std::sync::Mutex<Vec<String>>,
}

#[cfg(test)]
impl FakeLlm {
    pub fn new(v: Vec<Result<Value>>) -> Self {
        Self { replies: std::sync::Mutex::new(v.into()), prompts: Default::default() }
    }
}

#[cfg(test)]
impl Llm for FakeLlm {
    fn call_tool(&self, _: &str, user: &str, _: &ToolSpec) -> Result<Value> {
        self.prompts.lock().unwrap().push(user.to_string());
        self.replies.lock().unwrap().pop_front().unwrap_or_else(|| Err(anyhow!("FakeLlm: 응답 소진")))
    }
}

#[cfg(test)]
mod tests {
use super::*;

#[test]
fn ollama_body_uses_schema_as_format() {
    let o = Ollama { url: "http://x".into(), model: "m".into() };
    let b = o.body("sys", "usr", &ToolSpec { name: "t", description: "d", input_schema: json!({"type":"object"}) });
    assert_eq!(b["format"], json!({"type":"object"}));
    assert_eq!(b["stream"], json!(false));
    assert_eq!(b["messages"][0]["role"], "system");
}
#[test]
fn ollama_parse_reads_content_json_and_rejects_garbage() {
    assert_eq!(Ollama::parse(r#"{"message":{"content":"{\"a\":1}"}}"#).unwrap(), json!({"a":1}));
    assert!(Ollama::parse(r#"{"message":{"content":"not json"}}"#).is_err());
}
#[test]
fn claude_parse_ok_missing_tool_use_and_max_tokens() {
    let ok = r#"{"stop_reason":"tool_use","content":[{"type":"text","text":"x"},{"type":"tool_use","input":{"items":[]}}]}"#;
    assert_eq!(Claude::parse(ok).unwrap(), json!({"items":[]}));
    assert!(Claude::parse(r#"{"stop_reason":"end_turn","content":[{"type":"text","text":"x"}]}"#).is_err());
    assert!(Claude::parse(r#"{"stop_reason":"max_tokens","content":[{"type":"tool_use","input":{"items":[]}}]}"#).is_err());
    assert!(Claude::parse(r#"{"stop_reason":"tool_use","content":[{"type":"tool_use","input":"oops"}]}"#).is_err());
}
#[test]
fn fake_llm_pops_in_order_then_errs() {
    let f = FakeLlm::new(vec![Ok(json!(1))]);
    let t = ToolSpec { name: "t", description: "d", input_schema: json!({}) };
    assert_eq!(f.call_tool("", "", &t).unwrap(), json!(1));
    assert!(f.call_tool("", "", &t).is_err());
}
#[test]
fn clients_are_send_sync_and_object_safe() {
    fn ok<T: Send + Sync + ?Sized>() {}
    ok::<Claude>(); ok::<Ollama>(); ok::<dyn Llm + Send + Sync>();
}
}
