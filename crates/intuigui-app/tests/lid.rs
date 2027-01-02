//! The lid with its latch, on the mock Intui lathe: what the operator sees and may do.
//!
//! Reference: ISO 14119 (interlocking guard with guard locking: opened only at standstill, and
//! shutting it starts nothing) and the lid of `linuxcnc-lathe-sim` (its README, "Lid of the
//! Intui lathe"), which the mock follows. Clause numbers were not checked (**unverified**).
//! The words on the screen are our own: regression only.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes the pictures of the pull request.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_controller::Controller;
use intuigui_protocol::{
    Axis, Capabilities, Command, CommandError, Event, IoValue, Lid, MachineStatus, OperatingMode,
    ProgramState, SpindleDirection, ToolEntry,
};

/// The answer to the bar and the zero, asked before a program runs (issue #221).
const HELD: &str = "It is held like this and the zero is set";

/// The lathe, with a hand on its lid beside the screen.
#[derive(Clone)]
struct Lathe(Arc<Mutex<MockLathe>>, Capabilities);

impl Lathe {
    fn new() -> Lathe {
        let m = MockLathe::with_manual_clock(MockConfig::intui_lathe());
        let caps = m.capabilities().clone();
        Lathe(Arc::new(Mutex::new(m)), caps)
    }
    fn get(&self) -> MutexGuard<'_, MockLathe> {
        self.0.lock().unwrap_or_else(|e| panic!("{e}"))
    }
    fn now(&self) -> MachineStatus {
        self.get().status().unwrap_or_else(|e| panic!("{e}"))
    }
    fn send(&self, commands: &[Command]) {
        for c in commands {
            let sent = self.get().command(c);
            sent.unwrap_or_else(|e| panic!("{c:?}: {e}"));
            self.get().advance(Duration::from_secs(1));
        }
    }
}

impl Controller for Lathe {
    fn capabilities(&self) -> &Capabilities {
        &self.1
    }
    fn status(&mut self) -> Result<MachineStatus, CommandError> {
        self.get().status()
    }
    fn command(&mut self, command: &Command) -> Result<(), CommandError> {
        self.get().command(command)
    }
    fn events(&mut self) -> Result<Vec<Event>, CommandError> {
        self.get().events()
    }
    fn read_io(&mut self, names: &[&str]) -> Result<Vec<IoValue>, CommandError> {
        self.get().read_io(names)
    }
    fn write_io(&mut self, name: &str, value: &IoValue) -> Result<(), CommandError> {
        self.get().write_io(name, value)
    }
    fn tool_table(&mut self) -> Result<Vec<ToolEntry>, CommandError> {
        self.get().tool_table()
    }
}

const READY: [Command; 4] = [
    Command::ResetEmergencyStop,
    Command::PowerOn,
    Command::HomeAll,
    Command::SetMode(OperatingMode::ManualDataInput),
];

fn screen(lathe: &Lathe) -> Harness<'static, IntuiGui> {
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(
            |ui, app: &mut IntuiGui| app.ui(ui),
            IntuiGui::new(Box::new(lathe.clone())).for_experts(),
        );
    h.step();
    h
}

