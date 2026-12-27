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
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::{Command, MachineState, OperatingMode, ProgramState, TopSpeed};

fn harness() -> Harness<'static, IntuiGui> {
    harness_with(MockConfig::modulathe_v2())
}

fn harness_with(config: MockConfig) -> Harness<'static, IntuiGui> {
    let mock = MockLathe::new(config);
    Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(
            |ui, app: &mut IntuiGui| app.ui(ui),
            IntuiGui::new(Box::new(mock)).for_experts(),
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

// Reference: IEC 60073 (yellow for an abnormal condition, clause unverified) for the role;
// no outside reference for the place: regression test that a standing warning shows on the
// machine page, stays, and leaves the next step reachable (issue #78).
#[test]
fn a_standing_warning_shows_on_the_machine_page() {
    let warning = "Other computers on the network may be able to control this machine \
                   (open ports: 5005, 5007). Load IntuiGUI's firewall rule to close them.";
    let mut h = harness_with(MockConfig {
        warnings: vec![warning.into()],
        ..MockConfig::modulathe_v2()
    });
    h.step();
    h.get_by_label(warning);
    press(&mut h, "Reset emergency stop");
    assert_eq!(state(&mut h).state, MachineState::Off);
    h.get_by_label(warning);
    shot(&mut h, "issues/78/warning");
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

    // Jog X+ by the selected 1 mm step: X moves 1 mm radially (Reference: ISO 841, X
    // radial; LinuxCNC jogs machine X, which the sim reports in radius).
    let x0 = state(&mut h).machine_position[0].1;
    press(&mut h, "X+");
    sleep(Duration::from_millis(600));
    h.step();
    let x1 = state(&mut h).machine_position[0].1;
    assert!(
        (x1 - x0 - 1.0).abs() < 1e-9,
        "jog X+ 1 mm moved {}",
        x1 - x0
    );

    // Spindle forward at the typed speed, sent as ISO 6983 words (S800 M3).
    press(&mut h, "Forward");
    sleep(Duration::from_millis(50));
    h.step();
    let sp = state(&mut h).spindles[0].clone();
    assert_eq!(sp.direction, intuigui_protocol::SpindleDirection::Clockwise);
    assert_eq!(sp.commanded_rpm, Some(800.0));
    press(&mut h, "Coolant on");
    assert!(state(&mut h).flood);

    // A typed command, then the same again from the history.
    h.get_by_label("Command").focus();
    h.get_by_label("Command").type_text("G0 X10 Z5");
    h.step();
    press(&mut h, "Run command");
    sleep(Duration::from_millis(800));
    h.step();
    // X10 is a diameter (the sim starts in G7), so machine X, a radius, is 5.
    let s = state(&mut h);
    assert!((s.machine_position[0].1 - 5.0).abs() < 1e-9, "{s:?}");
    assert_eq!(h.state().machine.history(), ["G0 X10 Z5".to_string()]);
    {
        let c = h.state_mut().machine.controller_mut();
        c.command(&Command::ManualDataInput("G0 X12 Z5".into()))
            .unwrap_or_else(|e| panic!("{e}"));
    }
    sleep(Duration::from_millis(300));
    h.step();
    press(&mut h, "G0 X10 Z5");
    sleep(Duration::from_millis(300));
    h.step();
    assert!((state(&mut h).machine_position[0].1 - 5.0).abs() < 1e-9);
    press(&mut h, "Stop");
    press(&mut h, "Coolant off");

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

    // The choice on the settings page switches the shared Intui theme
    // (IntuiCAM docs/theme.md) to its dark variant and back.
    press(&mut h, "Settings of this screen");
    press(&mut h, "Dark");
    assert_eq!(h.ctx.theme(), egui::Theme::Dark);
    assert_eq!(
        design::palette(&h.ctx).page,
        egui::Color32::from_gray(27),
        "egui 0.38 Visuals::dark() panel fill"
    );
    press(&mut h, "Machine");
    shot(&mut h, "machine-page-ready-dark");
    press(&mut h, "Settings of this screen");
    press(&mut h, "Light");
    press(&mut h, "Machine");
    assert_eq!(h.ctx.theme(), egui::Theme::Light);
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

// Reference: LinuxCNC holds a spindle at `[SPINDLE_0] MAX_FORWARD_VELOCITY` and
// `MAX_REVERSE_VELOCITY` (LinuxCNC manual, "INI Configuration"; checked on LinuxCNC in the
// backend's `tests/top_speed.rs`), 2000 rpm on the ModuLathe v2 of `linuxcnc-lathe-sim`. That
// the page refuses more instead of sending it: regression test (issue #83).
#[test]
fn a_speed_above_the_spindles_top_speed_is_not_sent() {
    let mut h = harness_with(MockConfig {
        top_speed: Some(TopSpeed {
            forward: 2000.0,
            reverse: 1500.0,
        }),
        ..MockConfig::modulathe_v2()
    });
    h.step();
    for label in ["Reset emergency stop", "Switch on", "Home all axes"] {
        press(&mut h, label);
    }
    sleep(Duration::from_millis(500));
    h.step();
    h.get_by_label("up to 2000, reverse 1500");
    let mut type_speed = |rpm: &str| {
        h.get_by_label("Speed").focus();
        h.step();
        h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        h.get_by_label("Speed").type_text(rpm);
        h.step();
        h.step();
        ["Forward", "Reverse"].map(|l| !h.get_by_label(l).accesskit_node().is_disabled())
    };
    assert_eq!(type_speed("9000"), [false, false]);
    assert_eq!(type_speed("2000"), [true, false]);
    assert_eq!(type_speed("1500"), [true, true]);
    assert_eq!(type_speed("9000"), [false, false]);
    h.get_by_label("Spindle: it turns only up to 2000, reverse 1500 rpm.");
    press(&mut h, "Forward");
    assert_eq!(
        state(&mut h).spindles[0].direction,
        intuigui_protocol::SpindleDirection::Stopped
    );
}

// Reference: IEC 60073 (yellow for an abnormal condition, clause unverified) and the meaning
// of the number: 100 % is the torque the motor holds for ever, as `linuxcnc-lathe-sim` gives
// it (README, "Spindle load"). That it stands on the page: regression test (issue #83).
#[test]
fn the_load_on_the_spindle_shows_where_the_machine_knows_it() {
    for (load, says, picture) in [
        (Some(82.0), "Spindle load 82 %", "load"),
        (
            Some(140.0),
            "Spindle load 140 %: too much for long",
            "overload",
        ),
        (None, "", ""),
    ] {
        let mut h = harness_with(MockConfig {
            spindle_load: load,
            ..MockConfig::intui_lathe()
        });
        h.step();
        for label in ["Reset emergency stop", "Switch on", "Home all axes"] {
            press(&mut h, label);
        }
        sleep(Duration::from_millis(500));
        h.step();
        if load.is_none() {
            assert!(h.query_by_label_contains("Spindle load").is_none());
            continue;
        }
        h.get_by_label("Spindle load 0 %");
        press(&mut h, "Forward");
        h.step();
        h.get_by_label(says);
        shot(&mut h, &format!("issues/83/{picture}"));
    }
}

// Reference: `[EMC]MACHINE` of the machines of `linuxcnc-lathe-sim`, which IntuiCAM's machine
// profiles carry as their names. A machine without a model is never drawn as another one.
#[test]
fn the_3d_model_is_the_one_of_this_machine() {
    let unknown = MockConfig {
        name: "Bench CNC lathe (LinuxCNC)".into(),
        ..MockConfig::modulathe_v2()
    };
    for (config, says, picture) in [
        (MockConfig::intui_lathe(), "Intui lathe", "twin-intui"),
        (MockConfig::modulathe_v2(), "ModuLathe v2", "twin-modulathe"),
        (unknown, "There is no 3D model of this machine", "twin-none"),
    ] {
        let mut h = harness_with(config);
        h.step();
        press(&mut h, "3D twin");
        h.get_by_label_contains(says);
        shot(&mut h, &format!("issues/83/{picture}"));
    }
}

/// As [`harness_with`], with the 3D views on the graphics card, as in the app's window.
fn on_a_card(config: MockConfig) -> Harness<'static, IntuiGui> {
    use eframe::egui_wgpu;
    use egui_kittest::wgpu::{WgpuTestRenderer, create_render_state, default_wgpu_setup};
    let mut options = egui_wgpu::WgpuConfiguration {
        wgpu_setup: default_wgpu_setup(),
        ..Default::default()
    };
    intuicam_view::gpu::ask_for(&mut options);
    let card = create_render_state(options.wgpu_setup, egui_wgpu::RendererOptions::PREDICTABLE);
    Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .with_context_setup({
            let card = card.clone();
            move |ctx: &egui::Context| {
                design::install(ctx);
                intuicam_view::gpu::install(ctx, &card);
            }
        })
        .renderer(WgpuTestRenderer::from_render_state(card))
        .build_ui_state(
            |ui, app: &mut IntuiGui| app.ui(ui),
            IntuiGui::new(Box::new(MockLathe::new(config))).for_experts(),
        )
}

/// Waits until the lathe's own 3D model is read.
fn read_model(h: &mut Harness<'static, IntuiGui>) {
    let t0 = std::time::Instant::now();
    while h.state().machine.reading_model() {
        assert!(t0.elapsed() < Duration::from_secs(120), "reading the model");
        sleep(Duration::from_millis(50));
        h.step();
    }
    h.step();
}

// Reference: the model is the one `linuxcnc-lathe-sim` names for this machine in its
// `machines.json`; where its parts stand is checked against Vismach in `twin.rs`. That the
// page shows it, says so, and follows a tool change and a move: regression test (issue #139).
// Needs the model (`INTUIGUI_MODELS_DIR`, a `linuxcnc-lathe-sim` checkout); skips otherwise.
#[test]
fn the_lathes_own_model_is_drawn_and_moves() {
    let Some(folder) = std::env::var_os("INTUIGUI_MODELS_DIR") else {
        eprintln!("skipped: set INTUIGUI_MODELS_DIR");
        return;
    };
    let mut config = MockConfig::intui_lathe();
    config.tools = vec![intuigui_protocol::ToolEntry {
        number: 3,
        pocket: Some(3),
        ..config.tools[0].clone()
    }];
    let mut h = on_a_card(config);
    h.state_mut().machine.set_model_folder(folder.into());
    h.step();
    for label in ["Reset emergency stop", "Switch on", "Home all axes"] {
        press(&mut h, label);
    }
    sleep(Duration::from_millis(500));
    press(&mut h, "3D twin");
    read_model(&mut h);
    h.get_by_label_contains("lid left out");
    shot(&mut h, "issues/139/home");
    for cmd in [
        Command::SetMode(OperatingMode::ManualDataInput),
        Command::ManualDataInput("T3 M6".into()),
        Command::ManualDataInput("G53 G0 X40 Z-60".into()),
    ] {
        let sent = h.state_mut().machine.controller_mut().command(&cmd);
        sent.unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
    }
    sleep(Duration::from_secs(4));
    h.step();
    h.get_by_label("Turret at station 3");
    shot(&mut h, "issues/139/at-the-work");
    // close to the chuck, where the parts are drawn finer from their solids (issue #165)
    h.hover_at(egui::pos2(520.0, 530.0));
    for _ in 0..12 {
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: egui::vec2(0.0, 3.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        h.step();
    }
    // each part made finer asks for a new frame; none for 8 s means they are done
    let mut quiet = 0;
    for _ in 0..900 {
        sleep(Duration::from_millis(100));
        quiet = if h.ctx.has_requested_repaint() {
            0
        } else {
            quiet + 1
        };
        if quiet > 80 {
            break;
        }
        h.step();
    }
    shot(&mut h, "issues/165/close");
}
