use clap::{Parser, Subcommand};

use crate::language::Language;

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
}

#[cfg(test)]
mod tests {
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
}
