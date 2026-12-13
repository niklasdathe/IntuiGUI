# Conformance reference

- `modulathe_v2.json`: checkpoints of `intuigui_controller::conformance::run`, recorded
  from LinuxCNC 2.10 (commit f6d2c4e, `uspace`) running the ModuLathe v2 headless config
  of `linuxcnc-lathe-sim` (commit f45808c, startup code with `G7`), through `intuigui-backend-linuxcnc`, whose
  readings `tests/live_sim.rs` checks against `linuxcnc.stat`. Re-record with
  `INTUIGUI_RECORD_CONFORMANCE=1 cargo test -p intuigui-backend-linuxcnc --test
  conformance_reference` (needs `LINUXCNC_DIR`, `LINUXCNC_LATHE_SIM_DIR`). CI checks
  that LinuxCNC still reproduces it.
- `turn.ngc`: our own test program (ISO 6983-1 subset), written for this suite.
