//! Manual machining with the hand wheel on the mock Intui lathe: the page as a readout, what it
//! says when the wheel is held, and what is blocked meanwhile.
//!
//! Reference: `linuxcnc-lathe-sim`, README, "Manual machining with the hand wheel of the Intui
//! lathe", which the mock follows in part; X reads as a diameter (LinuxCNC, "Lathe User
//! Information", G7). The words on the screen are our own: regression only.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes the pictures of the pull request.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::by_hand::hold_words;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_controller::Controller;
use intuigui_protocol::{
    Axis, BarState, Capabilities, Command, CommandError, Event, IoValue, MachineStatus,
    OperatingMode, SpindleDirection, ToolEntry, WheelHold,
};

/// The lathe, with a hand on its wheel and lid beside the screen.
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
            IntuiGui::new(Box::new(lathe.clone())),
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
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/issues/by-hand");
    std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
    img.save(dir.join(format!("{name}.png")))
        .unwrap_or_else(|e| panic!("save: {e}"));
}

fn enter(h: &mut Harness<'static, IntuiGui>, label: &str, value: &str) {
    h.get_by_label(label).focus();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.step();
    h.get_by_label(label).type_text(value);
    h.step();
    h.key_press(egui::Key::Escape);
    h.step();
    h.step();
}

fn started() -> (Lathe, Harness<'static, IntuiGui>) {
    let lathe = Lathe::new();
    lathe.send(&READY);
    lathe.send(&[Command::ManualDataInput("G0 X40 Z-20".into())]);
    lathe.get().advance(Duration::from_secs(20));
    let mut h = screen(&lathe);
    press(&mut h, "Manual machining");
    assert!(lathe.now().by_hand());
    assert_eq!(lathe.now().mode, OperatingMode::Manual);
    (lathe, h)
}

fn turn(lathe: &Lathe, h: &mut Harness<'static, IntuiGui>, axis: Axis, clicks: i32) {
    lathe.get().pick_axis(Some(axis));
    lathe.get().turn_wheel(clicks);
    h.step();
    h.step();
}

#[test]
fn the_page_reads_out_and_zeroes_without_touching_the_work_offset() {
    let (lathe, mut h) = started();
    h.get_by_label("The switch beside the wheel is off. Turn it to X or Z.");
    turn(&lathe, &mut h, Axis::Z, 5);
    h.get_by_label("Enter the bar first.");
    assert_eq!(lathe.now().wheel.map(|w| w.bar), Some(BarState::Unknown));
    press(&mut h, "New bar, not turned yet");
    h.get_by_label("Bar: Ø30 × 50 mm");

    // a click of 0.1 on X changes the diameter by 0.1
    press(&mut h, "0.1");
    turn(&lathe, &mut h, Axis::X, 10);
    h.get_by_label("The wheel moves X.");
    h.get_by_label("41.000");
    let offsets = lathe.now().work_offset;
    press(&mut h, "Zero X");
    turn(&lathe, &mut h, Axis::X, -5);
    h.get_by_label("-0.500");
    enter(&mut h, "Z shall read", "12.5");
    press(&mut h, "Set Z");
    h.get_by_label("12.500");
    turn(&lathe, &mut h, Axis::Z, 3);
    h.get_by_label("12.800");
    assert_eq!(lathe.now().work_offset, offsets);
    press(&mut h, "Work zero");
    h.get_by_label("40.500");
    h.get_by_label("-19.700");
}

#[test]
fn it_says_why_the_wheel_is_held() {
    let (lathe, mut h) = started();
    press(&mut h, "New bar, not turned yet");
    press(&mut h, "0.1");
    turn(&lathe, &mut h, Axis::Z, -400); // beside the bar, whose front is at Z -50
    turn(&lathe, &mut h, Axis::X, -200);
    h.get_by_label("The spindle does not turn forward. Start it to cut.");
    shot(&mut h, "held-by-a-bar-at-rest");
    press(&mut h, "Forward");
    // the page puts the machine back into manual mode by itself
    lathe.get().advance(Duration::from_secs(1));
    h.step();
    std::thread::sleep(Duration::from_millis(600));
    h.step();
    h.step();
    assert_eq!(lathe.now().mode, OperatingMode::Manual);
    assert_eq!(
        lathe.now().spindles[0].direction,
        SpindleDirection::Clockwise
    );
    turn(&lathe, &mut h, Axis::X, -200);
    h.get_by_label("Too deep: at most 1.0 mm in one cut.");
    h.get_by_label("28.000");
    shot(&mut h, "too-deep");
}

#[test]
fn nothing_else_moves_the_tool_and_safe_mode_goes_off_only_when_asked_twice() {
    let (lathe, mut h) = started();
    press(&mut h, "Safe mode is on");
    h.run_steps(20); // the page scrolls to the question
    assert!(lathe.now().wheel.is_some_and(|w| w.safe));
    shot(&mut h, "asks-before-safe-mode-goes-off");
    press(&mut h, "Switch safe mode off");
    h.run_steps(20);
    assert!(lathe.now().wheel.is_some_and(|w| !w.safe));
    h.get_by_label("Safe mode is off: nothing stops the tool before the chuck.");
    press(&mut h, "Safe mode on");
    assert!(lathe.now().wheel.is_some_and(|w| w.safe));

    assert!(h.query_by_label("X+").is_none());
    press(&mut h, "Program");
    h.get_by_label("Machine").click();
    h.step();
    press(&mut h, "End manual machining");
    assert!(!lathe.now().by_hand());
    assert!(enabled(&h, "X+"));
}

#[test]
fn after_the_lid_was_open_it_asks_for_the_bar() {
    let (lathe, mut h) = started();
    press(&mut h, "New bar, not turned yet");
    press(&mut h, "Unlock lid");
    lathe.get().advance(Duration::from_secs(1));
    h.step();
    lathe.get().shut_lid();
    h.step();
    h.step();
    h.get_by_label("Bar: the lid was open. Is it still the same one?");
    press(&mut h, "Same bar as before");
    assert_eq!(lathe.now().wheel.map(|w| w.bar), Some(BarState::Known));
}

// No outside reference: every reason has a sentence of its own.
#[test]
fn every_reason_has_its_own_words() {
    let all = [
        WheelHold::NotReady,
        WheelHold::NoBar,
        WheelHold::ToolUnknown,
        WheelHold::EndOfTravel,
        WheelHold::Chuck,
        WheelHold::Tailstock,
        WheelHold::NeighbourTool,
        WheelHold::SpindleStopped,
        WheelHold::TooDeep(1.0),
        WheelHold::TooFast(890.0),
        WheelHold::Holder,
        WheelHold::CannotCut,
        WheelHold::BarTooLong(80.0),
        WheelHold::Overload(110.0),
        WheelHold::FeedLimited(0.15),
        WheelHold::Centre,
        WheelHold::TooHeavy,
    ];
    let words: std::collections::HashSet<String> = all.into_iter().map(hold_words).collect();
    assert_eq!(words.len(), all.len());
}
