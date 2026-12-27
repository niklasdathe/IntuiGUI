//! The page on a phone and in a computer's browser window, fed with what the server
//! sends.

use std::path::Path;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_bridge::feed::{Machine3d, Message, MessageKind, ProgramFile, Snapshot, Update};
use intuigui_protocol::{
    Axis, MachineState, MachineStatus, OperatingMode, ProgramState, SpindleDirection, SpindleStatus,
};
use intuigui_viewer::page::{News, ViewerPage, only_watching};
use intuigui_viewer::{design, glb, progress::Plan};

const SHAFT: &str = include_str!("../../intuigui-app/demo/shaft.ngc");
/// An iPhone 12 to 14 (Apple Human Interface Guidelines, "Layout": 390 × 844 pt).
const PHONE: egui::Vec2 = egui::vec2(390.0, 844.0);

struct Shown {
    page: ViewerPage,
    now: f64,
}

fn status(line: u32, x: f64, z: f64) -> MachineStatus {
    MachineStatus {
        state: MachineState::On,
        mode: OperatingMode::Automatic,
        program_state: ProgramState::Running,
        homed: vec![(Axis::X, true), (Axis::Z, true)],
        machine_position: vec![(Axis::X, x), (Axis::Z, z - 40.0)],
        work_position: vec![(Axis::X, x), (Axis::Z, z)],
        work_offset: vec![(Axis::X, 0.0), (Axis::Z, -40.0)],
        velocity: Some(3.0),
        feed_override_percent: 100.0,
        rapid_override_percent: Some(100.0),
        spindles: vec![SpindleStatus {
            direction: SpindleDirection::Clockwise,
            commanded_rpm: Some(900.0),
            actual_rpm: Some(899.6),
            revolutions: Some(12.0),
            override_percent: 100.0,
            load_percent: Some(62.0),
        }],
        flood: true,
        mist: false,
        lid: None,
        wheel: None,
        tool: Some(2),
        program: Some("/home/somebody/programs/shaft.ngc".into()),
        program_line: line,
        active_codes: vec!["G18".into(), "G54".into()],
    }
}

fn update(status: Result<MachineStatus, String>, age_s: f64) -> String {
    let mut snapshot = Snapshot::new(status);
    snapshot.machine = Some("ModuLathe v2".into());
    snapshot.program = Some(ProgramFile { revision: 1 });
    serde_json_string(&Update { age_s, snapshot })
}

fn serde_json_string(u: &Update) -> String {
    serde_json::to_string(u).unwrap_or_else(|e| panic!("{e}"))
}

fn harness(size: egui::Vec2) -> Harness<'static, Shown> {
    Harness::builder()
        .with_size(size)
        .with_pixels_per_point(2.0)
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(
            |ui, s: &mut Shown| {
                egui::Frame::new()
                    .fill(design::palette(ui.ctx()).page)
                    .inner_margin(design::space::S)
                    .show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        s.page.ui(ui, s.now);
                    });
            },
            Shown {
                page: ViewerPage::default(),
                now: 0.0,
            },
        )
}

fn steps(h: &mut Harness<'static, Shown>) {
    for _ in 0..4 {
        h.step();
    }
}

fn picture(h: &mut Harness<'static, Shown>, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        img.save(dir.join(name))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
}

/// The page while the shaft is cut, at `line`.
fn cutting(size: egui::Vec2, line: u32) -> Harness<'static, Shown> {
    let mut h = harness(size);
    let page = &mut h.state_mut().page;
    page.receive(&update(Ok(status(line, 11.0, -10.0)), 0.0), 0.0);
    assert_eq!(page.wants_program(), Some(1));
    page.set_program(1, SHAFT.into());
    assert_eq!(page.wants_program(), None);
    for i in 0..20 {
        let z = 2.0 - f64::from(i);
        page.receive(&update(Ok(status(line, 11.0, z)), 0.0), 0.0);
    }
    steps(&mut h);
    h
}

fn text_with(h: &Harness<'static, Shown>, part: &str) -> String {
    h.get_by_label_contains(part)
        .accesskit_node()
        .value()
        .unwrap_or_default()
}

