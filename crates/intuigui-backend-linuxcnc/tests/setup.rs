//! `intuigui --setup` on a machine's INI file (issue #78).
//!
//! Reference: LinuxCNC itself, started from the prepared file: the passwords it accepts and
//! refuses and the application it starts decide; the file's rights are read with
//! `stat(1)`. Needs `LINUXCNC_DIR` and `LINUXCNC_LATHE_SIM_DIR`; skips without them.
#![cfg(unix)]

mod common;

use std::os::unix::fs::PermissionsExt;
use std::process::Command as Proc;
use std::time::{Duration, Instant};

use common::{env_dirs, stage_sim, start_staged};
use intuigui_backend_linuxcnc::rsh::{Rsh, RshConfig, RshError};
use intuigui_backend_linuxcnc::setup;

#[test]
fn linuxcnc_starts_with_own_passwords_and_opens_intuigui() {
    let Some((lcnc, sim)) = env_dirs() else {
        eprintln!("skipped: set LINUXCNC_DIR and LINUXCNC_LATHE_SIM_DIR");
        return;
    };
    // A folder with a space, and a machine that used another screen until now.
    let parent = std::env::temp_dir().join("intuigui-setup");
    let _ = std::fs::remove_dir_all(&parent);
    let work = parent.join("my lathe");
    stage_sim(&sim, &work, "axis");
    let path = work.join("m.ini");
    setup::prepare(&path).unwrap_or_else(|e| panic!("{e}"));
    let first = std::fs::read_to_string(&path).unwrap_or_default();
    setup::prepare(&path).unwrap_or_else(|e| panic!("{e}"));
    let ini = std::fs::read_to_string(&path).unwrap_or_default();
    let mode = Proc::new("stat").args(["-c", "%a"]).arg(&path).output();
    assert_eq!(mode.map(|o| o.stdout).unwrap_or_default(), b"600\n");

    // Stands in for the installed `intuigui`, found through PATH. It writes down where and
    // how it was called.
    let programs = parent.join("bin");
    std::fs::create_dir_all(&programs).unwrap_or_else(|e| panic!("{e}"));
    let app = programs.join("intuigui");
    std::fs::write(
        &app,
        "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$@\" > called.part && mv called.part called\n",
    )
    .unwrap_or_else(|e| panic!("{e}"));
    std::fs::set_permissions(&app, std::fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| panic!("{e}"));

    let _sim = start_staged(&lcnc, &work, &programs);
    let own = RshConfig::from_ini(&ini).unwrap_or_else(|e| panic!("{e}"));
    let old = RshConfig::from_ini(&first).unwrap_or_else(|e| panic!("{e}"));
    assert_ne!(own.connect_password, old.connect_password);
    for refused in [RshConfig::default(), old] {
        assert!(matches!(
            Rsh::connect(&refused),
            Err(RshError::Nak(_) | RshError::Io(_))
        ));
    }
    // `connect` also takes control with the second password.
    Rsh::connect(&own).unwrap_or_else(|e| panic!("own passwords: {e}"));

    let t0 = Instant::now();
    let called = loop {
        if let Ok(text) = std::fs::read_to_string(work.join("called")) {
            break text;
        }
        assert!(t0.elapsed() < Duration::from_secs(10), "not started");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(
        called.lines().collect::<Vec<_>>(),
        [&*work.display().to_string(), "--linuxcnc", "--ini", "m.ini"]
    );
}
