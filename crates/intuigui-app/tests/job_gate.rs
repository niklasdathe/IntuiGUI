//! The program page with IntuiCAM jobs (issue #53, roadmap 3.3): Run and One line are
//! refused while IntuiCAM's checks block the program.
//!
//! Reference: IntuiCAM's release gate. The jobs in `tests/programs/jobs/` were written
//! by IntuiCAM's CLI (`SOURCE.md` there): `collar` is released by IntuiCAM, and
//! `collar_unsafe` is refused by it (one critical finding). A program edited after the
//! check no longer matches the SHA-256 in its job file (FIPS 180-4).
//!
//! The job's tools are also matched to the controller's tool table (issue #59, roadmap
//! 5.2). Reference: the tools the job file names (written by IntuiCAM) and the sim's
//! ModuLathe v2 table (`linuxcnc-lathe-sim` `configs/modulathe_v2/tool.tbl`, which the
//! mock holds by default). Unless a test says otherwise, the controller holds the job's
//! own tools, as an operator who loaded IntuiCAM's tool table would.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/program-page-checked.png`,
//! `program-page-blocked.png`, `program-page-tools.png`, `program-part-grows.png` and
//! `program-part-done.png`.

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Axis, Command, MachineStatus, OperatingMode, ProgramState, ToolEntry};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

type H = Harness<'static, IntuiGui>;

fn jobs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/jobs")
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn state(h: &mut H) -> MachineStatus {
    h.state_mut()
        .machine
        .controller_mut()
        .status()
        .unwrap_or_else(|e| panic!("{e}"))
}

fn enabled(h: &H, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

/// The tools the collar job names, as a controller's table holding them.
fn collar_tools() -> Vec<ToolEntry> {
    let text = std::fs::read_to_string(jobs().join("collar.intuijob")).unwrap_or_default();
    let m = intuicam_job::Manifest::from_json(&text).unwrap_or_else(|e| panic!("{e}"));
    m.setups[0]
        .tools
        .iter()
        .map(|t| ToolEntry {
            number: t.number,
            pocket: Some(t.number),
            x_offset: 0.0,
            z_offset: 0.0,
            x_wear: 0.0,
            z_wear: 0.0,
            nose_radius: t.nose_radius_mm,
            orientation: Some(t.orientation),
            comment: t.name.clone(),
        })
        .collect()
}

/// The worst note in the collar's job file, as the page says it beside the button.
const CAN_RUN: &str = "Can run, but the part is not finished by it: \
                       no drill in the library opens the Ø12.000 bore; it is not machined";

fn page(dir: PathBuf) -> H {
    page_with(dir, collar_tools())
}

/// Opens IntuiCAM's notes in the middle column.
fn read_notes(h: &mut H) {
    h.get_by_label_contains("Read ").click();
    h.step();
    h.step();
}

fn page_with(dir: PathBuf, tools: Vec<ToolEntry>) -> H {
    page_sized(dir, tools, 800.0)
}

fn page_sized(dir: PathBuf, tools: Vec<ToolEntry>, height: f32) -> H {
    let cfg = MockConfig {
        tools,
        ..MockConfig::modulathe_v2()
    };
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(cfg)));
    gui.machine.set_expert(true);
    gui.machine.set_program_dir(dir);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, height))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    press(&mut h, "Program");
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        let c = h.state_mut().machine.controller_mut();
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
    }
    for _ in 0..100 {
        sleep(Duration::from_millis(50));
        h.step();
        if state(&mut h).homed.iter().all(|(_, x)| *x) {
            break;
        }
    }
    h
}

fn shot(h: &mut H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        img.save(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../docs/images")
                .join(name),
        )
        .unwrap_or_else(|e| panic!("save: {e}"));
    }
}

