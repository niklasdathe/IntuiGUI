//! The program page with IntuiCAM jobs (issue #53, roadmap 3.3): Run and One line are
//! refused while IntuiCAM's checks block the program.
//!
//! Reference: IntuiCAM's release gate. The jobs in `tests/programs/jobs/` were written
//! by IntuiCAM's CLI (`SOURCE.md` there): `collar` is released by IntuiCAM, and
//! `collar_unsafe` is refused by it (one critical finding). A program edited after the
//! check no longer matches the SHA-256 in its job file (FIPS 180-4).
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/program-page-checked.png` and
//! `program-page-blocked.png`.

use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Command, MachineStatus, ProgramState};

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

fn page(dir: PathBuf) -> H {
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(MockConfig::modulathe_v2())));
    gui.machine.set_program_dir(dir);
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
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

#[test]
fn critical_findings_block_the_start() {
    let mut h = page(jobs());

    // released by IntuiCAM: may run, its notes shown
    press(&mut h, "collar.ngc");
    h.get_by_label("Checked by IntuiCAM (setup 1): read the notes");
    assert!(enabled(&h, "Run program") && enabled(&h, "One line"));
    shot(&mut h, "program-page-checked.png");

    // refused by IntuiCAM: neither Run nor One line
    press(&mut h, "collar_unsafe.ngc");
    h.get_by_label("Blocked: IntuiCAM found a critical problem in this program.");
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
    h.get_by_label("Not checked by IntuiCAM");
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
    h.get_by_label("Checked by IntuiCAM (setup 1): read the notes");
    assert!(enabled(&h, "Run program"));
}
