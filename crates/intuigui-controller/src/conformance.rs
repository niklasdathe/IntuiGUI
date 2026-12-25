//! The conformance suite: one scripted session every backend must get through with the
//! same observable results (roadmap phase 1.2/1.5).
//!
//! The expected results are not written by hand: they are recorded from LinuxCNC on the
//! simulator (`tests/reference/conformance/`), after the LinuxCNC backend itself was
//! checked field by field against `linuxcnc.stat`. So LinuxCNC is the reference every
//! other backend (the mock backend now, a future Rust controller later) is held to.

use std::thread::sleep;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::Controller;
use intuigui_protocol::{
    Axis, Command, CommandError, Event, MachineState, MachineStatus, OperatingMode, ProgramState,
    ToolValues,
};

/// What is compared at each checkpoint: the operator-visible state, not timing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Checkpoint {
    /// Step name.
    pub step: String,
    /// Machine state.
    pub state: MachineState,
    /// Operating mode.
    pub mode: OperatingMode,
    /// Interpreter state.
    pub program_state: ProgramState,
    /// Every configured axis homed.
    pub all_homed: bool,
    /// Machine position, rounded to 1 µm.
    pub machine_position: Vec<(Axis, f64)>,
    /// Whether an error event arrived since the previous checkpoint.
    pub error_reported: bool,
}

impl Checkpoint {
    fn from_status(step: &str, s: &MachineStatus, error_reported: bool) -> Checkpoint {
        Checkpoint {
            step: step.into(),
            state: s.state,
            mode: s.mode,
            program_state: s.program_state,
            all_homed: s.homed.iter().all(|(_, h)| *h),
            machine_position: s
                .machine_position
                .iter()
                .map(|(a, x)| (*a, (x * 1000.0).round() / 1000.0))
                .collect(),
            error_reported,
        }
    }
}

/// How the scenario reaches its steps.
#[derive(Debug, Clone)]
pub struct Scenario {
    /// A program file the controller can open (`tests/reference/conformance/turn.ngc`).
    pub program: String,
    /// Longest wait for one step.
    pub timeout: Duration,
    /// Pause between status polls.
    pub poll: Duration,
}

/// Why the scenario stopped.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    /// Step that failed.
    pub step: String,
    /// What went wrong.
    pub reason: String,
}

fn fail(step: &str, reason: impl Into<String>) -> Failure {
    Failure {
        step: step.into(),
        reason: reason.into(),
    }
}

/// Run the scripted session on a controller and return its checkpoints.
///
/// Steps: start; reset E-stop and power on; home (manual mode); MDI `G0 X10 Z-5`; MDI
/// `G0 X9999` (past every lathe's X travel: must be refused with an error event);
/// automatic mode, open, run, pause; abort.
pub fn run(c: &mut dyn Controller, sc: &Scenario) -> Result<Vec<Checkpoint>, Failure> {
    let mut out = Vec::new();
    let mut errors = false;

    let status = |c: &mut dyn Controller, step: &str| -> Result<MachineStatus, Failure> {
        c.status().map_err(|e| fail(step, e.to_string()))
    };
    let drain = |c: &mut dyn Controller, step: &str, errors: &mut bool| -> Result<(), Failure> {
        for e in c.events().map_err(|e| fail(step, e.to_string()))? {
            if matches!(e, Event::Error(_)) {
                *errors = true;
            }
        }
        Ok(())
    };
    let send = |c: &mut dyn Controller, step: &str, cmd: Command| -> Result<(), Failure> {
        c.command(&cmd)
            .map_err(|e| fail(step, format!("{cmd:?}: {e}")))
    };
    let wait = |c: &mut dyn Controller,
                step: &str,
                pred: &dyn Fn(&MachineStatus) -> bool|
     -> Result<MachineStatus, Failure> {
        let t0 = Instant::now();
        loop {
            let s = c.status().map_err(|e| fail(step, e.to_string()))?;
            if pred(&s) {
                return Ok(s);
            }
            if t0.elapsed() > sc.timeout {
                return Err(fail(step, format!("timed out in {s:?}")));
            }
            sleep(sc.poll);
        }
    };

    let s = status(c, "start")?;
    drain(c, "start", &mut errors)?;
    out.push(Checkpoint::from_status("start", &s, false));

    send(c, "power on", Command::ResetEmergencyStop)?;
    send(c, "power on", Command::PowerOn)?;
    let s = wait(c, "power on", &|s| s.state == MachineState::On)?;
    out.push(Checkpoint::from_status("power on", &s, false));

    send(c, "homed", Command::SetMode(OperatingMode::Manual))?;
    send(c, "homed", Command::HomeAll)?;
    let s = wait(c, "homed", &|s| s.homed.iter().all(|(_, h)| *h))?;
    out.push(Checkpoint::from_status("homed", &s, false));

    send(
        c,
        "mdi move",
        Command::SetMode(OperatingMode::ManualDataInput),
    )?;
    send(c, "mdi move", Command::ManualDataInput("G0 X10 Z-5".into()))?;
    // Wait for the move to end, not only for Z to arrive: a controller may report idle
    // while an MDI move still runs, and the last µm of X can trail Z's.
    let s = wait(c, "mdi move", &|s| {
        s.program_state == ProgramState::Idle
            && s.velocity.unwrap_or(0.0) == 0.0
            && s.machine_position
                .iter()
                .any(|(a, x)| *a == Axis::Z && (x + 5.0).abs() < 1e-3)
    })?;
    errors = false;
    drain(c, "mdi move", &mut errors)?;
    out.push(Checkpoint::from_status("mdi move", &s, errors));

    errors = false;
    let _refused = c.command(&Command::ManualDataInput("G0 X9999".into()));
    sleep(sc.poll * 6);
    let s = wait(c, "refused move", &|s| {
        s.program_state == ProgramState::Idle
    })?;
    drain(c, "refused move", &mut errors)?;
    out.push(Checkpoint::from_status("refused move", &s, errors));

    send(c, "paused", Command::SetMode(OperatingMode::Automatic))?;
    send(c, "paused", Command::OpenProgram(sc.program.clone()))?;
    send(c, "paused", Command::Run { from_line: None })?;
    wait(c, "paused", &|s| s.program_state == ProgramState::Running)?;
    send(c, "paused", Command::Pause)?;
    let s = wait(c, "paused", &|s| s.program_state == ProgramState::Paused)?;
    // Where the pause lands depends on timing, so the position is not compared here.
    let mut cp = Checkpoint::from_status("paused", &s, false);
    cp.machine_position.clear();
    out.push(cp);

    send(c, "aborted", Command::Abort)?;
    let s = wait(c, "aborted", &|s| s.program_state == ProgramState::Idle)?;
    let mut cp = Checkpoint::from_status("aborted", &s, false);
    cp.machine_position.clear();
    out.push(cp);
    Ok(out)
}

