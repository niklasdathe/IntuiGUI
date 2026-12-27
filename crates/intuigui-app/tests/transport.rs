//! The red bar that locks the slides of the Intui lathe while it travels (issue #181), on the
//! mock. On LinuxCNC the way to its place is tried in `program_run_live.rs`.
//!
//! Reference: IntuiLATHE, `mechanics/design/README.md`: "Unpacking" (the bar comes out before the
//! first switching on) and "Transport lock of the slides" (tool plane 40 mm in front of the jaws,
//! X at -32 mm, station 8 at the work). The words are our own.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/issues/181/*.png`.

mod tour;

use std::path::{Path, PathBuf};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuicam_tooling::ToolLibrary;
use intuigui_app::settings::Settings;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Axis, Command, MachineState, ToolEntry};
use tour::H;

fn intui() -> MockConfig {
    let library = ToolLibrary::builtin_by_id("intui-standard");
    let library = library.unwrap_or_else(|| panic!("no library"));
    let tools = library.tools.iter().map(|t| ToolEntry {
        number: t.number,
        pocket: library.station_of(t.number),
        x_offset: 0.0,
        z_offset: 0.0,
        x_wear: 0.0,
        z_wear: 0.0,
        nose_radius: 0.0,
        orientation: None,
        comment: t.name.clone(),
    });
    MockConfig {
        tools: tools.collect(),
        ..MockConfig::intui_lathe()
    }
}

fn start(c: MockConfig, path: &Path, size: [f32; 2]) -> H {
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(c)));
    gui.keep_settings(path.into());
    let mut h = Harness::builder()
        .with_size(egui::Vec2::from(size))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    h.step();
    h
}

fn settings(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("intuigui-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("intuigui.json")
}

fn shot(h: &mut H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    h.step();
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/issues/181");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    img.save(dir.join(format!("{name}.png")))
        .unwrap_or_else(|e| panic!("save: {e}"));
}

fn send(h: &mut H, commands: &[Command]) {
    for cmd in commands {
        let c = h.state_mut().machine.controller_mut();
        c.command(cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    }
}

const READY: [Command; 3] = [
    Command::ResetEmergencyStop,
    Command::PowerOn,
    Command::HomeAll,
];

#[test]
fn the_first_start_asks_for_the_bar_before_anything_can_be_switched_on() {
    let path = settings("bar-first");
    let mut h = start(intui(), &path, [1280.0, 800.0]);
    h.get_by_label("Is the red transport bar out?");
    for gone in [
        "Reset emergency stop",
        "Switch on",
        "Home all axes",
        "Program",
    ] {
        assert!(h.query_by_label(gone).is_none(), "{gone}");
    }
    shot(&mut h, "first-start");
    // asked again as long as nobody has answered
    drop(h);
    let mut h = start(intui(), &path, [1080.0, 1920.0]);
    shot(&mut h, "first-start-upright");
    tour::press(&mut h, "The bar is out");
    h.get_by_label("Reset emergency stop");
    assert!(Settings::load(&path).transport_bar_out);
    drop(h);
    let h = start(intui(), &path, [1280.0, 800.0]);
    h.get_by_label("Reset emergency stop");
    drop(h);
    // another lathe has no such bar
    let mut h = start(
        MockConfig::modulathe_v2(),
        &settings("bar-other"),
        [1280.0, 800.0],
    );
    h.get_by_label("Reset emergency stop");
    tour::press(&mut h, "Settings of this screen");
    assert!(h.query_by_label("Put the transport bar in").is_none());
}

#[test]
fn packing_leads_to_the_place_for_the_bar() {
    let path = settings("bar-pack");
    let mut h = start(intui(), &path, [1280.0, 800.0]);
    tour::press(&mut h, "The bar is out");
    tour::press(&mut h, "Settings of this screen");
    tour::press(&mut h, "Put the transport bar in");
    let go = "Go to the place for the bar";
    h.get_by_label("Switch the machine on and home it first.");
    assert!(h.get_by_label(go).accesskit_node().is_disabled());
    send(&mut h, &READY);
    std::thread::sleep(std::time::Duration::from_secs(2));
    h.step();
    h.step();
    shot(&mut h, "pack");
    tour::press(&mut h, go);
    tour::wait_for(&mut h, "Put the red bar in");
    // room for the bar of 120 mm between jaws and disc
    let c = h.state_mut().machine.controller_mut();
    let s = c.status().unwrap_or_else(|e| panic!("{e}"));
    let z = s.machine_position.iter().find(|(a, _)| *a == Axis::Z);
    assert!(z.is_some_and(|(_, z)| z + 100.0 + 8.0 > 120.0), "{z:?}");
    shot(&mut h, "put-in");
    tour::press(&mut h, "Move the bar into the chuck");
    tour::wait_for(&mut h, "Close the chuck on the bar");
    let c = h.state_mut().machine.controller_mut();
    let s = c.status().unwrap_or_else(|e| panic!("{e}"));
    for (axis, to) in [(Axis::X, -32.0), (Axis::Z, -100.0 + 40.0)] {
        let v = s.machine_position.iter().find(|(a, _)| *a == axis);
        assert!(
            v.is_some_and(|(_, v)| (v - to).abs() < 1e-3),
            "{axis:?} {v:?}"
        );
    }
    assert_eq!(s.tool, Some(8), "T8 stands in station 8");
    shot(&mut h, "clamp");
    tour::press(&mut h, "The bar is in, switch the machine off");
    let c = h.state_mut().machine.controller_mut();
    let s = c.status().unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(s.state, MachineState::Off);
    // from now on it is asked for again
    h.get_by_label("Is the red transport bar out?");
    assert!(!Settings::load(&path).transport_bar_out);
}

#[test]
fn a_turret_that_is_stopped_on_the_way_is_not_at_its_place() {
    let mut h = start(intui(), &settings("bar-stop"), [1280.0, 800.0]);
    tour::press(&mut h, "The bar is out");
    send(&mut h, &READY);
    std::thread::sleep(std::time::Duration::from_secs(2));
    tour::press(&mut h, "Settings of this screen");
    tour::press(&mut h, "Put the transport bar in");
    tour::press(&mut h, "Go to the place for the bar");
    tour::press(&mut h, "Stop program");
    tour::wait_for(&mut h, "The turret has not got there.");
    assert!(h.query_by_label("Put the red bar in").is_none());
}
