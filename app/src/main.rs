mod config;
mod db;
mod eval;
mod llm;
mod pipeline;
mod required;
mod search;
mod verify;
mod web;

use std::path::PathBuf;
use std::sync::Arc;

/// serve와 eval이 공유하는 설정 로딩. db_path와 필수 항목표는 설정 파일이 있는 저장소 루트 기준.
fn load_state(config_path: &std::path::Path) -> anyhow::Result<(web::AppState, PathBuf)> {
    let cfg = config::load(config_path).map_err(|e| anyhow::anyhow!("설정 파일을 읽을 수 없음 ({}): {e}", config_path.display()))?;
    let root = config_path.parent().map(|p| p.to_path_buf()).unwrap_or_default();
    let req = required::load(&root.join("data/required_items.toml"))?;
    let state = web::AppState {
        db_path: root.join(&cfg.db_path),
        local: Arc::new(llm::Ollama { url: cfg.ollama_url, model: cfg.local_model }),
        claude: Arc::new(llm::Claude { api_key: cfg.anthropic_api_key, model: cfg.model }),
        req: Arc::new(req),
    };
    Ok((state, root))
}

fn run_eval(config_path: PathBuf) -> anyhow::Result<bool> {
    let (s, root) = load_state(&config_path)?;
    let cases = eval::load_cases(&root.join("eval/products.toml"))?;
    let conn = db::open(&s.db_path)?;
    let llms = pipeline::Llms { local: s.local.as_ref(), claude: s.claude.as_ref() };
    eval::run(&conn, &llms, &s.req, &cases)
}

async fn serve(config_path: PathBuf) -> anyhow::Result<()> {
    let (state, _) = load_state(&config_path)?;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:8787").await?;
    println!("http://127.0.0.1:8787");
    axum::serve(listener, web::router(state)).await?;
    Ok(())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some(cmd @ ("serve" | "eval")) => {
            let cfg = match args.iter().position(|a| a == "--config") {
                Some(i) => args.get(i + 1).map(PathBuf::from).unwrap_or_else(|| "../config.toml".into()),
                None => "../config.toml".into(),
            };
            if cmd == "eval" {
                // 블로킹 HTTP 클라이언트라 런타임 스레드 밖에서 실행.
                match tokio::task::spawn_blocking(move || run_eval(cfg)).await.unwrap() {
                    Ok(true) => {}
                    Ok(false) => std::process::exit(1),
                    Err(e) => {
                        eprintln!("오류: {e:#}");
                        std::process::exit(1);
                    }
                }
                return;
            }
            if let Err(e) = serve(cfg).await {
                eprintln!("오류: {e:#}");
                std::process::exit(1);
            }
        }
        _ => {
            eprintln!("usage: logistics-sales serve|eval");
            std::process::exit(2);
        }
    }
}
