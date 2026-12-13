//! IntuiGUI controller backend for LinuxCNC (roadmap phase 1.3–1.4).
//!
//! Task status and commands go through LinuxCNC's documented `linuxcncrsh` text protocol
//! (`linuxcncrsh(1)`) on `127.0.0.1`; fast values and I/O through `halcmd`'s documented
//! command mode (`halcmd(1)`, `-f` reading commands from standard input) in one
//! long-running process. Both are separate GPL programs used at arm's length; LinuxCNC's
//! libraries are never linked (roadmap, "Licence and legal"). Reply formats come from
//! observing the running programs, recorded in `docs/bridge/linuxcnc-observed.md`.
//!
//! Which status value comes from where is listed in `docs/bridge/coverage.md`.

#![forbid(unsafe_code)]

pub mod hal;
pub mod parse;
pub mod rsh;

use std::path::PathBuf;

use intuigui_controller::Controller;
use intuigui_protocol::{
    Axis, Capabilities, Command, CommandError, Event, IoValue, MachineStatus, ProgramState,
    SpindleDirection, SpindleStatus, ToolChanger, ToolEntry,
};

use hal::HalCmd;
use rsh::{Rsh, RshConfig, RshError};

/// Settings for the LinuxCNC backend.
#[derive(Debug, Clone, Default)]
pub struct LinuxCncConfig {
    /// The `linuxcncrsh` session.
    pub rsh: RshConfig,
    /// LinuxCNC's `bin` directory for `halcmd`; `None` to take it from `PATH`.
    pub linuxcnc_bin: Option<PathBuf>,
}

/// How long `set resume` waits for LinuxCNC before `linuxcncrsh` answers.
const RESUME_WAIT: std::time::Duration = std::time::Duration::from_millis(200);

/// HAL pins read for every status snapshot (names from the `motion(9)` man page).
const STATUS_PINS: [&str; 4] = [
    "motion.current-vel",
    "spindle.0.speed-out",
    "spindle.0.speed-in",
    "spindle.0.revs",
];

/// A LinuxCNC machine, reached through `linuxcncrsh` and `halcmd`.
pub struct LinuxCnc {
    rsh: Rsh,
    /// The last program command was `Abort` (see [`LinuxCnc::status`], issue #40).
    aborted: bool,
    /// `get program_line` when a program was started: it keeps the previous run's last
    /// line until the first motion line starts (observed, issue #39).
    stale_line: Option<u32>,
    /// A `set step` was sent and no run, resume or abort since (issue #39).
    single_block: bool,
    hal: HalCmd,
    capabilities: Capabilities,
    /// Axis driven by each joint, in joint order (identity kinematics, see
    /// [`parse::joint_axes`]).
    joint_axes: Vec<Axis>,
}

/// Jog speeds: the protocol uses units per second, `linuxcncrsh`'s `set jog` and
/// `set jog_incr` take units per minute (observed, `docs/bridge/linuxcnc-observed.md`).
fn per_minute(per_second: f64) -> f64 {
    per_second * 60.0
}

fn io_err(e: impl core::fmt::Display) -> CommandError {
    CommandError::Disconnected(e.to_string())
}

fn rsh_err(e: RshError) -> CommandError {
    match e {
        RshError::Io(m) => CommandError::Disconnected(m),
        RshError::Nak(m) | RshError::Unexpected(m) => CommandError::Refused(m),
    }
}

fn parse_err(what: &str, got: &[String]) -> CommandError {
    CommandError::Refused(format!("cannot read {what} from {got:?}"))
}

impl LinuxCnc {
    /// Connect to a running LinuxCNC.
    pub fn connect(config: &LinuxCncConfig) -> Result<LinuxCnc, CommandError> {
        let mut rsh = Rsh::connect(&config.rsh).map_err(rsh_err)?;
        let hal = HalCmd::start(config.linuxcnc_bin.as_deref()).map_err(io_err)?;
        let coords = rsh.get("ini COORDINATES TRAJ").map_err(rsh_err)?;
        let axes = parse::coordinates(&coords)
            .ok_or_else(|| CommandError::Refused(format!("no axes in {coords:?}")))?;
        let joint_axes = parse::joint_axes(&coords).unwrap_or_else(|| axes.clone());
        let spindles = rsh
            .get("ini SPINDLES TRAJ")
            .ok()
            .and_then(|r| r.split_once('=').and_then(|(_, v)| v.trim().parse().ok()))
            .unwrap_or(1);
        let mut me = LinuxCnc {
            rsh,
            aborted: false,
            stale_line: None,
            single_block: false,
            hal,
            capabilities: Capabilities {
                controller: "LinuxCNC (linuxcncrsh)".into(),
                axes,
                spindles,
                rapid_override: false,
                probe: false,
                tool_changer: ToolChanger::Manual,
                run_from_line: true,
            },
            joint_axes,
        };
        me.capabilities.probe = me
            .hal
            .getp(&["motion.probe-input"])
            .map(|v| v.first().is_some_and(Option::is_some))
            .unwrap_or(false);
        Ok(me)
    }