// Reference: closed form: with the zero point 80 mm further towards the chuck, Z-64 of line
// 58 is Z-144 on the machine, 24 mm past its limit of Z-120 (the sim's ModuLathe v2). With the zero point back where it was, IntuiCAM's release counts again (issue #150).
#[test]
fn a_zero_point_the_part_does_not_fit_at_blocks_a_checked_program() {
    let mut h = page(jobs());
    press(&mut h, "collar.ngc");
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program") && enabled(&h, "One line"));
    let touch_off = |h: &mut H, position: f64| {
        for cmd in [
            Command::SetMode(OperatingMode::ManualDataInput),
            Command::TouchOffWork {
                axis: Axis::Z,
                position,
            },
        ] {
            let c = h.state_mut().machine.controller_mut();
            c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        }
        h.step();
        h.step();
    };
    touch_off(&mut h, 80.0);
    h.get_by_label_contains(
        "Blocked: Check the zero point: line 58 goes 24 mm past the lower Z limit",
    );
    assert!(!enabled(&h, "Run program") && !enabled(&h, "One line"));
    // the whole sentence says what it depends on
    read_notes(&mut h);
    let why = "That is with the zero point and tool offsets as they are now.";
    assert!(h.query_all_by_label_contains(why).count() > 1);
    shot(&mut h, "program-blocked-zero.png");
    press(&mut h, "Back to the program");
    touch_off(&mut h, 0.0);
    h.get_by_label(CAN_RUN);
    assert!(enabled(&h, "Run program") && enabled(&h, "One line"));
}

#[test]
fn critical_findings_block_the_start() {
    let mut h = page(jobs());

    // released by IntuiCAM: may run, its notes shown
    press(&mut h, "collar.ngc");
    h.get_by_label(CAN_RUN);
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program") && enabled(&h, "One line"));
    shot(&mut h, "program-page-checked.png");

    // refused by IntuiCAM: neither Run nor One line
    press(&mut h, "collar_unsafe.ngc");
    h.get_by_label("Blocked: IntuiCAM found a critical problem in this program.");
    read_notes(&mut h);
    h.get_by_label("CRITICAL");
    assert!(!enabled(&h, "Run program") && !enabled(&h, "One line"));
    shot(&mut h, "program-page-blocked.png");
    assert_eq!(state(&mut h).program_state, ProgramState::Idle);
}

#[test]
fn a_program_changed_after_the_check_is_blocked() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("job_gate_changed");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    for f in ["collar.ngc", "collar.intuijob"] {
        std::fs::copy(jobs().join(f), dir.join(f)).unwrap_or_else(|e| panic!("{e}"));
    }
    let mut h = page(dir.clone());
    press(&mut h, "collar.ngc");
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program"));

    // edited after it was picked: Run reads it again and refuses it
    let text = std::fs::read_to_string(dir.join("collar.ngc")).unwrap_or_default();
    std::fs::write(dir.join("collar.ngc"), text.replacen("F0.", "F1.", 1))
        .unwrap_or_else(|e| panic!("{e}"));
    press(&mut h, "Run program");
    assert_eq!(state(&mut h).program_state, ProgramState::Idle);
    h.get_by_label(
        "Blocked: collar.ngc was changed after IntuiCAM checked it. Post it again from IntuiCAM.",
    );
    assert!(!enabled(&h, "Run program"));
}

#[test]
fn a_plain_program_says_it_was_not_checked() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-controller/tests/reference/conformance");
    let mut h = page(dir);
    press(&mut h, "turn.ngc");
    h.get_by_label("1 warning: read it before you start");
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program"));
}

// Reference: IntuiCAM's release gate (`intuicam_project::release`) on the same project:
// an IntuiCAM project opened on the page is checked like a posted job.
#[test]
fn an_intuicam_project_is_checked_like_a_job() {
    let parts = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/parts");
    let text = std::fs::read_to_string(parts.join("collar_shaft.intuicam")).unwrap_or_default();
    let project = intuicam_project::Project::from_json(&text).unwrap_or_else(|e| panic!("{e}"));
    let mut job = intuicam_project::Job::from_project(project);
    let plan = job.plan().unwrap_or_else(|e| panic!("{e}")).clone();
    assert!(intuicam_project::release(&plan, false).is_ok());

    let mut h = page(parts);
    press(&mut h, "collar_shaft.intuicam");
    h.get_by_label(CAN_RUN);
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program"));
}

// Reference: the collar job's tools (T1 r 0.4, T2 r 0.4, T7 r 0.1, all orientation 2;
// written by IntuiCAM) against the sim's ModuLathe v2 table, the same Paulimot set
// (`tool.tbl` at 72d7692, issue #69): nothing differs and the program may run.
#[test]
fn the_sims_own_tool_table_holds_the_jobs_tools() {
    let mut h = page_with(jobs(), MockConfig::modulathe_v2().tools);
    press(&mut h, "collar.ngc");
    sleep(Duration::from_millis(1100));
    h.step();
    h.step();
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program"));
}

