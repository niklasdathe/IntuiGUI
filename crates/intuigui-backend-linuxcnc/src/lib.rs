//! IntuiGUI controller backend for LinuxCNC (roadmap phase 1.3–1.4).
//!
//! Task status and commands go through LinuxCNC's documented `linuxcncrsh` text protocol
//! (`linuxcncrsh(1)`) on `127.0.0.1`; fast values and I/O through `halcmd`'s documented
//! command mode (`halcmd(1)`, `-f` reading commands from standard input) in one
//! long-running process. The kind of the next operator message is looked up, read-only, on
//! LinuxCNC's message server ([`queue`]), so that no message is lost. All are separate GPL programs used at arm's length; LinuxCNC's
//! libraries are never linked (roadmap, "Licence and legal"). Reply formats come from
//! observing the running programs, recorded in `docs/bridge/linuxcnc-observed.md`.
//!
//! Which status value comes from where is listed in `docs/bridge/coverage.md`.

#![forbid(unsafe_code)]

pub mod exposure;
mod file;
pub mod hal;
pub mod parse;
pub mod queue;
pub mod rsh;
#[cfg(unix)]
pub mod setup;
pub mod wear;
mod wheel;

use intuigui_words::tr;
use std::collections::BTreeMap;
use std::path::PathBuf;

use intuigui_controller::Controller;
use intuigui_protocol::{
    Axis, AxisLimit, Capabilities, Command, CommandError, Event, HIGHEST_TOOL, IoValue,
    MachineState, MachineStatus, OperatingMode, ProgramState, SpindleDirection, SpindleStatus,
    ToolChanger, ToolEntry, TopSpeed, WORK_OFFSETS, WheelSetting,
};

use hal::HalCmd;
use queue::{Kind, Queue};
use rsh::{Rsh, RshConfig, RshError};
use wear::Wear;

/// Settings for the LinuxCNC backend.
#[derive(Debug, Clone)]
pub struct LinuxCncConfig {
    /// The `linuxcncrsh` session.
    pub rsh: RshConfig,
    /// LinuxCNC's `bin` directory for `halcmd`; `None` to take it from `PATH`.
    pub linuxcnc_bin: Option<PathBuf>,
    /// Host and port of LinuxCNC's message server, asked which kind of message is next;
    /// `None` to do without it (then only the last of several messages sent at once shows).
    pub queue_address: Option<String>,
}

impl LinuxCncConfig {
    /// The ports IntuiGUI uses on this machine; empty when LinuxCNC runs elsewhere.
    fn local_ports(&self) -> Vec<u16> {
        [Some(&self.rsh.address), self.queue_address.as_ref()]
            .into_iter()
            .flatten()
            .filter_map(|a| a.parse::<std::net::SocketAddr>().ok())
            .filter(|a| a.ip().is_loopback())
            .map(|a| a.port())
            .collect()
    }
}

impl Default for LinuxCncConfig {
    fn default() -> Self {
        LinuxCncConfig {
            rsh: RshConfig::default(),
            linuxcnc_bin: None,
            // The port of LinuxCNC's standard configuration (observed).
            queue_address: Some("127.0.0.1:5005".into()),
        }
    }
}

/// How long `set resume` waits for LinuxCNC before `linuxcncrsh` answers.
const RESUME_WAIT: std::time::Duration = std::time::Duration::from_millis(200);

/// Longest wait for LinuxCNC to be idle before a typed block. Clearing up a refused move took
/// at most 94 ms on an overloaded computer (observed, issue #94).
const LONGEST_CLEAR_UP: std::time::Duration = std::time::Duration::from_millis(500);

/// How often LinuxCNC is asked during that wait.
const IDLE_POLL: std::time::Duration = std::time::Duration::from_millis(2);

/// Most reads of one kind in a row, so that a flood of errors cannot stall a status poll.
const MAX_EVENTS: usize = 32;

/// How long after a command only errors are read when the queue cannot be looked at: a refused command queues several errors
/// a moment later, and a message read between two of them loses one (observed, issue #66).
const MESSAGE_WAIT: std::time::Duration = std::time::Duration::from_millis(100);

/// HAL pins read for every status snapshot (names from the `motion(9)` man page).
///
/// The last one is no pin of LinuxCNC: a machine that knows the load on its spindle motor
/// gives it as `spindle-load.percent`, as the Intui lathe of `linuxcnc-lathe-sim` does (its
/// README, "Spindle load"). Without such a pin there is no load to show. The same goes for the
/// lid with its latch, `lid.state` and `lid.shut` (its README, "Lid of the Intui lathe").
const STATUS_PINS: [&str; 8] = [
    "motion.current-vel",
    "spindle.0.speed-out",
    "spindle.0.speed-in",
    "spindle.0.revs",
    "motion.program-line",
    "spindle-load.percent",
    "lid.state",
    "lid.shut",
];

/// How long the button of the lid is held.
const LID_PRESS: std::time::Duration = std::time::Duration::from_millis(50);

