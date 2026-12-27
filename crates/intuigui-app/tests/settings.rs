//! What the operator chose is there again after a restart (issues #167 and #168).
//!
//! In a file of its own: the language is one for the whole program.

mod tour;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_words::{Language, language};

/// IntuiGUI as it starts with the settings in `path`.
fn start(path: &std::path::Path) -> tour::H {
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(MockConfig::intui_lathe())));
    gui.keep_settings(path.into());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    h
}

// Reference: ISO 9241-110:2020, "suitability for individualization" (an individual setting
// can be kept; clause unverified): the second start shows what the first one ended with.
#[test]
fn language_and_commands_outlive_a_restart() {
    let folder = std::env::temp_dir().join(format!("intuigui-kept-{}", std::process::id()));
    let path = folder.join("intuigui.json");
    let mut h = start(&path);
    assert!(!path.exists(), "nothing was chosen yet");
    // asked on the lathe's first start only (`transport.rs`)
    tour::press(&mut h, "The bar is out");
    for step in ["Reset emergency stop", "Switch on", "Home all axes"] {
        tour::press(&mut h, step);
    }
    tour::wait_for(&mut h, "Ready");
    assert!(h.query_by_label("Command").is_none());
    tour::press(&mut h, "Settings of this screen");
    tour::press(&mut h, "Shown");
    tour::press(&mut h, "Machine");
    for command in ["G0 X20", "M8"] {
        tour::enter(&mut h, "Command", command);
        tour::press(&mut h, "Run command");
    }
    tour::press(&mut h, "Settings of this screen");
    tour::press(&mut h, "Deutsch");
    assert_eq!(language(), Language::German);
    drop(h);

    let kept = intuigui_app::settings::Settings::load(&path);
    assert_eq!(kept.language(None), Language::German);
    let mut h = start(&path);
    assert_eq!(h.state().machine.history(), ["M8", "G0 X20"]);
    tour::wait_for(&mut h, "G0 X20");
    std::fs::remove_dir_all(folder).unwrap_or_else(|e| panic!("{e}"));
}
