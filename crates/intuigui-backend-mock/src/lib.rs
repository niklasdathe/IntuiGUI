//! A lightweight stand-in controller in Rust, for fast UI tests and demos without LinuxCNC
//! (roadmap phase 1.5). It is a test double, not a machine simulator: the machine
//! simulation is `linuxcnc-lathe-sim` (real LinuxCNC on virtual lathes), which stays the
//! reference.
//!
//! It implements [`intuigui_controller::Controller`] and is held to the same conformance
//! suite as the LinuxCNC backend, against expected states recorded from LinuxCNC on the
//! ModuLathe v2 (`intuigui-controller/tests/reference/conformance/`). It models what the
//! operator sees (machine state, modes, homing, soft limits, program run/hold/abort,
//! linear motion over time), not a motion planner: there is no acceleration and feed
//! moves run at [`MockConfig::feed_velocity`] unless the block gives `G94 F`.
//!
//! The G-code it reads is a small subset of ISO 6983-1: `G0`, `G1`, `G7`/`G8` (lathe
//! diameter/radius mode, as LinuxCNC documents them), `G20`/`G21`, `G94 F`, axis words for
//! the configured axes, `T`, `M6`, `G43`/`G49` and `G54` to `G59.3` (tools and work
//! offsets), `M2`/`M30`; other words are accepted and ignored, a `G10` block as a whole.
//! Conditions (`O… if`) that ask for the tool and the place are followed ([`flow`]).

#![forbid(unsafe_code)]

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

// `std::time::Instant` panics in the browser (wasm32-unknown-unknown); `web_time::Instant`
// is the same type on native targets and `performance.now()` in the browser.
use web_time::Instant;

mod flow;
mod wheel;

use intuigui_controller::Controller;
use intuigui_protocol::{
    Axis, AxisLimit, Capabilities, Command, CommandError, Event, HIGHEST_TOOL, HandWheel, IoValue,
    Lid, MachineState, MachineStatus, OperatingMode, ProgramState, SpindleDirection, SpindleStatus,
    ToolChanger, ToolEntry, TopSpeed, WORK_OFFSETS,
};

/// One configured axis.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisConfig {
    /// Axis letter.
    pub axis: Axis,
    /// Soft limits in machine coordinates, mm.
    pub min: f64,
    /// Upper soft limit, mm.
    pub max: f64,
    /// Home position, mm.
    pub home: f64,
    /// Highest velocity, mm/s.
    pub max_velocity: f64,
}

/// How long a request to open the lid lasts, as on the Intui lathe of `linuxcnc-lathe-sim`
/// (`[LID]WAIT_S`).
const LID_WAIT: Duration = Duration::from_secs(30);

/// The machine the stand-in pretends to be.
#[derive(Debug, Clone, PartialEq)]
pub struct MockConfig {
    /// The machine's name.
    pub name: String,
    /// Axes in ISO 841 order.
    pub axes: Vec<AxisConfig>,
    /// Velocity of feed moves without `G94 F`, mm/s.
    pub feed_velocity: f64,
    /// How long homing takes.
    pub homing_time: Duration,
    /// The tool table.
    pub tools: Vec<ToolEntry>,
    /// Standing warnings to report (`Controller::warnings`).
    pub warnings: Vec<String>,
    /// Top speed of the spindle.
    pub top_speed: Option<TopSpeed>,
    /// Load on the spindle motor while the spindle turns, percent; `None` for a lathe that
    /// does not know it. A fixed number: the stand-in cuts nothing.
    pub spindle_load: Option<f64>,
    /// Whether it has a lid that it watches and holds shut.
    pub lid: bool,
    /// Whether it has a hand wheel with an axis switch and a safe mode.
    pub wheel: bool,
    /// Whether the screen can end this controller, as it can end LinuxCNC. A demo has
    /// nothing to end.
    pub shut_down: bool,
}

impl MockConfig {
    /// The ModuLathe v2 of `linuxcnc-lathe-sim` (`configs/modulathe_v2/machine.inc` at the
    /// pinned commit: X −5…67, Z −120…280, home 0, 50 mm/s, spindle up to 2000 rpm).
    pub fn modulathe_v2() -> MockConfig {
        let axis = |axis, min, max| AxisConfig {
            axis,
            min,
            max,
            home: 0.0,
            max_velocity: 50.0,
        };
        MockConfig {
            name: "ModuLathe v2".into(),
            axes: vec![axis(Axis::X, -5.0, 67.0), axis(Axis::Z, -120.0, 280.0)],
            feed_velocity: 5.0,
            homing_time: Duration::from_millis(300),
            tools: modulathe_v2_tools(),
            warnings: Vec::new(),
            top_speed: Some(TopSpeed {
                forward: 2000.0,
                reverse: 2000.0,
            }),
            spindle_load: None,
            lid: false,
            wheel: false,
            shut_down: false,
        }
    }

    /// The Intui lathe of `linuxcnc-lathe-sim` (`configs/intui_lathe/machine.inc` at
    /// 2e92aeb: X −35…65, Z −97.5…160.5, home 0, 10 m/min, spindle up to 3500 rpm), which
    /// knows the load on its spindle motor. Its tools are those of the ModuLathe.
    pub fn intui_lathe() -> MockConfig {
        let axis = |axis, min, max| AxisConfig {
            axis,
            min,
            max,
            home: 0.0,
            max_velocity: 10_000.0 / 60.0,
        };
        MockConfig {
            name: "Intui lathe (1.5 kW servo spindle)".into(),
            axes: vec![axis(Axis::X, -35.0, 65.0), axis(Axis::Z, -97.5, 160.5)],
            top_speed: Some(TopSpeed {
                forward: 3500.0,
                reverse: 3500.0,
            }),
            spindle_load: Some(0.0),
            lid: true,
            wheel: true,
            ..MockConfig::modulathe_v2()
        }
    }
}

/// The ModuLathe v2's tool table in `linuxcnc-lathe-sim` (`configs/modulathe_v2/tool.tbl`
/// at 72d7692, IntuiCAM's Paulimot 12 mm set): `D` is the nose diameter, `Q` the
/// orientation; no offsets.
fn modulathe_v2_tools() -> Vec<ToolEntry> {
    [
        (1, 0.8, 2, "SCLCR1212-06 right, turning, facing, chamfering"),
        (2, 0.8, 2, "SDJCR1212-07 right, turning"),
        (3, 0.8, 2, "SDNCN1212-07 neutral, turning"),
        (4, 0.8, 2, "SSSCR1215H09 right, facing and chamfering"),
        (5, 0.8, 1, "SCLCL1212-06 left, turning"),
        (6, 0.8, 3, "SWUCR1012J06 right, boring"),
        (7, 0.2, 2, "QA1212R-03 parting and grooving, CK3"),
        (8, 0.1, 2, "LW1212R-04 external metric threads, JCL15-120E"),
        (9, 0.1, 3, "LN12R-04 internal metric threads, JCL15-120E"),
        (10, 0.0, 0, "DIN 1897 stub drill D5 <MK2 chuck>"),
        (11, 0.0, 0, "DIN 1897 stub drill D8.5 <MK2 chuck>"),
        (12, 0.0, 0, "DIN 1897 stub drill D10 <MK2 chuck>"),
        (13, 0.0, 0, "DIN 1897 stub drill D12 <MK2 chuck>"),
        (14, 0.0, 0, "DIN 1897 stub drill D13 <ER20 toolpost>"),
        (15, 0.0, 0, "ATORN stub drill D18 <ER32 axial, D25 shank>"),
        (
            16,
            0.0,
            0,
            "DIN 1897 stub drill D16 <ER32 axial, D25 shank>",
        ),
    ]
    .into_iter()
    .map(|(number, d, q, comment)| ToolEntry {
        number,
        pocket: Some(number),
        x_offset: 0.0,
        z_offset: 0.0,
        x_wear: 0.0,
        z_wear: 0.0,
        nose_radius: d / 2.0,
        orientation: Some(q),
        comment: comment.to_string(),
    })
    .collect()
}

