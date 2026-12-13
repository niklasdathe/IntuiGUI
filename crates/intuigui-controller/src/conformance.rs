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
    Axis, Command, Event, MachineState, MachineStatus, OperatingMode, ProgramState,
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

/// Compare a backend's checkpoints with the reference. Returns every difference.
pub fn differences(reference: &[Checkpoint], got: &[Checkpoint]) -> Vec<String> {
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
            d.push(format!("{}: expected {r:?}, got {g:?}", r.step));
        }
    }
    d
}