// Reference: the same job and table, with a 0.2 mm insert in T2 and T7 taken out (as in
// the sim's table up to 0309b48). The start is blocked and both are named.
#[test]
fn tools_not_in_the_machines_table_block_the_start() {
    let mut tools = MockConfig::modulathe_v2().tools;
    tools.retain(|t| t.number != 7);
    for t in tools.iter_mut().filter(|t| t.number == 2) {
        t.nose_radius = 0.2;
    }
    let mut h = page_with(jobs(), tools);
    press(&mut h, "collar.ngc");
    sleep(Duration::from_millis(1100));
    h.step();
    h.step();
    h.get_by_label("Blocked: 2 tools differ from the machine's tool table.");
    read_notes(&mut h);
    h.get_by_label(
        "T2 has nose radius 0.2 mm in the machine's tool table; IntuiCAM planned with 0.4 mm.",
    );
    h.get_by_label("T7 (QA1212R-03 parting and grooving, CK3) is not in the machine's tool table.");
    h.get_by_label(
        "T1  r 0.4 mm, orientation 2  SCLCR1212-06 right, turning, facing, chamfering: as planned",
    );
    assert!(!enabled(&h, "Run program") && !enabled(&h, "One line"));
    shot(&mut h, "program-page-tools.png");
    assert_eq!(state(&mut h).program_state, ProgramState::Idle);
}

// Reference: the findings in the job file IntuiCAM's CLI wrote: every one can be read on a
// 1280 × 720 panel, and what starts and stops the machine stays in view (ISO 9241-110:2020
// "controllability", clause number **unverified**; issue #98).
#[test]
fn every_note_can_be_read_on_a_720p_panel() {
    let text = std::fs::read_to_string(jobs().join("collar.intuijob")).unwrap_or_default();
    let m = intuicam_job::Manifest::from_json(&text).unwrap_or_else(|e| panic!("{e}"));
    let findings: Vec<String> = m
        .findings
        .iter()
        .chain(&m.setups[0].findings)
        .map(|f| f.message.clone())
        .collect();
    assert!(!findings.is_empty());

    let mut h = page_sized(jobs(), collar_tools(), 720.0);
    press(&mut h, "collar.ngc");
    press(&mut h, HELD);
    let button = match findings.len() {
        1 => "Read 1 note".to_string(),
        n => format!("Read {n} notes"),
    };
    let foot = 720.0;
    let in_view = |h: &H, labels: &[&str]| {
        for l in labels {
            let r = h.get_by_label(l).rect();
            assert!(r.bottom() < foot, "{l} at {r:?}, the page ends at {foot}");
        }
    };
    in_view(&h, &[button.as_str(), "Run program", "Stop program"]);
    shot(&mut h, "issues/98/button.png");
    press(&mut h, &button);
    let page = [
        "Close the notes",
        "Back to the program",
        "Run program",
        "Stop program",
    ];
    in_view(&h, &page);
    shot(&mut h, "issues/98/notes.png");
    for f in &findings {
        h.get_all_by_label(f)
            .next()
            .unwrap_or_else(|| panic!("no note {f}"))
            .scroll_to_me();
        for _ in 0..20 {
            h.step();
        }
        let r = h
            .get_all_by_label(f)
            .next()
            .unwrap_or_else(|| panic!("no note {f}"))
            .rect();
        let back = h.get_by_label("Back to the program").rect().top();
        assert!(r.top() > 184.0 && r.bottom() <= back, "{f} at {r:?}");
    }

    press(&mut h, "Back to the program");
    h.get_by_label("(COLLAR_SHAFT)");
    // reading the notes does not hold up the machine, and a run shows the program
    press(&mut h, &button);
    press(&mut h, "Run program");
    h.get_by_label("(COLLAR_SHAFT)");
    assert_ne!(state(&mut h).program_state, ProgramState::Idle);
}

