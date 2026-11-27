mod catalog;
mod cli;
mod config;
mod language;
mod paths;

use std::process::ExitCode;

use clap::Parser;
use netfiles_identity::NodeKey;

use crate::catalog::{Catalog, Message};
use crate::cli::{Cli, Command};
use crate::config::Config;
use crate::language::Language;
use crate::paths::ConfigDir;

fn main() -> ExitCode {
    let cli = Cli::parse();
    let language = cli.lang.unwrap_or_else(Language::of_system);
    let catalog = match Catalog::for_language(language) {
        Ok(catalog) => catalog,
        Err(error) => {
            eprintln!("error: {error:#}");
            return ExitCode::FAILURE;
        }
    };
    let outcome = match cli.command {
        Command::Id => show_identity(&catalog),
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let details = format!("{error:#}");
            eprintln!("{}", catalog.text(Message::Error, &[("details", &details)]));
            ExitCode::FAILURE
        }
    }
}

fn show_identity(catalog: &Catalog) -> anyhow::Result<()> {
    let config_dir = ConfigDir::for_current_user()?;
    let config = Config::load_if_present(&config_dir.config_file())?;
    let node_key = NodeKey::load_or_create(&config_dir.node_key_file())?;
    if let Some(config) = config {
        println!(
            "{}",
            catalog.text(Message::NodeName, &[("name", &config.node.name)])
        );
    }
    println!(
        "{}",
        catalog.text(Message::NodeId, &[("id", &node_key.node_id())])
    );
    Ok(())
}