fn press(h: &mut Harness<'static, IntuiGui>, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

fn enabled(h: &Harness<'static, IntuiGui>, label: &str) -> bool {
    !h.get_by_label(label).accesskit_node().is_disabled()
}

fn shot(h: &mut Harness<'static, IntuiGui>, name: &str) {
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_none() {
        return;
    }
    h.step();
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/issues/lid");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    img.save(dir.join(format!("{name}.png")))
        .unwrap_or_else(|e| panic!("save: {e}"));
}

#[test]
fn the_lid_opens_at_standstill_and_nothing_starts_while_it_is_open() {
    let lathe = Lathe::new();
    lathe.send(&READY);
    lathe.send(&[Command::ManualDataInput("S1200 M3".into())]);
    let mut h = screen(&lathe);
    press(&mut h, "Unlock lid");
    assert_eq!(lathe.now().lid, Some(Lid::WaitsForStandstill));
    h.step();
    h.get_by_label("The lid opens as soon as the chuck stands.");
    shot(&mut h, "machine-page-waits");

    lathe.send(&[Command::ManualDataInput("M5".into())]);
    assert_eq!(lathe.now().lid, Some(Lid::Open));
    h.step();
    h.get_by_label("Lid open");
    for button in ["Forward", "X+", "Z-"] {
        assert!(!enabled(&h, button), "{button}");
    }
    shot(&mut h, "machine-page-open");
    let x = lathe.now().machine_position;
    assert!(
        lathe
            .get()
            .command(&Command::Spindle {
                spindle: 0,
                direction: SpindleDirection::Clockwise
            })
            .is_err()
    );

    lathe.get().shut_lid();
    lathe.get().advance(Duration::from_secs(2));
    h.step();
    h.get_by_label("Ready");
    assert!(enabled(&h, "Forward"));
    let s = lathe.now();
    assert_eq!(s.machine_position, x);
    assert_eq!(s.spindles[0].direction, SpindleDirection::Stopped);
}

#[test]
fn a_request_lapses_when_the_chuck_does_not_stop() {
    let lathe = Lathe::new();
    lathe.send(&READY);
    lathe.send(&[Command::ManualDataInput("S1200 M3".into())]);
    let mut h = screen(&lathe);
    press(&mut h, "Unlock lid");
    lathe.get().advance(Duration::from_secs(31));
    assert_eq!(lathe.now().lid, Some(Lid::Locked));
    lathe.send(&[Command::ManualDataInput("M5".into())]);
    assert_eq!(lathe.now().lid, Some(Lid::Locked));
}

#[test]
fn a_stopped_program_goes_on_only_with_the_lid_shut() {
    let path = std::env::temp_dir().join("intuigui-lid.ngc");
    let text = "G21 G8 G94 F600\nG1 X10\n(TURN THE PART AROUND)\nM0\nG1 X20\nM2\n";
    std::fs::write(&path, text).unwrap_or_else(|e| panic!("{e}"));
    let lathe = Lathe::new();
    lathe.send(&READY);
    let mut h = screen(&lathe);
    press(&mut h, "Program"); // the page
    lathe.send(&[
        Command::SetMode(OperatingMode::Automatic),
        Command::OpenProgram(path.display().to_string()),
        Command::Run { from_line: None },
    ]);
    lathe.get().advance(Duration::from_secs(5));
    assert_eq!(lathe.now().program_state, ProgramState::Paused);
    h.step();
    assert!(enabled(&h, "Continue"));
    press(&mut h, "Unlock lid");
    h.step();
    h.get_by_label("Lid open");
    h.get_by_label("Shut the lid first.");
    assert!(!enabled(&h, "Continue"));
    shot(&mut h, "program-page-open");
    lathe.get().shut_lid();
    h.step();
    press(&mut h, "Continue");
    assert_eq!(lathe.now().program_state, ProgramState::Running);
}

#[test]
fn every_state_of_the_lid_says_what_to_do() {
    use intuigui_app::machine::{headline, next_step};
    let lathe = Lathe::new();
    let mut s = lathe.now();
    for (lid, title, step) in [
        (Lid::Locked, "Emergency stop", Some("Reset emergency stop")),
        (Lid::Open, "Emergency stop", None),
        (Lid::TestNeeded, "Try the lid", Some("Unlock lid")),
        (Lid::Fault, "Check the lid", Some("Unlock lid")),
        (Lid::CameOpen, "Lid came open", None),
    ] {
        s.lid = Some(lid);
        assert_eq!(headline(&s).title, title, "{lid:?}");
        assert_eq!(next_step(&s).map(|a| a.label), step, "{lid:?}");
    }
}

// Reference: the program is IntuiCAM's (`tests/programs/steps/SOURCE.md`,
// `collar_shaft_bar_stop.ngc.expected`), and the lid is `linuxcnc-lathe-sim`'s. On the real
// lathe an open lid also switches the drives off (its README, "Bar stop"). The words are our own.
#[test]
fn the_bar_is_pulled_out_between_two_starts_of_the_program() {
    let (lathe, mut h) = at_the_bar_stop("led");
    // it has ended, but the part is not finished
    h.get_by_label("Program waits");
    assert_eq!(lathe.now().program_state, ProgramState::Idle);
    assert!(h.query_by_label_contains("Finished in").is_none());
    assert!(!enabled(&h, RUN), "the bar is not pulled out yet");
    shot(&mut h, "bar-stop-ended");
    press(&mut h, "Unlock lid");
    h.step();
    h.get_by_label_contains("Pull the bar out to the stop, 69 mm out of the jaws.");
    assert!(!enabled(&h, RUN));
    shot(&mut h, "bar-stop-pull");
    lathe.send(&[Command::PowerOff]);
    lathe.get().shut_lid();
    h.step();
    h.step();
    assert!(
        h.query_by_label_contains("Then press Run program.")
            .is_none()
    );
    lathe.send(&[Command::PowerOn]);
    h.step();
    h.step();
    h.get_by_label_contains("Then press Run program.");
    shot(&mut h, "bar-stop-start");
    press(&mut h, RUN);
    // it backs the stop off, asks nothing again and turns
    let mut tools = vec![lathe.now().tool];
    for _ in 0..4000 {
        lathe.get().advance(Duration::from_millis(200));
        h.step();
        let s = lathe.now();
        if tools.last() != Some(&s.tool) {
            tools.push(s.tool);
        }
        assert_ne!(s.program_state, ProgramState::Paused);
        if s.program_state == ProgramState::Idle {
            break;
        }
    }
    assert_eq!(tools[..2], [Some(9), Some(1)], "{tools:?}");
    h.step();
    h.get_by_label_contains("Finished in");
}

// Reference: closed form: the bar stands as much too far in or out as the stop was pushed away.
// IntuiCAM's program compares that itself and refuses above 0.05 mm (issue #199, IntuiCAM #704).
#[test]
fn a_program_does_not_go_on_from_a_bar_stop_that_was_pushed_away() {
    let (lathe, mut h) = at_the_bar_stop("pushed");
    press(&mut h, "Unlock lid");
    lathe.send(&[Command::PowerOff]);
    lathe.get().shut_lid();
    lathe.send(&[Command::PowerOn]);
    jog(&lathe, -1.2);
    h.step();
    h.step();
    press(&mut h, RUN);
    lathe.get().advance(Duration::from_secs(1));
    h.step();
    h.step();
    assert_eq!(lathe.now().tool, Some(9));
    assert_eq!(lathe.now().program_state, ProgramState::Idle);
    h.get_by_label_contains("The stop was pushed away by 1.20 mm");
    shot(&mut h, "../199/pushed");
    // out of the way it begins again
    jog(&lathe, 10.0);
    h.step();
    h.step();
    press(&mut h, RUN);
    lathe.get().advance(Duration::from_secs(5));
    h.step();
    h.step();
    assert_eq!(lathe.now().program_state, ProgramState::Paused);
    h.get_by_label_contains("Station 5 must hold T9 Bar stop.");
}

// Reference: IntuiCAM's program (above) looks for the stop within 5 mm of where it was brought;
// from farther away it begins from its first line.
#[test]
fn a_slide_driven_away_ends_the_wait_for_the_bar() {
    let (lathe, mut h) = at_the_bar_stop("left");
    jog(&lathe, 10.0);
    h.step();
    h.step();
    assert!(h.query_by_label_contains("to pull the bar out").is_none());
    assert!(enabled(&h, RUN));
}

const RUN: &str = "Run program";

/// Moves the Z slide by hand.
fn jog(lathe: &Lathe, distance: f64) {
    lathe.send(&[
        Command::SetMode(OperatingMode::Manual),
        Command::JogIncrement {
            axis: Axis::Z,
            velocity: 20.0,
            distance,
        },
    ]);
}

/// The lathe and its screen where the program has ended for the bar to be pulled out.
fn at_the_bar_stop(name: &str) -> (Lathe, Harness<'static, IntuiGui>) {
    let dir = std::env::temp_dir().join(format!("intuigui-bar-stop-{name}"));
    let posted = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/programs/steps/collar_shaft_bar_stop.ngc.expected");
    std::fs::create_dir_all(&dir)
        .and_then(|()| std::fs::copy(posted, dir.join("bar.ngc")))
        .unwrap_or_else(|e| panic!("{e}"));
    let lathe = Lathe::new();
    lathe.send(&READY);
    // the part stands 68 mm out of the jaws at Z -100
    lathe.send(&[Command::ManualDataInput("G10 L2 P1 X0 Z-32".into())]);
    let mut h = screen(&lathe);
    h.state_mut().machine.set_program_dir(dir);
    press(&mut h, "Program");
    press(&mut h, "bar.ngc");
    press(&mut h, HELD);
    press(&mut h, RUN);
    lathe.get().advance(Duration::from_secs(1));
    h.step();
    h.step();
    h.get_by_label_contains("Station 5 must hold T9 Bar stop.");
    press(&mut h, "Continue");
    for _ in 0..60 {
        lathe.get().advance(Duration::from_millis(500));
        h.step();
    }
    assert_eq!(lathe.now().tool, Some(9));
    h.get_by_label("Unlock the lid and open it to pull the bar out.");
    (lathe, h)
}
