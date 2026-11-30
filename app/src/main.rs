mod config;
mod db;
mod llm;
mod pipeline;
mod required;
mod search;
mod verify;

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("serve") | Some("eval") => {
            eprintln!("not implemented yet");
            std::process::exit(2);
        }
        _ => {
            eprintln!("usage: logistics-sales serve|eval");
            std::process::exit(2);
        }
    }
}