/// The HAL pins with the tool offset in use, one per axis (`motion(9)`).
fn tool_offset_pins(axes: &[Axis]) -> Vec<String> {
    axes.iter()
        .map(|a| format!("motion.tooloffset.{}", a.letter().to_ascii_lowercase()))
        .collect()
}

/// Tracks whether an executing program has reached a motion line yet so `program_line`
/// agrees with `linuxcnc.stat.motion_line` (issues #39, #40, #43).
#[derive(Debug, Default, Clone, PartialEq)]
struct LineTracker {
    /// The last program command was `Abort` (`docs/bridge/linuxcnc-observed.md`, issue #40).
    aborted: bool,
    /// Commanded axis positions captured right before starting from idle (`Run` or
    /// `Step`). While `Some`, `get program_line` can still name a previous run's last line
    /// or a read-ahead line (or a zero-length motion line) before any tool motion, while
    /// `linuxcnc.stat.motion_line` remains `0` (issue #43).
    awaiting_motion: Option<Vec<(Axis, f64)>>,
}

impl LineTracker {
    fn on_start(&mut self, start_cmd_pos: Vec<(Axis, f64)>) {
        self.aborted = false;
        self.awaiting_motion = Some(start_cmd_pos);
    }

    fn on_continue(&mut self) {
        self.aborted = false;
    }

    fn on_abort(&mut self) {
        self.aborted = true;
        self.awaiting_motion = None;
    }

    fn on_open(&mut self) {
        self.awaiting_motion = None;
    }

    fn is_aborted_idle(&self, program_state: ProgramState) -> bool {
        self.aborted && program_state == ProgramState::Idle
    }

    fn needs_cmd_pos(&self, program_state: ProgramState) -> bool {
        self.awaiting_motion.is_some() && !self.is_aborted_idle(program_state)
    }

    fn resolve(
        &mut self,
        program_state: ProgramState,
        raw_line: u32,
        cmd_pos: Option<&[(Axis, f64)]>,
        velocity: Option<f64>,
        hal_motion_line: Option<i64>,
    ) -> u32 {
        if self.is_aborted_idle(program_state) {
            return 0;
        }
        if let Some(start) = &self.awaiting_motion {
            let moved = cmd_pos.is_some_and(|cur| {
                cur.len() == start.len()
                    && cur
                        .iter()
                        .zip(start)
                        .any(|((a1, p1), (a2, p2))| a1 == a2 && (p1 - p2).abs() > 1e-9)
            });
            let moving = velocity.is_some_and(|v| v.abs() > 0.0);
            let hal_line = hal_motion_line
                .and_then(|l| u32::try_from(l).ok())
                .filter(|&l| l > 0);
            if moved || moving || hal_line.is_some() {
                self.awaiting_motion = None;
                hal_line.unwrap_or(raw_line)
            } else {
                0
            }
        } else {
            raw_line
        }
    }
}

/// A LinuxCNC machine, reached through `linuxcncrsh` and `halcmd`.
pub struct LinuxCnc {
    rsh: Rsh,
    /// Where `linuxcncrsh` listens.
    address: String,
    /// Tracks abort and pre-motion program line state (issues #40, #43).
    line: LineTracker,
    /// A `set step` was sent and no run, resume or abort since (issue #39).
    single_block: bool,
    /// The look at the message queue; `None` when it is not available.
    queue: Option<Queue>,
    /// Whether the control ports answer on the network (issue #78).
    exposure: exposure::Watch,
    /// Why the queue cannot be looked at, until it is reported as a message.
    queue_notice: Option<String>,
    /// When the last command was sent (see [`MESSAGE_WAIT`]).
    last_command: Option<std::time::Instant>,
    hal: HalCmd,
    capabilities: Capabilities,
    /// Axis driven by each joint, in joint order (identity kinematics, see
    /// [`parse::joint_axes`]).
    joint_axes: Vec<Axis>,
    /// Full names of the tools, by number: LinuxCNC cuts them when it writes the table.
    names: BTreeMap<u32, String>,
    /// Manual machining with the hand wheel was on at the last status.
    by_hand: bool,
    /// The table file as last read, to see that nothing writes it at the moment.
    table_text: String,
}

/// The limits of `axis`, driven by `joint`, from the machine's configuration (LinuxCNC
/// documentation, "INI Configuration", `[AXIS_<letter>]` and `[JOINT_<num>]`: `MIN_LIMIT` and
/// `MAX_LIMIT`). A move must keep both sections, so the tighter value counts. `None` when a
/// side has no limit.
fn axis_limit(
    axis: Axis,
    joint: Option<usize>,
    mut ini: impl FnMut(&str) -> Option<String>,
) -> Option<AxisLimit> {
    let mut read = |name: &str| -> Vec<f64> {
        let joint = joint.map(|j| format!("JOINT_{j}"));
        [Some(format!("AXIS_{}", axis.letter())), joint]
            .into_iter()
            .flatten()
            .filter_map(|section| {
                let answer = ini(&format!("{name} {section}"))?;
                answer.split_once('=')?.1.trim().parse().ok()
            })
            .collect()
    };
    Some(AxisLimit {
        axis,
        min: read("MIN_LIMIT").into_iter().reduce(f64::max)?,
        max: read("MAX_LIMIT").into_iter().reduce(f64::min)?,
    })
}

