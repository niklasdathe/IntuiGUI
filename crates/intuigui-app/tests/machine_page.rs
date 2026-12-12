//! The machine page driven like an operator would, on the mock controller.
//!
//! Reference: the start-up and run sequence LinuxCNC enforces on the sim, as recorded by
//! the conformance suite (`intuigui-controller/tests/reference/conformance/`), which the
//! mock reproduces. After each press, the controller's own state is checked, not the
//! screen's text alone.
//!
//! With `INTUIGUI_SCREENSHOTS=1` the test also writes the screenshots used in the README
//! and in `docs/images/` (rendered with wgpu; needs a Vulkan or GL driver, e.g. Mesa).

use std::path::Path;
use std::thread::sleep;
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Command, MachineState, OperatingMode, ProgramState};

fn harness() -> Harness<'static, IntuiGui> {
    let mock = MockLathe::new(MockConfig::modulathe_v2());
    Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_render_cursor(false)
        .build_ui_state(
            |ui, app: &mut IntuiGui| app.ui(ui),
            IntuiGui::new(Box::new(mock)),
        )
}

fn press(h: &mut Harness<'static, IntuiGui>, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn state(h: &mut Harness<'static, IntuiGui>) -> intuigui_protocol::MachineStatus {
    h.state_mut()
        .machine
        .controller_mut()
        .status()
        .unwrap_or_else(|e| panic!("{e}"))
}

fn shot(h: &mut Harness<'static, IntuiGui>, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    h.step();
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images");
    img.save(dir.join(format!("{name}.png")))
        .unwrap_or_else(|e| panic!("save: {e}"));
}

#[test]
fn start_up_home_and_run_from_the_page() {
    let mut h = harness();
    h.step();
    h.get_by_label("Emergency stop");
    shot(&mut h, "machine-page-estop");

    press(&mut h, "Reset emergency stop");
    assert_eq!(state(&mut h).state, MachineState::Off);
    press(&mut h, "Switch on");
    assert_eq!(state(&mut h).state, MachineState::On);
    h.get_by_label("Not homed");
    press(&mut h, "Home all axes");
    sleep(Duration::from_millis(500));
    h.step();
    assert!(state(&mut h).homed.iter().all(|(_, homed)| *homed));
    h.get_by_label("Ready");

    // Move somewhere and run the conformance program, as the program page will later.
    let program = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-controller/tests/reference/conformance/turn.ngc")
        .display()
        .to_string();
    {
        let c = h.state_mut().machine.controller_mut();
        for cmd in [
            Command::SetMode(OperatingMode::ManualDataInput),
            Command::ManualDataInput("G7 G0 X25 Z2".into()),
        ] {
            c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        }
    }
    sleep(Duration::from_millis(1000));
    h.step();
    shot(&mut h, "machine-page-ready");
    {
        let c = h.state_mut().machine.controller_mut();
        for cmd in [
            Command::SetMode(OperatingMode::Automatic),
            Command::OpenProgram(program),
            Command::Run { from_line: None },
        ] {
            c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        }
    }
    sleep(Duration::from_millis(1500));
    h.step();
    h.get_by_label("Running program");
    shot(&mut h, "machine-page-running");
    press(&mut h, "Pause");
    assert_eq!(state(&mut h).program_state, ProgramState::Paused);
    press(&mut h, "Stop program");
    assert_eq!(state(&mut h).program_state, ProgramState::Idle);
}
