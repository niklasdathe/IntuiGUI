//! The languages of IntuiGUI (roadmap 3.2).
//!
//! Every text the operator reads goes through [`tr!`]. English is written in the code; the
//! other language stands in a gettext PO file, `po/de.po`, which any PO editor opens. Not
//! translated: G-code and its comments, file names, tool names and what LinuxCNC says. What
//! IntuiCAM says has its German in IntuiCAM (`intuigui_core::intuicam::say`).
//!
//! One language for the whole program: the pages, the threads that work for them and the
//! backends all ask [`language`].

#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicU8, Ordering};

pub use intuigui_words_macros::tr;

/// A language of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    /// English, the language of the texts in the code.
    #[default]
    English,
    /// German.
    German,
}

static SHOWN: AtomicU8 = AtomicU8::new(0);

impl Language {
    /// All of them, in the order they are offered.
    pub const ALL: [Language; 2] = [Language::English, Language::German];

    /// Its name in the language itself, so that whoever needs it can read it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::German => "Deutsch",
        }
    }

    /// Its code (ISO 639-1).
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Language::English => "en",
            Language::German => "de",
        }
    }

    /// The language of a tag such as `de`, `de-DE` (RFC 5646, as browsers give it) or
    /// `de_DE.UTF-8` (POSIX.1-2017, 8.2, as the environment does).
    #[must_use]
    pub fn of_tag(tag: &str) -> Option<Language> {
        let first = tag.split(['-', '_', '.', '@']).next()?;
        Language::ALL
            .into_iter()
            .find(|l| first.eq_ignore_ascii_case(l.code()))
    }

    /// The language the user set for messages: `LC_ALL`, else `LC_MESSAGES`, else `LANG`
    /// (POSIX.1-2017, 8.2). English for any language there is no translation to.
    #[must_use]
    pub fn of_environment(variable: impl Fn(&str) -> Option<String>) -> Language {
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(|v| variable(v).filter(|v| !v.is_empty()))
            .and_then(|tag| Language::of_tag(&tag))
            .unwrap_or_default()
    }
}

/// The language shown now.
#[must_use]
pub fn language() -> Language {
    if is_german() {
        Language::German
    } else {
        Language::English
    }
}

/// Whether German is shown now: what [`tr!`] asks.
#[must_use]
pub fn is_german() -> bool {
    SHOWN.load(Ordering::Relaxed) == Language::German as u8
}

/// Shows `language` from the next frame on.
pub fn set_language(language: Language) {
    SHOWN.store(language as u8, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: RFC 5646 section 2.1 (language first, case does not matter) and
    // POSIX.1-2017 8.2 (`language[_territory][.codeset][@modifier]`).
    #[test]
    fn a_tag_names_a_language() {
        for tag in ["de", "DE-at", "de_DE.UTF-8", "de_DE@euro"] {
            assert_eq!(Language::of_tag(tag), Some(Language::German), "{tag}");
        }
        assert_eq!(Language::of_tag("en-US"), Some(Language::English));
        assert_eq!(Language::of_tag("den"), None);
        assert_eq!(Language::of_tag("C.UTF-8"), None);
    }

    // Reference: POSIX.1-2017 8.2: LC_ALL goes before the category's own variable, that
    // before LANG, and an empty variable counts as not set.
    #[test]
    fn the_environment_names_a_language_in_posix_order() {
        let env = |all: &'static str, messages: &'static str, lang: &'static str| {
            Language::of_environment(move |v| {
                let value = match v {
                    "LC_ALL" => all,
                    "LC_MESSAGES" => messages,
                    _ => lang,
                };
                Some(value.to_string())
            })
        };
        assert_eq!(env("", "", "de_DE.UTF-8"), Language::German);
        assert_eq!(env("", "en_GB.UTF-8", "de_DE.UTF-8"), Language::English);
        assert_eq!(env("de_CH", "en_GB.UTF-8", "en_US"), Language::German);
        assert_eq!(env("fr_FR", "", ""), Language::English);
        assert_eq!(Language::of_environment(|_| None), Language::English);
    }
}
