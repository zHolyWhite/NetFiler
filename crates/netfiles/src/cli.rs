use clap::Parser;

use crate::language::Language;

#[derive(Debug, Parser)]
#[command(name = "netfiles", version)]
pub struct Cli {
    #[arg(long, global = true, value_enum)]
    pub lang: Option<Language>,
}

#[cfg(test)]
mod tests {
    use clap::{CommandFactory, Parser};

    use super::Cli;
    use crate::language::Language;

    #[test]
    fn command_definition_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_lang_flag() {
        let cli = Cli::try_parse_from(["netfiles", "--lang", "es"]).unwrap();
        assert_eq!(cli.lang, Some(Language::Spanish));
        assert!(Cli::try_parse_from(["netfiles", "--lang", "fr"]).is_err());
    }
}
