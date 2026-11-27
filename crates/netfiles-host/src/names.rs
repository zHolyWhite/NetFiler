use netfiles_proto::{FsError, NameCase};

const MAX_NAME_BYTES: usize = 255;
const WINDOWS_FORBIDDEN_CHARS: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];
const WINDOWS_RESERVED_STEMS: &[&str] = &["CON", "PRN", "AUX", "NUL"];
const WINDOWS_NUMBERED_STEMS: &[&str] = &["COM", "LPT"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameRules {
    Posix,
    Windows,
}

impl NameRules {
    pub fn of_this_host() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else {
            Self::Posix
        }
    }

    pub fn name_case(self) -> NameCase {
        match self {
            Self::Posix => NameCase::Sensitive,
            Self::Windows => NameCase::Insensitive,
        }
    }

    pub fn validate(self, name: &str) -> Result<(), FsError> {
        let portable = !name.is_empty()
            && name != "."
            && name != ".."
            && name.len() <= MAX_NAME_BYTES
            && !name.contains(['/', '\0']);
        let allowed = portable
            && match self {
                Self::Posix => true,
                Self::Windows => is_valid_on_windows(name),
            };
        if allowed {
            Ok(())
        } else {
            Err(FsError::InvalidName)
        }
    }
}

fn is_valid_on_windows(name: &str) -> bool {
    !name.contains(WINDOWS_FORBIDDEN_CHARS)
        && !name.chars().any(char::is_control)
        && !name.ends_with(['.', ' '])
        && !is_reserved_device_name(name)
}

fn is_reserved_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let upper = stem.to_ascii_uppercase();
    if WINDOWS_RESERVED_STEMS.contains(&upper.as_str()) {
        return true;
    }
    WINDOWS_NUMBERED_STEMS.iter().any(|prefix| {
        upper
            .strip_prefix(prefix)
            .is_some_and(|digit| digit.len() == 1 && digit.chars().all(|c| matches!(c, '1'..='9')))
    })
}

#[cfg(test)]
mod tests {
    use super::NameRules;

    #[test]
    fn rejects_names_that_change_the_path_everywhere() {
        for rules in [NameRules::Posix, NameRules::Windows] {
            for name in ["", ".", "..", "a/b", "nul\0byte", &"x".repeat(256)] {
                assert!(rules.validate(name).is_err(), "{rules:?} {name:?}");
            }
        }
    }

    #[test]
    fn posix_accepts_what_windows_rejects() {
        for name in ["a:b", "back\\slash", "CON", "trailing.", "q?"] {
            assert!(NameRules::Posix.validate(name).is_ok(), "{name:?}");
            assert!(NameRules::Windows.validate(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn windows_rejects_device_names_with_extensions() {
        for name in ["con", "Nul.txt", "COM1", "lpt9.log", "AUX .tar.gz"] {
            assert!(NameRules::Windows.validate(name).is_err(), "{name:?}");
        }
        for name in ["COM0", "COM10", "console", "nulls.txt", "notes.txt"] {
            assert!(NameRules::Windows.validate(name).is_ok(), "{name:?}");
        }
    }

    #[test]
    fn windows_rejects_alternate_data_streams_and_trailing_space() {
        for name in ["file.txt:secret", "file.txt:$DATA", "ends with space "] {
            assert!(NameRules::Windows.validate(name).is_err(), "{name:?}");
        }
    }
}