/// What is compared after each step of [`run_setup`]: the tool in place, the offsets and
/// what the position reads with them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SetupCheckpoint {
    /// Step name.
    pub step: String,
    /// Tool in place.
    pub tool: Option<u32>,
    /// Number of the active work offset (1 = `G54`).
    pub work_offset_number: Option<u8>,
    /// The active work offset, rounded to 1 µm like every length here.
    pub work_offset: Vec<(Axis, f64)>,
    /// Machine position.
    pub machine_position: Vec<(Axis, f64)>,
    /// Position with the work offset and the tool's offset.
    pub work_position: Vec<(Axis, f64)>,
    /// Tools 1 and 2 in the table.
    pub tools: Vec<ToolValues>,
    /// Whether the controller refused the step or reported an error.
    pub refused: bool,
}

/// The commands of [`run_setup`], one step each. `X` typed as a block is a diameter in `G7`
/// and lengths are inches in `G20`; the commands themselves always give radii in
/// millimetres, so the steps in `G8` and `G20` must come out alike.
fn setup_steps() -> Vec<(&'static str, Command)> {
    let block = |b: &str| Command::ManualDataInput(b.into());
    let touch_tool = |axis, position| Command::TouchOffTool { axis, position };
    let touch_work = |axis, position| Command::TouchOffWork { axis, position };
    let tool_2 = ToolValues {
        number: 2,
        x_offset: 1.25,
        z_offset: -3.5,
        x_wear: 0.0,
        z_wear: 0.0,
        nose_radius: 0.2,
        orientation: 3,
    };
    vec![
        ("move to the part", block("G7 G0 X20 Z-5")),
        ("tool 1 in place", Command::ToolInPlace(1)),
        ("tool 1 touches a diameter", touch_tool(Axis::X, 12.5)),
        ("tool 1 touches the face", touch_tool(Axis::Z, 0.0)),
        ("write tool 2", Command::SetTool(tool_2)),
        ("tool 2 in place", Command::ToolInPlace(2)),
        (
            "write the tool in place",
            Command::SetTool(ToolValues {
                x_offset: 1.5,
                ..tool_2
            }),
        ),
        (
            "wear on the tool in place",
            Command::SetTool(ToolValues {
                x_offset: 1.52,
                x_wear: 0.02,
                z_offset: -3.55,
                z_wear: -0.05,
                ..tool_2
            }),
        ),
        ("touch-off clears its wear", touch_tool(Axis::X, 8.0)),
        ("second zero point", Command::SelectWorkOffset(2)),
        ("zero on the face", touch_work(Axis::Z, 1.5)),
        ("zero across", touch_work(Axis::X, 10.0)),
        ("move with both offsets", block("G0 X30 Z2")),
        ("first zero point again", Command::SelectWorkOffset(1)),
        ("radius mode", block("G8")),
        ("touch in radius mode", touch_tool(Axis::X, 11.0)),
        ("inch mode", block("G7 G20")),
        ("touch in inch mode", touch_tool(Axis::X, 12.7)),
        ("zero in inch mode", touch_work(Axis::Z, 2.0)),
        ("millimetres again", block("G21")),
        ("offsets off", block("G49")),
        ("zero with the offsets off", touch_work(Axis::Z, 0.0)),
        ("a tool the table lacks", Command::ToolInPlace(40)),
        ("no tool", Command::ToolInPlace(0)),
    ]
}

