mod byte_size;
mod catalog;
mod cli;
mod config;
mod config_writer;
mod host_command;
mod id_command;
mod join_command;
mod language;
mod logging;
mod mcp;
mod mount_adapter;
mod mount_command;
mod pair_command;
mod pairing_code;
mod paths;
mod remote;
mod service_command;
mod setup_command;
mod shutdown;
mod status;
mod status_command;

use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;

use crate::catalog::{Catalog, Message};
use crate::cli::{Cli, Command, ServiceAction};
use crate::join_command::JoinOptions;
use crate::language::Language;
use crate::pair_command::PairOptions;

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
    match run(cli.command, &catalog) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let details = format!("{error:#}");
            eprintln!("{}", catalog.text(Message::Error, &[("details", &details)]));
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command, catalog: &Arc<Catalog>) -> anyhow::Result<()> {
    match command {
        Command::Id => id_command::run(catalog),
        Command::Init { name } => setup_command::init(catalog, name),
        Command::Share { name, folder } => setup_command::add_share(catalog, name, &folder),
        Command::Host { listen } => {
            logging::start();
            host_command::run(catalog, listen)
        }
        Command::Pair {
            shares,
            read_only,
            address,
            listen,
        } => {
            logging::start();
            let options = PairOptions {
                shares,
                read_only,
                address,
                listen,
            };
            pair_command::run(catalog, options)
        }
        Command::Join { code, mount, share } => {
            logging::start();
            join_command::run(catalog, JoinOptions { code, mount, share })
        }
        Command::Mount { target, path } => {
            logging::start();
            mount_command::run(catalog.clone(), target.zip(path))
        }
        Command::Status { json } => status_command::run(catalog, json),
        Command::Service { action } => match action {
            ServiceAction::Install { role } => service_command::install(catalog, role),
            ServiceAction::Uninstall { role } => service_command::uninstall(catalog, role),
        },
        Command::Mcp { targets } => {
            logging::start();
            mcp::run(catalog, targets)
        }
    }
}
