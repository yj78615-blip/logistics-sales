#![allow(dead_code)]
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

fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder().timeout(Duration::from_secs(120)).build()?)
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
        let resp = client()?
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
        let v: Value = serde_json::from_str(&text).map_err(|_| anyhow!("Claude 응답 해석 실패: {}", head300(&text)))?;
        v["content"]
            .as_array()
            .and_then(|a| a.iter().find(|b| b["type"] == "tool_use"))
            .map(|b| b["input"].clone())
            .ok_or_else(|| anyhow!("Claude 응답에 tool_use 없음: {}", head300(&text)))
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
        let resp = client()?.post(&url).json(&self.body(system, user, tool)).send().map_err(|e| {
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
pub struct FakeLlm(pub std::sync::Mutex<std::collections::VecDeque<Result<Value>>>);

#[cfg(test)]
impl FakeLlm {
    pub fn new(v: Vec<Result<Value>>) -> Self {
        Self(std::sync::Mutex::new(v.into()))
    }
}

#[cfg(test)]
impl Llm for FakeLlm {
    fn call_tool(&self, _: &str, _: &str, _: &ToolSpec) -> Result<Value> {
        self.0.lock().unwrap().pop_front().unwrap_or_else(|| Err(anyhow!("FakeLlm: 응답 소진")))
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