// Reference: LinuxCNC documentation, "Lathe User Information", G7: a lathe's X is shown as
// a diameter, twice the 11 mm of the status; Z as it is.
#[test]
fn a_phone_shows_state_position_and_progress() {
    let mut h = cutting(PHONE, 19);
    h.get_by_label("Running program");
    h.get_by_label("ModuLathe v2");
    h.get_by_label("shaft.ngc");
    h.get_by_label("X Ø");
    h.get_by_label("22.000");
    h.get_by_label("-17.000");
    h.get_by_label("900 rpm");
    h.get_by_label("T2");
    h.get_by_label(only_watching());
    let p = Plan::new(SHAFT, Some("ModuLathe v2"))
        .unwrap_or_else(|| panic!("no plan"))
        .at(19);
    let words = text_with(&h, "left as planned");
    assert!(
        words.starts_with(&format!("{:.0} %", (p.share * 100.0).floor())),
        "{words}"
    );
    assert!(words.ends_with("line 19"), "{words}");
    picture(&mut h, "viewer-phone.png");
}

#[test]
fn a_browser_window_has_the_toolpath_beside_the_values() {
    let mut h = cutting(egui::vec2(1100.0, 700.0), 19);
    h.get_by_label("Running program");
    picture(&mut h, "viewer-browser.png");
}

// Reference: WCAG 2.2 success criterion 2.1.1 names what a user interface can be operated
// with; the page has nothing that can be operated: no button, field or slider in its
// accessibility tree (AccessKit roles).
#[test]
fn there_is_nothing_to_press() {
    use egui::accesskit::Role;
    for size in [PHONE, egui::vec2(1100.0, 700.0)] {
        let h = cutting(size, 19);
        for role in [
            Role::Button,
            Role::CheckBox,
            Role::RadioButton,
            Role::Slider,
            Role::SpinButton,
            Role::TextInput,
            Role::ComboBox,
            Role::Link,
        ] {
            assert_eq!(h.query_all_by_role(role).count(), 0, "{role:?}");
        }
    }
}

/// The feed with a 3D machine of `revision`: one group with a box in it.
fn with_machine(revision: u64) -> (String, Vec<u8>) {
    let up = [-1.0, 0.0, 0.0];
    let mut u =
        Update::parse(&update(Ok(status(19, 11.0, -10.0)), 0.0)).unwrap_or_else(|e| panic!("{e}"));
    u.snapshot.machine_3d = Some(Machine3d {
        revision,
        moves: vec![[1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0]],
        up,
        centre: [0.0; 3],
        radius: 30.0,
        bar_diameter: 20,
        simplified: false,
        station: Some(3),
        fine: false,
    });
    let solid = intuicam_geom::mesh::box_mesh([-9.0; 3].into(), [9.0; 3].into());
    let part = glb::Part {
        name: "box".into(),
        color: egui::Color32::from_rgb(200, 100, 50),
        mesh: intuicam_geom::SurfaceMesh {
            positions: solid.positions,
            triangles: solid.triangles,
            ..Default::default()
        },
    };
    let group = glb::Group {
        name: "static".into(),
        parts: vec![part],
    };
    (serde_json_string(&u), glb::write(&[group], up.into()))
}

// No outside reference: the shapes are asked for once for each revision, a file that is no
// machine is said to be none and not asked for again, and there is still nothing to press.
// That the picture is the lathe's: `twin.rs` of `intuigui-app`.
#[test]
fn the_machine_is_shown_once_its_shapes_are_there() {
    for size in [PHONE, egui::vec2(1100.0, 700.0)] {
        let mut h = cutting(size, 19);
        assert_eq!(h.state().page.wants_shapes(), None);
        let (event, file) = with_machine(4);
        h.state_mut().page.receive(&event, 0.0);
        steps(&mut h);
        h.get_by_label("Loading the 3D machine …");
        assert_eq!(h.state().page.wants_shapes(), Some((4, false)));
        h.state_mut().page.set_shapes(4, false, &file);
        assert_eq!(h.state().page.wants_shapes(), None);
        steps(&mut h);
        h.get_by_label_contains("Uncut bar Ø20");
        h.get_by_label_contains("Turret at station 3");
        for role in [egui::accesskit::Role::Button, egui::accesskit::Role::Slider] {
            assert_eq!(h.query_all_by_role(role).count(), 0, "{role:?}");
        }
        h.state_mut().page.receive(&with_machine(5).0, 0.0);
        assert_eq!(h.state().page.wants_shapes(), Some((5, false)));
        h.state_mut().page.set_shapes(5, false, b"not a machine");
        assert_eq!(h.state().page.wants_shapes(), None);
        steps(&mut h);
        h.get_by_label_contains("cannot be read");
    }
}

