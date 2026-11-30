use serde::Deserialize;
use std::path::{Path, PathBuf};

#[allow(dead_code)]
#[derive(Debug, Deserialize)]
pub struct Config {
    pub db_path: PathBuf,
    pub anthropic_api_key: String,
    pub model: String,
    #[serde(default = "default_ollama_url")]
    pub ollama_url: String,
    #[serde(default = "default_local_model")]
    pub local_model: String,
}

#[allow(dead_code)]
fn default_ollama_url() -> String {
    "http://127.0.0.1:11434".into()
}
#[allow(dead_code)]
fn default_local_model() -> String {
    "qwen3:4b-instruct-2507-q4_K_M".into()
}

// Unknown keys (law_oc, unipass_key: Python side) are ignored by serde.
#[allow(dead_code)]
pub fn load(path: &Path) -> anyhow::Result<Config> {
    Ok(toml::from_str(&std::fs::read_to_string(path)?)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_unknown_keys() {
        let c: Config = toml::from_str("db_path=\"d.db\"\nanthropic_api_key=\"k\"\nmodel=\"m\"\nlaw_oc=\"x\"").unwrap();
        assert_eq!(c.ollama_url, "http://127.0.0.1:11434");
        assert_eq!(c.local_model, "qwen3:4b-instruct-2507-q4_K_M");
    }
}