    fn values(&mut self, sub: &str) -> Result<Vec<String>, CommandError> {
        self.rsh.get_values(sub).map_err(rsh_err)
    }

    fn word(&mut self, sub: &str) -> Result<String, CommandError> {
        let v = self.values(sub)?;
        v.first().cloned().ok_or_else(|| parse_err(sub, &v))
    }

    fn flag(&mut self, sub: &str) -> Result<bool, CommandError> {
        let w = self.word(sub)?;
        parse::on_off(&w).ok_or_else(|| parse_err(sub, &[w]))
    }

    fn number(&mut self, sub: &str, index: usize) -> Result<f64, CommandError> {
        let v = self.values(sub)?;
        v.get(index)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| parse_err(sub, &v))
    }

    fn axis_values(&mut self, sub: &str) -> Result<Vec<(Axis, f64)>, CommandError> {
        let v = self.values(sub)?;
        let refs: Vec<&str> = v.iter().map(String::as_str).collect();
        parse::positions(&refs, &self.capabilities.axes).ok_or_else(|| parse_err(sub, &v))
    }

    /// The `linuxcncrsh` name of an axis for jogging: its letter in teleop mode, else its
    /// joint number (`linuxcncrsh(1)`, `set jog`).
    fn jog_target(&mut self, axis: Axis) -> Result<String, CommandError> {
        if self.flag("teleop_enable")? {
            Ok(axis.letter().to_string())
        } else {
            self.joint_of(axis).map(|j| j.to_string())
        }
    }

    fn joint_of(&self, axis: Axis) -> Result<usize, CommandError> {
        self.joint_axes
            .iter()
            .position(|a| *a == axis)
            .ok_or(CommandError::Unsupported)
    }

    /// `set resume` wants `wait_mode done` (`linuxcncrsh(1)`, `set resume`); in
    /// `wait_mode received` it is refused (warning + `NAK`, nothing resumes), and in
    /// `wait_mode done` it only answers when the program ends, stalling the session
    /// (both observed, `docs/bridge/linuxcnc-observed.md`). So it is sent in `wait_mode
    /// done` with a short `set timeout` (`linuxcncrsh(1)`), then both are put back.
    fn resume(&mut self) -> Result<(), CommandError> {
        self.set(&format!("timeout {}", RESUME_WAIT.as_secs_f64()))?;
        self.set("wait_mode done")?;
        let r = match self.set("resume") {
            // With the short timeout an accepted resume answers "timed out" (observed).
            Err(CommandError::Refused(e)) if e.ends_with("timed out") => Ok(()),
            r => r,
        };
        let back = self
            .set("wait_mode received")
            .and_then(|()| self.set("timeout 0"));
        r?;
        back
    }

    fn set(&mut self, sub: &str) -> Result<(), CommandError> {
        self.rsh.set(sub).map_err(rsh_err)
    }

    /// Ask LinuxCNC to shut down (only when `linuxcncrsh` is its display).
    pub fn shutdown(self) -> Result<(), CommandError> {
        self.rsh.shutdown().map_err(rsh_err)
    }
}

