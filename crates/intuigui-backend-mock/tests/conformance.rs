//! The mock backend against the conformance reference (roadmap phase 1.5).
//!
//! Reference: checkpoints recorded from LinuxCNC 2.10 on the ModuLathe v2 of
//! `linuxcnc-lathe-sim` (see `intuigui-controller/tests/reference/conformance/SOURCE.md`).

use std::path::Path;
use std::time::Duration;

use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_controller::conformance::{self, Checkpoint, Scenario, SetupCheckpoint};

#[test]
fn mock_reproduces_what_linuxcnc_recorded() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-controller/tests/reference/conformance");
    let text = std::fs::read_to_string(dir.join("modulathe_v2.json")).unwrap_or_default();
    let reference: Vec<Checkpoint> = serde_json::from_str(&text).unwrap_or_default();
    assert!(!reference.is_empty(), "reference missing");

    let mut mock = MockLathe::new(MockConfig::modulathe_v2());
    let sc = Scenario {
        program: dir.join("turn.ngc").display().to_string(),
        timeout: Duration::from_secs(10),
        poll: Duration::from_millis(10),
    };
    let got = conformance::run(&mut mock, &sc).unwrap_or_else(|f| panic!("{f:?}"));
    let d = conformance::differences(&reference, &got);
    assert!(d.is_empty(), "{}", d.join("\n"));
}

// Reference: the set-up session (tool in place, touch-off, zero points) recorded from the
// same LinuxCNC in `setup_modulathe_v2.json`.
#[test]
fn mock_sets_up_tools_and_zero_points_as_linuxcnc_recorded() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../intuigui-controller/tests/reference/conformance");
    let text = std::fs::read_to_string(dir.join("setup_modulathe_v2.json")).unwrap_or_default();
    let reference: Vec<SetupCheckpoint> = serde_json::from_str(&text).unwrap_or_default();
    assert!(!reference.is_empty(), "reference missing");

    let mut mock = MockLathe::new(MockConfig::modulathe_v2());
    let sc = Scenario {
        program: String::new(),
        timeout: Duration::from_secs(10),
        poll: Duration::from_millis(10),
    };
    let got = conformance::run_setup(&mut mock, &sc).unwrap_or_else(|f| panic!("{f:?}"));
    let d = conformance::differences(&reference, &got);
    assert!(d.is_empty(), "{}", d.join("\n"));
}
