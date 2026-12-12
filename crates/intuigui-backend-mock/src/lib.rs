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
//! diameter/radius mode, as LinuxCNC documents them), `G94 F`, axis words for the
//! configured axes, `M2`/`M30`; other words are accepted and ignored.

#![forbid(unsafe_code)]

use std::time::{Duration, Instant};

use intuigui_controller::Controller;
use intuigui_protocol::{
    Axis, Capabilities, Command, CommandError, Event, IoValue, MachineState, MachineStatus,
    OperatingMode, ProgramState, SpindleDirection, SpindleStatus, ToolChanger,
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

/// The machine the stand-in pretends to be.
#[derive(Debug, Clone, PartialEq)]
pub struct MockConfig {
    /// Axes in ISO 841 order.
    pub axes: Vec<AxisConfig>,
    /// Velocity of feed moves without `G94 F`, mm/s.
    pub feed_velocity: f64,
    /// How long homing takes.
    pub homing_time: Duration,
}

impl MockConfig {
    /// The ModuLathe v2 of `linuxcnc-lathe-sim` (`configs/modulathe_v2/machine.inc` at the
    /// pinned commit: X −5…67, Z −120…280, home 0, 50 mm/s).
    pub fn modulathe_v2() -> MockConfig {
        let axis = |axis, min, max| AxisConfig {
            axis,
            min,
            max,
            home: 0.0,
            max_velocity: 50.0,
        };
        MockConfig {
            axes: vec![axis(Axis::X, -5.0, 67.0), axis(Axis::Z, -120.0, 280.0)],
            feed_velocity: 5.0,
            homing_time: Duration::from_millis(300),
        }
    }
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
    velocity: f64,
    diameter_mode: bool,
    feed_override: f64,
    spindle: SpindleStatus,
    flood: bool,
    mist: bool,
    program: Option<(String, Vec<Move>)>,
    program_line: u32,
    events: Vec<Event>,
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
            axes: cfg.axes.iter().map(|a| a.axis).collect(),
            spindles: 1,
            rapid_override: false,
            probe: false,
            tool_changer: ToolChanger::Manual,
            run_from_line: false,
        };
        MockLathe {
            position: vec![0.0; cfg.axes.len()],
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
            velocity: 0.0,
            diameter_mode: false,
            feed_override: 100.0,
            spindle: SpindleStatus {
                direction: SpindleDirection::Stopped,
                commanded_rpm: Some(0.0),
                actual_rpm: Some(0.0),
                revolutions: Some(0.0),
                override_percent: 100.0,
            },
            flood: false,
            mist: false,
            program: None,
            program_line: 0,
            events: Vec::new(),
        }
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

    /// Bring the machine up to the present time.
    fn step(&mut self) {
        let now = self.now();
        let mut dt = (now - self.last).as_secs_f64();
        self.last = now;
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
            return;
        }
        self.velocity = 0.0;
        if self.program_state == ProgramState::Paused {
            return;
        }
        while dt > 0.0 {
            let Some(m) = self.queue.first().cloned() else {
                break;
            };
            self.program_line = m.line;
            let dist: f64 = m
                .target
                .iter()
                .zip(&self.position)
                .map(|(t, p)| (t - p).powi(2))
                .sum::<f64>()
                .sqrt();
            let v = m.velocity * self.feed_override / 100.0;
            if v <= 0.0 {
                break;
            }
            let need = dist / v;
            self.velocity = v;
            if need <= dt {
                self.position = m.target;
                self.queue.remove(0);
                dt -= need;
            } else {
                let f = dt * v / dist;
                for (p, t) in self.position.iter_mut().zip(&m.target) {
                    *p += (t - *p) * f;
                }
                dt = 0.0;
            }
        }
        if self.queue.is_empty() && self.program_state == ProgramState::Running {
            self.program_state = ProgramState::Idle;
            self.velocity = 0.0;
        }
    }

    fn require_on(&self) -> Result<(), CommandError> {
        if self.state == MachineState::On {
            Ok(())
        } else {
            Err(CommandError::NotAllowed("machine is not on".into()))
        }
    }

    fn require_idle(&self) -> Result<(), CommandError> {
        if self.program_state == ProgramState::Idle
            && self.queue.is_empty()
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
        let rapid_v = self
            .cfg
            .axes
            .iter()
            .map(|a| a.max_velocity)
            .fold(f64::INFINITY, f64::min);
        let mut moves = Vec::new();
        for (n, raw) in text.lines().enumerate() {
            let line = strip_comments(raw).to_ascii_uppercase();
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
            for (letter, value) in &words {
                // Codes in tenths, so G7 is 70 and a G-code like G33.1 stays distinct.
                let code = (value * 10.0).round() as i64;
                match (letter, code) {
                    ('G', 0) => rapid = true,
                    ('G', 10) => rapid = false,
                    ('G', 70) => self.diameter_mode = true,
                    ('G', 80) => self.diameter_mode = false,
                    ('G', 940) => per_minute = true,
                    ('G', 950) => per_minute = false,
                    ('M', 20) | ('M', 300) => end = true,
                    ('F', _) if per_minute && *value > 0.0 => feed = value / 60.0,
                    _ => {}
                }
                if let Some(i) = Axis::from_letter(*letter)
                    .and_then(|a| self.cfg.axes.iter().position(|c| c.axis == a))
                {
                    let v = if *letter == 'X' && self.diameter_mode {
                        value / 2.0
                    } else {
                        *value
                    };
                    target[i] = v;
                    has_axis = true;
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
                });
                pos = target;
            }
            if end {
                break;
            }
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
            work_position: vals(&self.position),
            work_offset: vals(&vec![0.0; axes.len()]),
            velocity: Some(self.velocity),
            feed_override_percent: self.feed_override,
            rapid_override_percent: None,
            spindles: vec![self.spindle.clone()],
            flood: self.flood,
            mist: self.mist,
            tool: Some(0),
            program: self.program.as_ref().map(|(p, _)| p.clone()),
            program_line: self.program_line,
            active_codes: Vec::new(),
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
        self.step();
        Ok(self.snapshot())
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
            Command::JogIncrement {
                axis,
                velocity,
                distance,
            } => {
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
                });
            }
            Command::JogContinuous { .. } => return Err(CommandError::Unsupported),
            Command::JogStop(_) => self.queue.clear(),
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
                let text = std::fs::read_to_string(path)
                    .map_err(|e| CommandError::Refused(format!("{path}: {e}")))?;
                let keep = (self.diameter_mode, self.position.clone());
                let moves = self.interpret(&text);
                self.diameter_mode = keep.0;
                let moves = moves.map_err(CommandError::Refused)?;
                self.program = Some((path.clone(), moves));
            }
            Command::Run { from_line } => {
                self.require_on()?;
                self.require_mode(OperatingMode::Automatic)?;
                self.require_idle()?;
                if from_line.is_some() {
                    return Err(CommandError::Unsupported);
                }
                if !self.homed {
                    return Err(CommandError::NotAllowed("machine is not homed".into()));
                }
                let moves = match &self.program {
                    Some((_, m)) => m.clone(),
                    None => return Err(CommandError::NotAllowed("no program loaded".into())),
                };
                self.queue = moves;
                self.program_state = ProgramState::Running;
            }
            Command::Pause => {
                if self.program_state != ProgramState::Running {
                    return Err(CommandError::NotAllowed("nothing is running".into()));
                }
                self.program_state = ProgramState::Paused;
            }
            Command::Resume => {
                if self.program_state == ProgramState::Paused {
                    self.program_state = ProgramState::Running;
                }
            }
            Command::Step => return Err(CommandError::Unsupported),
            Command::Abort => {
                self.queue.clear();
                self.program_state = ProgramState::Idle;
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