/// Where simulated time comes from.
#[derive(Debug, Clone, Copy)]
enum Clock {
    Real(Instant),
    Manual(Duration),
}

/// A straight move to `target` at `velocity`.
#[derive(Debug, Clone, PartialEq)]
struct Move {
    target: Vec<f64>,
    velocity: f64,
    line: u32,
    /// Spindle and coolant words of the block, applied when the block starts.
    effects: Vec<Effect>,
}

/// A non-motion word of a block (ISO 6983-1 S and M functions).
#[derive(Debug, Clone, PartialEq)]
enum Effect {
    Speed(f64),
    Spindle(SpindleDirection),
    Flood(bool),
    Mist(bool),
    /// The tool in place (0: none).
    Tool(u32),
    /// `G43` (true) or `G49`.
    ToolOffset(bool),
    /// Active work offset, counted from 0.
    WorkOffset(usize),
    Inch(bool),
    /// Program stop (M0): held until resumed.
    Hold,
    /// The program stops itself with this message (`(ABORT, …)`).
    Fail(String),
}

impl Effect {
    /// Changes which offsets or units hold, nothing the operator sees moving or turning.
    fn is_setup(&self) -> bool {
        matches!(
            self,
            Effect::Tool(_) | Effect::ToolOffset(_) | Effect::WorkOffset(_) | Effect::Inch(_)
        )
    }
}

/// The stand-in lathe.
#[derive(Debug)]
pub struct MockLathe {
    cfg: MockConfig,
    caps: Capabilities,
    clock: Clock,
    last: Duration,
    state: MachineState,
    mode: OperatingMode,
    program_state: ProgramState,
    homed: bool,
    homing_left: Option<Duration>,
    position: Vec<f64>,
    queue: Vec<Move>,
    /// Continuous jog: axis index and signed velocity, mm/s.
    jog: Option<(usize, f64)>,
    spindle_speed: f64,
    velocity: f64,
    diameter_mode: bool,
    inch: bool,
    /// Tool in place, 0 for none.
    tool: u32,
    /// `G43` is active.
    tool_offset_on: bool,
    /// The tool offset in use, one value per axis; a table change shows here only after
    /// the next `G43`, as on LinuxCNC.
    tool_offset: Vec<f64>,
    /// Work offsets `G54` … `G59.3`, one value per axis each.
    work_offsets: Vec<Vec<f64>>,
    /// Active work offset, counted from 0.
    work: usize,
    feed_override: f64,
    spindle: SpindleStatus,
    flood: bool,
    mist: bool,
    lid: Option<Lid>,
    wheel: Option<HandWheel>,
    /// The request to open the lid lapses then.
    unlock_until: Duration,
    /// Path and text of the loaded program; read again at each start, with the offsets
    /// that hold then.
    program: Option<(String, String)>,
    program_line: u32,
    /// Single block: hold after the move in progress ends.
    stepping: bool,
    /// Single block mode: the task stays paused between and during steps, as
    /// `linuxcnc.stat.paused` reads on LinuxCNC (issue #39).
    single_block: bool,
    /// Started by a step: the first further step only reads ahead to the first motion
    /// line (LinuxCNC moves nothing on it, observed).
    read_ahead_done: bool,
    events: Vec<Event>,
    /// Programs held in memory, by path, opened before the file system is asked (the
    /// browser demo has no file system).
    files: Programs,
    /// The screen ended this controller.
    ended: bool,
}

/// Programs held in memory, by path. A clone is a handle to the same programs, so a page
/// without a file system can give the controller a program it made (the browser demo).
#[derive(Debug, Clone, Default)]
pub struct Programs(Arc<Mutex<Vec<(String, String)>>>);

impl Programs {
    /// Holds `text` under `path`, in place of an earlier program there.
    pub fn add(&self, path: impl Into<String>, text: impl Into<String>) {
        let path = path.into();
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.retain(|(p, _)| *p != path);
        held.push((path, text.into()));
    }

    fn get(&self, path: &str) -> Option<String> {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.iter().find(|(p, _)| p == path).map(|(_, t)| t.clone())
    }
}

impl MockLathe {
    /// A lathe that follows the wall clock.
    pub fn new(cfg: MockConfig) -> MockLathe {
        MockLathe::with_clock(cfg, Clock::Real(Instant::now()))
    }

    /// A lathe whose time only moves with [`MockLathe::advance`], for deterministic tests.
    pub fn with_manual_clock(cfg: MockConfig) -> MockLathe {
        MockLathe::with_clock(cfg, Clock::Manual(Duration::ZERO))
    }

    fn with_clock(cfg: MockConfig, clock: Clock) -> MockLathe {
        let caps = Capabilities {
            controller: format!("intuigui-backend-mock {}", env!("CARGO_PKG_VERSION")),
            machine: Some(cfg.name.clone()),
            axes: cfg.axes.iter().map(|a| a.axis).collect(),
            limits: cfg
                .axes
                .iter()
                .map(|a| AxisLimit {
                    axis: a.axis,
                    min: a.min,
                    max: a.max,
                })
                .collect(),
            spindles: 1,
            top_speed: cfg.top_speed,
            rapid_override: false,
            probe: false,
            tool_changer: ToolChanger::Manual,
            run_from_line: false,
            shut_down: cfg.shut_down,
        };
        MockLathe {
            lid: cfg.lid.then_some(Lid::Locked),
            wheel: cfg.wheel.then(wheel::at_start),
            unlock_until: Duration::ZERO,
            position: vec![0.0; cfg.axes.len()],
            inch: false,
            tool: 0,
            tool_offset_on: false,
            tool_offset: vec![0.0; cfg.axes.len()],
            work_offsets: vec![vec![0.0; cfg.axes.len()]; WORK_OFFSETS.len()],
            work: 0,
            cfg,
            caps,
            clock,
            last: Duration::ZERO,
            state: MachineState::EmergencyStop,
            mode: OperatingMode::Manual,
            program_state: ProgramState::Idle,
            homed: false,
            homing_left: None,
            queue: Vec::new(),
            jog: None,
            spindle_speed: 0.0,
            velocity: 0.0,
            // The sims start in diameter mode (`RS274NGC_STARTUP_CODE` has G7,
            // linuxcnc-lathe-sim #25), so a typed X is a diameter.
            diameter_mode: true,
            feed_override: 100.0,
            spindle: SpindleStatus {
                direction: SpindleDirection::Stopped,
                commanded_rpm: Some(0.0),
                actual_rpm: Some(0.0),
                revolutions: Some(0.0),
                override_percent: 100.0,
                load_percent: None,
            },
            flood: false,
            mist: false,
            program: None,
            program_line: 0,
            stepping: false,
            single_block: false,
            read_ahead_done: false,
            events: Vec::new(),
            files: Programs::default(),
            ended: false,
        }
    }

