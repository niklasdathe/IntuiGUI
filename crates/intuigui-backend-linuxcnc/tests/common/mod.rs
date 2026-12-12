//! Starting LinuxCNC on the sim for the live tests.
#![allow(dead_code)]

use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Proc, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

/// A running LinuxCNC, stopped on drop.
pub struct Sim {
    child: Child,
    lcnc: PathBuf,
}

impl Drop for Sim {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // `linuxcnc` leaves realtime and HAL behind when killed; its own script cleans up.
        let _ = Proc::new(self.lcnc.join("scripts/realtime"))
            .arg("stop")
            .env("LD_LIBRARY_PATH", self.lcnc.join("lib"))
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
    std::fs::create_dir_all(work).unwrap_or(());
    let tool = work.join("tool.tbl");
    std::fs::copy(sim.join("configs/modulathe_v2/tool.tbl"), &tool).unwrap_or(0);
    std::fs::write(work.join("m.var"), "").unwrap_or(());
    let script = format!(
        "import sys; sys.path.insert(0, {runner:?}); import run_headless as rh; \
         rh.stage_headless_ini({src:?}, {dst:?}, display_cmd='linuxcncrsh', \
         param_file={var:?}, tool_table={tool:?})",
        runner = sim.join("runner").display().to_string(),
        src = sim
            .join("configs/modulathe_v2/modulathe_v2_headless.ini")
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

    let mut cmd = Proc::new(lcnc.join("scripts/linuxcnc"));
    cmd.arg(work.join("m.ini"))
        .current_dir(work)
        .env_remove("DISPLAY")
        .env(
            "PATH",
            format!(
                "{}:{}:{}",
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
