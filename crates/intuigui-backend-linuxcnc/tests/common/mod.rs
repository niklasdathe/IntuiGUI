//! Starting LinuxCNC on the sim for the live tests.
#![allow(dead_code)]

use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Proc, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use intuigui_backend_linuxcnc::LinuxCnc;
use intuigui_controller::Controller;
use intuigui_protocol::{Axis, MachineStatus};

/// A running LinuxCNC, stopped on drop.
pub struct Sim {
    child: Child,
    lcnc: PathBuf,
    ini: PathBuf,
}

impl Drop for Sim {
    fn drop(&mut self) {
        // SIGTERM lets the `linuxcnc` script shut its servers and HAL down itself; a
        // SIGKILL leaves `linuxcncsvr` and the port behind for the next test.
        let _ = Proc::new("kill")
            .args(["-TERM", &self.child.id().to_string()])
            .status();
        let t0 = Instant::now();
        while matches!(self.child.try_wait(), Ok(None)) && t0.elapsed() < Duration::from_secs(5) {
            sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        // The script does not stop `linuxcncsvr` and the display (`linuxcncrsh`) when it
        // is signalled; they are ours by the staged ini path on their command line.
        let _ = Proc::new("pkill")
            .args(["-f", &self.ini.display().to_string()])
            .status();
        sleep(Duration::from_millis(500));
        // Whatever is left of realtime and HAL.
        let _ = Proc::new(self.lcnc.join("scripts/realtime"))
            .arg("stop")
            .env("LD_LIBRARY_PATH", self.lcnc.join("lib"))
            .env(
                "RTAPI_UID",
                std::env::var("RTAPI_UID").unwrap_or_else(|_| "65534".into()),
            )
            .output();
    }
}

/// `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`.
pub fn env_dirs() -> Option<(PathBuf, PathBuf)> {
    let lcnc = std::env::var_os("LINUXCNC_DIR")?;
    let sim = std::env::var_os("LINUXCNC_LATHE_SIM_DIR")?;
    Some((lcnc.into(), sim.into()))
}

/// Paths the LinuxCNC Python tools need.
pub fn python_env(cmd: &mut Proc, lcnc: &Path) {
    cmd.env("LD_LIBRARY_PATH", lcnc.join("lib"))
        .env("PYTHONPATH", lcnc.join("lib/python"));
}

/// Stage the sim's headless ModuLathe ini with `DISPLAY = linuxcncrsh`, using the sim's
/// own staging helper, and start LinuxCNC.
pub fn start_sim(lcnc: &Path, sim: &Path, work: &Path) -> Sim {
    start_sim_with(lcnc, sim, work, "linuxcncrsh")
}

/// [`start_sim`] with another `DISPLAY` line.
pub fn start_sim_with(lcnc: &Path, sim: &Path, work: &Path, display: &str) -> Sim {
    stage_sim(sim, work, display);
    start_staged(lcnc, work, &lcnc.join("bin"))
}

/// Write the sim's headless ModuLathe configuration to `work`, as `m.ini`.
pub fn stage_sim(sim: &Path, work: &Path, display: &str) {
    stage_machine(sim, work, display, "modulathe_v2");
}

/// [`stage_sim`] for another machine of the sim, by its folder in `configs/`.
pub fn stage_machine(sim: &Path, work: &Path, display: &str, machine: &str) {
    let configs = sim.join("configs").join(machine);
    std::fs::create_dir_all(work).unwrap_or(());
    let tool = work.join("tool.tbl");
    std::fs::copy(configs.join("tool.tbl"), &tool).unwrap_or(0);
    std::fs::write(work.join("m.var"), "").unwrap_or(());
    let script = format!(
        "import sys; sys.path.insert(0, {runner:?}); import run_headless as rh; \
         rh.stage_headless_ini({src:?}, {dst:?}, display_cmd={display:?}, \
         param_file={var:?}, tool_table={tool:?})",
        runner = sim.join("runner").display().to_string(),
        src = configs
            .join(format!("{machine}_headless.ini"))
            .display()
            .to_string(),
        dst = work.join("m.ini").display().to_string(),
        var = work.join("m.var").display().to_string(),
        tool = tool.display().to_string(),
    );
    let staged = Proc::new("python3").args(["-c", &script]).status();
    assert!(
        staged.is_ok_and(|s| s.success()),
        "staging the sim ini failed"
    );
}

/// Start LinuxCNC on the configuration [`stage_sim`] wrote, with the folder `programs`
/// first in its `PATH`.
pub fn start_staged(lcnc: &Path, work: &Path, programs: &Path) -> Sim {
    assert!(
        TcpStream::connect("127.0.0.1:5007").is_err(),
        "a LinuxCNC is already listening on 5007; stop it first"
    );
    let mut cmd = Proc::new(lcnc.join("scripts/linuxcnc"));
    cmd.arg(work.join("m.ini"))
        .current_dir(work)
        .env_remove("DISPLAY")
        .env(
            "PATH",
            format!(
                "{}:{}:{}:{}",
                programs.display(),
                lcnc.join("bin").display(),
                lcnc.join("scripts").display(),
                std::env::var("PATH").unwrap_or_default()
            ),
        )
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    python_env(&mut cmd, lcnc);
    if std::env::var_os("RTAPI_UID").is_none() {
        cmd.env("RTAPI_UID", "65534");
    }
    let child = cmd
        .spawn()
        .unwrap_or_else(|e| panic!("cannot start linuxcnc: {e}"));
    let sim = Sim {
        child,
        lcnc: lcnc.to_path_buf(),
        ini: work.join("m.ini"),
    };
    let t0 = Instant::now();
    while TcpStream::connect("127.0.0.1:5007").is_err() {
        assert!(
            t0.elapsed() < Duration::from_secs(60),
            "linuxcncrsh did not come up"
        );
        sleep(Duration::from_millis(200));
    }
    sim
}

fn axis_list(v: &[(Axis, f64)]) -> Vec<f64> {
    v.iter().map(|(_, x)| *x).collect()
}

fn close(a: &[f64], b: &serde_json::Value, what: &str) {
    let b: Vec<f64> = b
        .as_array()
        .map(|v| v.iter().filter_map(|x| x.as_f64()).collect())
        .unwrap_or_default();
    assert_eq!(a.len(), b.len(), "{what}: {a:?} vs {b:?}");
    for (x, y) in a.iter().zip(&b) {
        assert!((x - y).abs() < 1e-6, "{what}: backend {a:?}, oracle {b:?}");
    }
}

/// Compare a backend snapshot with an oracle snapshot (`stat.py`/`grpc_oracle.py` keys), field by field.
pub fn compare(step: &str, s: &MachineStatus, o: &serde_json::Value) {
    let name = |v: &dyn core::fmt::Debug| format!("{v:?}");
    assert_eq!(
        name(&s.state),
        o["state"].as_str().unwrap_or(""),
        "{step}: state"
    );
    assert_eq!(
        name(&s.mode),
        o["mode"].as_str().unwrap_or(""),
        "{step}: mode"
    );
    assert_eq!(
        name(&s.program_state),
        o["program_state"].as_str().unwrap_or(""),
        "{step}: program state"
    );
    let homed: Vec<bool> = s.homed.iter().map(|(_, h)| *h).collect();
    let o_homed: Vec<bool> = o["homed"]
        .as_array()
        .map(|v| v.iter().filter_map(|x| x.as_bool()).collect())
        .unwrap_or_default();
    assert_eq!(homed, o_homed, "{step}: homed");
    close(
        &axis_list(&s.machine_position),
        &o["machine_position"],
        step,
    );
    close(&axis_list(&s.work_position), &o["work_position"], step);
    close(&axis_list(&s.work_offset), &o["work_offset"], step);
    assert!(
        (s.feed_override_percent - o["feed_override_percent"].as_f64().unwrap_or(-1.0)).abs()
            < 1e-6,
        "{step}: feed override"
    );
    assert_eq!(
        name(&s.spindles[0].direction),
        o["spindle_direction"].as_str().unwrap_or(""),
        "{step}: spindle direction"
    );
    assert_eq!(
        s.flood,
        o["flood"].as_bool().unwrap_or(!s.flood),
        "{step}: flood"
    );
    assert_eq!(
        s.tool.unwrap_or(0) as i64,
        o["tool"].as_i64().unwrap_or(-1),
        "{step}: tool"
    );
    assert_eq!(
        s.program.as_deref(),
        o["program"].as_str(),
        "{step}: program file"
    );
}

/// Wait until the machine stands still, then long enough for an oracle's status cache
/// (linuxcnc-grpc) to refresh, and read again. Comparing while the axes still decelerate (after a
/// pause) compares two different moments.
pub fn settled(c: &mut LinuxCnc) -> MachineStatus {
    let mut last = c.status().unwrap_or_else(|e| panic!("{e}"));
    let t0 = Instant::now();
    loop {
        sleep(Duration::from_millis(100));
        let s = c.status().unwrap_or_else(|e| panic!("{e}"));
        if s.machine_position == last.machine_position && s.velocity.unwrap_or(0.0) == 0.0 {
            break;
        }
        assert!(
            t0.elapsed() < Duration::from_secs(10),
            "machine does not settle"
        );
        last = s;
    }
    sleep(Duration::from_millis(300));
    c.status().unwrap_or_else(|e| panic!("{e}"))
}
