//! A part from its STEP file on the program page (roadmap phase 5, issue #127): set up,
//! planned, checked and run on the stand-in lathe.
//!
//! Reference: IntuiCAM's own command line at the pinned commit
//! (`tests/programs/steps/SOURCE.md`). For the same choices, the programs and the job file
//! must be the ones it writes, byte for byte.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/part-*.png`.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Command, MachineStatus, OperatingMode, ProgramState, ToolEntry};

type H = Harness<'static, IntuiGui>;

fn steps() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/steps")
}

fn text(name: &str) -> String {
    let p = steps().join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// The tools of a LinuxCNC tool table (LinuxCNC documentation, "Tool Table Format").
fn table(name: &str) -> Vec<ToolEntry> {
    let word = |l: &str, w: char| -> Option<f64> {
        let words = l.split_whitespace();
        words.filter_map(|x| x.strip_prefix(w)?.parse().ok()).next()
    };
    let lines = text(name);
    let entry = |l: &str| {
        let (words, comment) = l.split_once(';')?;
        Some(ToolEntry {
            number: word(words, 'T')? as u32,
            pocket: word(words, 'P').map(|p| p as u32),
            x_offset: word(words, 'X')?,
            z_offset: word(words, 'Z')?,
            x_wear: 0.0,
            z_wear: 0.0,
            nose_radius: word(words, 'D')? / 2.0,
            orientation: word(words, 'Q').map(|q| q as u8),
            comment: comment.trim().into(),
        })
    };
    lines.lines().filter_map(entry).collect()
}

/// A folder with copies of the parts: the page saves the choices for a part beside it.
fn folder() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir()
        .join(format!("intuigui-steps-{}-{n}", std::process::id()))
        .join("steps");
    std::fs::remove_dir_all(&dir).unwrap_or(());
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    for f in ["collar_shaft.step", "showcase_shaft.step"] {
        std::fs::copy(steps().join(f), dir.join(f)).unwrap_or_else(|e| panic!("{e}"));
    }
    dir
}

/// The page on a stand-in lathe that is on and homed and holds these tools.
fn page(size: egui::Vec2, tools: Vec<ToolEntry>) -> H {
    page_on(MockConfig::intui_lathe(), size, tools)
}

fn page_on(c: MockConfig, size: egui::Vec2, tools: Vec<ToolEntry>) -> H {
    page_in(&folder(), c, size, tools)
}

fn page_in(dir: &Path, mut c: MockConfig, size: egui::Vec2, tools: Vec<ToolEntry>) -> H {
    c.tools = tools;
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(c)));
    gui.machine.set_program_dir(dir.to_path_buf());
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        let sent = gui.machine.controller_mut().command(&cmd);
        sent.unwrap_or_else(|e| panic!("{e}"));
    }
    let mut h = Harness::builder()
        .with_size(size)
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    let t0 = Instant::now();
    loop {
        h.step();
        let homed = h
            .state()
            .machine
            .status()
            .is_some_and(|s| s.homed.iter().all(|(_, x)| *x));
        if homed {
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(30), "homing");
        std::thread::sleep(Duration::from_millis(50));
    }
    press(&mut h, "Program");
    h
}

const PANEL: egui::Vec2 = egui::vec2(1280.0, 800.0);

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    for _ in 0..3 {
        h.step();
    }
}

fn enter(h: &mut H, label: &str, value: &str) {
    h.get_by_label(label).focus();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.step();
    h.get_by_label(label).type_text(value);
    h.step();
    h.step();
}

fn choose(h: &mut H, menu: &str, entry: &str) {
    press(h, menu);
    h.get_by_label_contains(entry).click();
    h.step();
    h.step();
}