    /// Hold a program in memory under `path`: `OpenProgram(path)` then reads `text`
    /// instead of the file system (for the browser demo, which has none).
    pub fn add_program(&mut self, path: impl Into<String>, text: impl Into<String>) {
        self.files.add(path, text);
    }

    /// The programs held in memory, to add to them later.
    pub fn programs(&self) -> Programs {
        self.files.clone()
    }

    /// Move simulated time on (manual clock only; ignored for the wall clock).
    pub fn advance(&mut self, dt: Duration) {
        if let Clock::Manual(t) = &mut self.clock {
            *t += dt;
        }
        self.step();
    }

    fn now(&self) -> Duration {
        match self.clock {
            Clock::Real(t0) => t0.elapsed(),
            Clock::Manual(t) => t,
        }
    }

    // Integrate within each program block, including remaining wall time after
    // motion stops. The virtual encoder follows the mock's instantaneous RPM.
    fn turn_spindle(&mut self, seconds: f64) {
        let sign = match self.spindle.direction {
            SpindleDirection::Stopped => return,
            SpindleDirection::Clockwise => 1.0,
            SpindleDirection::CounterClockwise => -1.0,
        };
        if let Some(revs) = &mut self.spindle.revolutions {
            *revs += sign * seconds * self.spindle_speed * self.spindle.override_percent / 6000.0;
        }
    }

    /// Bring the machine up to the present time.
    fn step(&mut self) {
        let now = self.now();
        let mut dt = (now - self.last).as_secs_f64();
        self.last = now;
        self.watch_lid();
        if let Some(left) = self.homing_left {
            let rest = left.saturating_sub(Duration::from_secs_f64(dt));
            if rest.is_zero() {
                self.homing_left = None;
                self.homed = true;
                for (p, a) in self.position.iter_mut().zip(&self.cfg.axes) {
                    *p = a.home;
                }
            } else {
                self.homing_left = Some(rest);
            }
            self.turn_spindle(dt);
            return;
        }
        self.velocity = 0.0;
        if let Some((i, v)) = self.jog {
            let a = &self.cfg.axes[i];
            let mut p = self.position[i] + v * dt;
            if self.homed && (p < a.min || p > a.max) {
                // Like a controller, a jog stops at the soft limit.
                p = p.clamp(a.min, a.max);
                self.jog = None;
            }
            self.position[i] = p;
            self.velocity = v.abs();
            self.turn_spindle(dt);
            return;
        }
        if self.program_state == ProgramState::Paused && !self.stepping {
            self.turn_spindle(dt);
            return;
        }
        while dt > 0.0 {
            if let Some(head) = self.queue.first_mut() {
                let effects = std::mem::take(&mut head.effects);
                let hold = effects.contains(&Effect::Hold);
                for e in effects {
                    self.apply(e);
                }
                if hold {
                    // the stop is a block of its own, without motion
                    self.queue.remove(0);
                    self.stepping = false;
                    break;
                }
            }
            let Some(m) = self.queue.first().cloned() else {
                break;
            };
            let dist: f64 = m
                .target
                .iter()
                .zip(&self.position)
                .map(|(t, p)| (t - p).powi(2))
                .sum::<f64>()
                .sqrt();
            if dist > 1e-9 {
                self.program_line = m.line;
            }
            let v = m.velocity * self.feed_override / 100.0;
            if v <= 0.0 {
                break;
            }
            let need = if dist > 0.0 { dist / v } else { 0.0 };
            self.velocity = v;
            self.turn_spindle(need.min(dt));
            if need <= dt {
                self.position = m.target;
                self.queue.remove(0);
                dt -= need;
                if self.stepping {
                    self.stepping = false;
                    self.velocity = 0.0;
                    break;
                }
            } else {
                let f = dt * v / dist;
                for (p, t) in self.position.iter_mut().zip(&m.target) {
                    *p += (t - *p) * f;
                }
                dt = 0.0;
            }
        }
        self.turn_spindle(dt);
        let stepped_to_end = self.single_block && self.read_ahead_done && !self.stepping;
        if self.queue.is_empty() && (self.program_state == ProgramState::Running || stepped_to_end)
        {
            self.program_state = ProgramState::Idle;
            self.single_block = false;
            self.velocity = 0.0;
        }
    }

    fn apply(&mut self, e: Effect) {
        match e {
            // Held back at the top speed, as LinuxCNC does (`tests/top_speed.rs` of its
            // backend).
            Effect::Speed(s) => {
                self.spindle_speed = self.cfg.top_speed.map_or(s, |top| s.min(top.forward));
            }
            Effect::Spindle(d) => self.spindle.direction = d,
            Effect::Flood(on) => self.flood = on,
            Effect::Mist(on) => self.mist = on,
            Effect::Tool(n) => self.tool = n,
            Effect::ToolOffset(on) => {
                self.tool_offset_on = on;
                self.tool_offset = self.table_offset(if on { self.tool } else { 0 });
            }
            Effect::WorkOffset(i) => self.work = i,
            Effect::Inch(on) => self.inch = on,
            Effect::Hold => {
                if self.program_state == ProgramState::Running {
                    self.program_state = ProgramState::Paused;
                }
            }
            Effect::Fail(text) => {
                self.events.push(Event::Error(text));
                self.queue.clear();
                self.program_line = 0;
            }
        }
    }

    /// A tool's offsets from the table, one value per axis; zeros for no tool.
    fn table_offset(&self, tool: u32) -> Vec<f64> {
        let entry = self.cfg.tools.iter().find(|t| t.number == tool);
        self.cfg
            .axes
            .iter()
            .map(|a| match (entry, a.axis) {
                (Some(t), Axis::X) => t.x_offset,
                (Some(t), Axis::Z) => t.z_offset,
                _ => 0.0,
            })
            .collect()
    }

    fn axis_index(&self, axis: Axis) -> Result<usize, CommandError> {
        self.cfg
            .axes
            .iter()
            .position(|a| a.axis == axis)
            .ok_or(CommandError::Unsupported)
    }

