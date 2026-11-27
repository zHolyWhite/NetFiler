mod catalog;
mod cli;
mod config;
mod host_command;
mod id_command;
mod language;
mod logging;
mod mount_adapter;
mod mount_command;
mod paths;
mod shutdown;

use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;

use crate::catalog::{Catalog, Message};
use crate::cli::{Cli, Command};
use crate::language::Language;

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
    let catalog = Arc::new(catalog);
    let outcome = match cli.command {
        Command::Id => id_command::run(&catalog),
        Command::Host { listen } => {
            logging::start();
            host_command::run(&catalog, listen)
        }
        Command::Mount { target, path } => {
            logging::start();
            mount_command::run(catalog.clone(), target.zip(path))
        }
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
