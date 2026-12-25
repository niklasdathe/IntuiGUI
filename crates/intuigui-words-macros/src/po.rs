//! What `tr!` needs of the PO format and of Rust's string literals.

/// The translations of a PO file, English and then the other language, in its order. Reads
/// `msgid` and `msgstr` with their continued lines; plurals and contexts are not used here.
pub fn entries(text: &str) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = Vec::new();
    let mut in_translation = false;
    for line in text.lines().map(str::trim) {
        let quoted = if let Some(rest) = line.strip_prefix("msgid ") {
            all.push(Default::default());
            in_translation = false;
            rest
        } else if let Some(rest) = line.strip_prefix("msgstr ") {
            in_translation = true;
            rest
        } else if line.starts_with('"') {
            line
        } else {
            continue;
        };
        if let (Some(e), Some(t)) = (all.last_mut(), rust_text(quoted)) {
            if in_translation { &mut e.1 } else { &mut e.0 }.push_str(&t);
        }
    }
    // the first entry, without an English text, is the file's header
    all.retain(|(english, other)| !english.is_empty() && !other.is_empty());
    all
}

/// The text of a string literal as Rust writes it (The Rust Reference, "String literals");
/// the strings of a PO file, which are C's, use the same escapes for what we write.
pub fn rust_text(literal: &str) -> Option<String> {
    if let Some(raw) = literal.strip_prefix('r') {
        let bare = raw.trim_matches('#');
        return Some(bare.strip_prefix('"')?.strip_suffix('"')?.into());
    }
    let inner = literal.strip_prefix('"')?.strip_suffix('"')?;
    let mut out = String::new();
    let mut rest = inner.chars().peekable();
    while let Some(c) = rest.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match rest.next()? {
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'r' => out.push('\r'),
            '0' => out.push('\0'),
            'u' => {
                let hex: String = rest.by_ref().take_while(|c| *c != '}').skip(1).collect();
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
            }
            // a line that goes on below, without the space in front
            '\n' => while rest.next_if(|c| c.is_whitespace()).is_some() {},
            c @ ('"' | '\'' | '\\') => out.push(c),
            _ => return None,
        }
    }
    Some(out)
}

/// The placeholders of a `format!` text, `{{` and `}}` left out.
pub fn placeholders(text: &str) -> Vec<String> {
    let bare = text.replace("{{", "").replace("}}", "");
    bare.split('{')
        .skip(1)
        .filter_map(|p| p.split_once('}'))
        .map(|(name, _)| name.to_string())
        .collect()
}

pub fn has_placeholder(text: &str) -> bool {
    !placeholders(text).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GERMAN: &str = include_str!("../../intuigui-words/po/de.po");

    // Reference: GNU gettext manual, "The Format of PO Files": strings are written as in C and
    // a string may go on over several lines; the entry with the empty msgid is the header.
    #[test]
    fn a_po_file_is_read() {
        let po = "msgid \"\"\nmsgstr \"Language: de\\n\"\n\n# note\nmsgid \"\"\n\"one \\\"two\\\"\\n\"\n\"three\"\nmsgstr \"eins\"\n";
        assert_eq!(
            entries(po),
            [("one \"two\"\nthree".to_string(), "eins".to_string())]
        );
    }

    // Reference: The Rust Reference, "String literals" and "Raw string literals".
    #[test]
    fn a_literal_is_read_as_rust_does() {
        assert_eq!(
            rust_text(r#""a \"b\" \u{d8}""#).as_deref(),
            Some("a \"b\" Ø")
        );
        assert_eq!(
            rust_text("\"on \\\n    one line\"").as_deref(),
            Some("on one line")
        );
        assert_eq!(rust_text("r#\"\\n\"#").as_deref(), Some("\\n"));
        assert_eq!(rust_text("12"), None);
    }

    /// `{}` and `{:.1}` in order as `{0}` and `{1:.1}`.
    fn numbered(text: &str) -> Vec<String> {
        let mut next = 0;
        let mut all: Vec<String> = placeholders(text)
            .into_iter()
            .map(|p| {
                if p.is_empty() || p.starts_with(':') {
                    next += 1;
                    format!("{}{p}", next - 1)
                } else {
                    p
                }
            })
            .collect();
        all.sort();
        all
    }

    // Reference: std::fmt, "Positional parameters" and "Named parameters": both languages have
    // to show the same values the same way. (No reference exists for the wording.)
    #[test]
    fn german_shows_every_value_the_english_text_shows() {
        let all = entries(GERMAN);
        assert!(all.len() > 800, "{}", all.len());
        for (english, german) in &all {
            assert_eq!(
                numbered(english),
                numbered(german),
                "{english:?}: {german:?}"
            );
        }
    }

    // Reference: GNU gettext manual, "The Format of PO Files": no two entries of one file
    // have the same untranslated string.
    #[test]
    fn no_text_stands_twice() {
        let mut english: Vec<String> = entries(GERMAN).into_iter().map(|e| e.0).collect();
        english.sort();
        for pair in english.windows(2) {
            assert_ne!(pair[0], pair[1]);
        }
    }

    fn sources(folder: &std::path::Path, out: &mut String) {
        for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push_str(&std::fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }

    // Regression test without an outside reference: a text changed in the code does not leave
    // its old German behind.
    #[test]
    fn every_text_is_still_in_use() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut code = String::new();
        for e in std::fs::read_dir(crates).into_iter().flatten().flatten() {
            sources(&e.path().join("src"), &mut code);
        }
        let mut plain = String::new();
        for (i, part) in code.split("\\\n").enumerate() {
            plain.push_str(if i == 0 { part } else { part.trim_start() });
        }
        let unused: Vec<_> = entries(GERMAN)
            .into_iter()
            .map(|(english, _)| english)
            .filter(|e| {
                let literal = e.replace('\\', "\\\\").replace('"', "\\\"");
                !plain.contains(&format!("\"{}\"", literal.replace('\n', "\\n")))
            })
            .collect();
        assert!(unused.is_empty(), "{unused:#?}");
    }
}
