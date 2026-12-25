//! Every page on the lathe's own screen, 800 × 1280 and upright (roadmap phase 3.1,
//! issue #166).
//!
//! Reference: WCAG 2.2 success criterion 1.4.10 (reflow: nothing needs scrolling sideways) and
//! 2.5.8 (targets that do not cover each other), and the panel's own size (Waveshare 10.1",
//! 800 × 1280). Rects are closed form.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/portrait-*.png`.

mod tour;

const PANEL: egui::Vec2 = egui::vec2(800.0, 1280.0);

/// The views whose pictures are in the documents.
const KEPT: [&str; 6] = [
    "machine-ready",
    "machine-pad-speed",
    "program-checked",
    "part-operations",
    "cycles-turn",
    "tools-values",
];

#[test]
fn every_page_fits_the_upright_panel() {
    let mut h = tour::open(PANEL);
    let mut wrong = Vec::new();
    tour::tour(&mut h, |s| s, &mut |h, name| {
        if KEPT.contains(&name) {
            tour::picture(h, "portrait", name);
        }
        tour::fits(h, name, &mut wrong);
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
}
