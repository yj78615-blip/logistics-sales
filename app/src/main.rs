mod config;
mod db;
mod llm;
mod pipeline;
mod required;
mod search;
mod verify;
mod web;

use std::path::PathBuf;
use std::sync::Arc;

async fn serve(config_path: PathBuf) -> anyhow::Result<()> {
    let cfg = config::load(&config_path)?;
    // db_path와 필수 항목표는 설정 파일이 있는 저장소 루트 기준.
    let root = config_path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let req = required::load(&root.join("data/required_items.toml"))?;
    let state = web::AppState {
        db_path: root.join(&cfg.db_path),
        local: Arc::new(llm::Ollama { url: cfg.ollama_url, model: cfg.local_model }),
        claude: Arc::new(llm::Claude { api_key: cfg.anthropic_api_key, model: cfg.model }),
        req: Arc::new(req),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:8787").await?;
    println!("http://127.0.0.1:8787");
    axum::serve(listener, web::router(state)).await?;
    Ok(())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some("serve") => {
            let cfg = match args.iter().position(|a| a == "--config") {
                Some(i) => args.get(i + 1).map(PathBuf::from).unwrap_or_else(|| "../config.toml".into()),
                None => "../config.toml".into(),
            };
            if let Err(e) = serve(cfg).await {
                eprintln!("오류: {e:#}");
                std::process::exit(1);
            }
        }
        Some("eval") => {
            eprintln!("not implemented yet");
            std::process::exit(2);
        }
        _ => {
            eprintln!("usage: logistics-sales serve|eval");
            std::process::exit(2);
        }
    }
}