    /// What setting up tools and offsets needs, as LinuxCNC's MDI does.
    fn require_setup(&self) -> Result<(), CommandError> {
        self.require_on()?;
        self.require_mode(OperatingMode::ManualDataInput)?;
        self.require_idle()?;
        if self.homed {
            Ok(())
        } else {
            Err(CommandError::NotAllowed("machine is not homed".into()))
        }
    }

    /// Whether the table holds the tool; if not, an error event like LinuxCNC's (observed).
    fn holds(&self, tool: u32) -> bool {
        self.cfg.tools.iter().any(|t| t.number == tool)
    }

    /// The tool table changes only on a machine that is on and idle.
    fn require_table_change(&self) -> Result<(), CommandError> {
        self.require_on()?;
        self.require_idle()
    }

    fn known_tool(&mut self, tool: u32) -> bool {
        let known = self.holds(tool);
        if !known {
            self.events.push(Event::Error(format!(
                "Requested tool {tool} not found in the tool table"
            )));
        }
        known
    }

    fn require_on(&self) -> Result<(), CommandError> {
        if self.state != MachineState::On {
            return Err(CommandError::NotAllowed("machine is not on".into()));
        }
        self.require_lid_shut()
    }

    /// Shut the lid, as the operator does by hand; its latch catches by itself.
    pub fn shut_lid(&mut self) {
        if self.lid.is_some() {
            self.lid = Some(Lid::Locked);
        }
    }

    /// Opens the latch once nothing turns or moves; it pushes the lid ajar.
    fn watch_lid(&mut self) {
        let still = self.spindle.direction == SpindleDirection::Stopped
            && self.jog.is_none()
            && self.homing_left.is_none()
            && self.program_state != ProgramState::Running
            && (self.queue.is_empty() || self.program_state == ProgramState::Paused);
        self.lid = match self.lid {
            Some(Lid::WaitsForStandstill) if self.now() >= self.unlock_until => Some(Lid::Locked),
            Some(Lid::WaitsForStandstill) if still => Some(Lid::Open),
            lid => lid,
        };
        if self.lid == Some(Lid::Open) {
            self.doubt_bar();
        }
    }

    fn require_lid_shut(&self) -> Result<(), CommandError> {
        match self.lid {
            None | Some(Lid::Locked | Lid::WaitsForStandstill) => Ok(()),
            _ => Err(CommandError::NotAllowed("the lid is open".into())),
        }
    }

    fn require_idle(&self) -> Result<(), CommandError> {
        if self.program_state == ProgramState::Idle
            && self.queue.is_empty()
            && self.jog.is_none()
            && self.homing_left.is_none()
        {
            Ok(())
        } else {
            Err(CommandError::NotAllowed(
                "a program or move is running".into(),
            ))
        }
    }

    fn require_mode(&self, mode: OperatingMode) -> Result<(), CommandError> {
        if self.mode == mode {
            Ok(())
        } else {
            Err(CommandError::NotAllowed(format!("needs {mode:?} mode")))
        }
    }

    /// Stop everything, as an E-stop or drives-off does.
    fn halt(&mut self) {
        self.queue.clear();
        self.jog = None;
        self.homing_left = None;
        self.program_state = ProgramState::Idle;
        self.velocity = 0.0;
        self.spindle.direction = SpindleDirection::Stopped;
    }

    /// Check a move against the soft limits; report like a controller does.
    fn within_limits(&mut self, target: &[f64]) -> bool {
        for (t, a) in target.iter().zip(&self.cfg.axes) {
            if *t < a.min || *t > a.max {
                self.events.push(Event::Error(format!(
                    "move on line exceeds {} {} limit",
                    a.axis.letter(),
                    if *t < a.min { "negative" } else { "positive" }
                )));
                return false;
            }
        }
        true
    }