/// Steps until IntuiCAM has finished and `label` is there.
fn wait_for(h: &mut H, label: &str) {
    let t0 = Instant::now();
    while h.query_by_label_contains(label).is_none() {
        assert!(t0.elapsed() < Duration::from_secs(120), "no \"{label}\"");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    h.step();
    h.step();
}

/// Steps until the machine says so.
fn until(h: &mut H, what: &str, is: impl Fn(&MachineStatus) -> bool) {
    let t0 = Instant::now();
    while !h.state().machine.status().is_some_and(&is) {
        assert!(t0.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    h.step();
}

fn picture(h: &mut H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let to = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
    img.save(to.join(format!("part-{name}.png")))
        .unwrap_or_else(|e| panic!("save: {e}"));
}

/// The file `name` of the job that is ready to run.
fn posted(h: &H, name: &str) -> String {
    let page = h.state().machine.program_page();
    let program = page
        .selected_program()
        .unwrap_or_else(|| panic!("no program"));
    let p = program.with_file_name(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Reads `file`, picks `material` and plans it.
fn plan(h: &mut H, file: &str, material: &str) {
    press(h, file);
    wait_for(h, "Plan the part");
    choose(h, "Material", material);
    press(h, "Plan the part");
}

fn enabled(h: &H, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

// Reference: the program IntuiCAM's command line writes for the ModuLathe and its tools
// (`SOURCE.md`). The page takes both from the controller, nobody chooses them (issue #83).
#[test]
fn a_part_is_planned_for_the_lathe_it_is_opened_on() {
    let lathe = MockConfig::modulathe_v2();
    let tools = lathe.tools.clone();
    let mut h = page_on(lathe, PANEL, tools);
    plan(&mut h, "collar_shaft.step", "Carbon steel C45");
    wait_for(&mut h, "It is held like this");
    assert_eq!(
        posted(&h, "collar_shaft.ngc"),
        text("collar_shaft_modulathe.ngc.expected")
    );
}

#[test]
fn a_step_part_is_planned_as_intuicam_plans_it_and_runs() {
    let mut h = page(PANEL, table("collar_shaft.tbl"));
    press(&mut h, "collar_shaft.step");
    wait_for(&mut h, "Plan the part");
    // nothing is assumed about the material
    h.get_by_label("Choose the material.");
    assert!(!enabled(&h, "Plan the part"));
    choose(&mut h, "Material", "Carbon steel C45");
    picture(&mut h, "set-up");
    press(&mut h, "Plan the part");
    wait_for(&mut h, "It is held like this");
    for f in ["collar_shaft.ngc", "collar_shaft.intuijob"] {
        assert_eq!(posted(&h, f), text(&format!("{f}.expected")), "{f}");
    }

    // it does not run before the bar is held and the zero set
    h.get_by_label("Put the bar in the chuck.");
    assert!(!enabled(&h, "Run program"));
    picture(&mut h, "hold");
    press(&mut h, "Operations");
    picture(&mut h, "operations");
    press(&mut h, "Set-up");
    press(&mut h, "It is held like this and the zero is set");
    assert!(enabled(&h, "Run program"));
    press(&mut h, "Run program");
    let t0 = Instant::now();
    loop {
        let s = h.state().machine.status();
        let (runs, program) = s.map_or((false, None), |s| {
            (s.program_state == ProgramState::Running, s.program.clone())
        });
        if runs {
            assert!(program.is_some_and(|p| p.ends_with("/collar_shaft.ngc")));
            break;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "it does not run");
        h.step();
    }
    std::thread::sleep(Duration::from_millis(1500));
    h.step();
    picture(&mut h, "running");

    // the bar is not as it was, so the next start asks for it again
    press(&mut h, "Stop program");
    wait_for(&mut h, "Put the bar in the chuck.");
    assert!(!enabled(&h, "Run program"));
}

#[test]
fn a_part_with_two_sides_gives_two_programs() {
    let mut h = page(PANEL, table("showcase_shaft.tbl"));
    press(&mut h, "showcase_shaft.step");
    wait_for(&mut h, "Plan the part");
    // the class k5 of its Ø20 stands in the file (tests/programs/steps/SOURCE.md)
    h.get_by_label_contains("Ø20 k5");
    choose(&mut h, "Material", "42CrMo4");
    choose(&mut h, "Threads", "M24x1.5-6g");
    enter(&mut h, "Bar Ø", "36");
    enter(&mut h, "Finish Ra", "0.8");
    press(&mut h, "Plan the part");
    wait_for(&mut h, "It is held like this");
    for f in [
        "showcase_shaft.ngc",
        "showcase_shaft_op2.ngc",
        "showcase_shaft.intuijob",
    ] {
        assert_eq!(posted(&h, f), text(&format!("{f}.expected")), "{f}");
    }
    let shown = |h: &H| {
        let p = h.state().machine.program_page().selected_program();
        p.and_then(|p| Some(p.file_name()?.to_str()?.to_string()))
    };
    assert_eq!(shown(&h).as_deref(), Some("showcase_shaft.ngc"));
    press(&mut h, "It is held like this and the zero is set");
    press(&mut h, "Side 2");
    assert_eq!(shown(&h).as_deref(), Some("showcase_shaft_op2.ngc"));
    // each side is held on its own
    h.get_by_label("Turn the part round.");
    // nothing runs off the page
    let right = |l: &str| h.get_by_label(l).rect().right();
    assert!(right("Side 2") < h.get_by_label("Run program").rect().left());
    picture(&mut h, "second-side");
    for cmd in [
        Command::SetMode(OperatingMode::ManualDataInput),
        Command::ToolInPlace(1),
    ] {
        let sent = h.state_mut().machine.controller_mut().command(&cmd);
        sent.unwrap_or_else(|e| panic!("{e}"));
    }
    until(&mut h, "a tool in place", |s| s.tool == Some(1));
    press(&mut h, "The tool touches it: set zero");
    until(&mut h, "the second side counts from G55", |s| {
        s.work_offset_number() == Some(2)
    });
}

#[test]
fn a_changed_operation_is_planned_as_intuicam_plans_it() {
    let mut h = page(PANEL, table("collar_shaft.tbl"));
    plan(&mut h, "collar_shaft.step", "Carbon steel C45");
    wait_for(&mut h, "It is held like this");
    press(&mut h, "Operations");
    press(&mut h, "2  Rough turning");
    enter(&mut h, "Speed", "150");
    picture(&mut h, "operation");
    press(&mut h, "Plan it like this");
    wait_for(&mut h, "It is held like this");
    assert_eq!(
        posted(&h, "collar_shaft.ngc"),
        text("collar_shaft_slower.ngc.expected")
    );
}

// Reference: the program IntuiCAM's command line writes with `--fit "Ø20 h6"` (`SOURCE.md`).
// The part is planned twice, the second time on a page opened anew, from the saved choices.
#[test]
fn a_fit_is_planned_as_intuicam_plans_it_and_kept() {
    let dir = folder();
    let open = || {
        page_in(
            &dir,
            MockConfig::intui_lathe(),
            PANEL,
            table("collar_shaft.tbl"),
        )
    };
    let mut h = open();
    press(&mut h, "collar_shaft.step");
    wait_for(&mut h, "Plan the part");
    choose(&mut h, "Material", "Carbon steel C45");
    press(&mut h, "Fits: None");
    picture(&mut h, "fits");
    press(&mut h, "Ø20");
    picture(&mut h, "fit-classes");
    press(&mut h, "h6");
    press(&mut h, "Back to the set-up");
    press(&mut h, "Plan the part");
    wait_for(&mut h, "It is held like this");
    let expected = text("collar_shaft_fit.ngc.expected");
    assert_eq!(posted(&h, "collar_shaft.ngc"), expected);
    drop(h);

    let mut h = open();
    press(&mut h, "collar_shaft.step");
    wait_for(&mut h, "Set up as the last time.");
    h.get_by_label_contains("Ø20 h6");
    picture(&mut h, "last-time");
    // no program before the operator says so
    assert!(
        h.state()
            .machine
            .program_page()
            .selected_program()
            .is_none()
    );
    press(&mut h, "Plan the part");
    wait_for(&mut h, "It is held like this");
    assert_eq!(posted(&h, "collar_shaft.ngc"), expected);
    drop(h);

    // another part under the same name does not take them over
    let other = steps().join("showcase_shaft.step");
    std::fs::copy(other, dir.join("collar_shaft.step")).unwrap_or_else(|e| panic!("{e}"));
    let mut h = open();
    press(&mut h, "collar_shaft.step");
    wait_for(&mut h, "Its earlier set-up is not used.");
    h.get_by_label("Choose the material.");
}

// Reference: LinuxCNC refuses `T.. M6` for a tool that is not in its table ("Requested tool
// not found in the tool table"; the live test tries it); the names are those of the table
// IntuiCAM's command line writes (`collar_shaft.tbl`).
#[test]
fn a_tool_the_lathe_does_not_have_is_named_and_holds_the_program_back() {
    let mut tools = table("collar_shaft.tbl");
    tools.retain(|t| t.number != 7);
    for t in &mut tools {
        if t.number == 3 {
            t.comment = "Knurling tool".into();
        }
    }
    let mut h = page(PANEL, tools);
    plan(&mut h, "collar_shaft.step", "Carbon steel C45");
    wait_for(&mut h, "It is held like this");
    // both said in full where the part is held, not only on the check card
    h.get_by_label_contains("Set them right on the Tools page. T3 is \"Knurling tool\"");
    picture(&mut h, "missing-tool");
    press(&mut h, "It is held like this and the zero is set");
    h.get_by_label_contains("Blocked: T7 (A08H-SCLCR06 boring bar 8 mm)");
    assert!(!enabled(&h, "Run program"));
}

// Reference: IntuiCAM's release gate: its command line refuses this part when rough turning
// takes 6 mm at once (`depth_of_cut` in the project's `settings.overrides`), because the jaws
// do not hold it. With the depth it chooses itself there is nothing to refuse.
#[test]
fn a_plan_that_is_not_released_gives_no_program_until_it_is_changed() {
    let mut h = page(PANEL, table("collar_shaft.tbl"));
    plan(&mut h, "collar_shaft.step", "Carbon steel C45");
    wait_for(&mut h, "It is held like this");
    press(&mut h, "Operations");
    press(&mut h, "2  Rough turning");
    enter(&mut h, "Depth", "6");
    press(&mut h, "Plan it like this");
    wait_for(&mut h, "slips or tips in the jaws");
    assert!(
        h.state()
            .machine
            .program_page()
            .selected_program()
            .is_none()
    );
    assert!(!enabled(&h, "Run program"));
    picture(&mut h, "refused");
    press(&mut h, "2  Rough turning");
    enter(&mut h, "Depth", "0.78");
    press(&mut h, "Plan it like this");
    wait_for(&mut h, "It is held like this");
    assert!(
        h.state()
            .machine
            .program_page()
            .selected_program()
            .is_some()
    );
}

// Reference: IntuiCAM's reader refuses the same text (`intuicam plan` on it).
#[test]
fn a_file_that_is_no_part_is_named() {
    let dir = std::env::temp_dir().join(format!("intuigui-no-part-{}", std::process::id()));
    let made = std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::write(dir.join("broken.step"), "ISO-10303-21;\nnothing"));
    made.unwrap_or_else(|e| panic!("{e}"));
    let mut h = page(PANEL, Vec::new());
    h.state_mut().machine.set_program_dir(dir);
    h.step();
    press(&mut h, "broken.step");
    wait_for(&mut h, "Pick another part.");
}
