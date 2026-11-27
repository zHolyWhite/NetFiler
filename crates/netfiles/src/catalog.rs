use std::collections::HashMap;

use anyhow::Context;

use crate::language::Language;

const ENGLISH_SOURCE: &str = include_str!("../locales/en/messages.toml");
const SPANISH_SOURCE: &str = include_str!("../locales/es/messages.toml");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message {
    NodeName,
    NodeId,
    Error,
}

impl Message {
    #[cfg(test)]
    const ALL: [Message; 3] = [Message::NodeName, Message::NodeId, Message::Error];

    fn key(self) -> &'static str {
        match self {
            Message::NodeName => "node-name",
            Message::NodeId => "node-id",
            Message::Error => "error",
        }
    }
}

pub struct Catalog(HashMap<String, String>);

impl Catalog {
    pub fn for_language(language: Language) -> anyhow::Result<Self> {
        let source = match language {
            Language::English => ENGLISH_SOURCE,
            Language::Spanish => SPANISH_SOURCE,
        };
        let entries = toml::from_str(source)
            .with_context(|| format!("message catalog for {language:?} is malformed"))?;
        Ok(Self(entries))
    }

    pub fn text(&self, message: Message, values: &[(&str, &dyn std::fmt::Display)]) -> String {
        let template = self
            .0
            .get(message.key())
            .map_or(message.key(), String::as_str);
        values
            .iter()
            .fold(template.to_owned(), |text, (placeholder, value)| {
                text.replace(&format!("{{{placeholder}}}"), &value.to_string())
            })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{Catalog, Message};
    use crate::language::Language;

    const LANGUAGES: [Language; 2] = [Language::English, Language::Spanish];

    fn placeholders(template: &str) -> BTreeSet<&str> {
        template
            .split('{')
            .skip(1)
            .filter_map(|rest| rest.split_once('}').map(|(name, _)| name))
            .collect()
    }

    #[test]
    fn every_catalog_has_exactly_the_known_messages() {
        let expected: BTreeSet<&str> = Message::ALL.iter().map(|m| m.key()).collect();
        for language in LANGUAGES {
            let catalog = Catalog::for_language(language).unwrap();
            let keys: BTreeSet<&str> = catalog.0.keys().map(String::as_str).collect();
            assert_eq!(keys, expected, "{language:?}");
        }
    }

    #[test]
    fn translations_use_the_same_placeholders() {
        let english = Catalog::for_language(Language::English).unwrap();
        let spanish = Catalog::for_language(Language::Spanish).unwrap();
        for message in Message::ALL {
            assert_eq!(
                placeholders(&english.0[message.key()]),
                placeholders(&spanish.0[message.key()]),
                "{message:?}"
            );
        }
    }

    #[test]
    fn fills_placeholders() {
        let spanish = Catalog::for_language(Language::Spanish).unwrap();
        let text = spanish.text(Message::NodeName, &[("name", &"laptop")]);
        assert_eq!(text, "Nombre del nodo: laptop");
    }
}
