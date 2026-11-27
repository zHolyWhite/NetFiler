use clap::ValueEnum;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Language {
    #[value(name = "en")]
    English,
    #[value(name = "es")]
    Spanish,
}

impl Language {
    pub fn of_system() -> Self {
        sys_locale::get_locale()
            .map(|tag| Self::from_locale_tag(&tag))
            .unwrap_or(Self::English)
    }

    fn from_locale_tag(tag: &str) -> Self {
        let primary = tag.split(['-', '_', '.']).next().unwrap_or_default();
        if primary.eq_ignore_ascii_case("es") {
            Self::Spanish
        } else {
            Self::English
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Language;

    #[test]
    fn spanish_tags_select_spanish() {
        for tag in ["es", "es-ES", "es_MX.UTF-8", "ES-419"] {
            assert_eq!(Language::from_locale_tag(tag), Language::Spanish, "{tag}");
        }
    }

    #[test]
    fn other_tags_fall_back_to_english() {
        for tag in ["en-US", "fr-FR", "C", "POSIX", "", "est-EE"] {
            assert_eq!(Language::from_locale_tag(tag), Language::English, "{tag}");
        }
    }
}
