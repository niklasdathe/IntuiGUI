//! The messages page (roadmap phase 3.4) on the mock: a controller error shows as a
//! "new error" badge next to the page choice and in the log, newest first.
//!
//! Reference: LinuxCNC reports a move past a soft limit as an error and refuses it
//! (observed with `runner/run_sim.py` of linuxcnc-lathe-sim, see `messages_live.rs`,
//! which checks the same on LinuxCNC); the mock does the same.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/messages-page.png`.

use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::log::Kind;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::Command;

type H = Harness<'static, IntuiGui>;

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

#[test]
fn an_error_shows_as_new_and_in_the_log() {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(
            |ui, app: &mut IntuiGui| app.ui(ui),
            IntuiGui::new(Box::new(MockLathe::new(MockConfig::modulathe_v2()))).for_experts(),
        );
    h.step();
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        let c = h.state_mut().machine.controller_mut();
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
    }
    sleep(Duration::from_millis(600));
    h.step();

    h.get_by_label("Command").focus();
    h.get_by_label("Command").type_text("G7 G0 X200");
    h.step();
    press(&mut h, "Run command");
    sleep(Duration::from_millis(100));
    h.step();
    h.step();
    let errors: Vec<String> = h
        .state()
        .machine
        .log()
        .entries()
        .iter()
        .filter(|e| e.kind == Kind::Error)
        .map(|e| e.text.clone())
        .collect();
    assert_eq!(errors.len(), 1, "{errors:?}");
    h.get_by_label("1 new error");

    press(&mut h, "Messages");
    h.get_by_label(&errors[0]);
    assert_eq!(h.state().machine.log().unseen_errors(), 0);
    assert!(h.query_by_label("1 new error").is_none());
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        img.save(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/messages-page.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
}
