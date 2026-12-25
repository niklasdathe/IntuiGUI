# Backplot reference: LinuxCNC's canonical moves

`turn.canon` and `collar_shaft.canon` are the canonical machining calls that LinuxCNC's
standalone interpreter `rs274` writes for:

- `crates/intuigui-controller/tests/reference/conformance/turn.ngc`
- `crates/intuigui-app/tests/programs/parts/collar_shaft.ngc`

Each program's file lines are given as N words, so every call names its program line.

- LinuxCNC: built from commit `f6d2c4efbe7be7a5d8fd3aef4f9cd42fc2ee022f` (2026-12-04),
  uspace, the same build as the sim's CI. Used only as a test oracle; nothing of it is
  linked or copied.
- Machine: `linuxcnc-lathe-sim` at `770e9b46af540d1dcb04a8087663478a59039c15`,
  `configs/modulathe_v2/modulathe_v2_headless.ini` and `configs/modulathe_v2/tool.tbl`,
  staged by the sim's `runner/trace_check.py run_rs274`.
- Recorded with `record.py LINUXCNC_DIR LINUXCNC_LATHE_SIM_DIR`, 2026-12-24 (`turn.canon` came out as on 2026-12-13).

The output of a GPL program, recorded as test data. It holds no LinuxCNC code.
