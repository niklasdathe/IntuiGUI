//! The window shown when IntuiGUI finds no controller to work with.
//!
//! No outside reference for the wording: regression test. That LinuxCNC 2.9 is recognised
//! is tested in `rsh.rs` against its recorded answers.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/no-controller.png`.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{design, no_controller};
use intuigui_backend_linuxcnc::rsh::RshError;

#[test]
fn the_reason_is_on_the_screen() {
    let reason = format!("Cannot connect to LinuxCNC: {}.", RshError::TooOld);
    let text = reason.clone();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 400.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui(move |ui| no_controller(ui, &text));
    h.step();
    h.step();
    h.get_by_label("IntuiGUI cannot control this machine");
    h.get_by_label(&reason);
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs/images/no-controller.png"
        );
        h.render()
            .unwrap_or_else(|e| panic!("{e}"))
            .save(path)
            .unwrap_or_else(|e| panic!("{e}"));
    }
}
