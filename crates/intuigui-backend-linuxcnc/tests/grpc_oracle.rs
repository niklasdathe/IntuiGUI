//! The LinuxCNC backend against linuxcnc-grpc, a second, independent client of LinuxCNC
//! (roadmap phases 1.3–1.4).
//!
//! Reference: linuxcnc-grpc 1.1.0 (MIT, `pip install linuxcnc-grpc`), read through its
//! published `linuxcnc.proto` by `tests/oracle/grpc_oracle.py`.
//!
//! 1. Status: after each step of a session driven by this backend, its snapshot equals
//!    linuxcnc-grpc's `GetStatus` field by field (server with `--error-channel off`, so
//!    it takes no errors away from the backend; see issue #18).
//! 2. Commands (differential): the conformance session sent through linuxcnc-grpc's
//!    `SendCommand` on a fresh LinuxCNC gives the same checkpoints as the recording made
//!    through this backend.
//!
//! Needs `LINUXCNC_DIR`, `LINUXCNC_LATHE_SIM_DIR` and `LINUXCNC_GRPC_VENV` (a Python
//! environment with linuxcnc-grpc); skips without `LINUXCNC_DIR`, fails without the venv.

mod common;

use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Proc, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use common::{compare, env_dirs, python_env, settled, start_sim};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_controller::Controller;
use intuigui_controller::conformance::{self, Checkpoint};
use intuigui_protocol::{Axis, Command, MachineState, MachineStatus, OperatingMode, ProgramState};

const ADDR: &str = "127.0.0.1:50051";

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn venv() -> PathBuf {
    std::env::var_os("LINUXCNC_GRPC_VENV")
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("LINUXCNC_GRPC_VENV is not set"))
}

fn conformance_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../intuigui-controller/tests/reference/conformance")
}

fn start_server(lcnc: &Path, error_channel: &str) -> Server {
    let mut cmd = Proc::new(venv().join("bin/linuxcnc-grpc"));
    cmd.args([
        "--host",
        "127.0.0.1",
        "--port",
        "50051",
        "--error-channel",
        error_channel,
    ])
    .arg("--nc-files")
    .arg(conformance_dir())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    python_env(&mut cmd, lcnc);
    let server = Server(cmd.spawn().unwrap_or_else(|e| panic!("linuxcnc-grpc: {e}")));
    let t0 = Instant::now();
    while TcpStream::connect(ADDR).is_err() {
        assert!(
            t0.elapsed() < Duration::from_secs(30),
            "linuxcnc-grpc did not come up"
        );
        sleep(Duration::from_millis(200));
    }
    // Give the server time to attach to LinuxCNC's status channel.
    sleep(Duration::from_secs(1));
    server
}

fn grpc(lcnc: &Path, args: &[&str]) -> Vec<u8> {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/oracle/grpc_oracle.py");
    let mut cmd = Proc::new(venv().join("bin/python3"));
    cmd.arg(script).args(args);
    python_env(&mut cmd, lcnc);
    let out = cmd
        .output()
        .unwrap_or_else(|e| panic!("grpc_oracle.py: {e}"));
    assert!(
        out.status.success(),
        "grpc_oracle.py {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn snapshot(lcnc: &Path) -> serde_json::Value {
    serde_json::from_slice(&grpc(lcnc, &["status", ADDR, "XZ"])).unwrap_or_default()
}

fn wait_for(c: &mut LinuxCnc, what: &str, pred: impl Fn(&MachineStatus) -> bool) -> MachineStatus {
    let t0 = Instant::now();
    loop {
        let s = c.status().unwrap_or_else(|e| panic!("status: {e}"));
        if pred(&s) {
            return s;
        }
        assert!(t0.elapsed() < Duration::from_secs(60), "timed out: {what}");
        sleep(Duration::from_millis(50));
    }
}

fn step(c: &mut LinuxCnc, cmd: Command) {
    c.command(&cmd).unwrap_or_else(|e| panic!("{cmd:?}: {e}"));
}

#[test]
fn backend_agrees_with_linuxcnc_grpc() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let program = conformance_dir().join("turn.ngc").display().to_string();

    // 1. Status, field by field, over a session driven by the backend.
    {
        let _sim = start_sim(&lcnc, &sim, &std::env::temp_dir().join("intuigui-grpc-1"));
        let _server = start_server(&lcnc, "off");
        let mut c = LinuxCnc::connect(&LinuxCncConfig {
            linuxcnc_bin: Some(lcnc.join("bin")),
            ..LinuxCncConfig::default()
        })
        .unwrap_or_else(|e| panic!("connect: {e}"));
        let s = settled(&mut c);
        compare("start", &s, &snapshot(&lcnc));
        step(&mut c, Command::ResetEmergencyStop);
        step(&mut c, Command::PowerOn);
        wait_for(&mut c, "on", |s| s.state == MachineState::On);
        let s = settled(&mut c);
        compare("power on", &s, &snapshot(&lcnc));
        step(&mut c, Command::SetMode(OperatingMode::Manual));
        step(&mut c, Command::HomeAll);
        wait_for(&mut c, "homed", |s| s.homed.iter().all(|(_, h)| *h));
        let s = settled(&mut c);
        compare("homed", &s, &snapshot(&lcnc));
        step(&mut c, Command::SetMode(OperatingMode::ManualDataInput));
        step(&mut c, Command::ManualDataInput("G0 X10 Z-5".into()));
        wait_for(&mut c, "mdi", |s| {
            s.program_state == ProgramState::Idle
                && s.machine_position
                    .iter()
                    .any(|(a, z)| *a == Axis::Z && (z + 5.0).abs() < 1e-3)
        });
        let s = settled(&mut c);
        compare("after MDI", &s, &snapshot(&lcnc));
        step(&mut c, Command::SetMode(OperatingMode::Automatic));
        step(&mut c, Command::OpenProgram(program.clone()));
        step(&mut c, Command::Run { from_line: None });
        wait_for(&mut c, "running", |s| {
            s.program_state == ProgramState::Running
        });
        step(&mut c, Command::Pause);
        wait_for(&mut c, "paused", |s| {
            s.program_state == ProgramState::Paused
        });
        let s = settled(&mut c);
        compare("paused", &s, &snapshot(&lcnc));
        step(&mut c, Command::Abort);
        wait_for(&mut c, "aborted", |s| s.program_state == ProgramState::Idle);
        let s = settled(&mut c);
        compare("aborted", &s, &snapshot(&lcnc));
        let _ = c.shutdown();
    }

    // 2. The conformance session sent through linuxcnc-grpc on a fresh LinuxCNC.
    let _sim = start_sim(&lcnc, &sim, &std::env::temp_dir().join("intuigui-grpc-2"));
    let _server = start_server(&lcnc, "always");
    let got: Vec<Checkpoint> =
        serde_json::from_slice(&grpc(&lcnc, &["scenario", ADDR, &program])).unwrap_or_default();
    let text = std::fs::read_to_string(conformance_dir().join("modulathe_v2.json"))
        .unwrap_or_else(|e| panic!("{e}"));
    let reference: Vec<Checkpoint> = serde_json::from_str(&text).unwrap_or_default();
    let d = conformance::differences(&reference, &got);
    assert!(
        d.is_empty(),
        "linuxcnc-grpc vs recording:\n{}",
        d.join("\n")
    );
}
