//! The tips on the lathe screen's settings (issue #201): the `?` beside the jog choices
//! opens the card of the jog step, a second press or its Close button shuts it, and it
//! stands clear of the jog buttons and of the machine-state banner.
//!
//! Reference: none outside the screen for the behaviour (a regression test); the
//! drawing's numbers are checked against ISO 841 and LinuxCNC's `G7` in `tips.rs`.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/tips/jog-step*.png`.

use std::path::Path;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_words::{Language, set_language};

fn screen() -> Harness<'static, IntuiGui> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(
            |ui, app: &mut IntuiGui| app.ui(ui),
            IntuiGui::new(Box::new(MockLathe::new(MockConfig::modulathe_v2()))),
        );
    h.step();
    h.step();
    h
}

fn press(h: &mut Harness<'static, IntuiGui>, label: &str) {
    h.get_by_label(label).click();
    // a window fades in and out over a few frames
    for _ in 0..12 {
        h.step();
    }
}

fn open(h: &Harness<'static, IntuiGui>, title: &str) -> bool {
    h.query_all_by_label(title).next().is_some()
}

fn shot(h: &mut Harness<'static, IntuiGui>, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    h.step();
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/tips");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    img.save(dir.join(format!("{name}.png")))
        .unwrap_or_else(|e| panic!("save: {e}"));
}

#[test]
fn the_question_mark_opens_and_closes_the_jog_step_card() {
    for (lang, title, close, name) in [
        (Language::English, "Jog step", "Close", "jog-step"),
        (Language::German, "Schrittweite", "Schließen", "jog-step-de"),
    ] {
        set_language(lang);
        let mut h = screen();
        assert!(!open(&h, title), "{lang:?}: open before the press");
        press(&mut h, "?");
        // the card's title (and the window named after it)
        let card = h
            .get_all_by_label(title)
            .map(|n| n.rect())
            .reduce(|a, b| a.union(b))
            .unwrap_or_else(|| panic!("{lang:?}: no card"));
        shot(&mut h, name);
        // clear of the jog buttons and the banner at the top
        let jog = h.get_by_label("Z+").rect();
        assert!(
            !card.intersects(jog),
            "{lang:?}: the card {card:?} covers Z+ {jog:?}"
        );
        assert!(
            card.min.y > 120.0,
            "{lang:?}: the card {card:?} reaches the banner"
        );
        press(&mut h, close);
        assert!(!open(&h, title), "{lang:?}: still open after Close");
        press(&mut h, "?");
        press(&mut h, "?");
        assert!(!open(&h, title), "{lang:?}: a second press keeps it");
    }
    set_language(Language::English);
}