    /// Turn program text into moves, starting from the present position and modes.
    fn interpret(&mut self, text: &str) -> Result<Vec<Move>, String> {
        let mut pos = self.position.clone();
        let mut rapid = true;
        let mut feed = self.cfg.feed_velocity;
        let mut per_minute = false;
        let mut inch = self.inch;
        let (mut tool, mut selected) = (self.tool, self.tool);
        let mut work = self.work_offsets[self.work].clone();
        let mut tool_offset = self.tool_offset.clone();
        // Constant surface speed (G96): m/min and the highest speed (D), rpm.
        let mut surface: Option<(f64, f64)> = None;
        let rapid_v = self
            .cfg
            .axes
            .iter()
            .map(|a| a.max_velocity)
            .fold(f64::INFINITY, f64::min);
        let mut moves = Vec::new();
        // Tool, offset and unit words of blocks without motion: they take effect with the
        // next move, so that single block does not stop for them.
        let mut waiting: Vec<Effect> = Vec::new();
        // a program asks where the machine stands before it moves
        let place = |a: Axis| {
            let i = self.cfg.axes.iter().position(|c| c.axis == a);
            i.map_or(0.0, |i| pos[i] - work[i] - tool_offset[i])
        };
        let taken = flow::taken(
            text,
            &flow::Stands {
                tool,
                x: place(Axis::X),
                z: place(Axis::Z),
            },
        )?;
        for (n, raw) in taken.text.lines().enumerate() {
            let line = strip_comments(raw).to_ascii_uppercase();
            // the first and last line of a file may be a percent sign (ISO 6983-1)
            if line.trim() == "%" {
                continue;
            }
            let mut words = Vec::new();
            let mut chars = line.chars().filter(|c| !c.is_whitespace()).peekable();
            while let Some(letter) = chars.next() {
                let mut num = String::new();
                while let Some(c) = chars.peek() {
                    if c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+' {
                        num.push(*c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                let value: f64 = num
                    .parse()
                    .map_err(|_| format!("line {}: bad number after {letter}", n + 1))?;
                words.push((letter, value));
            }
            let mut target = pos.clone();
            let mut has_axis = false;
            let mut end = false;
            let mut effects = std::mem::take(&mut waiting);
            // Codes in tenths, so G7 is 70 and a G-code like G33.1 stays distinct.
            let tenths = |value: f64| (value * 10.0).round() as i64;
            let has = |l: char, code: i64| {
                words
                    .iter()
                    .any(|(letter, v)| *letter == l && tenths(*v) == code)
            };
            // Tool, then its offset, then the work offset, whatever their order in the block
            // (ISO 6983-1; LinuxCNC G-code overview, "Order of Execution").
            if let Some((_, t)) = words.iter().find(|(l, v)| *l == 'T' && *v >= 0.0) {
                selected = *t as u32;
            }
            if has('M', 60) && selected != tool {
                if selected != 0 && !self.known_tool(selected) {
                    return Err(format!("line {}: no tool {selected}", n + 1));
                }
                tool = selected;
                effects.push(Effect::Tool(tool));
            }
            if has('G', 430) {
                tool_offset = self.table_offset(tool);
                effects.push(Effect::ToolOffset(true));
            } else if has('G', 490) {
                tool_offset = self.table_offset(0);
                effects.push(Effect::ToolOffset(false));
            }
            let chosen = WORK_OFFSETS
                .iter()
                .position(|w| w[1..].parse().is_ok_and(|v: f64| has('G', tenths(v))));
            if let Some(i) = chosen {
                work = self.work_offsets[i].clone();
                effects.push(Effect::WorkOffset(i));
            }
            if has('G', 200) || has('G', 210) {
                inch = has('G', 200);
                effects.push(Effect::Inch(inch));
            }
            let sets_data = has('G', 100);
            let unit = if inch { 25.4 } else { 1.0 };
            // G53: this block is in machine coordinates (LinuxCNC G-code reference)
            let machine = has('G', 530);
            let mut hold = false;
            let word = |w: char| words.iter().find(|(l, _)| *l == w).map(|(_, v)| *v);
            if words.contains(&('G', 97.0)) {
                surface = None;
            } else if words.contains(&('G', 96.0)) {
                surface = Some((0.0, word('D').unwrap_or(f64::INFINITY)));
            }
            for (letter, value) in &words {
                let code = tenths(*value);
                match (letter, code) {
                    ('G', 0) => rapid = true,
                    // an arc is cut short along its chord
                    ('G', 10 | 20 | 30) => rapid = false,
                    // a thread at the feed, not in step with the spindle
                    ('G', 330) => rapid = false,
                    ('G', 70) => self.diameter_mode = true,
                    ('G', 80) => self.diameter_mode = false,
                    ('G', 940) => per_minute = true,
                    ('G', 950) => per_minute = false,
                    ('M', 0) => hold = true,
                    ('M', 20) | ('M', 300) => end = true,
                    ('M', 30) => effects.push(Effect::Spindle(SpindleDirection::Clockwise)),
                    ('M', 40) => effects.push(Effect::Spindle(SpindleDirection::CounterClockwise)),
                    ('M', 50) => effects.push(Effect::Spindle(SpindleDirection::Stopped)),
                    ('M', 70) => effects.push(Effect::Mist(true)),
                    ('M', 80) => effects.push(Effect::Flood(true)),
                    ('M', 90) => {
                        effects.push(Effect::Mist(false));
                        effects.push(Effect::Flood(false));
                    }
                    ('S', _) if *value >= 0.0 && surface.is_some() => {
                        surface = surface.map(|(_, most)| (*value, most));
                    }
                    ('S', _) if *value >= 0.0 => effects.push(Effect::Speed(*value)),
                    ('F', _) if per_minute && *value > 0.0 => feed = value * unit / 60.0,
                    _ => {}
                }
                if let Some(i) = Axis::from_letter(*letter)
                    .filter(|_| !sets_data)
                    .and_then(|a| self.cfg.axes.iter().position(|c| c.axis == a))
                {
                    let v = if *letter == 'X' && self.diameter_mode {
                        value / 2.0
                    } else {
                        *value
                    };
                    let offset = work[i] + tool_offset[i];
                    target[i] = v * unit + if machine { 0.0 } else { offset };
                    has_axis = true;
                }
            }
            let x = self.cfg.axes.iter().position(|a| a.axis == Axis::X);
            if let (Some((speed, most)), Some(x)) = (surface, x)
                && (has_axis || word('S').is_some())
            {
                // at the tool's tip, so without the offsets
                let radius = target[x] - work[x] - tool_offset[x];
                let around = 2.0 * std::f64::consts::PI * radius.abs();
                let rpm = (speed * 1000.0 / around).min(most);
                if rpm.is_finite() {
                    effects.push(Effect::Speed(rpm));
                }
            }
            if has_axis {
                if !self.within_limits(&target) {
                    return Err(format!("line {}: outside the soft limits", n + 1));
                }
                moves.push(Move {
                    target: target.clone(),
                    velocity: if rapid { rapid_v } else { feed },
                    line: n as u32 + 1,
                    effects,
                });
                pos = target;
            } else if effects.iter().all(Effect::is_setup) {
                waiting = effects;
            } else {
                moves.push(Move {
                    target: pos.clone(),
                    velocity: rapid_v,
                    line: n as u32 + 1,
                    effects,
                });
            }
            if hold {
                moves.push(Move {
                    target: pos.clone(),
                    velocity: rapid_v,
                    line: n as u32 + 1,
                    effects: vec![Effect::Hold],
                });
            }
            if end {
                break;
            }
        }
        waiting.extend(taken.abort.map(Effect::Fail));
        if !waiting.is_empty() {
            moves.push(Move {
                target: pos,
                velocity: rapid_v,
                line: 0,
                effects: waiting,
            });
        }
        Ok(moves)
    }

    fn snapshot(&self) -> MachineStatus {
        let axes = &self.caps.axes;
        let vals = |v: &[f64]| axes.iter().copied().zip(v.iter().copied()).collect();
        MachineStatus {
            state: self.state,
            mode: self.mode,
            program_state: self.program_state,
            homed: axes.iter().map(|a| (*a, self.homed)).collect(),
            machine_position: vals(&self.position),
            work_position: axes
                .iter()
                .enumerate()
                .map(|(i, a)| {
                    let offset = self.work_offsets[self.work][i] + self.tool_offset[i];
                    (*a, self.position[i] - offset)
                })
                .collect(),
            work_offset: vals(&self.work_offsets[self.work]),
            velocity: Some(self.velocity),
            feed_override_percent: self.feed_override,
            rapid_override_percent: None,
            spindles: vec![{
                let mut sp = self.spindle.clone();
                let turning = sp.direction != SpindleDirection::Stopped;
                sp.commanded_rpm = Some(if turning { self.spindle_speed } else { 0.0 });
                sp.actual_rpm = Some(if turning {
                    self.spindle_speed * sp.override_percent / 100.0
                } else {
                    0.0
                });
                sp.load_percent = self.cfg.spindle_load.map(|l| if turning { l } else { 0.0 });
                sp
            }],
            flood: self.flood,
            mist: self.mist,
            lid: self.lid,
            wheel: self.wheel.clone(),
            tool: (self.tool != 0).then_some(self.tool),
            program: self.program.as_ref().map(|(p, _)| p.clone()),
            program_line: self.program_line,
            active_codes: [
                "G18",
                if self.inch { "G20" } else { "G21" },
                "G90",
                "G94",
                if self.diameter_mode { "G7" } else { "G8" },
                WORK_OFFSETS[self.work],
                if self.tool_offset_on { "G43" } else { "G49" },
            ]
            .map(str::to_string)
            .to_vec(),
        }
    }
}

fn strip_comments(line: &str) -> String {
    let line = line.split(';').next().unwrap_or("");
    let mut out = String::new();
    let mut depth = 0;
    for c in line.chars() {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

impl Controller for MockLathe {
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    fn status(&mut self) -> Result<MachineStatus, CommandError> {
        if self.ended {
            return Err(CommandError::Disconnected(
                "the controller has ended".into(),
            ));
        }
        self.step();
        Ok(self.snapshot())
    }

    fn warnings(&mut self) -> Vec<String> {
        self.cfg.warnings.clone()
    }

    fn command(&mut self, cmd: &Command) -> Result<(), CommandError> {
        self.step();
        match cmd {
            Command::EmergencyStop => {
                self.halt();
                self.state = MachineState::EmergencyStop;
            }
            Command::ResetEmergencyStop => {
                if self.state == MachineState::EmergencyStop {
                    self.state = MachineState::Off;
                }
            }
            Command::PowerOn => {
                if self.state == MachineState::EmergencyStop {
                    return Err(CommandError::NotAllowed("emergency stop is active".into()));
                }
                self.require_lid_shut()?;
                self.state = MachineState::On;
            }
            Command::PowerOff => {
                self.halt();
                if self.state == MachineState::On {
                    self.state = MachineState::Off;
                }
            }
            Command::SetMode(m) => {
                self.require_idle()?;
                self.mode = *m;
            }
            Command::HomeAll | Command::Home(_) => {
                self.require_on()?;
                self.require_mode(OperatingMode::Manual)?;
                self.require_idle()?;
                self.homing_left = Some(self.cfg.homing_time);
            }
            Command::SetWheel(setting) => self.set_wheel(setting)?,
            Command::JogIncrement {
                axis,
                velocity,
                distance,
            } => {
                self.require_no_wheel()?;
                self.require_on()?;
                self.require_mode(OperatingMode::Manual)?;
                let i = self
                    .cfg
                    .axes
                    .iter()
                    .position(|a| a.axis == *axis)
                    .ok_or(CommandError::Unsupported)?;
                let mut target = self.position.clone();
                target[i] += distance;
                if self.homed && !self.within_limits(&target) {
                    return Ok(());
                }
                self.queue.push(Move {
                    target,
                    velocity: velocity.abs(),
                    line: 0,
                    effects: Vec::new(),
                });
            }
            Command::JogContinuous { axis, velocity } => {
                self.require_no_wheel()?;
                self.require_on()?;
                self.require_mode(OperatingMode::Manual)?;
                self.require_idle()?;
                let i = self
                    .cfg
                    .axes
                    .iter()
                    .position(|a| a.axis == *axis)
                    .ok_or(CommandError::Unsupported)?;
                let max = self.cfg.axes[i].max_velocity;
                self.jog = Some((i, velocity.clamp(-max, max)));
            }
            Command::JogStop(_) => {
                self.jog = None;
                if self.program_state == ProgramState::Idle {
                    self.queue.clear();
                }
            }
            Command::ManualDataInput(block) => {
                self.require_on()?;
                self.require_mode(OperatingMode::ManualDataInput)?;
                self.require_idle()?;
                if !self.homed {
                    return Err(CommandError::NotAllowed("machine is not homed".into()));
                }
                // Like LinuxCNC, a block the interpreter rejects is reported as an error
                // event; the command itself was delivered.
                if let Ok(moves) = self.interpret(block) {
                    self.queue.extend(moves);
                }
            }
            Command::OpenProgram(path) => {
                self.require_idle()?;
                self.require_mode(OperatingMode::Automatic)?;
                let text = match self.files.get(path) {
                    Some(t) => t,
                    None => std::fs::read_to_string(path)
                        .map_err(|e| CommandError::Refused(format!("{path}: {e}")))?,
                };
                let keep = (self.diameter_mode, self.position.clone());
                let moves = self.interpret(&text);
                self.diameter_mode = keep.0;
                moves.map_err(CommandError::Refused)?;
                self.program = Some((path.clone(), text));
            }
            Command::Run { from_line } => {
                self.single_block = false;
                self.stepping = false;
                self.require_on()?;
                self.require_mode(OperatingMode::Automatic)?;
                self.require_idle()?;
                if from_line.is_some() {
                    return Err(CommandError::Unsupported);
                }
                if !self.homed {
                    return Err(CommandError::NotAllowed("machine is not homed".into()));
                }
                let Some((_, text)) = self.program.clone() else {
                    return Err(CommandError::NotAllowed("no program loaded".into()));
                };
                let keep = self.diameter_mode;
                let moves = self.interpret(&text);
                self.diameter_mode = keep;
                self.queue = moves.map_err(CommandError::Refused)?;
                self.program_state = ProgramState::Running;
                // as LinuxCNC's `motion_line` until the first move (observed, issue #43)
                self.program_line = 0;
            }
            Command::Pause => {
                if self.program_state != ProgramState::Running {
                    return Err(CommandError::NotAllowed("nothing is running".into()));
                }
                self.program_state = ProgramState::Paused;
            }
            Command::Resume => {
                self.require_lid_shut()?;
                if self.program_state == ProgramState::Paused {
                    self.program_state = ProgramState::Running;
                    self.single_block = false;
                    self.stepping = false;
                }
            }
            Command::Step if self.require_lid_shut().is_err() => self.require_lid_shut()?,
            Command::Step => match self.program_state {
                // From idle, LinuxCNC starts the program held before its first line
                // (observed on the sim: paused, motion line 0).
                ProgramState::Idle => {
                    self.command(&Command::Run { from_line: None })?;
                    self.program_state = ProgramState::Paused;
                    self.program_line = 0;
                    self.single_block = true;
                    self.read_ahead_done = false;
                }
                // The step after that reads ahead to the first motion line and moves
                // nothing (observed).
                ProgramState::Paused if self.single_block && !self.read_ahead_done => {
                    self.read_ahead_done = true;
                }
                // Otherwise one move, then held; the task reads paused throughout.
                ProgramState::Paused | ProgramState::Running => {
                    self.single_block = true;
                    self.read_ahead_done = true;
                    self.stepping = true;
                    self.program_state = ProgramState::Paused;
                }
            },
            Command::Abort => {
                self.single_block = false;
                self.stepping = false;
                self.queue.clear();
                self.program_state = ProgramState::Idle;
                // as LinuxCNC's `motion_line` after an abort (observed, issue #40)
                self.program_line = 0;
                self.velocity = 0.0;
            }
            Command::SetFeedOverride(p) => self.feed_override = p.max(0.0),
            Command::SetRapidOverride(_) => return Err(CommandError::Unsupported),
            Command::SetSpindleOverride {
                spindle: 0,
                percent,
            } => {
                self.spindle.override_percent = percent.max(0.0);
            }
            Command::Spindle {
                spindle: 0,
                direction,
            } => {
                self.require_on()?;
                self.spindle.direction = *direction;
            }
            Command::SetSpindleOverride { .. } | Command::Spindle { .. } => {
                return Err(CommandError::Unsupported);
            }
            Command::Flood(on) => self.flood = *on,
            Command::Mist(on) => self.mist = *on,
            Command::UnlockLid => {
                if self.lid.is_none() {
                    return Err(CommandError::Unsupported);
                }
                if self.program_state == ProgramState::Running {
                    return Err(CommandError::NotAllowed("a program is running".into()));
                }
                if self.lid == Some(Lid::Locked) {
                    self.lid = Some(Lid::WaitsForStandstill);
                    self.unlock_until = self.now() + LID_WAIT;
                }
                self.watch_lid();
            }
            Command::ToolInPlace(n) => {
                self.require_setup()?;
                if *n == 0 || self.known_tool(*n) {
                    self.apply(Effect::Tool(*n));
                    self.apply(Effect::ToolOffset(true));
                }
            }
            Command::SetTool(v) => {
                self.require_setup()?;
                if !self.known_tool(v.number) {
                    return Ok(());
                }
                for t in self.cfg.tools.iter_mut().filter(|t| t.number == v.number) {
                    t.x_offset = v.x_offset;
                    t.z_offset = v.z_offset;
                    t.x_wear = v.x_wear;
                    t.z_wear = v.z_wear;
                    t.nose_radius = v.nose_radius;
                    t.orientation = Some(v.orientation);
                }
                if self.tool == v.number {
                    self.apply(Effect::ToolOffset(true));
                }
            }
            Command::TouchOffTool { axis, position } => {
                self.require_setup()?;
                let i = self.axis_index(*axis)?;
                if self.tool == 0 {
                    return Err(CommandError::NotAllowed("no tool is in place".into()));
                }
                let offset = self.position[i] - self.work_offsets[self.work][i] - position;
                for t in self.cfg.tools.iter_mut().filter(|t| t.number == self.tool) {
                    match axis {
                        Axis::X => (t.x_offset, t.x_wear) = (offset, 0.0),
                        Axis::Z => (t.z_offset, t.z_wear) = (offset, 0.0),
                        _ => return Err(CommandError::Unsupported),
                    }
                }
                self.apply(Effect::ToolOffset(true));
            }
            Command::SelectWorkOffset(n) => {
                self.require_setup()?;
                let i = usize::from(*n)
                    .checked_sub(1)
                    .filter(|i| *i < WORK_OFFSETS.len())
                    .ok_or(CommandError::Unsupported)?;
                self.apply(Effect::WorkOffset(i));
            }
            Command::TouchOffWork { axis, position } => {
                self.require_setup()?;
                let i = self.axis_index(*axis)?;
                self.apply(Effect::ToolOffset(true));
                self.work_offsets[self.work][i] = self.position[i] - self.tool_offset[i] - position;
            }
            Command::AddTool { number, name } => {
                self.require_table_change()?;
                if !(1..=HIGHEST_TOOL).contains(number) || self.holds(*number) {
                    let why = format!("T{number} cannot be added");
                    return Err(CommandError::NotAllowed(why));
                }
                self.cfg.tools.push(ToolEntry {
                    number: *number,
                    pocket: Some(*number),
                    x_offset: 0.0,
                    z_offset: 0.0,
                    x_wear: 0.0,
                    z_wear: 0.0,
                    nose_radius: 0.0,
                    orientation: Some(0),
                    comment: name.trim().to_string(),
                });
            }
            Command::RemoveTool(number) => {
                self.require_table_change()?;
                if self.tool == *number || !self.holds(*number) {
                    let why = format!("T{number} cannot be removed");
                    return Err(CommandError::NotAllowed(why));
                }
                self.cfg.tools.retain(|t| t.number != *number);
            }
            Command::RenameTool { number, name } => {
                self.require_table_change()?;
                let tool = self.cfg.tools.iter_mut().find(|t| t.number == *number);
                let Some(tool) = tool else {
                    let why = format!("T{number} is not in the table");
                    return Err(CommandError::NotAllowed(why));
                };
                tool.comment = name.trim().to_string();
            }
        }
        Ok(())
    }

    fn events(&mut self) -> Result<Vec<Event>, CommandError> {
        Ok(std::mem::take(&mut self.events))
    }

    fn read_io(&mut self, _names: &[&str]) -> Result<Vec<IoValue>, CommandError> {
        Err(CommandError::Unsupported)
    }

    fn write_io(&mut self, _name: &str, _value: &IoValue) -> Result<(), CommandError> {
        Err(CommandError::Unsupported)
    }

    fn tool_table(&mut self) -> Result<Vec<ToolEntry>, CommandError> {
        Ok(self.cfg.tools.clone())
    }

    fn shut_down(&mut self) -> Result<(), CommandError> {
        if !self.cfg.shut_down {
            return Err(CommandError::Unsupported);
        }
        if !self.status()?.at_rest() {
            return Err(CommandError::NotAllowed("the machine is working".into()));
        }
        self.ended = true;
        Ok(())
    }

    fn ended(&mut self) -> bool {
        self.ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: ISO 6983-1 block syntax (words, comments in parentheses); `;` comments
    // as LinuxCNC documents them ("G-code overview", comments).
    #[test]
    fn comments_are_stripped() {
        assert_eq!(strip_comments("G0 (move) X1 ; rest"), "G0  X1 ");
    }

    // Reference: LinuxCNC "Lathe user information": in G7 an X word is a diameter, so
    // the tool moves to half of it. Regression of the interpreter otherwise.
    #[test]
    fn diameter_mode_halves_x() {
        let mut s = MockLathe::with_manual_clock(MockConfig::modulathe_v2());
        let m = s
            .interpret("G7\nG0 X20 Z-1\nG8\nG0 X20")
            .unwrap_or_default();
        assert_eq!(m[0].target, vec![10.0, -1.0]);
        assert_eq!(m[1].target, vec![20.0, -1.0]);
    }

    // Reference: ISO 6983-1 miscellaneous functions M03/M04/M05 (spindle clockwise,
    // counter-clockwise, stop), M07/M08/M09 (coolant) and the S word (spindle speed).
    #[test]
    fn spindle_and_coolant_words() {
        let mut s = MockLathe::with_manual_clock(MockConfig::modulathe_v2());
        for c in [
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ] {
            assert_eq!(s.command(&c), Ok(()));
        }
        s.advance(Duration::from_secs(1));
        assert_eq!(
            s.command(&Command::SetMode(OperatingMode::ManualDataInput)),
            Ok(())
        );
        assert_eq!(
            s.command(&Command::ManualDataInput("S800 M3 M8".into())),
            Ok(())
        );
        s.advance(Duration::from_millis(10));
        let st = s.snapshot();
        assert_eq!(st.spindles[0].direction, SpindleDirection::Clockwise);
        assert_eq!(st.spindles[0].actual_rpm, Some(800.0));
        assert!(
            st.spindles[0]
                .revolutions
                .is_some_and(|r| (r - 8.0 / 60.0).abs() < 1e-10)
        );
        assert_eq!(s.command(&Command::ManualDataInput("M4".into())), Ok(()));
        s.advance(Duration::from_millis(10));
        assert!(
            s.snapshot().spindles[0]
                .revolutions
                .is_some_and(|r| r.abs() < 1e-10)
        );
        assert!(st.flood);
        assert_eq!(s.command(&Command::ManualDataInput("M5 M9".into())), Ok(()));
        s.advance(Duration::from_millis(10));
        let st = s.snapshot();
        assert_eq!(st.spindles[0].direction, SpindleDirection::Stopped);
        assert!(!st.flood);
    }

    // Reference: LinuxCNC's G-code documentation: M0 pauses the program until it is resumed;
    // G96 Dmax S keeps S metres a minute at the tool, at most Dmax rpm; a file may start and
    // end with a percent sign. Speed in closed form: n = 1000 v / (pi d).
    #[test]
    fn a_program_stop_waits_and_g96_follows_the_diameter() {
        let mut c = MockLathe::with_manual_clock(MockConfig::modulathe_v2());
        c.add_program(
            "p.ngc",
            "%\nG7 G95\nG96 D2000 S100 M3\nG0 X40 Z2\nM0\nG1 X1 F0.1\nM5\nM2\n%\n",
        );
        for cmd in [
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ] {
            c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        }
        c.advance(Duration::from_secs(1));
        for cmd in [
            Command::SetMode(OperatingMode::Automatic),
            Command::OpenProgram("p.ngc".into()),
            Command::Run { from_line: None },
        ] {
            c.command(&cmd).unwrap_or_else(|e| panic!("{e}"));
        }
        let rpm = |c: &MockLathe| c.snapshot().spindles[0].commanded_rpm.unwrap_or(0.0);
        for _ in 0..3 {
            c.advance(Duration::from_secs(5));
            let s = c.status().unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(s.program_state, ProgramState::Paused);
        }
        let at_40 = 1000.0 * 100.0 / (std::f64::consts::PI * 40.0);
        assert!((rpm(&c) - at_40).abs() < 1e-6, "{}", rpm(&c));
        c.command(&Command::Resume)
            .unwrap_or_else(|e| panic!("{e}"));
        c.advance(Duration::from_millis(100));
        assert_eq!(rpm(&c), 2000.0);
        c.advance(Duration::from_secs(60));
        let s = c.status().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(s.program_state, ProgramState::Idle);
    }

    // Reference: LinuxCNC on the sim (docs/bridge/linuxcnc-observed.md, single block):
    // with turn.ngc, steps from idle read stat.paused throughout with motion_line 0, 0,
    // 4, 5: held before the first line, then a read-ahead step that moves nothing, then
    // one motion line per step.
    #[test]
    fn single_block_follows_linuxcnc() {
        let mut s = MockLathe::with_manual_clock(MockConfig::modulathe_v2());
        for c in [
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ] {
            assert_eq!(s.command(&c), Ok(()));
        }
        s.advance(Duration::from_secs(1));
        let program = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../intuigui-controller/tests/reference/conformance/turn.ngc"
        );
        for c in [
            Command::SetMode(OperatingMode::Automatic),
            Command::OpenProgram(program.into()),
            Command::Step,
        ] {
            assert_eq!(s.command(&c), Ok(()));
        }
        let mut lines = Vec::new();
        for i in 0..4 {
            if i > 0 {
                assert_eq!(s.command(&Command::Step), Ok(()));
            }
            s.advance(Duration::from_secs(30));
            let st = s.snapshot();
            assert_eq!(st.program_state, ProgramState::Paused);
            lines.push(st.program_line);
        }
        assert_eq!(lines, vec![0, 0, 4, 5]);
    }

    // Reference: issue #43 on ModuLathe v2 after turn.ngc ends at X34 Z5 (radius 17, Z 5):
    // line 4 `G0 X34 Z5` makes no motion, so `stat.motion_line` stays 0 through press 3 and
    // becomes 5 on press 4 (`G1 Z0.2`).
    #[test]
    fn single_block_from_first_target_keeps_zero_until_motion() {
        let mut s = MockLathe::with_manual_clock(MockConfig::modulathe_v2());
        for c in [
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ] {
            assert_eq!(s.command(&c), Ok(()));
        }
        s.advance(Duration::from_secs(1));
        let program = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../intuigui-controller/tests/reference/conformance/turn.ngc"
        );
        for c in [
            Command::SetMode(OperatingMode::Automatic),
            Command::OpenProgram(program.into()),
            Command::Run { from_line: None },
        ] {
            assert_eq!(s.command(&c), Ok(()));
        }
        s.advance(Duration::from_secs(120));
        assert_eq!(s.snapshot().program_state, ProgramState::Idle);
        assert_eq!(s.command(&Command::Step), Ok(()));
        let mut lines = Vec::new();
        for i in 0..4 {
            if i > 0 {
                assert_eq!(s.command(&Command::Step), Ok(()));
            }
            s.advance(Duration::from_secs(30));
            let st = s.snapshot();
            assert_eq!(st.program_state, ProgramState::Paused);
            lines.push(st.program_line);
        }
        assert_eq!(lines, vec![0, 0, 0, 5]);
    }

    // No outside reference: the model's own jog timing (LinuxCNC's is checked in the
    // LinuxCNC backend's live jog test). Regression test.
    #[test]
    fn continuous_jog_runs_until_stopped_and_stops_at_the_limit() {
        let mut s = MockLathe::with_manual_clock(MockConfig::modulathe_v2());
        for c in [
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ] {
            assert_eq!(s.command(&c), Ok(()));
        }
        s.advance(Duration::from_secs(1));
        let jog = Command::JogContinuous {
            axis: Axis::X,
            velocity: 10.0,
        };
        assert_eq!(s.command(&jog), Ok(()));
        s.advance(Duration::from_millis(500));
        assert!((s.snapshot().machine_position[0].1 - 5.0).abs() < 1e-9);
        assert_eq!(s.command(&Command::JogStop(Axis::X)), Ok(()));
        s.advance(Duration::from_millis(500));
        assert!((s.snapshot().machine_position[0].1 - 5.0).abs() < 1e-9);
        assert_eq!(s.command(&jog), Ok(()));
        s.advance(Duration::from_secs(60));
        assert!((s.snapshot().machine_position[0].1 - 67.0).abs() < 1e-9);
    }

    // No outside reference: timing of the model itself. Regression test.
    #[test]
    fn a_rapid_move_takes_distance_over_velocity() {
        let mut s = MockLathe::with_manual_clock(MockConfig::modulathe_v2());
        for c in [
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ] {
            assert_eq!(s.command(&c), Ok(()));
        }
        s.advance(Duration::from_secs(1));
        assert_eq!(
            s.command(&Command::SetMode(OperatingMode::ManualDataInput)),
            Ok(())
        );
        assert_eq!(
            s.command(&Command::ManualDataInput("G0 Z-50".into())),
            Ok(())
        );
        s.advance(Duration::from_millis(500));
        let st = s.snapshot();
        assert!((st.machine_position[1].1 + 25.0).abs() < 1e-9, "{st:?}");
        s.advance(Duration::from_millis(600));
        assert!((s.snapshot().machine_position[1].1 + 50.0).abs() < 1e-9);
    }
}
