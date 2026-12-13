//! The machine page in a short window (issue #50).
//!
//! Reference: ISO 9241-110:2020 "controllability" (every control the task needs must be
//! reachable; clause number unverified) and the smallest screen the roadmap targets, a
//! 1280 × 720 panel (720p, ITU-R BT.1543 / SMPTE 296M frame). The test checks the
//! controller's state after pressing the lowest jog button, not only the screen.

use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::MachineState;

fn harness(w: f32, h: f32) -> Harness<'static, IntuiGui> {
    let mock = MockLathe::new(MockConfig::modulathe_v2());
    Harness::builder()
        .with_size(egui::vec2(w, h))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(
            |ui, app: &mut IntuiGui| app.ui(ui),
            IntuiGui::new(Box::new(mock)),
        )
}

fn press(h: &mut Harness<'static, IntuiGui>, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

/// Scrolls the control into view; the scroll takes effect a frame later, so a few
/// frames are run before its place is read.
fn scroll_to(h: &mut Harness<'static, IntuiGui>, label: &str) {
    h.get_by_label(label).scroll_to_me();
    for _ in 0..4 {
        h.step();
    }
}

#[test]
fn every_jog_button_is_reachable_at_720p() {
    let mut h = harness(1280.0, 720.0);
    h.step();
    press(&mut h, "Reset emergency stop");
    press(&mut h, "Switch on");
    press(&mut h, "Home all axes");
    sleep(Duration::from_millis(500));
    h.step();
    h.step();
    // Every control of the machine view can be brought into the window and lies
    // wholly inside it then.
    for label in [
        "X+",
        "Z-",
        "Z+",
        "X-",
        "Run command",
        "Coolant on",
        "Switch off",
    ] {
        scroll_to(&mut h, label);
        let r = h.get_by_label(label).rect();
        assert!(
            r.top() >= 0.0 && r.bottom() <= 720.0,
            "{label} lies at y {}..{}, outside the 720 px window",
            r.top(),
            r.bottom()
        );
    }
    scroll_to(&mut h, "X-");
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        img.save(dir.join("machine-page-1280x720.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
    let s0 = h
        .state_mut()
        .machine
        .controller_mut()
        .status()
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(s0.state, MachineState::On);
    let x0 = s0.machine_position[0].1;
    press(&mut h, "X-");
    sleep(Duration::from_millis(600));
    h.step();
    let x1 = h
        .state_mut()
        .machine
        .controller_mut()
        .status()
        .unwrap_or_else(|e| panic!("{e}"))
        .machine_position[0]
        .1;
    assert!((x0 - x1 - 1.0).abs() < 1e-9, "X- moved {}", x1 - x0);
}
