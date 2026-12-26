//! Every page in German, on the wide and on the upright screen (roadmap 3.2, issue #167).
//!
//! Reference: WCAG 2.2 success criterion 1.4.10 (reflow: nothing needs scrolling sideways) and
//! 2.5.8 (targets that do not cover each other) for the longer German words; for the words
//! themselves the translation files, `crates/intuigui-words/po/de.po` and IntuiCAM's. (No outside reference
//! says how an operator's screen has to be worded.)
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/german-*.png`.

#[path = "../../intuigui-words-macros/src/po.rs"]
#[allow(dead_code)]
mod po;
mod tour;

use std::collections::{HashMap, HashSet};

use egui_kittest::kittest::Queryable;
use intuigui_words::{Language, set_language};

/// The views whose pictures are in the documents.
const KEPT: [&str; 4] = [
    "machine-ready",
    "part-operations",
    "part-notes",
    "cycles-turn",
];

fn every_page_fits(size: egui::Vec2, kind: &str) {
    let german: HashMap<&'static str, &'static str> =
        po::entries(include_str!("../../intuigui-words/po/de.po"))
            .into_iter()
            .map(|(e, g)| (&*e.leak(), &*g.leak()))
            .collect();
    let words: HashSet<&str> = german.values().copied().collect();
    set_language(Language::German);
    let mut h = tour::open(size);
    let mut wrong = Vec::new();
    let translate = |s: &'static str| *german.get(s).unwrap_or_else(|| panic!("no German: {s}"));
    tour::tour(&mut h, translate, &mut |h, name| {
        if KEPT.contains(&name) || std::env::var_os("INTUIGUI_TOUR_DIR").is_some() {
            tour::picture(h, kind, name);
        }
        tour::fits(h, name, &mut wrong);
        for w in tour::words(h) {
            if german.contains_key(&*w) && !words.contains(&*w) {
                wrong.push(format!("{name}: \"{w}\" is English"));
            }
            let said = intuicam_words::Language::German.say(&w);
            // the comments of a program stay as they stand in it
            if said != w && !w.starts_with('(') {
                wrong.push(format!(
                    "{name}: IntuiCAM's \"{w}\" is English, not \"{said}\""
                ));
            }
        }
        if let Some(d) = std::env::var_os("INTUIGUI_TOUR_DIR") {
            let to = std::path::Path::new(&d).join(format!("{kind}-{name}.txt"));
            std::fs::write(to, tour::words(h).join("\n")).unwrap_or_else(|e| panic!("{e}"));
        }
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn every_page_fits_the_wide_screen_in_german() {
    every_page_fits(egui::vec2(1280.0, 800.0), "german");
}

#[test]
fn every_page_fits_the_upright_panel_in_german() {
    every_page_fits(egui::vec2(800.0, 1280.0), "german-portrait");
}

/// Presses the keys of the pad that is open, one by one.
fn type_on_pad(h: &mut tour::H, text: &str) {
    for c in text.chars() {
        let key = if c == ' ' {
            "Leer".to_string()
        } else {
            format!("Taste {c}")
        };
        tour::press(h, &key);
    }
}

// Reference: DIN 2137-1 (the German keyboard has the keys ä, ö, ü and ß, and z where the
// English one has y; clause unverified). The name holds all of them.
#[test]
fn a_german_name_is_typed_on_the_pad() {
    set_language(Language::German);
    let mut h = tour::open(egui::vec2(800.0, 1280.0));
    for step in [
        "Not-Halt zurücksetzen",
        "Einschalten",
        "Alle Achsen referenzieren",
    ] {
        tour::press(&mut h, step);
    }
    tour::wait_for(&mut h, "Bereit");
    tour::press(&mut h, "Werkzeuge");
    std::thread::sleep(std::time::Duration::from_millis(250));
    tour::steps(&mut h, 3);
    tour::press(&mut h, "Werkzeug anlegen");
    tour::press(&mut h, "Neuer Name");
    let place = |h: &tour::H, key: &str| h.get_by_label(key).rect().center();
    let (q, z, y) = (
        place(&h, "Taste Q"),
        place(&h, "Taste Z"),
        place(&h, "Taste Y"),
    );
    assert!((q.y - z.y).abs() < 1.0 && y.y > z.y, "{q:?} {z:?} {y:?}");
    type_on_pad(&mut h, "Größe ä, zyl. ü");
    tour::picture(&mut h, "german", "pad-name");
    tour::press(&mut h, "Fertig");
    assert_eq!(
        h.get_by_label("Neuer Name").value().as_deref(),
        Some("Größe ä, zyl. ü")
    );
}
