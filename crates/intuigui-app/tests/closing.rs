//! Closing the window asks about the controller, and the window closes after the controller
//! has ended (issue #87), on the mock controller.
//!
//! No outside reference for the wording and the five seconds: regression test. That
//! LinuxCNC really ends, and what it does when it does, is tested in `closing_live.rs`.

use std::thread::sleep;
use std::time::Duration;

use egui::{ViewportCommand, ViewportEvent, ViewportId};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, closing::STAYS_FOR, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Command, OperatingMode, SpindleDirection};

type H = Harness<'static, IntuiGui>;

/// The page on a homed machine, on a controller that ends with its screen or not.
fn ready(shut_down: bool) -> H {
    let mut mock = MockLathe::new(MockConfig {
        shut_down,
        homing_time: Duration::ZERO,
        ..MockConfig::modulathe_v2()
    });
    use intuigui_controller::Controller;
    for c in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        mock.command(&c).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(
            |ui, app: &mut IntuiGui| app.ui(ui),
            IntuiGui::new(Box::new(mock)),
        );
    h.step();
    h
}

/// The window's close button, as eframe reports it. Answers whether the window closes.
fn close_window(h: &mut H) -> bool {
    h.input_mut()
        .viewports
        .entry(ViewportId::ROOT)
        .or_default()
        .events
        .push(ViewportEvent::Close);
    h.step();
    let kept = commands(h).contains(&ViewportCommand::CancelClose);
    h.step();
    !kept
}

fn commands(h: &H) -> Vec<ViewportCommand> {
    h.output()
        .viewport_output
        .get(&ViewportId::ROOT)
        .map(|v| v.commands.clone())
        .unwrap_or_default()
}

/// Press a button; answers whether the window then closes.
fn press(h: &mut H, label: &str) -> bool {
    h.get_by_label(label).click();
    let mut closes = false;
    for _ in 0..3 {
        h.step();
        closes |= commands(h).contains(&ViewportCommand::Close);
    }
    closes
}

fn command(h: &mut H, c: Command) {
    h.state_mut()
        .machine
        .controller_mut()
        .command(&c)
        .unwrap_or_else(|e| panic!("{e}"));
    h.step();
}

fn ended(h: &mut H) -> bool {
    h.state_mut().machine.controller_mut().ended()
}

const END: &str = concat!(
    "End intuigui-backend-mock ",
    env!("CARGO_PKG_VERSION"),
    " and close"
);

#[test]
fn closing_asks_and_ends_the_controller() {
    let mut h = ready(true);
    assert!(!close_window(&mut h), "it asks first");
    assert!(!press(&mut h, "Back to the machine"));
    assert!(h.query_by_label("Close only IntuiGUI").is_none());
    assert!(!ended(&mut h));

    assert!(!close_window(&mut h));
    assert!(press(&mut h, END), "closes once the controller has ended");
    assert!(ended(&mut h));
    assert!(close_window(&mut h), "and asks no more");
}

#[test]
fn only_the_window_closes_if_the_operator_wants_that() {
    let mut h = ready(true);
    assert!(!close_window(&mut h));
    assert!(press(&mut h, "Close only IntuiGUI"));
    assert!(!ended(&mut h));
}

#[test]
fn a_working_machine_is_not_ended() {
    let mut h = ready(true);
    command(
        &mut h,
        Command::Spindle {
            spindle: 0,
            direction: SpindleDirection::Clockwise,
        },
    );
    assert!(!close_window(&mut h));
    h.get_by_label("The spindle is still turning. Stop it, then wait until it stands.");
    assert!(h.get_by_label(END).accesskit_node().is_disabled());
    let refused = h.state_mut().machine.controller_mut().shut_down();
    assert!(refused.is_err() && !ended(&mut h));

    command(
        &mut h,
        Command::Spindle {
            spindle: 0,
            direction: SpindleDirection::Stopped,
        },
    );
    command(&mut h, Command::SetMode(OperatingMode::ManualDataInput));
    command(&mut h, Command::ManualDataInput("G1 Z-50".into()));
    h.get_by_label("The machine is still moving. Wait until it stands.");
    assert!(h.get_by_label(END).accesskit_node().is_disabled());
}

#[test]
fn nothing_is_asked_where_the_controller_does_not_end_with_the_screen() {
    assert!(close_window(&mut ready(false)));
}

#[test]
fn the_window_closes_after_the_controller_has_ended() {
    for keep in [false, true] {
        let mut h = ready(true);
        h.state_mut()
            .machine
            .controller_mut()
            .shut_down()
            .unwrap_or_else(|e| panic!("{e}"));
        h.step();
        h.step();
        h.get_by_label("IntuiGUI closes in 5 seconds.");
        if keep {
            assert!(!press(&mut h, "Keep it open to read the messages"));
        }
        sleep(STAYS_FOR);
        h.step();
        assert_eq!(commands(&h).contains(&ViewportCommand::Close), !keep);
        assert!(close_window(&mut h), "nothing left to ask");
    }
}
