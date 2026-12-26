//! What IntuiCAM says, in the language on the screen. IntuiCAM writes its findings, errors and
//! material names in English, and so they stand in its job files; its crate `intuicam-words`
//! knows them in German (IntuiCAM issue #589).
//!
//! Say a text where it is shown, not where it is taken: what a page finds out from IntuiCAM's
//! words, it finds out from the English ones.

use std::borrow::Cow;

use intuicam_words::Language;

/// IntuiCAM's name for the language on the screen.
#[must_use]
pub fn language() -> Language {
    match intuigui_words::language() {
        intuigui_words::Language::English => Language::English,
        intuigui_words::Language::German => Language::German,
    }
}

/// A sentence or name of IntuiCAM in the language on the screen. Anything it does not know
/// stays as it is.
#[must_use]
pub fn say(text: &str) -> Cow<'_, str> {
    language().say(text)
}
