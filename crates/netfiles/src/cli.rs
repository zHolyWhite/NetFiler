use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;

use clap::{Parser, Subcommand};
use netfiles_proto::ShareName;

use crate::config::NodeName;
use crate::language::Language;

const DEFAULT_LISTEN: &str = "0.0.0.0:7443";

#[derive(Debug, Parser)]
#[command(name = "netfiles", version)]
pub struct Cli {
    #[arg(long, global = true, value_enum)]
    pub lang: Option<Language>,
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, PartialEq, Eq, Subcommand)]
pub enum Command {
    Id,
    Host {
        #[arg(long, default_value = DEFAULT_LISTEN)]
        listen: SocketAddr,
    },
    Mount {
        #[arg(requires = "path")]
        target: Option<RemoteShare>,
        path: Option<PathBuf>,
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
            peer: NodeName::try_from(peer.to_owned())?,
            share: ShareName::try_from(share.to_owned()).map_err(|error| error.to_string())?,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use clap::{CommandFactory, Parser};

    use super::{Cli, Command};
    use crate::language::Language;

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
}
