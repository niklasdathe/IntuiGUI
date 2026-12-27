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
            IntuiGui::new(Box::new(mock)).for_experts(),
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

// Reference: ISO 9241-110:2020 "controllability" (clause number unverified), and the size named
// in issue #219: from 1280 × 800 up the four direction buttons and the overrides are on the
// screen without scrolling.
#[test]
fn directions_and_overrides_are_always_on_the_screen() {
    for (w, height) in [(1280.0, 800.0), (1440.0, 810.0), (800.0, 1280.0)] {
        for config in [MockConfig::intui_lathe(), MockConfig::modulathe_v2()] {
            let mut h = Harness::builder()
                .with_size(egui::vec2(w, height))
                .with_context_setup(design::install)
                .build_ui_state(
                    |ui, app: &mut IntuiGui| app.ui(ui),
                    IntuiGui::new(Box::new(MockLathe::new(config))),
                );
            h.step();
            for b in ["Reset emergency stop", "Switch on"] {
                press(&mut h, b);
            }
            let seen = |h: &Harness<'static, IntuiGui>| {
                // "Spindle" is the second override too
                for label in ["X+", "Z-", "Z+", "X-", "Overrides", "Feed", "Spindle"] {
                    let all = h.query_all_by_label(label);
                    let rects: Vec<_> = all.map(|n| n.rect()).collect();
                    let foot = height - 24.0;
                    let on = |r: &egui::Rect| r.top() >= 0.0 && r.bottom() <= foot;
                    assert!(
                        !rects.is_empty() && rects.iter().all(on),
                        "{label} {rects:?}"
                    );
                }
            };
            seen(&h);
            press(&mut h, "Home all axes");
            sleep(Duration::from_millis(700));
            h.step();
            h.step();
            seen(&h);
            // as the axes lie (ISO 841): Z- left, Z+ right, X+ over X-
            let at = |l: &str| h.get_by_label(l).rect().center();
            assert!(at("Z-").x < at("X+").x && at("X+").x < at("Z+").x);
            assert!(at("X+").y < at("X-").y);
        }
    }
}

// Reference: ISO 6983-1 word address format for the block the machine receives, and the
// controller's own status after it (S1200 M3 turns the spindle forward at 1200 rpm,
// LinuxCNC's documented S and M3). Nothing is typed on a keyboard (issue #92).
#[test]
fn spindle_speed_and_commands_work_without_a_keyboard() {
    let mut h = harness(1280.0, 720.0);
    h.step();
    for b in ["Reset emergency stop", "Switch on", "Home all axes"] {
        press(&mut h, b);
    }
    sleep(Duration::from_millis(500));
    h.step();
    h.step();
    let shot = |h: &mut Harness<'static, IntuiGui>, name: &str| {
        if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/issues/92");
            let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
            img.save(dir.join(name))
                .unwrap_or_else(|e| panic!("save: {e}"));
        }
    };
    // a turning spindle can be stopped while a pad is open
    let clear_of_stop = |h: &Harness<'static, IntuiGui>, first: &str| {
        let pad = h
            .get_by_label(first)
            .rect()
            .union(h.get_by_label("Done").rect());
        let stop = h.get_by_label("Stop").rect();
        assert!(
            !pad.expand(design::space::M).intersects(stop),
            "Stop is covered"
        );
        assert!(pad.top() >= 0.0 && pad.bottom() <= 720.0, "{pad:?}");
    };
    scroll_to(&mut h, "Stop");
    press(&mut h, "Speed");
    for k in ["1", "2", "0", "0"] {
        key(&mut h, k);
    }
    clear_of_stop(&h, "Key 7");
    shot(&mut h, "speed.png");
    press(&mut h, "Done");
    press(&mut h, "Forward");
    assert_eq!(h.state().machine.history().len(), 0);
    h.step();
    let s = h.state().machine.status().cloned();
    let spindle = s.and_then(|s| s.spindles.first().cloned());
    assert_eq!(spindle.and_then(|s| s.commanded_rpm), Some(1200.0));

    press(&mut h, "Command");
    for k in ["G", "0", "X", "2", "0", "Z", "2"] {
        key(&mut h, k);
    }
    clear_of_stop(&h, "Key G");
    // nor does it cover where the tool is
    let z = h.get_by_label("Z").rect();
    assert!(h.get_by_label("Command:").rect().top() > z.bottom());
    shot(&mut h, "command.png");
    press(&mut h, "Done");
    press(&mut h, "Run command");
    assert_eq!(h.state().machine.history(), ["G0 X20 Z2"]);
}

/// Presses a key of the pad: a single character, or a key with a name.
fn key(h: &mut Harness<'static, IntuiGui>, k: &str) {
    let name = if k.len() == 1 {
        format!("Key {k}")
    } else {
        k.to_string()
    };
    press(h, &name);
}