// Reference: the job file IntuiCAM wrote for the collar (its bar and part length) and its
// program's facing step (1 mm in front of the finished face). LinuxCNC's documentation of
// `G10 L20`: afterwards the present position reads the value given.
#[test]
fn the_bar_and_the_zero_are_asked_before_the_first_run() {
    let mut h = page(jobs());
    let commands = [
        Command::SetMode(OperatingMode::ManualDataInput),
        Command::ManualDataInput("T1 M6 G43".into()),
    ];
    for cmd in &commands {
        let c = h.state_mut().machine.controller_mut();
        c.command(cmd).unwrap_or_else(|e| panic!("{e}"));
    }
    sleep(Duration::from_millis(300));
    h.step();
    press(&mut h, "collar.ngc");
    h.get_by_label("Put the bar in the chuck: Ø32 mm, 69 mm out of the jaws.");
    h.get_by_label("Put the bar in the chuck.");
    assert!(!enabled(&h, "Run program") && !enabled(&h, "One line"));
    shot(&mut h, "program-hold.png");
    press(&mut h, "Set G54 here");
    sleep(Duration::from_millis(300));
    h.step();
    h.step();
    let z = |s: &MachineStatus| {
        let of = s.work_position.iter().find(|(a, _)| *a == Axis::Z);
        of.map_or(f64::NAN, |(_, z)| *z)
    };
    let now = z(&state(&mut h));
    assert!((now - 1.0).abs() < 1e-6, "{now}");
    press(&mut h, HELD);
    assert!(enabled(&h, "Run program") && enabled(&h, "One line"));
    // the program that runs is not asked about, and stopping it leaves the bar where it is
    press(&mut h, "Run program");
    press(&mut h, "Stop program");
    sleep(Duration::from_millis(300));
    h.step();
    h.step();
    assert!(h.query_by_label(HELD).is_none());
    // another program is for another bar
    press(&mut h, "collar_unsafe.ngc");
    assert!(h.query_by_label(HELD).is_none());
    press(&mut h, "collar.ngc");
    assert!(!enabled(&h, "Run program"));
}

// Reference: the material in the job file IntuiCAM wrote; the time is the one the page gives
// when the program is picked (`steps.rs`).
#[test]
fn the_list_shows_what_each_program_makes() {
    let mut h = page(jobs());
    let said = "about 2 min  ·  C45";
    let t0 = std::time::Instant::now();
    while h.query_all_by_label(said).count() < 2 {
        assert!(
            t0.elapsed() < Duration::from_secs(20),
            "the list says nothing"
        );
        sleep(Duration::from_millis(50));
        h.step();
    }
    // the words over the row do not take the press
    press(&mut h, "collar.ngc");
    h.get_by_label(CAN_RUN);
    shot(&mut h, "program-list.png");
}

// Reference: closed form, the collar shaft (`tests/programs/jobs/SOURCE.md`): half the section
// of its bar, Ø32 × 81 mm, is 1296 mm² before the first cut. What is cut stays cut, and after
// the last move the finished part stands there until the next bar is in (issue #226).
#[test]
fn the_part_grows_out_of_the_bar_while_the_program_runs() {
    let mut h = page(jobs());
    h.state_mut().machine.set_expert(false);
    press(&mut h, "collar.ngc");
    let left = |h: &mut H| {
        let page = h.state_mut().machine.program_page_mut();
        page.left_mm2().unwrap_or_else(|| panic!("no work"))
    };
    assert!((left(&mut h) - 1296.0).abs() < 1e-3);
    press(&mut h, HELD);
    let c = h.state_mut().machine.controller_mut();
    c.command(&Command::SetFeedOverride(1000.0))
        .unwrap_or_else(|e| panic!("{e}"));
    press(&mut h, "Run program");
    let text = std::fs::read_to_string(jobs().join("collar.ngc")).unwrap_or_default();
    let step = |name: &str| text.lines().position(|l| l.starts_with(name)).unwrap_or(0);
    let roughing = step("(OP2")..step("(OP3");
    let (mut last, mut pictured) = (1296.0, false);
    for _ in 0..3000 {
        sleep(Duration::from_millis(10));
        h.step();
        let s = state(&mut h);
        if h.query_by_label("Continue").is_some() {
            // the tool of the next step is in
            press(&mut h, "Continue");
        }
        let now = left(&mut h);
        assert!(now <= last + 1e-6, "{now} after {last}");
        last = now;
        if !pictured && now < 1210.0 && roughing.contains(&(s.program_line as usize)) {
            shot(&mut h, "program-part-grows.png");
            pictured = true;
        }
        if s.program_state == ProgramState::Idle && pictured {
            break;
        }
    }
    assert!(pictured && last < 1100.0, "{last}");
    // until the page has read that the program ended
    for _ in 0..100 {
        if h.query_by_label("A new bar is in").is_some() {
            break;
        }
        sleep(Duration::from_millis(20));
        h.step();
    }
    shot(&mut h, "program-part-done.png");
    press(&mut h, "A new bar is in");
    assert!((left(&mut h) - 1296.0).abs() < 1e-3);
}
