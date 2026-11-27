use std::io::IsTerminal;
use std::str::FromStr;

use tracing::level_filters::LevelFilter;

const LEVEL_VARIABLE: &str = "NETFILES_LOG";

pub fn start() {
    let level = std::env::var(LEVEL_VARIABLE)
        .ok()
        .and_then(|value| LevelFilter::from_str(&value).ok())
        .unwrap_or(LevelFilter::INFO);
    tracing_subscriber::fmt()
        .with_max_level(level)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal())
        .init();
}
