//! Programs from a USB stick on the program page (issue #172), on the mock. A folder stands
//! in for the stick; `scripts/usb_stick_vm.sh` finds and opens real ones.
//!
//! Reference: the file system (bytes before and after) and IntuiCAM's own release gate, which
//! gives the copied program the check it had beside its job file (`job_gate.rs`).
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/usb-stick-*.png`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::stick::{Stick, Sticks};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Command, ProgramState};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

type H = Harness<'static, IntuiGui>;

fn tests(p: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/programs")
        .join(p)
}

fn copy(from: &str, to: &Path) {
    if let Some(d) = to.parent() {
        std::fs::create_dir_all(d).unwrap_or_else(|e| panic!("{e}"));
    }
    std::fs::copy(tests(from), to).unwrap_or_else(|e| panic!("{from}: {e}"));
}

/// The page with a program folder and a stick in `name`; what is on the stick is put there
/// before.
fn page(name: &str) -> (H, PathBuf, PathBuf, Sticks) {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    let (programs, usb) = (dir.join("Programs"), dir.join("INTUI"));
    copy("plain/fine.ngc", &programs.join("pin.ngc"));
    copy("plain/fine.ngc", &programs.join("Shafts/shaft_24.ngc"));
    for f in ["collar.ngc", "collar.intuijob"] {
        copy(&format!("jobs/{f}"), &usb.join("Collars").join(f));
    }
    copy("plain/warnings.ngc", &usb.join("pin.ngc"));
    copy(
        "steps/showcase_shaft.step",
        &usb.join("showcase_shaft.step"),
    );
    copy("plain/fine.ngc", &usb.join("._pin.ngc"));
    copy("plain/fine.ngc", &usb.join("letter.pdf"));
    copy(
        "plain/fine.ngc",
        &usb.join("System Volume Information/x.ngc"),
    );

    let sticks = Sticks::default();
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(MockConfig::intui_lathe())));
    gui.machine.set_program_dir(programs.clone());
    gui.machine.set_sticks(sticks.clone());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    press(&mut h, "Program");
    let c = h.state_mut().machine.controller_mut();
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::HomeAll,
    ] {
        c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
    }
    (h, programs, usb, sticks)
}

fn plug(sticks: &Sticks, folder: Option<&Path>) {
    let s = Stick {
        name: "INTUI".into(),
        folder: folder.map(Path::to_path_buf),
    };
    if let Ok(mut l) = sticks.lock() {
        *l = vec![s];
    }
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn has(h: &H, label: &str) -> bool {
    h.query_all_by_label_contains(label).next().is_some()
}

fn wait_for(h: &mut H, label: &str) {
    let t0 = Instant::now();
    while !has(h, label) {
        assert!(t0.elapsed() < Duration::from_secs(20), "no \"{label}\"");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    h.step();
}

fn program_state(h: &mut H) -> ProgramState {
    let c = h.state_mut().machine.controller_mut();
    c.status().unwrap_or_else(|e| panic!("{e}")).program_state
}

fn same(a: &Path, b: &Path) -> bool {
    let read = |p: &Path| std::fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    read(a) == read(b)
}

fn shot(h: &mut H, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
        img.save(out.join(name))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }
}

#[test]
fn a_program_comes_in_with_its_check() {
    let (mut h, programs, usb, sticks) = page("usb_check");
    assert!(!has(&h, "USB stick"));
    plug(&sticks, Some(&usb));
    h.step();
    h.step();
    shot(&mut h, "usb-stick-plugged.png");
    press_when_there(&mut h, "USB stick: INTUI");
    wait_for(&mut h, "showcase_shaft.step");
    for hidden in ["._pin.ngc", "letter.pdf", "System Volume Information"] {
        assert!(!has(&h, hidden), "{hidden}");
    }
    shot(&mut h, "usb-stick-open.png");
    press(&mut h, "Collars");
    wait_for(&mut h, "collar.ngc");
    h.get_by_label("USB stick: INTUI  ›  Collars");
    press(&mut h, "collar.ngc");
    wait_for(&mut h, "collar.ngc is copied. You can pull the stick out.");
    h.get_by_label("Folder: Programs");
    for f in ["collar.ngc", "collar.intuijob"] {
        assert!(same(&programs.join(f), &usb.join("Collars").join(f)), "{f}");
    }
    let page = h.state().machine.program_page();
    let picked = page.selected_program().map(Path::to_path_buf);
    let copy = std::fs::canonicalize(programs.join("collar.ngc")).ok();
    assert_eq!(
        picked, copy,
        "the copy is opened, not the file on the stick"
    );
    // the words of IntuiCAM's check, not those for a plain program
    assert!(h.query_by_label_contains("Can run").is_some());
    shot(&mut h, "usb-stick-copied.png");
}

// Reference: LinuxCNC's documentation, O codes, "Calling Files": `o<name> call` runs the file
// `name.ngc` of the program folder. `program_run_live.rs` runs the copies on LinuxCNC.
#[test]
fn a_program_that_calls_a_file_brings_it_or_names_it() {
    let (mut h, programs, usb, sticks) = page("usb_calls");
    let write = |n: &str, t: &str| {
        std::fs::write(usb.join(n), t).unwrap_or_else(|e| panic!("{n}: {e}"));
    };
    write(
        "rings.ngc",
        "G21 G18\no<ring> call [10]\no<ring> call [20]\nM2\n",
    );
    write("ring.ngc", "o<ring> sub\nG0 X30 Z-#1\no<ring> endsub\nM2\n");
    write("lost.ngc", "G21 G18\no<probe> call\nM2\n");
    plug(&sticks, Some(&usb));
    press_when_there(&mut h, "USB stick: INTUI");
    wait_for(&mut h, "rings.ngc");
    press(&mut h, "rings.ngc");
    wait_for(&mut h, "rings.ngc is copied. You can pull the stick out.");
    assert!(same(&programs.join("ring.ngc"), &usb.join("ring.ngc")));

    press_when_there(&mut h, "USB stick: INTUI");
    wait_for(&mut h, "lost.ngc");
    press(&mut h, "lost.ngc");
    wait_for(&mut h, "does not run without probe.ngc");
    shot(&mut h, "issues/176/missing.png");
}

#[test]
fn a_file_goes_into_the_folder_that_was_open() {
    let (mut h, programs, usb, sticks) = page("usb_folder");
    plug(&sticks, Some(&usb));
    wait_for(&mut h, "USB stick: INTUI");
    press(&mut h, "Shafts");
    press_when_there(&mut h, "USB stick: INTUI");
    wait_for(
        &mut h,
        "Press a file to copy it to Programs  ›  Shafts and open it.",
    );
    press(&mut h, "pin.ngc");
    wait_for(&mut h, "pin.ngc is copied");
    h.get_by_label("Folder: Programs  ›  Shafts");
    assert!(same(&programs.join("Shafts/pin.ngc"), &usb.join("pin.ngc")));
    assert!(same(&programs.join("pin.ngc"), &tests("plain/fine.ngc")));
}

#[test]
fn a_different_file_of_the_same_name_is_asked_about() {
    let (mut h, programs, usb, sticks) = page("usb_replace");
    plug(&sticks, Some(&usb));
    let question = "Programs already holds a different pin.ngc.";
    let ask = |h: &mut H| {
        press_when_there(h, "USB stick: INTUI");
        wait_for(h, "showcase_shaft.step");
        press(h, "pin.ngc");
        wait_for(h, question);
    };
    ask(&mut h);
    assert!(same(&programs.join("pin.ngc"), &tests("plain/fine.ngc")));
    shot(&mut h, "usb-stick-replace.png");
    press(&mut h, "Keep what is there");
    press(&mut h, "Back to Programs");
    assert!(same(&programs.join("pin.ngc"), &tests("plain/fine.ngc")));

    // not while it runs
    press(&mut h, "pin.ngc");
    let t0 = Instant::now();
    // the lathe is ready when it asks for the bar
    while h.query_by_label(HELD).is_none() {
        assert!(t0.elapsed() < Duration::from_secs(20), "not ready to run");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    press(&mut h, HELD);
    press(&mut h, "Run program");
    assert_eq!(program_state(&mut h), ProgramState::Running);
    ask(&mut h);
    h.get_by_label("Wait until the running program has ended.");
    assert!(h.get_by_label("Replace").accesskit_node().is_disabled());
    let c = h.state_mut().machine.controller_mut();
    c.command(&Command::Abort).unwrap_or_else(|e| panic!("{e}"));
    h.step();
    h.step();
    press(&mut h, "Replace");
    wait_for(&mut h, "pin.ngc is copied");
    assert!(same(&programs.join("pin.ngc"), &usb.join("pin.ngc")));
}

#[test]
fn a_stick_that_goes_or_cannot_be_read() {
    let (mut h, _, usb, sticks) = page("usb_gone");
    plug(&sticks, Some(&usb));
    press_when_there(&mut h, "USB stick: INTUI");
    wait_for(&mut h, "showcase_shaft.step");
    if let Ok(mut l) = sticks.lock() {
        l.clear();
    }
    h.step();
    h.step();
    h.get_by_label("Folder: Programs");
    assert!(!has(&h, "USB stick"));
    plug(&sticks, None);
    h.step();
    h.step();
    assert!(has(&h, "The USB stick INTUI cannot be read."));
}

fn press_when_there(h: &mut H, label: &str) {
    wait_for(h, label);
    press(h, label);
}