/// Run the scripted set-up session (tool in place, touch-off, zero points) on a controller
/// in emergency stop and return its checkpoints.
pub fn run_setup(c: &mut dyn Controller, sc: &Scenario) -> Result<Vec<SetupCheckpoint>, Failure> {
    let mut out = Vec::new();
    let settle = |c: &mut dyn Controller, step: &str| -> Result<MachineStatus, Failure> {
        let t0 = Instant::now();
        let mut last = c.status().map_err(|e| fail(step, e.to_string()))?;
        let mut same = 0;
        // A controller may take a moment to start a block and to show its result.
        while same < 4 {
            sleep(sc.poll);
            let s = c.status().map_err(|e| fail(step, e.to_string()))?;
            let still = s.program_state == ProgramState::Idle && s.velocity.unwrap_or(0.0) == 0.0;
            same = if still && s == last { same + 1 } else { 0 };
            last = s;
            if t0.elapsed() > sc.timeout {
                return Err(fail(step, format!("does not settle: {last:?}")));
            }
        }
        Ok(last)
    };
    for cmd in [
        Command::ResetEmergencyStop,
        Command::PowerOn,
        Command::SetMode(OperatingMode::Manual),
        Command::HomeAll,
    ] {
        c.command(&cmd)
            .map_err(|e| fail("start", format!("{cmd:?}: {e}")))?;
        settle(c, "start")?;
    }
    let t0 = Instant::now();
    while !c
        .status()
        .is_ok_and(|s| s.homed.iter().all(|(_, homed)| *homed))
    {
        if t0.elapsed() > sc.timeout {
            return Err(fail("start", "not homed"));
        }
        sleep(sc.poll);
    }
    c.command(&Command::SetMode(OperatingMode::ManualDataInput))
        .map_err(|e| fail("start", e.to_string()))?;
    c.events().map_err(|e| fail("start", e.to_string()))?;

    let micron = |v: f64| (v * 1000.0).round() / 1000.0 + 0.0;
    let round = |v: &[(Axis, f64)]| v.iter().map(|(a, x)| (*a, micron(*x))).collect();
    for (step, cmd) in setup_steps() {
        // A controller may refuse at once, report an error event, or both.
        let refused = match c.command(&cmd) {
            Ok(()) => false,
            Err(CommandError::Refused(_)) => true,
            Err(e) => return Err(fail(step, format!("{cmd:?}: {e}"))),
        };
        let s = settle(c, step)?;
        let table = c.tool_table().map_err(|e| fail(step, e.to_string()))?;
        let events = c.events().map_err(|e| fail(step, e.to_string()))?;
        out.push(SetupCheckpoint {
            step: step.into(),
            tool: s.tool,
            work_offset_number: s.work_offset_number(),
            work_offset: round(&s.work_offset),
            machine_position: round(&s.machine_position),
            work_position: round(&s.work_position),
            tools: table
                .iter()
                .filter(|t| t.number == 1 || t.number == 2)
                .map(|t| ToolValues {
                    number: t.number,
                    x_offset: micron(t.x_offset),
                    z_offset: micron(t.z_offset),
                    x_wear: micron(t.x_wear),
                    z_wear: micron(t.z_wear),
                    nose_radius: micron(t.nose_radius),
                    orientation: t.orientation.unwrap_or(0),
                })
                .collect(),
            refused: refused || events.iter().any(|e| matches!(e, Event::Error(_))),
        });
    }
    Ok(out)
}

/// A checkpoint of either session.
pub trait Named: PartialEq + core::fmt::Debug {
    /// The step it was taken after.
    fn step(&self) -> &str;
}

impl Named for Checkpoint {
    fn step(&self) -> &str {
        &self.step
    }
}

impl Named for SetupCheckpoint {
    fn step(&self) -> &str {
        &self.step
    }
}

/// Compare a backend's checkpoints with the reference. Returns every difference.
pub fn differences<C: Named>(reference: &[C], got: &[C]) -> Vec<String> {
    let mut d = Vec::new();
    if reference.len() != got.len() {
        d.push(format!(
            "{} checkpoints, reference has {}",
            got.len(),
            reference.len()
        ));
    }
    for (r, g) in reference.iter().zip(got) {
        if r != g {
            d.push(format!("{}: expected {r:?}, got {g:?}", r.step()));
        }
    }
    d
}
