//! The code that locks tools, zero points and settings (issue #202), as an operator meets it.
//!
//! No outside reference for what is locked and what stays free: the owner decided it on
//! 27 December 2026 (issue #202). The touch targets are held to WCAG 2.2, success
//! criterion 2.5.5, by the tests `portrait` and `german`.
//!
//! With `INTUIGUI_SCREENSHOTS=1` the test also writes the pictures in `docs/images/`.

mod tour;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Axis, ToolEntry};

fn start(path: &std::path::Path) -> tour::H {
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(MockConfig::modulathe_v2())));
    gui.keep_settings(path.into());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    h
}

fn code(h: &mut tour::H, digits: &str) {
    for c in digits.chars() {
        tour::press(h, &format!("Key {c}"));
    }
    tour::press(h, "Done");
}

fn shot(h: &mut tour::H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    h.step();
    let to = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    img.save(to.join(name)).unwrap_or_else(|e| panic!("{e}"));
}

fn tools(h: &mut tour::H) -> Vec<ToolEntry> {
    let table = h.state_mut().machine.controller_mut().tool_table();
    table.unwrap_or_else(|e| panic!("{e}"))
}

fn enabled(h: &tour::H, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

#[test]
fn one_code_locks_what_sets_up_the_lathe() {
    let folder = std::env::temp_dir().join(format!("intuigui-lock-{}", std::process::id()));
    let path = folder.join("intuigui.json");
    let mut h = start(&path);
    for step in ["Reset emergency stop", "Switch on", "Home all axes"] {
        tour::press(&mut h, step);
    }
    tour::wait_for(&mut h, "Ready");

    // without a code everything is open, as before
    tour::press(&mut h, "Tools");
    tour::wait_for(&mut h, "Add a tool");
    assert!(enabled(&h, "Add a tool"));
    assert!(h.query_by_label("Unlock with the code").is_none());

    tour::press(&mut h, "Settings of this screen");
    tour::press(&mut h, "Shown");
    tour::press(&mut h, "Set a code");
    code(&mut h, "2468");
    // a slip in the second try does not set a code nobody knows
    code(&mut h, "2469");
    tour::wait_for(&mut h, "The two codes differ. Type the new code again.");
    code(&mut h, "2468");
    code(&mut h, "2468");
    tour::press(&mut h, "Lock now");
    assert!(!enabled(&h, "Hidden") && enabled(&h, "Deutsch"));
    shot(&mut h, "lock-settings.png");
    drop(h);

    // a restart does not open it
    let mut h = start(&path);
    assert!(h.state().machine.lock.is_locked());
    for step in ["Reset emergency stop", "Switch on", "Home all axes"] {
        tour::press(&mut h, step);
    }
    tour::wait_for(&mut h, "Ready");
    assert!(h.query_by_label("Run command").is_none(), "typed commands");
    let before = tools(&mut h);
    h.state_mut().machine.run_command("G10 L2 P1 Z5");
    tour::steps(&mut h, 3);
    let zero = h.state().machine.status().map(|s| s.work_offset.clone());
    let z = zero.unwrap_or_default().into_iter();
    assert!(z.clone().count() > 0 && z.clone().all(|(a, v)| a != Axis::Z || v == 0.0));

    tour::press(&mut h, "Tools");
    tour::wait_for(&mut h, "Add a tool");
    for label in ["Add a tool", "Set the zero point here", "G55"] {
        assert!(!enabled(&h, label), "{label}");
    }
    shot(&mut h, "lock-tools.png");
    tour::press(&mut h, "Unlock with the code");
    code(&mut h, "1111");
    tour::wait_for(&mut h, "That is not the code.");
    assert!(h.state().machine.lock.is_locked());
    shot(&mut h, "lock-code.png");
    code(&mut h, "2468");
    assert!(enabled(&h, "Add a tool") && enabled(&h, "G55"));
    assert_eq!(tools(&mut h), before);

    tour::press(&mut h, "Settings of this screen");
    tour::press(&mut h, "Remove the code");
    drop(h);
    assert!(!start(&path).state().machine.lock.is_locked());
    std::fs::remove_dir_all(folder).unwrap_or_else(|e| panic!("{e}"));
}

/// With the code set, whoever has none still runs a program, stops it and opens the lid; and
/// a command that sets something is refused even where a page would send it.
#[test]
fn running_and_stopping_need_no_code() {
    use intuigui_protocol::{Command, ToolValues};
    let mut lock = intuigui_app::lock::Lock::default();
    lock.set_code(Some("2468".into()));
    for free in [
        Command::OpenProgram("a.ngc".into()),
        Command::Run { from_line: None },
        Command::Pause,
        Command::Resume,
        Command::Abort,
        Command::EmergencyStop,
        Command::PowerOff,
        Command::UnlockLid,
    ] {
        assert_eq!(lock.refuses(&free), None, "{free:?}");
    }
    let values = ToolValues {
        number: 1,
        x_offset: 0.0,
        z_offset: 0.0,
        x_wear: 0.0,
        z_wear: 0.0,
        nose_radius: 0.4,
        orientation: 2,
    };
    let (axis, position) = (Axis::Z, 0.0);
    for locked in [
        Command::SetTool(values),
        Command::RemoveTool(1),
        Command::TouchOffTool { axis, position },
        Command::TouchOffWork { axis, position },
    ] {
        assert!(lock.refuses(&locked).is_some(), "{locked:?}");
    }
}
