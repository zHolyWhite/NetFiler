use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;

use clap::{Parser, Subcommand};
use netfiles_proto::ShareName;

use crate::config::NodeName;
use crate::language::Language;
use crate::pairing_code::PairingCode;
use crate::service_command::ServiceRole;

const DEFAULT_LISTEN: &str = "0.0.0.0:7443";

#[derive(Debug, Parser)]
#[command(
    name = "netfiles",
    version,
    about = "Mount a folder of another machine as a local folder"
)]
pub struct Cli {
    #[arg(long, global = true, value_enum)]
    pub lang: Option<Language>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, PartialEq, Eq, Subcommand)]
pub enum Command {
    Id,
    Init {
        #[arg(long, value_parser = node_name)]
        name: Option<NodeName>,
    },
    Share {
        #[arg(value_parser = share_name)]
        name: ShareName,
        folder: PathBuf,
    },
    Host {
        #[arg(long, default_value = DEFAULT_LISTEN)]
        listen: SocketAddr,
    },
    Pair {
        #[arg(long = "share", value_parser = share_name)]
        shares: Vec<ShareName>,
        #[arg(long)]
        read_only: bool,
        #[arg(long)]
        address: Option<String>,
        #[arg(long, default_value = DEFAULT_LISTEN)]
        listen: SocketAddr,
    },
    Join {
        code: PairingCode,
        #[arg(long)]
        mount: Option<PathBuf>,
        #[arg(long, requires = "mount", value_parser = share_name)]
        share: Option<ShareName>,
    },
    Mount {
        #[arg(requires = "path")]
        target: Option<RemoteShare>,
        path: Option<PathBuf>,
    },
    Status {
        #[arg(long)]
        json: bool,
    },
    Service {
        #[command(subcommand)]
        action: ServiceAction,
    },
    Mcp {
        targets: Vec<RemoteShare>,
    },
}

#[derive(Debug, PartialEq, Eq, Subcommand)]
pub enum ServiceAction {
    Install {
        #[arg(value_enum)]
        role: ServiceRole,
    },
    Uninstall {
        #[arg(value_enum)]
        role: ServiceRole,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteShare {
    pub peer: NodeName,
    pub share: ShareName,
}

impl FromStr for RemoteShare {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (peer, share) = text
            .split_once('/')
            .ok_or_else(|| format!("{text:?} must look like peer/share"))?;
        Ok(Self {
            peer: node_name(peer)?,
            share: share_name(share)?,
        })
    }
}

fn node_name(text: &str) -> Result<NodeName, String> {
    NodeName::try_from(text.to_owned())
}

fn share_name(text: &str) -> Result<ShareName, String> {
    ShareName::try_from(text.to_owned()).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clap::{CommandFactory, Parser};

    use super::{Cli, Command, ServiceAction};
    use crate::language::Language;
    use crate::service_command::ServiceRole;

    #[test]
    fn command_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_lang_before_or_after_the_command() {
        for args in [
            ["netfiles", "--lang", "es", "id"],
            ["netfiles", "id", "--lang", "es"],
        ] {
            let cli = Cli::try_parse_from(args).unwrap();
            assert_eq!(cli.command, Command::Id);
            assert_eq!(cli.lang, Some(Language::Spanish));
        }
        assert!(Cli::try_parse_from(["netfiles", "--lang", "fr", "id"]).is_err());
    }

    #[test]
    fn requires_a_command() {
        assert!(Cli::try_parse_from(["netfiles"]).is_err());
    }

    #[test]
    fn host_listens_on_the_default_port() {
        let cli = Cli::try_parse_from(["netfiles", "host"]).unwrap();
        assert_eq!(
            cli.command,
            Command::Host {
                listen: "0.0.0.0:7443".parse().unwrap()
            }
        );
    }

    #[test]
    fn mount_takes_a_target_with_its_path_or_nothing() {
        let cli = Cli::try_parse_from(["netfiles", "mount", "laptop/storage", "/mnt/net"]).unwrap();
        let Command::Mount { target, path } = cli.command else {
            panic!("expected mount");
        };
        let target = target.unwrap();
        assert_eq!(target.peer.to_string(), "laptop");
        assert_eq!(target.share.as_str(), "storage");
        assert_eq!(path, Some(PathBuf::from("/mnt/net")));
        assert!(Cli::try_parse_from(["netfiles", "mount"]).is_ok());
        assert!(Cli::try_parse_from(["netfiles", "mount", "laptop/storage"]).is_err());
        assert!(Cli::try_parse_from(["netfiles", "mount", "laptop", "/mnt/net"]).is_err());
    }

    #[test]
    fn parses_setup_commands() {
        let share = Cli::try_parse_from(["netfiles", "share", "storage", "D:\\Data"]).unwrap();
        assert!(matches!(share.command, Command::Share { .. }));
        assert!(Cli::try_parse_from(["netfiles", "share", "bad name", "x"]).is_err());
        let pair =
            Cli::try_parse_from(["netfiles", "pair", "--share", "storage", "--read-only"]).unwrap();
        let Command::Pair {
            shares, read_only, ..
        } = pair.command
        else {
            panic!("expected pair");
        };
        assert_eq!(shares.len(), 1);
        assert!(read_only);
        assert!(Cli::try_parse_from(["netfiles", "join", "not-a-code"]).is_err());
        let service = Cli::try_parse_from(["netfiles", "service", "install", "mount"]).unwrap();
        assert_eq!(
            service.command,
            Command::Service {
                action: ServiceAction::Install {
                    role: ServiceRole::Mount
                }
            }
        );
        let mcp = Cli::try_parse_from(["netfiles", "mcp", "laptop/storage"]).unwrap();
        assert!(matches!(mcp.command, Command::Mcp { targets } if targets.len() == 1));
    }
}
