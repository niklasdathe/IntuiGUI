//! The tips on the lathe screen's settings (issue #201): the `?` beside the jog choices
//! opens the card of the jog step, a second press or its Close button shuts it, and it
//! covers neither the jog buttons nor the next step nor the overrides (issue #212).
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

const SCREEN: egui::Vec2 = egui::vec2(1280.0, 800.0);

fn screen() -> Harness<'static, IntuiGui> {
    let mut h = Harness::builder()
        .with_size(SCREEN)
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
    for (lang, title, close, next, feed, note, end, name) in [
        (
            Language::English,
            "Jog step",
            "Close",
            "Reset emergency stop",
            "Feed",
            "One press, at the step chosen now.",
            "touch the part",
            "jog-step",
        ),
        (
            Language::German,
            "Schrittweite",
            "Schließen",
            "Not-Halt zurücksetzen",
            "Vorschub",
            "Ein Druck, mit der jetzt gewählten Schrittweite.",
            "das Teil ankratzen",
            "jog-step-de",
        ),
    ] {
        set_language(lang);
        let mut h = screen();
        assert!(!open(&h, title), "{lang:?}: open before the press");
        press(&mut h, "?");
        shot(&mut h, name);
        // everything the page offers beside the card is still there and stands clear of it
        let heading = h.get_by_label(title).rect();
        let last = h
            .get_all_by_role(egui::accesskit::Role::Label)
            .filter(|n| n.value().is_some_and(|v| v.contains(end)))
            .map(|n| n.rect())
            .next()
            .unwrap_or_else(|| panic!("{lang:?}: the card's last sentence is missing"));
        let card = heading.union(last);
        for beside in ["Z+", next, feed] {
            for n in h.get_all_by_label(beside) {
                let r = n.rect();
                assert!(
                    !card.intersects(r),
                    "{lang:?}: {card:?} covers {beside} {r:?}"
                );
            }
        }
        // the sentence, the drawing and what it is made from show without scrolling
        let note = h.get_by_label(note).rect();
        assert!(
            note.max.y <= SCREEN.y,
            "{lang:?}: the drawing ends at {note:?}"
        );
        // Reference: docs/design-system.md, type scale
        assert!(
            heading.height() >= design::text::title().size,
            "{lang:?}: the title is {} high",
            heading.height()
        );
        press(&mut h, close);
        assert!(!open(&h, title), "{lang:?}: still open after Close");
        press(&mut h, "?");
        press(&mut h, "?");
        assert!(!open(&h, title), "{lang:?}: a second press keeps it");
    }
    set_language(Language::English);
}