// No outside reference: the finer shapes are asked for only by somebody who looks closely, once,
// and what cannot be read of them does not take the first ones away (issue #185).
#[test]
fn finer_shapes_are_fetched_for_a_close_look() {
    for good in [true, false] {
        let mut h = cutting(egui::vec2(1100.0, 700.0), 19);
        let (event, file) = with_machine(4);
        let event = event.replace("\"fine\":false", "\"fine\":true");
        h.state_mut().page.receive(&event, 0.0);
        h.state_mut().page.set_shapes(4, false, &file);
        steps(&mut h);
        assert_eq!(h.state().page.wants_shapes(), None);
        // the wheel on the picture, under its caption: a test has no fingers
        let at = h
            .get_by_label_contains("Uncut bar Ø20")
            .rect()
            .center_bottom();
        h.hover_at(at + egui::vec2(0.0, 60.0));
        for _ in 0..4 {
            h.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, 6.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            h.step();
        }
        steps(&mut h);
        assert_eq!(h.state().page.wants_shapes(), Some((4, true)));
        let fine: &[u8] = if good { &file } else { b"not a machine" };
        h.state_mut().page.set_shapes(4, true, fine);
        assert_eq!(h.state().page.wants_shapes(), None);
        steps(&mut h);
        h.get_by_label_contains("Uncut bar Ø20");
        // another machine starts with its first shapes again
        h.state_mut().page.receive(&with_machine(5).0, 0.0);
        assert_eq!(h.state().page.wants_shapes(), Some((5, false)));
    }
}

// No outside reference: old news never looks live, whether the network or the lathe's
// own screen has stopped.
#[test]
fn old_news_is_said_to_be_old() {
    let mut h = cutting(PHONE, 19);
    h.state_mut().now = 2.9;
    steps(&mut h);
    h.get_by_label("Running program");
    h.state_mut().now = 12.0;
    steps(&mut h);
    assert!(h.query_by_label("Running program").is_none());
    h.get_by_label("No contact");
    h.get_by_label_contains("12 s old");
    picture(&mut h, "viewer-no-contact.png");

    // The feed still runs, but the lathe's screen has not reported for 8 s.
    let hung = update(Ok(status(19, 11.0, 0.0)), 8.0);
    h.state_mut().page.receive(&hung, 12.0);
    assert_eq!(h.state().page.news(12.0), News::Old(8.0));
    // And again.
    let back = update(Ok(status(19, 11.0, 0.0)), 0.1);
    h.state_mut().page.receive(&back, 13.0);
    assert_eq!(h.state().page.news(13.0), News::Live);
}

// No outside reference: another version of the feed is refused instead of misread.
#[test]
fn another_version_asks_to_load_the_page_again() {
    let mut h = cutting(PHONE, 19);
    let mut snapshot = Snapshot::new(Err("x".into()));
    snapshot.version += 1;
    let newer = serde_json_string(&Update {
        age_s: 0.0,
        snapshot,
    });
    h.state_mut().page.receive(&newer, 0.0);
    steps(&mut h);
    h.get_by_label("Load this page again");
    h.state_mut().page.receive("{\"something\":\"else\"}", 0.0);
    assert_eq!(h.state().page.news(0.0), News::OtherVersion);
}

// No outside reference: a page whose key the lathe no longer takes says what to do.
#[test]
fn an_old_code_has_to_be_scanned_again() {
    let mut h = cutting(PHONE, 19);
    h.state_mut().page.refused();
    steps(&mut h);
    h.get_by_label("Scan the code again");
    assert!(h.query_by_label("Running program").is_none());
}

#[test]
fn messages_and_a_lost_controller_are_shown() {
    let mut h = harness(PHONE);
    steps(&mut h);
    h.get_by_label("Looking for the lathe");
    let mut snapshot = Snapshot::new(Err("linuxcncrsh does not answer".into()));
    snapshot.messages = vec![Message {
        at_s: 30.0,
        kind: MessageKind::Error,
        text: "Linear move on line 12 would exceed Z's negative limit".into(),
    }];
    let u = serde_json_string(&Update {
        age_s: 0.0,
        snapshot,
    });
    h.state_mut().page.receive(&u, 0.0);
    steps(&mut h);
    h.get_by_label("No contact with the machine");
    h.get_by_label("linuxcncrsh does not answer");
    h.get_by_label_contains("negative limit");
}

// No outside reference: the lathe's folders stay on the lathe.
#[test]
fn only_the_program_s_name_leaves_the_lathe() {
    let sent = update(Ok(status(1, 0.0, 0.0)), 0.0);
    assert!(
        sent.contains("shaft.ngc") && !sent.contains("somebody"),
        "{sent}"
    );
}
