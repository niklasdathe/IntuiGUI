//! The tools page driven like an operator would, on the mock controller (issue #96).
//!
//! Reference: turning practice in closed form: with the tool standing at machine X `x`
//! (radius) after it cut the diameter `d`, the tool's X offset is `x − d/2` while X zero is
//! on the axis; Z likewise. That LinuxCNC takes the same values is checked in
//! `tools_page_live.rs`; the mock is held to LinuxCNC's recorded set-up session.
//!
//! With `INTUIGUI_SCREENSHOTS=1` the test also writes the pictures in `docs/images/`.

use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Axis, Command, MachineStatus, OperatingMode, ToolEntry};

type H = Harness<'static, IntuiGui>;

fn harness(w: f32, h: f32) -> H {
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

fn steps(h: &mut H, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

/// Presses a control, scrolled into view first (the column may be longer than the window).
fn press(h: &mut H, label: &str) {
    h.get_by_label(label).scroll_to_me();
    steps(h, 4);
    h.get_by_label(label).click();
    steps(h, 2);
    // the table is read again a moment later
    sleep(Duration::from_millis(220));
    steps(h, 2);
}

fn enter(h: &mut H, label: &str, typed: &str) {
    h.get_by_label(label).scroll_to_me();
    steps(h, 4);
    h.get_by_label(label).focus();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.step();
    h.get_by_label(label).type_text(typed);
    steps(h, 2);
}

fn command(h: &mut H, c: Command) {
    let r = h.state_mut().machine.controller_mut().command(&c);
    assert_eq!(r, Ok(()), "{c:?}");
}

fn state(h: &mut H) -> MachineStatus {
    h.state_mut()
        .machine
        .controller_mut()
        .status()
        .unwrap_or_else(|e| panic!("{e}"))
}

fn tool(h: &mut H, number: u32) -> ToolEntry {
    let table = h
        .state_mut()
        .machine
        .controller_mut()
        .tool_table()
        .unwrap_or_else(|e| panic!("{e}"));
    table
        .into_iter()
        .find(|t| t.number == number)
        .unwrap_or_else(|| panic!("no T{number}"))
}

fn shot(h: &mut H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    h.step();
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
    img.save(dir.join(name)).unwrap_or_else(|e| panic!("{e}"));
}

/// Switched on, homed and standing at `block`.
fn at(h: &mut H, block: &str) {
    h.step();
    for c in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        command(h, c);
    }
    sleep(Duration::from_millis(400));
    command(h, Command::SetMode(OperatingMode::ManualDataInput));
    command(h, Command::ManualDataInput(block.into()));
    sleep(Duration::from_millis(1500));
    // back to jogging, where an operator comes from: the page has to change the mode
    command(h, Command::SetMode(OperatingMode::Manual));
    h.step();
}

fn axis(values: &[(Axis, f64)], a: Axis) -> f64 {
    values
        .iter()
        .find(|(x, _)| *x == a)
        .map_or(f64::NAN, |(_, v)| *v)
}

#[test]
fn a_tool_and_the_zero_point_are_set_from_the_page() {
    let mut h = harness(1280.0, 800.0);
    // machine X 18.5 (a radius; typed as a diameter), Z 32
    at(&mut h, "G7 G0 X37 Z32");
    press(&mut h, "Tools");
    shot(&mut h, "tools-page.png");

    // Nothing is touched off before the tool is known.
    h.get_by_label("Say which tool is in the toolpost first.");
    press(&mut h, "T1 is in the toolpost");
    assert_eq!(state(&mut h).tool, Some(1));

    // The part's front face is the zero point: Z reads 0, X stays on the axis.
    press(&mut h, "Set the zero point here");
    let s = state(&mut h);
    assert!((axis(&s.work_offset, Axis::Z) - 32.0).abs() < 1e-9, "{s:?}");
    assert!(axis(&s.work_offset, Axis::X).abs() < 1e-9);

    // The bar measures 24.8 mm where the tool stands at machine X 18.5.
    enter(&mut h, "Measured Ø", "24,8");
    h.get_by_label("X offset: 0.000 now, will be 6.100");
    shot(&mut h, "tools-touch-off.png");
    press(&mut h, "Set X");
    assert!((tool(&mut h, 1).x_offset - (18.5 - 12.4)).abs() < 1e-9);
    let s = state(&mut h);
    assert!((axis(&s.work_position, Axis::X) - 12.4).abs() < 1e-9);
    h.get_by_label("X offset: 6.100 now");

    // A second tool touches the same face, 1.5 mm shorter: its Z offset takes that up.
    press(&mut h, "T2 SDJCR1212-07 right, turning");
    press(&mut h, "T2 is in the toolpost");
    at_z(&mut h, "G0 Z1.5");
    press(&mut h, "Set Z");
    assert!((tool(&mut h, 2).z_offset - 1.5).abs() < 1e-9);
    assert!(axis(&state(&mut h).work_position, Axis::Z).abs() < 1e-9);

    // Values by hand, for a tool that is not in place.
    press(&mut h, "T7 QA1212R-03 parting and grooving, CK3");
    press(&mut h, "Values");
    enter(&mut h, "Nose radius", "0.15");
    press(&mut h, "Cuts towards the tailstock and the axis");
    shot(&mut h, "tools-values.png");
    press(&mut h, "Save values");
    let t = tool(&mut h, 7);
    assert!((t.nose_radius - 0.15).abs() < 1e-9, "{t:?}");
    assert_eq!(t.orientation, Some(1));
    assert_eq!(
        state(&mut h).tool,
        Some(2),
        "saving leaves the tool in place"
    );

    // Another zero point, and back: the first one is kept.
    press(&mut h, "G55");
    let s = state(&mut h);
    assert_eq!(s.work_offset_number(), Some(2));
    assert!(axis(&s.work_offset, Axis::Z).abs() < 1e-9);
    press(&mut h, "G54");
    assert!((axis(&state(&mut h).work_offset, Axis::Z) - 32.0).abs() < 1e-9);

    // After setting up, a step jog works without the operator changing the mode.
    press(&mut h, "Machine");
    let x0 = axis(&state(&mut h).machine_position, Axis::X);
    press(&mut h, "X+");
    sleep(Duration::from_millis(400));
    let x1 = axis(&state(&mut h).machine_position, Axis::X);
    assert!((x1 - x0 - 1.0).abs() < 1e-9, "jogged by {}", x1 - x0);
    assert!(h.state().machine.log().entries().is_empty());
}

/// A typed move with the page's own mode change around it.
fn at_z(h: &mut H, block: &str) {
    command(h, Command::SetMode(OperatingMode::ManualDataInput));
    command(h, Command::ManualDataInput(block.into()));
    sleep(Duration::from_millis(400));
    steps(h, 2);
}

// Reference: LinuxCNC G-code reference, "G49": the tool's offsets are not applied until
// the next `G43`; IEC 60073 yellow for the note (clause unverified).
#[test]
fn a_position_without_the_tools_offsets_and_a_zero_off_the_axis_are_named() {
    let mut h = harness(1280.0, 800.0);
    at(&mut h, "G7 G0 X30 Z10");
    press(&mut h, "Tools");
    press(&mut h, "T1 is in the toolpost");
    enter(&mut h, "Measured Ø", "20");
    press(&mut h, "Set X");
    command(&mut h, Command::ManualDataInput("G49".into()));
    command(
        &mut h,
        Command::TouchOffWork {
            axis: Axis::X,
            position: 9.0,
        },
    );
    command(&mut h, Command::ManualDataInput("G49".into()));
    steps(&mut h, 3);
    h.get_by_label("The position is shown without this tool's offsets.");
    h.get_by_label("X zero is 1.000 mm off the spindle axis.");
    shot(&mut h, "tools-notes.png");
    press(&mut h, "Use the offsets of T1");
    press(&mut h, "Put X zero on the axis");
    let s = state(&mut h);
    assert!(axis(&s.work_offset, Axis::X).abs() < 1e-9, "{s:?}");
    assert!((axis(&s.work_position, Axis::X) - 10.0).abs() < 1e-9);
}

// Reference: ISO 9241-110:2020 "controllability" (clause unverified) and the 1280 × 720
// panel, as in `machine_page_small.rs`; before homing LinuxCNC takes no MDI (observed).
#[test]
fn every_control_is_reachable_at_720p_and_locked_before_homing() {
    let mut h = harness(1280.0, 720.0);
    h.step();
    command(&mut h, Command::ResetEmergencyStop);
    command(&mut h, Command::PowerOn);
    press(&mut h, "Tools");
    h.get_by_label("Nothing can be set now. Home the machine first.");
    press(&mut h, "T1 is in the toolpost");
    assert_eq!(state(&mut h).tool, None);
    command(&mut h, Command::HomeAll);
    sleep(Duration::from_millis(400));
    steps(&mut h, 2);
    press(&mut h, "T1 is in the toolpost");
    let reach = |h: &mut H, label: &str| {
        h.get_by_label(label).scroll_to_me();
        steps(h, 4);
        let r = h.get_by_label(label).rect();
        assert!(
            r.top() >= 0.0 && r.bottom() <= 720.0,
            "{label}: {r:?} is outside the window"
        );
    };
    for label in [
        "Set X",
        "Set Z",
        "Set the zero point here",
        "G59",
        "T16 DIN 1897 stub drill D16 <ER32 axial, D25 shank>",
    ] {
        reach(&mut h, label);
    }
    press(&mut h, "Values");
    reach(&mut h, "Save values");
    shot(&mut h, "tools-page-1280x720.png");
}

// Reference: closed form, the offset the machine uses is the tool's own plus its wear, and the
// position moves by the wear (`LinuxCNC G-code reference`, "G43"). That LinuxCNC uses the sum
// is checked in the backend's `tests/tool_table.rs`. No outside reference for the steps on the
// page: regression test (issue #137).
#[test]
fn wear_stands_apart_from_the_tools_own_offset() {
    let mut h = harness(1280.0, 800.0);
    at(&mut h, "G7 G0 X37 Z32");
    press(&mut h, "Tools");
    press(&mut h, "T1 is in the toolpost");
    enter(&mut h, "Measured Ø", "24.8");
    press(&mut h, "Set X");
    // the part came out 0.08 mm too thick
    enter(&mut h, "Wanted Ø", "20");
    enter(&mut h, "Part's Ø", "20.08");
    h.get_by_label("X wear: 0.000 now, will be -0.040")
        .scroll_to_me();
    steps(&mut h, 4);
    shot(&mut h, "tools-wear.png");
    press(&mut h, "Correct the tool");
    let t = tool(&mut h, 1);
    assert!((t.x_offset - 6.06).abs() < 1e-9 && (t.x_wear + 0.04).abs() < 1e-9);
    let x = axis(&state(&mut h).work_position, Axis::X);
    assert!((x - 12.44).abs() < 1e-9, "{x}");

    // Both stand in the values. Wear by hand leaves the tool's own offset.
    press(&mut h, "Values");
    enter(&mut h, "Z wear", "0,05");
    shot(&mut h, "tools-wear-values.png");
    press(&mut h, "Save values");
    let t = tool(&mut h, 1);
    assert!((t.z_offset - 0.05).abs() < 1e-9 && (t.x_offset - 6.06).abs() < 1e-9);
    assert!((t.own_offset(Axis::X) - 6.1).abs() < 1e-9 && t.own_offset(Axis::Z).abs() < 1e-9);
    enter(&mut h, "Z wear", "5");
    h.get_by_label("That is too much for wear. Touch the tool off again.");
    enter(&mut h, "Z wear", "0.05");

    // A new insert starts without wear, on the same own offset.
    press(&mut h, "Touch off");
    press(&mut h, "New insert: no wear");
    let t = tool(&mut h, 1);
    assert!((t.x_offset - 6.1).abs() < 1e-9 && t.z_offset.abs() < 1e-9);
    assert_eq!((t.x_wear, t.z_wear), (0.0, 0.0));
    assert!(h.query_by_label("New insert: no wear").is_none());

    // Touching off measures the tip as it is, so its wear starts again.
    enter(&mut h, "Wanted Ø", "20");
    enter(&mut h, "Part's Ø", "20.1");
    press(&mut h, "Correct the tool");
    enter(&mut h, "Measured Ø", "24.7");
    h.get_by_label("X offset: 6.100 now, will be 6.150");
    h.get_by_label("X wear: -0.050 now, will be 0.000");
    h.get_by_label("Set X").scroll_to_me();
    steps(&mut h, 4);
    shot(&mut h, "tools-wear-touch-off.png");
    press(&mut h, "Set X");
    let t = tool(&mut h, 1);
    assert!((t.x_offset - 6.15).abs() < 1e-9 && t.x_wear == 0.0, "{t:?}");
    assert!(h.state().machine.log().entries().is_empty());
}

/// Types on the pad that is open, with Shift for each capital.
fn tap_keys(h: &mut H, typed: &str) {
    for c in typed.chars() {
        let key = match c {
            ' ' => "Space".to_string(),
            c => format!("Key {c}"),
        };
        if h.query_by_label(&key).is_none() {
            press(h, "Shift");
        }
        press(h, &key);
    }
}

// Reference: IntuiCAM's name for the tool (ISO 5608 holder code and remark), as the sim's
// `tool.tbl` holds it. Only the pointer is used, as on a panel without a keyboard. That the
// pad stays off the field and the button that adds the tool is a regression test (issue #119).
#[test]
fn a_tool_is_named_by_touch_alone() {
    let mut h = harness(1280.0, 800.0);
    at(&mut h, "G0 Z10");
    press(&mut h, "Tools");
    press(&mut h, "Add a tool");
    press(&mut h, "New name");
    tap_keys(&mut h, "SDJCR1212-07 right, turning");
    shot(&mut h, "issues/119/new-name.png");
    let clear = |h: &H, labels: &[&str]| {
        let pad = (h.get_by_label_contains("ey q").rect())
            .union(h.get_by_label("Done").rect())
            .union(h.get_by_label("Shift").rect());
        for l in labels {
            let r = h.get_by_label(l).rect();
            assert!(!pad.intersects(r), "{l} {r:?} under the pad {pad:?}");
        }
    };
    clear(&h, &["New name", "Add T17", "Cancel"]);
    press(&mut h, "Done");
    press(&mut h, "Add T17");
    assert_eq!(tool(&mut h, 17).comment, "SDJCR1212-07 right, turning");

    // Its name in the values, in the middle column.
    press(&mut h, "Name");
    steps(&mut h, 2);
    for _ in 0..", turning".len() {
        press(&mut h, "Delete");
    }
    tap_keys(&mut h, " 0.4");
    shot(&mut h, "issues/119/name.png");
    clear(&h, &["Name"]);
    press(&mut h, "Done");
    press(&mut h, "Save values");
    assert_eq!(tool(&mut h, 17).comment, "SDJCR1212-07 right 0.4");
}

// Reference: the highest tool number is 99999 (LinuxCNC documentation, "Tool Table Format"),
// and a number stands once in the table. That LinuxCNC then knows the tool is checked in the
// backend's `tests/tool_names.rs`. No outside reference for the steps on the page: regression
// test (issue #101).
#[test]
fn a_tool_is_added_renamed_and_removed_on_the_page() {
    let mut h = harness(1280.0, 800.0);
    at(&mut h, "G0 Z10");
    press(&mut h, "Tools");
    press(&mut h, "T1 is in the toolpost");

    press(&mut h, "Add a tool");
    enter(&mut h, "Number", "5");
    h.get_by_label("T5 is already in the table.");
    enter(&mut h, "Number", "100000");
    h.get_by_label("The number has to be from 1 to 99999.");
    enter(&mut h, "Number", "17");
    press(&mut h, "Done");
    enter(&mut h, "New name", "Knurling tool 21 TPI");
    h.key_press(egui::Key::Escape);
    steps(&mut h, 2);
    shot(&mut h, "tools-add.png");
    press(&mut h, "Add T17");
    let t = tool(&mut h, 17);
    assert_eq!(t.comment, "Knurling tool 21 TPI");
    assert_eq!((t.x_offset, t.nose_radius), (0.0, 0.0));

    // It is picked, with its values open.
    enter(&mut h, "Name", "Knurling tool, 0.8 mm pitch");
    enter(&mut h, "Nose radius", "0.5");
    press(&mut h, "Save values");
    let t = tool(&mut h, 17);
    assert_eq!(t.comment, "Knurling tool, 0.8 mm pitch");
    assert_eq!(t.nose_radius, 0.5);

    // Removing asks first, and leaves the others as they are.
    press(&mut h, "Remove T17 from the table");
    h.get_by_label("Keep T17").scroll_to_me();
    steps(&mut h, 4);
    shot(&mut h, "tools-remove.png");
    press(&mut h, "Keep T17");
    assert_eq!(tool(&mut h, 17).nose_radius, 0.5);
    press(&mut h, "Remove T17 from the table");
    press(&mut h, "Remove T17");
    let table = h.state_mut().machine.controller_mut().tool_table();
    let numbers: Vec<u32> = table.unwrap_or_default().iter().map(|t| t.number).collect();
    assert_eq!(numbers, (1..=16).collect::<Vec<_>>());

    // The tool in the toolpost stays: the page falls back to it, without that button.
    assert!(h.query_by_label("Remove T1 from the table").is_none());
    let refused = h
        .state_mut()
        .machine
        .controller_mut()
        .command(&Command::RemoveTool(1));
    assert!(refused.is_err());
}

// Reference: the closed form at the top of this file, X offset = x - d/2 and the zero point
// at the face's Z, with every number entered on the pad (issue #92 for this page).
#[test]
fn touching_off_works_without_a_keyboard() {
    let mut h = harness(1280.0, 720.0);
    at(&mut h, "G7 G0 X37 Z32");
    press(&mut h, "Tools");
    press(&mut h, "T1 is in the toolpost");
    press(&mut h, "Measured Ø");
    for k in ["Key 2", "Key 4", "Key .", "Key 8"] {
        press(&mut h, k);
    }
    let pad = h.get_by_label("Measured Ø:").rect();
    let done = h.get_by_label("Done").rect();
    let set = h.get_by_label("Set X").rect();
    assert!(!pad.union(done).intersects(set), "the pad covers Set X");
    shot(&mut h, "tools-pad.png");
    press(&mut h, "Done");
    press(&mut h, "Set X");
    assert!((tool(&mut h, 1).x_offset - (18.5 - 12.4)).abs() < 1e-9);

    // the front face stands 2 mm behind the zero point
    press(&mut h, "Z of the front face");
    for k in ["Key 2", "Key -"] {
        press(&mut h, k);
    }
    press(&mut h, "Done");
    press(&mut h, "Set the zero point here");
    let s = state(&mut h);
    assert!((axis(&s.work_offset, Axis::Z) - 34.0).abs() < 1e-9, "{s:?}");
}
