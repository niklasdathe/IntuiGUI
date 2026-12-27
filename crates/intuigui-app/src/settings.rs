//! What the operator set on the screen and wants to find again after a restart: the
//! language and the commands typed last. IntuiGUI's own file; colours are in the theme file,
//! which IntuiCAM shares.

use std::path::{Path, PathBuf};

use intuigui_words::Language;
use serde::{Deserialize, Serialize};

/// The file: `intuigui.json` beside the theme file (`~/.config/intui`, XDG Base Directory
/// Specification 0.8).
#[must_use]
pub fn path() -> Option<PathBuf> {
    intuicam_theme::file::path().map(|p| p.with_file_name("intuigui.json"))
}

/// The settings as the file has them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    /// The language chosen on the screen (ISO 639-1), if one was.
    pub language: Option<String>,
    /// Typed commands, newest first.
    pub commands: Vec<String>,
    /// Somebody said that the transport bar is out of the lathe ([`crate::transport`]).
    pub transport_bar_out: bool,
    /// The file open on the program page.
    pub file: Option<PathBuf>,
    /// Typed commands and the lines of a program show.
    pub expert: bool,
}

impl Settings {
    /// Reads the file. Without one nothing is set. With one that is damaged nothing is set
    /// either, and the terminal says so: losing a language choice must not keep the machine's
    /// screen from starting.
    #[must_use]
    pub fn load(path: &Path) -> Settings {
        let read = match std::fs::read_to_string(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Settings::default(),
            Err(e) => Err(e.to_string()),
            Ok(t) => serde_json::from_str(&t).map_err(|e| e.to_string()),
        };
        read.unwrap_or_else(|e| {
            eprintln!("{}: {e}; starting without it", path.display());
            Settings::default()
        })
    }

    /// Writes the file beside its place and then moves it there, so that a power cut leaves
    /// the old one or the new one.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let write = || -> std::io::Result<()> {
            if let Some(folder) = path.parent() {
                std::fs::create_dir_all(folder)?;
            }
            let part = path.with_extension("json.part");
            std::fs::write(&part, serde_json::to_string_pretty(self)?)?;
            std::fs::rename(&part, path)
        };
        write().map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The language to start in: the one asked for when starting, else the one chosen on the
    /// screen, else the system's.
    #[must_use]
    pub fn language(&self, asked: Option<&str>) -> Language {
        asked
            .and_then(Language::of_tag)
            .or_else(|| Language::of_tag(self.language.as_deref()?))
            .unwrap_or_else(|| Language::of_environment(|v| std::env::var(v).ok()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: RFC 8259 (JSON): what was written is read back; anything else in the file
    // counts as no settings.
    #[test]
    fn settings_are_found_again() {
        let folder = std::env::temp_dir().join(format!("intuigui-settings-{}", std::process::id()));
        let path = folder.join("intui").join("intuigui.json");
        assert_eq!(Settings::load(&path), Settings::default());
        let s = Settings {
            language: Some("de".into()),
            commands: vec!["G0 X20".into(), "M8".into()],
            transport_bar_out: true,
            file: Some("/home/intui/parts/pin.step".into()),
            expert: true,
        };
        assert_eq!(s.save(&path), Ok(()));
        assert_eq!(Settings::load(&path), s);
        assert_eq!(s.language(None), Language::German);
        assert_eq!(s.language(Some("en")), Language::English);
        assert!(std::fs::write(&path, "{\"language\": 3").is_ok());
        assert_eq!(Settings::load(&path), Settings::default());
        assert!(std::fs::remove_dir_all(folder).is_ok());
    }
}