/// The tool table file's text. LinuxCNC can cut a name inside a letter such as `ü`.
fn read_table(path: &std::path::Path) -> Result<String, CommandError> {
    std::fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .map_err(|e| CommandError::Refused(format!("{}: {e}", path.display())))
}

/// A tool's name without spaces around it.
fn one_line(name: &str) -> Result<&str, CommandError> {
    if name.chars().any(char::is_control) {
        return Err(CommandError::NotAllowed(tr!("a name is one line").into()));
    }
    Ok(name.trim())
}

/// That the table holds a tool.
fn known(table: &[ToolEntry], number: u32) -> Result<(), String> {
    match table.iter().any(|t| t.number == number) {
        true => Ok(()),
        false => Err(tr!("T{number} is not in the table")),
    }
}

/// Jog speeds: the protocol uses units per second, `linuxcncrsh`'s `set jog` and
/// `set jog_incr` take units per minute (observed, `docs/bridge/linuxcnc-observed.md`).
fn per_minute(per_second: f64) -> f64 {
    per_second * 60.0
}

/// What the operator reads when the message queue cannot be looked at.
fn queue_lost(reason: &str) -> String {
    format!(
        "Only the last of several messages sent at once will show: \
         LinuxCNC's message server does not answer ({reason})"
    )
}

fn io_err(e: impl core::fmt::Display) -> CommandError {
    CommandError::Disconnected(e.to_string())
}