impl Controller for LinuxCnc {
    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn status(&mut self) -> Result<MachineStatus, CommandError> {
        let estop = self.flag("estop")?;
        let machine = self.flag("machine")?;
        let mode_word = self.word("mode")?;
        let mode = parse::mode(&mode_word).ok_or_else(|| parse_err("mode", &[mode_word]))?;
        let ps_word = self.word("program_status")?;
        let mut program_state = parse::program_state(&ps_word)
            .ok_or_else(|| parse_err("program_status", &[ps_word]))?;
        // In single block LinuxCNC's task stays paused (`linuxcnc.stat.paused`,
        // `task_paused` 1) while `get program_status` reads RUNNING, between steps and
        // during them (observed, issue #39). The protocol follows `stat.paused`.
        match program_state {
            ProgramState::Idle => self.single_block = false,
            ProgramState::Running if self.single_block => program_state = ProgramState::Paused,
            _ => {}
        }
        let homed_words = self.values("joint_homed -1")?;
        let mut homed: Vec<(Axis, bool)> = self
            .capabilities
            .axes
            .iter()
            .map(|a| {
                let joint = self.joint_axes.iter().position(|j| j == a);
                let h = joint
                    .and_then(|j| homed_words.get(j))
                    .and_then(|w| parse::on_off(w))
                    .unwrap_or(false);
                (*a, h)
            })
            .collect();
        homed.sort_by_key(|(a, _)| *a);
        let machine_position = self.axis_values("abs_act_pos")?;
        let work_position = self.axis_values("rel_act_pos")?;
        let work_offset = self.axis_values("pos_offset")?;
        let feed_override_percent = self.number("feed_override", 0)?;
        let spindle_override = self.number("spindle_override", 1)?;
        let dir_values = self.values("spindle 0")?;
        let direction = dir_values
            .get(1)
            .and_then(|w| parse::spindle_direction(w))
            .ok_or_else(|| parse_err("spindle", &dir_values))?;
        let flood = self.flag("flood")?;
        let mist = self.flag("mist")?;
        let tool = self.number("tool", 0)? as u32;
        let program = self.rsh.get_text("program").map_err(rsh_err)?;
        // After `set abort`, `get program_line` keeps the last line read while
        // `linuxcnc.stat.motion_line` is 0 (observed, issue #40): no line is executing.
        let program_line = if self.aborted && program_state == ProgramState::Idle {
            0
        } else {
            let raw = self.number("program_line", 0)? as u32;
            match self.stale_line {
                // Started, but no motion line yet: `stat.motion_line` is 0.
                // (It also reads 0 in between, observed.)
                Some(v) if (raw == v || raw == 0) && program_state != ProgramState::Idle => 0,
                _ => {
                    self.stale_line = None;
                    raw
                }
            }
        };
        let active_codes = self.values("program_codes")?;

        let pins = self.hal.getp(&STATUS_PINS).map_err(io_err)?;
        let pin = |i: usize| -> Option<f64> {
            pins.get(i)
                .and_then(|v| v.as_deref())
                .and_then(|s| s.parse().ok())
        };
        Ok(MachineStatus {
            state: parse::machine_state(estop, machine),
            mode,
            program_state,
            homed,
            machine_position,
            work_position,
            work_offset,
            velocity: pin(0),
            feed_override_percent,
            rapid_override_percent: None,
            spindles: vec![SpindleStatus {
                direction,
                commanded_rpm: pin(1),
                // `spindle.0.speed-in` is in revolutions per second (motion(9)).
                actual_rpm: pin(2).map(|rps| rps * 60.0),
                revolutions: pin(3),
                override_percent: spindle_override,
            }],
            flood,
            mist,
            tool: (tool != 0).then_some(tool),
            program: (!program.eq_ignore_ascii_case("NONE")).then_some(program),
            program_line,
            active_codes,
        })
    }

    fn command(&mut self, command: &Command) -> Result<(), CommandError> {
        match command {
            Command::EmergencyStop => self.set("estop on"),
            Command::ResetEmergencyStop => self.set("estop off"),
            Command::PowerOn => self.set("machine on"),
            Command::PowerOff => self.set("machine off"),
            Command::SetMode(m) => self.set(&format!("mode {}", parse::mode_word(*m))),
            Command::HomeAll => self.set("joint_home -1"),
            Command::Home(axis) => {
                let j = self.joint_of(*axis)?;
                self.set(&format!("joint_home {j}"))
            }
            Command::JogContinuous { axis, velocity } => {
                let t = self.jog_target(*axis)?;
                self.set(&format!("jog {t} {}", per_minute(*velocity)))
            }
            Command::JogIncrement {
                axis,
                velocity,
                distance,
            } => {
                // The sign of the speed is the direction (linuxcncrsh(1), `set jog_incr`).
                let t = self.jog_target(*axis)?;
                let speed = per_minute(velocity.abs()) * distance.signum();
                self.set(&format!("jog_incr {t} {speed} {}", distance.abs()))
            }
            Command::JogStop(axis) => {
                let t = self.jog_target(*axis)?;
                self.set(&format!("jog_stop {t}"))
            }
            Command::ManualDataInput(block) => self.set(&format!("mdi {block}")),
            Command::OpenProgram(path) => self.set(&format!("open {path}")),
            Command::Run { from_line } => {
                self.aborted = false;
                self.single_block = false;
                self.stale_line = Some(self.number("program_line", 0)? as u32);
                match from_line {
                    Some(l) => self.set(&format!("run {l}")),
                    None => self.set("run"),
                }
            }
            Command::Pause => self.set("pause"),
            Command::Resume => {
                self.single_block = false;
                self.resume()
            }
            Command::Step => {
                let idle =
                    parse::program_state(&self.word("program_status")?) == Some(ProgramState::Idle);
                if idle {
                    self.stale_line = Some(self.number("program_line", 0)? as u32);
                }
                self.aborted = false;
                self.single_block = true;
                self.set("step")
            }
            Command::Abort => {
                self.aborted = true;
                self.single_block = false;
                self.set("abort")
            }
            Command::SetFeedOverride(p) => self.set(&format!("feed_override {p}")),
            Command::SetRapidOverride(_) => Err(CommandError::Unsupported),
            Command::SetSpindleOverride { spindle, percent } => {
                self.set(&format!("spindle_override {percent} {spindle}"))
            }
            Command::Spindle { spindle, direction } => {
                let w = match direction {
                    SpindleDirection::Stopped => "off",
                    SpindleDirection::Clockwise => "forward",
                    SpindleDirection::CounterClockwise => "reverse",
                };
                self.set(&format!("spindle {w} {spindle}"))
            }
            Command::Flood(on) => self.set(&format!("flood {}", if *on { "on" } else { "off" })),
            Command::Mist(on) => self.set(&format!("mist {}", if *on { "on" } else { "off" })),
        }
    }

