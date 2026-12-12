//! Records, and then holds LinuxCNC to, the conformance reference (roadmap phase 1.5).
//!
//! Reference: LinuxCNC 2.10 itself on the ModuLathe v2 of `linuxcnc-lathe-sim`, through
//! this backend, which `live_sim.rs` checks field by field against `linuxcnc.stat`. The
//! recorded file `tests/reference/conformance/modulathe_v2.json` (in the controller
//! crate) is what every other backend must reproduce. Re-record with
//! `INTUIGUI_RECORD_CONFORMANCE=1`; otherwise the run must match the file.
//!
//! Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.

mod common;

use std::path::Path;
use std::time::Duration;

use common::{env_dirs, start_sim};
use intuigui_backend_linuxcnc::{LinuxCnc, LinuxCncConfig};
use intuigui_controller::conformance::{self, Checkpoint, Scenario};

fn reference_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../intuigui-controller/tests/reference/conformance")
}

#[test]
fn linuxcnc_reproduces_the_conformance_reference() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    let work = std::env::temp_dir().join("intuigui-conformance");
    let _sim = start_sim(&lcnc, &sim, &work);
    let mut c = LinuxCnc::connect(&LinuxCncConfig {
        linuxcnc_bin: Some(lcnc.join("bin")),
        ..LinuxCncConfig::default()
    })
    .unwrap_or_else(|e| panic!("connect: {e}"));
    let sc = Scenario {
        program: reference_dir().join("turn.ngc").display().to_string(),
        timeout: Duration::from_secs(60),
        poll: Duration::from_millis(50),
    };
    let got = conformance::run(&mut c, &sc).unwrap_or_else(|f| panic!("{f:?}"));
    let _ = c.shutdown();

    let file = reference_dir().join("modulathe_v2.json");
    if std::env::var_os("INTUIGUI_RECORD_CONFORMANCE").is_some() {
        let text = serde_json::to_string_pretty(&got).unwrap_or_default();
        std::fs::write(&file, text + "\n").unwrap_or_else(|e| panic!("write: {e}"));
        eprintln!("recorded {}", file.display());
        return;
    }
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("read: {e}"));
    let reference: Vec<Checkpoint> =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse: {e}"));
    let d = conformance::differences(&reference, &got);
    assert!(d.is_empty(), "{}", d.join("\n"));
}