fn rsh_err(e: RshError) -> CommandError {
    match e {
        RshError::Io(m) => CommandError::Disconnected(m),
        RshError::Nak(m) | RshError::Unexpected(m) => CommandError::Refused(m),
        e @ RshError::TooOld => CommandError::Refused(e.to_string()),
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
        let limits = axes
            .iter()
            .filter_map(|&axis| {
                let joint = joint_axes.iter().position(|a| *a == axis);
                axis_limit(axis, joint, |entry| rsh.get(&format!("ini {entry}")).ok())
            })
            .collect();
        // "INI Configuration", `[SPINDLE_<num>]`: `MAX_FORWARD_VELOCITY` is in rpm and holds
        // in reverse too, unless `MAX_REVERSE_VELOCITY` (negative) says otherwise.
        let mut speed = |name: &str| -> Option<f64> {
            let answer = rsh.get(&format!("ini {name} SPINDLE_0")).ok()?;
            let value: f64 = answer.split_once('=')?.1.trim().parse().ok()?;
            Some(value.abs())
        };
        let top_speed = speed("MAX_FORWARD_VELOCITY").map(|forward| TopSpeed {
            forward,
            reverse: speed("MAX_REVERSE_VELOCITY").unwrap_or(forward),
        });
        // "INI Configuration", `[EMC]`: `MACHINE` is the name of the configuration.
        let machine = rsh
            .get("ini MACHINE EMC")
            .ok()
            .and_then(|r| r.split_once('=').map(|(_, v)| v.trim().to_string()))
            .filter(|name| !name.is_empty());
        // `linuxcncrsh(1)`: `shutdown` ends LinuxCNC only when `linuxcncrsh` is its display,
        // and only for a session in control.
        let shut_down = config.rsh.enable_password.is_some()
            && rsh
                .get("ini DISPLAY DISPLAY")
                .is_ok_and(|r| r.contains("linuxcncrsh"));
        let (queue, queue_notice) = match config.queue_address.as_deref().map(Queue::connect) {
            Some(Ok(q)) => (Some(q), None),
            Some(Err(e)) => (None, Some(queue_lost(&e))),
            None => (None, None),
        };
        let mut me = LinuxCnc {
            rsh,
            address: config.rsh.address.clone(),
            queue,
            queue_notice,
            exposure: exposure::Watch::start(config.local_ports()),
            line: LineTracker::default(),
            single_block: false,
            last_command: None,
            hal,
            capabilities: Capabilities {
                controller: "LinuxCNC (linuxcncrsh)".into(),
                machine,
                axes,
                limits,
                spindles,
                top_speed,
                rapid_override: false,
                probe: false,
                tool_changer: ToolChanger::Manual,
                run_from_line: true,
                shut_down,
            },
            joint_axes,
            names: BTreeMap::new(),
            by_hand: false,
            table_text: String::new(),
        };
        // Know the tools' full names before anything writes the table.
        let _ = me.tool_table();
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
        // The resume itself waited; what it sets off comes after it.
        self.last_command = Some(std::time::Instant::now());
        r?;
        back
    }

    /// Presses the button that opens the lid's latch: `lid.ask` for a moment, longer than the
    /// 5 ms at which the lathe's lid component looks (`linuxcnc-lathe-sim`, "Lid of the Intui
    /// lathe").
    fn unlock_lid(&mut self) -> Result<(), CommandError> {
        let known = self.hal.getp(&["lid.ask"]).map_err(io_err)?;
        if known.first().is_none_or(Option::is_none) {
            return Err(CommandError::Unsupported);
        }
        for (value, hold) in [("1", LID_PRESS), ("0", std::time::Duration::ZERO)] {
            self.hal
                .setp("lid.ask", value)
                .map_err(CommandError::Refused)?;
            std::thread::sleep(hold);
        }
        Ok(())
    }

    /// The wheel moves axes, not joints, so it needs teleop mode (`motion(9)`, `axis.L.jog-enable`);
    /// after a typed command LinuxCNC comes back to manual without it (observed).
    fn axes_by_hand(&mut self) -> Result<(), CommandError> {
        self.set("teleop_enable on")
    }

    fn set(&mut self, sub: &str) -> Result<(), CommandError> {
        self.rsh.set(sub).map_err(rsh_err)
    }

    /// How a `G10` block writes lengths now. LinuxCNC reads the `X` of `G10 L1`, `L10` and
    /// `L20` as a diameter in `G7` and every length in inches in `G20` (observed,
    /// `docs/bridge/linuxcnc-observed.md`), so the words follow the active modes and the
    /// operator's modes stay as they are.
    fn words(&mut self) -> Result<parse::LengthWords, CommandError> {
        self.wait_idle()?;
        Ok(parse::LengthWords::from_codes(
            &self.values("program_codes")?,
        ))
    }

    fn tool_in_use(&mut self) -> Result<u32, CommandError> {
        self.wait_idle()?;
        Ok(self.number("tool", 0)? as u32)
    }

    /// Send one block once LinuxCNC is idle. While it still clears up a refused move it can
    /// accept a block and never run it, or run it late (issue #94), so a block that cannot
    /// start now is refused here instead.
    fn mdi(&mut self, block: &str) -> Result<(), CommandError> {
        self.wait_idle()?;
        self.set(&format!("mdi {block}"))
    }

    /// Wait until the last command is done. Until then LinuxCNC can still report the tool and
    /// the modes from before it, so whoever builds a block from them waits first.
    fn wait_idle(&mut self) -> Result<(), CommandError> {
        let asked = std::time::Instant::now();
        while parse::program_state(&self.word("program_status")?) != Some(ProgramState::Idle) {
            if asked.elapsed() > LONGEST_CLEAR_UP {
                return Err(CommandError::NotAllowed(
                    tr!("the machine is still busy with the last command").into(),
                ));
            }
            std::thread::sleep(IDLE_POLL);
        }
        Ok(())
    }

    /// An axis this machine has, or `Unsupported`.
    fn configured(&self, axis: Axis) -> Result<Axis, CommandError> {
        self.joint_of(axis).map(|_| axis)
    }

    /// The tool table file, and its name as LinuxCNC's INI file gives it.
    fn table_file(&mut self) -> Result<(PathBuf, String), CommandError> {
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
        Ok((path, name.to_string()))
    }

    /// Change the tool table file and have LinuxCNC read it again (`linuxcncrsh(1)`,
    /// `set load_tool_table`). LinuxCNC writes the whole table from its memory at the next
    /// `G10 L1`, so a change it has not read would be lost: if it refuses, the old file
    /// comes back.
    fn change_table(
        &mut self,
        change: impl FnOnce(&str, &[ToolEntry]) -> Result<String, String>,
    ) -> Result<(), CommandError> {
        let status = self.status()?;
        if status.state != MachineState::On || status.program_state != ProgramState::Idle {
            return Err(CommandError::NotAllowed(
                tr!("the machine has to be on and idle").into(),
            ));
        }
        let (path, name) = self.table_file()?;
        let written = |e: std::io::Error| {
            CommandError::Refused(format!("cannot write {}: {e}", path.display()))
        };
        // Whole names in the file first.
        let table = self.tool_table()?;
        let old = read_table(&path)?;
        let names = &self.names;
        let whole = parse::with_names(&old, |n| names.get(&n).cloned());
        let new = change(&whole, &table).map_err(CommandError::NotAllowed)?;
        file::replace(&path, &new, None).map_err(written)?;
        if let Err(e) = self.set(&format!("load_tool_table {name}")) {
            file::replace(&path, &old, None).map_err(written)?;
            return Err(e);
        }
        self.names = parse::tool_table(&new)
            .into_iter()
            .map(|t| (t.number, t.comment))
            .collect();
        Ok(())
    }

    /// Set a tool's wear in the file beside the tool table: `new` gives it from the wear the
    /// file holds now. Returns the wear from before, to put back if the table is not written.
    fn change_wear(
        &mut self,
        number: u32,
        new: impl FnOnce(Wear) -> Wear,
    ) -> Result<Wear, CommandError> {
        let path = wear::path(&self.table_file()?.0);
        let failed = |e: std::io::Error| CommandError::Refused(format!("{}: {e}", path.display()));
        let mut all = match std::fs::read(&path) {
            Ok(b) => wear::parse(&String::from_utf8_lossy(&b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(failed(e)),
        };
        let before = wear::text(&all);
        let old = all.get(&number).copied().unwrap_or_default();
        all.insert(number, new(old));
        let after = wear::text(&all);
        if after != before {
            if !path.exists() {
                std::fs::write(&path, "").map_err(failed)?;
            }
            file::replace(&path, &after, None).map_err(failed)?;
        }
        Ok(old)
    }

    /// Send a `G10` block that changes a tool's offsets, and its wear with it. The wear is
    /// written first: if the block then never runs, the wear does not belong to the table's
    /// offset and does not count ([`wear`]).
    fn mdi_with_wear(
        &mut self,
        block: &str,
        number: u32,
        new: impl FnOnce(Wear) -> Wear,
    ) -> Result<(), CommandError> {
        let old = self.change_wear(number, new)?;
        let sent = self.mdi(block);
        if sent.is_err() {
            self.change_wear(number, |_| old)?;
        }
        sent
    }

    /// `get error`, `get operator_display` or `get operator_text`: `OK` when there is none.
    fn next_event(&mut self, sub: &str) -> Result<Option<String>, CommandError> {
        let text = self.rsh.get_text(sub).map_err(rsh_err)?;
        Ok((!text.is_empty() && !text.eq_ignore_ascii_case("OK")).then_some(text))
    }

    /// Read errors until `get error` finds none twice running: the first `OK` can also mean
    /// that it took a message, with errors still queued behind it (observed).
    fn read_errors(&mut self, out: &mut Vec<Event>) -> Result<(), CommandError> {
        let mut none = 0;
        for _ in 0..MAX_EVENTS {
            match self.next_event("error")? {
                Some(text) => {
                    out.push(Event::Error(text));
                    none = 0;
                }
                None => none += 1,
            }
            if none == 2 {
                break;
            }
        }
        Ok(())
    }

    /// Events when the queue cannot be looked at: no error is lost, but of several messages
    /// queued at once only the last arrives (issue #71). Every `get error`,
    /// `get operator_display` and `get operator_text` takes one entry of *any* kind from
    /// LinuxCNC's queue and keeps only the newest of each kind (observed,
    /// `docs/bridge/linuxcnc-observed.md`), so an error taken by a message read is
    /// overwritten by the next one. Errors are therefore read until the queue is empty
    /// before a message is read, and again straight after it, and messages wait until
    /// [`MESSAGE_WAIT`] after a command (LinuxCNC keeps the newest one meanwhile).
    fn events_unseen(&mut self) -> Result<Vec<Event>, CommandError> {
        let mut out = Vec::new();
        self.read_errors(&mut out)?;
        if self
            .last_command
            .is_some_and(|t| t.elapsed() < MESSAGE_WAIT)
        {
            return Ok(out);
        }
        for sub in ["operator_display", "operator_text"] {
            for _ in 0..MAX_EVENTS {
                let Some(text) = self.next_event(sub)? else {
                    break;
                };
                out.push(Event::Message(text));
                self.read_errors(&mut out)?;
            }
            self.read_errors(&mut out)?;
        }
        Ok(out)
    }

    /// Ask LinuxCNC to shut down (only when `linuxcncrsh` is its display).
    pub fn shutdown(mut self) -> Result<(), CommandError> {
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
        let mut work_position = self.axis_values("rel_act_pos")?;
        let active_codes = self.values("program_codes")?;
        // In `G20` LinuxCNC answers `get pos_offset` in inches, the positions stay in the
        // machine's millimetres (observed).
        let unit = parse::LengthWords::from_codes(&active_codes).unit_mm();
        let mut work_offset = self.axis_values("pos_offset")?;
        for (axis, offset) in &mut work_offset {
            if !axis.is_rotary() {
                *offset *= unit;
            }
        }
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
        let offset_pins = tool_offset_pins(&self.capabilities.axes);
        let names: Vec<&str> = STATUS_PINS
            .into_iter()
            .chain(offset_pins.iter().map(String::as_str))
            .collect();
        let pins = self.hal.getp(&names).map_err(io_err)?;
        let pin = |i: usize| -> Option<f64> {
            pins.get(i)
                .and_then(|v| v.as_deref())
                .and_then(|s| s.parse().ok())
        };
        // `get rel_act_pos` leaves the tool offset in, against its man page (observed, issue
        // #99), and `get tool_offset` gives only Z.
        // With no offset in use (`G49`) the pins do not count: after a crash and a new start
        // they still hold the offsets from before it (observed).
        let no_offset = active_codes.iter().any(|c| c.eq_ignore_ascii_case("G49"));
        for (i, (axis, position)) in work_position.iter_mut().enumerate() {
            if no_offset {
                break;
            }
            let offset = pin(STATUS_PINS.len() + i).ok_or_else(|| {
                CommandError::Refused(format!("cannot read the tool offset of {axis:?}"))
            })?;
            *position -= offset;
        }
        let velocity = pin(0);
        let wheel = wheel::read(&mut self.hal).map_err(io_err)?;
        self.by_hand = wheel.as_ref().is_some_and(|w| w.on);
        #[allow(clippy::cast_possible_truncation)]
        let hal_motion_line = pin(4).map(|v| v.round() as i64);
        // After `set abort`, `get program_line` keeps the last line read while
        // `linuxcnc.stat.motion_line` is 0 (observed, issue #40). Similarly, after `set run`
        // or `set step` from idle, `get program_line` can report a prior run's last line, a
        // read-ahead line, or a zero-length move before motion begins while `stat.motion_line`
        // stays 0 (issue #43).
        let program_line = if self.line.is_aborted_idle(program_state) {
            0
        } else {
            let raw = self.number("program_line", 0)? as u32;
            let cmd_pos = if self.line.needs_cmd_pos(program_state) {
                Some(self.axis_values("abs_cmd_pos")?)
            } else {
                None
            };
            self.line.resolve(
                program_state,
                raw,
                cmd_pos.as_deref(),
                velocity,
                hal_motion_line,
            )
        };
        Ok(MachineStatus {
            state: parse::machine_state(estop, machine),
            mode,
            program_state,
            homed,
            machine_position,
            work_position,
            work_offset,
            velocity,
            feed_override_percent,
            rapid_override_percent: None,
            spindles: vec![SpindleStatus {
                direction,
                commanded_rpm: pin(1),
                // `spindle.0.speed-in` is in revolutions per second (motion(9)).
                actual_rpm: pin(2).map(|rps| rps * 60.0),
                revolutions: pin(3),
                override_percent: spindle_override,
                load_percent: pin(5),
            }],
            flood,
            mist,
            lid: pin(6).and_then(|state| {
                let shut = pins.get(7).and_then(Option::as_deref) == Some("TRUE");
                parse::lid(state, shut)
            }),
            wheel,
            tool: (tool != 0).then_some(tool),
            program: (!program.eq_ignore_ascii_case("NONE")).then_some(program),
            program_line,
            active_codes,
        })
    }

    fn command(&mut self, command: &Command) -> Result<(), CommandError> {
        self.last_command = Some(std::time::Instant::now());
        match command {
            Command::EmergencyStop => self.set("estop on"),
            Command::ResetEmergencyStop => self.set("estop off"),
            Command::PowerOn => self.set("machine on"),
            Command::PowerOff => self.set("machine off"),
            Command::SetMode(m) => {
                self.set(&format!("mode {}", parse::mode_word(*m)))?;
                if self.by_hand && *m == OperatingMode::Manual {
                    self.axes_by_hand()?;
                }
                Ok(())
            }
            Command::SetWheel(setting) => {
                if wheel::read(&mut self.hal).map_err(io_err)?.is_none() {
                    return Err(CommandError::Unsupported);
                }
                if *setting == WheelSetting::On(true) {
                    self.set("mode manual")?;
                    self.axes_by_hand()?;
                }
                wheel::set(&mut self.hal, setting)
            }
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
            Command::ManualDataInput(block) => self.mdi(block),
            Command::OpenProgram(path) => {
                self.set(&format!("open {path}"))?;
                self.line.on_open();
                Ok(())
            }
            Command::Run { from_line } => {
                let start_cmd = self.axis_values("abs_cmd_pos")?;
                match from_line {
                    Some(l) => self.set(&format!("run {l}"))?,
                    None => self.set("run")?,
                }
                self.single_block = false;
                self.line.on_start(start_cmd);
                Ok(())
            }
            Command::Pause => self.set("pause"),
            Command::Resume => {
                self.single_block = false;
                self.line.on_continue();
                self.resume()
            }
            Command::Step => {
                let idle =
                    parse::program_state(&self.word("program_status")?) == Some(ProgramState::Idle);
                if idle {
                    let start_cmd = self.axis_values("abs_cmd_pos")?;
                    self.set("step")?;
                    self.line.on_start(start_cmd);
                } else {
                    self.set("step")?;
                    self.line.on_continue();
                }
                self.single_block = true;
                Ok(())
            }
            Command::Abort => {
                self.set("abort")?;
                self.single_block = false;
                self.line.on_abort();
                Ok(())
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
            Command::UnlockLid => self.unlock_lid(),
            Command::Mist(on) => self.set(&format!("mist {}", if *on { "on" } else { "off" })),
            // LinuxCNC G-code and M-code references: "M61 Set Current Tool" (no tool change;
            // the offsets need a `G43` after it), "G10 L1", "G10 L10" and "G10 L20". `G43`
            // comes before `G10` within one block and has to follow it in a block of its own
            // (both observed).
            Command::ToolInPlace(tool) => self.mdi(&format!("M61 Q{tool} G43")),
            Command::SetTool(t) => {
                let w = self.words()?;
                let block = format!(
                    "G10 L1 P{} {} {} R{} Q{}",
                    t.number,
                    w.word(Axis::X, t.x_offset),
                    w.word(Axis::Z, t.z_offset),
                    w.length(t.nose_radius),
                    t.orientation
                );
                self.mdi_with_wear(&block, t.number, |_| Wear::of(t))?;
                if self.tool_in_use()? == t.number {
                    self.mdi("G43")?;
                }
                Ok(())
            }
            Command::TouchOffTool { axis, position } => {
                let axis = self.configured(*axis)?;
                let tool = self.tool_in_use()?;
                if tool == 0 {
                    return Err(CommandError::NotAllowed(tr!("no tool is in place").into()));
                }
                let word = self.words()?.word(axis, *position);
                let block = format!("G10 L10 P{tool} {word}");
                self.mdi_with_wear(&block, tool, |w| w.without(axis))?;
                self.mdi("G43")
            }
            Command::SelectWorkOffset(n) => {
                let word = usize::from(*n)
                    .checked_sub(1)
                    .and_then(|i| WORK_OFFSETS.get(i))
                    .ok_or(CommandError::Unsupported)?;
                self.mdi(word)
            }
            Command::TouchOffWork { axis, position } => {
                let axis = self.configured(*axis)?;
                let word = self.words()?.word(axis, *position);
                self.mdi(&format!("G43 G10 L20 P0 {word}"))
            }
            Command::AddTool { number, name } => {
                let name = one_line(name)?;
                self.change_table(|text, table| {
                    if !(1..=HIGHEST_TOOL).contains(number) {
                        return Err(tr!("tool numbers go from 1 to {HIGHEST_TOOL}"));
                    }
                    if table.iter().any(|t| t.number == *number) {
                        return Err(tr!("T{number} is already in the table"));
                    }
                    Ok(parse::with_tool(text, *number, name))
                })
            }
            Command::RemoveTool(number) => {
                if self.tool_in_use()? == *number {
                    return Err(CommandError::NotAllowed(tr!("T{number} is in use")));
                }
                self.change_table(|text, table| {
                    known(table, *number)?;
                    Ok(parse::without_tool(text, *number))
                })?;
                // A new tool of this number starts without wear. A line that stays belongs to
                // the old offsets and does not count.
                let _ = self.change_wear(*number, |_| Wear::default());
                Ok(())
            }
            Command::RenameTool { number, name } => {
                let name = one_line(name)?;
                self.change_table(|text, table| {
                    known(table, *number)?;
                    let new = |n| (n == *number).then(|| name.to_string());
                    Ok(parse::with_names(text, new))
                })
            }
        }
    }

    /// Every error and message, in the order LinuxCNC queued them (issue #18: IntuiGUI is
    /// the queue's only reader). See [`queue`] for how none is lost; without it, see
    /// `events_unseen`.
    fn events(&mut self) -> Result<Vec<Event>, CommandError> {
        let mut out: Vec<Event> = self
            .queue_notice
            .take()
            .map(Event::Message)
            .into_iter()
            .collect();
        for _ in 0..MAX_EVENTS {
            let Some(queue) = &mut self.queue else {
                out.extend(self.events_unseen()?);
                break;
            };
            match queue.next_kind() {
                Ok(None) => break,
                Ok(Some(Kind::Error)) => {
                    out.extend(self.next_event("error")?.map(Event::Error));
                }
                Ok(Some(Kind::Text)) => {
                    out.extend(self.next_event("operator_text")?.map(Event::Message));
                }
                Ok(Some(Kind::Display)) => {
                    out.extend(self.next_event("operator_display")?.map(Event::Message));
                }
                Err(e) => {
                    self.queue = None;
                    out.push(Event::Message(queue_lost(&e)));
                }
            }
        }
        Ok(out)
    }

    fn shut_down(&mut self) -> Result<(), CommandError> {
        if !self.capabilities.shut_down {
            return Err(CommandError::Unsupported);
        }
        if !self.status()?.at_rest() {
            return Err(CommandError::NotAllowed(
                tr!("the machine is working").into(),
            ));
        }
        self.rsh.shutdown().map_err(rsh_err)
    }

    /// LinuxCNC has ended when nobody listens on `linuxcncrsh`'s port any more.
    fn ended(&mut self) -> bool {
        std::net::TcpStream::connect(&self.address).is_err()
    }

    /// Control ports that answer on the network (issue #78, see [`exposure`]).
    fn warnings(&mut self) -> Vec<String> {
        exposure::warning(&self.exposure.open())
            .into_iter()
            .collect()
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
        let (path, _) = self.table_file()?;
        let text = read_table(&path)?;
        let mut table = parse::tool_table(&text);
        let worn = std::fs::read(wear::path(&path)).unwrap_or_default();
        let worn = wear::parse(&String::from_utf8_lossy(&worn));
        for t in &mut table {
            if let Some(w) = worn.get(&t.number) {
                w.put(t);
            }
        }
        let mut cut = false;
        for t in &mut table {
            match self.names.get(&t.number) {
                Some(full) if parse::is_cut(&t.comment, full) => {
                    t.comment.clone_from(full);
                    cut = true;
                }
                _ => {
                    self.names.insert(t.number, t.comment.clone());
                }
            }
        }
        // Put the names back once nothing writes the file: the machine is idle and the file
        // is as it was at the last look.
        let idle = cut
            && text == self.table_text
            && parse::program_state(&self.word("program_status")?) == Some(ProgramState::Idle);
        self.table_text = text;
        if idle {
            let names = &self.names;
            let whole = parse::with_names(&self.table_text, |n| names.get(&n).cloned());
            // Without the right to write it, the names stay whole on the screen only.
            let _ = file::replace(&path, &whole, None);
        }
        Ok(table)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn xz(x: f64, z: f64) -> Vec<(Axis, f64)> {
        vec![(Axis::X, x), (Axis::Z, z)]
    }

    // Reference: observed ModuLathe v2 behaviour on turn.ngc from X34 Z5 (radius 17, Z 5),
    // docs/bridge/linuxcnc-observed.md and issue #43: press 1 holds before line 1, press 2
    // reads ahead, press 3 runs line 4 `G0 X34 Z5` with zero motion (while `get program_line`
    // can already read 5), and press 4 moves on line 5 (`stat.motion_line` becomes 5).
    #[test]
    fn single_step_already_at_first_target_holds_zero_until_tool_moves() {
        let mut t = LineTracker::default();
        t.on_start(xz(17.0, 5.0));
        assert!(t.needs_cmd_pos(ProgramState::Paused));
        // Press 1: stale line 13 from previous run, no motion.
        assert_eq!(
            t.resolve(
                ProgramState::Paused,
                13,
                Some(&xz(17.0, 5.0)),
                Some(0.0),
                Some(0)
            ),
            0
        );
        // Press 2: read-ahead line 0/4, no motion.
        assert_eq!(
            t.resolve(
                ProgramState::Paused,
                0,
                Some(&xz(17.0, 5.0)),
                Some(0.0),
                Some(0)
            ),
            0
        );
        // Press 3: zero-length G0 X34 Z5; `get program_line` jumps to 5, `motion_line` stays 0.
        assert_eq!(
            t.resolve(
                ProgramState::Paused,
                5,
                Some(&xz(17.0, 5.0)),
                Some(0.0),
                Some(0)
            ),
            0
        );
        // Press 4: G1 Z0.2 moves Z to 0.2; after settling, `motion.program-line` is 0 again,
        // `cmd_pos` moved, and `raw_line` (5) is reported.
        assert_eq!(
            t.resolve(
                ProgramState::Paused,
                5,
                Some(&xz(17.0, 0.2)),
                Some(0.0),
                Some(0)
            ),
            5
        );
        assert!(!t.needs_cmd_pos(ProgramState::Paused));
    }

    // Reference: observed ModuLathe v2 behaviour on turn.ngc starting at X40 Z20 (issue #43):
    // read-ahead presses keep `stat.motion_line` at 0 even when `get program_line` already
    // names 4, and the first move to X34 Z5 reports line 4.
    #[test]
    fn single_step_from_away_ignores_read_ahead_until_motion() {
        let mut t = LineTracker::default();
        t.on_start(xz(20.0, 20.0));
        assert_eq!(
            t.resolve(
                ProgramState::Paused,
                0,
                Some(&xz(20.0, 20.0)),
                Some(0.0),
                Some(0)
            ),
            0
        );
        assert_eq!(
            t.resolve(
                ProgramState::Paused,
                4,
                Some(&xz(20.0, 20.0)),
                Some(0.0),
                Some(0)
            ),
            0
        );
        assert_eq!(
            t.resolve(
                ProgramState::Paused,
                4,
                Some(&xz(17.0, 5.0)),
                Some(0.0),
                Some(0)
            ),
            4
        );
    }

    // Reference: motion(9) `motion.program-line` and `motion.current-vel`: while a move is in
    // flight (including a closed move returning to the start point), HAL reports execution
    // immediately even before final position changes.
    #[test]
    fn hal_motion_line_or_velocity_releases_tracker_mid_move() {
        let mut t = LineTracker::default();
        t.on_start(xz(17.0, 5.0));
        assert_eq!(
            t.resolve(
                ProgramState::Paused,
                5,
                Some(&xz(17.0, 5.0)),
                Some(20.0),
                Some(4)
            ),
            4
        );
        assert!(!t.needs_cmd_pos(ProgramState::Paused));
    }

    // Reference: docs/bridge/linuxcnc-observed.md (issue #40) and zero-motion program ending
    // in idle: abort suppresses the last read line while idle, and a program with no motion
    // keeps line 0 even after finishing to idle.
    #[test]
    fn abort_and_zero_motion_idle_keep_zero() {
        let mut t = LineTracker::default();
        t.on_start(xz(17.0, 5.0));
        assert_eq!(
            t.resolve(
                ProgramState::Idle,
                13,
                Some(&xz(17.0, 5.0)),
                Some(0.0),
                Some(0)
            ),
            0
        );
        t.on_abort();
        assert!(!t.needs_cmd_pos(ProgramState::Idle));
        assert_eq!(
            t.resolve(ProgramState::Idle, 13, None, Some(0.0), Some(0)),
            0
        );
        // Re-starting with a 1-line move that finishes to idle before first poll still reports.
        t.on_start(xz(17.0, 5.0));
        assert_eq!(
            t.resolve(
                ProgramState::Idle,
                4,
                Some(&xz(17.0, 0.2)),
                Some(0.0),
                Some(0)
            ),
            4
        );
    }
}