    fn events(&mut self) -> Result<Vec<Event>, CommandError> {
        let mut out = Vec::new();
        // Each `get error` returns the next queued error, `OK` when none is left
        // (observed). The queue is shared with every other reader, so this sees every
        // error only while IntuiGUI is the only error reader (decision on issue #18). The loop is bounded so a flood of errors cannot stall a status poll.
        for (sub, as_error) in [
            ("error", true),
            ("operator_display", false),
            ("operator_text", false),
        ] {
            for _ in 0..32 {
                let text = self.rsh.get_text(sub).map_err(rsh_err)?;
                if text.eq_ignore_ascii_case("OK") || text.is_empty() {
                    break;
                }
                out.push(if as_error {
                    Event::Error(text)
                } else {
                    Event::Message(text)
                });
            }
        }
        Ok(out)
    }

    fn read_io(&mut self, names: &[&str]) -> Result<Vec<IoValue>, CommandError> {
        let raw = self.hal.getp(names).map_err(io_err)?;
        names
            .iter()
            .zip(raw)
            .map(|(name, v)| {
                let s = v.ok_or_else(|| CommandError::Refused(format!("no HAL pin {name}")))?;
                Ok(match s.as_str() {
                    "TRUE" => IoValue::Bit(true),
                    "FALSE" => IoValue::Bit(false),
                    _ => match (s.parse::<i64>(), s.parse::<f64>()) {
                        (Ok(i), _) => IoValue::Signed(i),
                        (_, Ok(f)) => IoValue::Float(f),
                        _ => return Err(CommandError::Refused(format!("{name} = {s}"))),
                    },
                })
            })
            .collect()
    }

    fn write_io(&mut self, name: &str, value: &IoValue) -> Result<(), CommandError> {
        let v = match value {
            IoValue::Bit(b) => if *b { "1" } else { "0" }.to_string(),
            IoValue::Float(f) => f.to_string(),
            IoValue::Signed(i) => i.to_string(),
            IoValue::Unsigned(u) => u.to_string(),
        };
        self.hal.setp(name, &v).map_err(CommandError::Refused)
    }

    /// The tool table file LinuxCNC uses: `get inifile` names the INI file and
    /// `get ini TOOL_TABLE EMCIO` the table, relative to the INI file's folder
    /// (`linuxcncrsh(1)`; LinuxCNC documentation, "Tool Table"). LinuxCNC writes the file
    /// itself whenever a tool's data changes (G10 L1, touch off), so the file is the
    /// table it holds; read with [`parse::tool_table`].
    fn tool_table(&mut self) -> Result<Vec<ToolEntry>, CommandError> {
        let ini = self.rsh.get_text("inifile").map_err(rsh_err)?;
        let reply = self.rsh.get("ini TOOL_TABLE EMCIO").map_err(rsh_err)?;
        let (_, name) = reply
            .split_once('=')
            .ok_or_else(|| parse_err("TOOL_TABLE", std::slice::from_ref(&reply)))?;
        // the first name, if the entry lists several (a tool database)
        let name = name.split_whitespace().next().unwrap_or_default();
        let ini = PathBuf::from(ini.trim());
        let path = ini
            .parent()
            .map_or_else(|| PathBuf::from(name), |d| d.join(name));
        let text = std::fs::read_to_string(&path)
            .map_err(|e| CommandError::Refused(format!("{}: {e}", path.display())))?;
        Ok(parse::tool_table(&text))
    }
}
