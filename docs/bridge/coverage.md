# Bridge coverage: what phase 3 needs, and where it comes from

Roadmap phase 1.1. For every status value and command the operator screen needs in
phase 3, which path of our own bridge provides it:

- **rsh**: LinuxCNC's `linuxcncrsh` text protocol, as documented in its man page
  `linuxcncrsh(1)` (LinuxCNC `docs/src/man/man1/linuxcncrsh.1.adoc` at the pinned commit
  `f6d2c4e`). Exact reply formats are taken from observing the running program, not from
  its source (clean-room rules in the roadmap).
- **HAL**: a pin of LinuxCNC's motion or spindle component, netted in the machine's HAL
  file to an input pin of our own component `intuigui.*` (pin names from LinuxCNC's
  published HAL documentation: the `motion(9)` man page and the Integrator Manual).
- **gap**: neither path; listed for the D2 fallback decision.

**Oracle** for every row: the same value from LinuxCNC's Python interface
(`linuxcnc.stat` attribute, documented in the Python Interface chapter) and from
linuxcnc-grpc, both on the simulator, in CI only.

## Status

| Value | `linuxcnc.stat` (oracle) | Our path | Notes |
| --- | --- | --- | --- |
| E-stop | `estop`, `task_state` | rsh `get estop` | |
| Machine on/off | `task_state` | rsh `get machine` | |
| Mode (manual / auto / MDI) | `task_mode` | rsh `get mode` | |
| Interpreter state (idle, running, paused) | `interp_state`, `paused` | rsh `get program_status` | |
| Homed per joint | `homed` | rsh `get joint_homed -1` | |
| Machine position (commanded / actual) | `position`, `actual_position` | HAL `axis.L.pos-cmd`, `joint.N.pos-fb`; rsh `get abs_cmd_pos`, `get abs_act_pos` | HAL for the live DRO and twin (servo rate); rsh as a cross-check |
| Work position | position − `g5x_offset` − `g92_offset` − tool offset | rsh `get rel_act_pos` minus HAL `motion.tooloffset.*` | rsh leaves the tool offset in (#99) |
| Active work offset values | `g5x_offset`, `g5x_index` | rsh `get pos_offset` | `G54…G59` index: from `get program_codes` |
| Current velocity | `current_vel` | HAL `motion.current-vel` | |
| Distance to go | `distance_to_go` | **gap** | can be derived from the preview and position; decide in 1.3 |
| Feed override | `feedrate` | rsh `get feed_override` | |
| Rapid override | `rapidrate` | **gap** (rsh has none) | HAL `halui` rapid-override pins if `halui` is loaded |
| Spindle override | `spindle[0]['override']` | rsh `get spindle_override` | |
| Spindle direction, on/off | `spindle[0]['direction']`, `enabled` | rsh `get spindle` | |
| Spindle speed commanded / actual | `spindle[0]['speed']` | HAL `spindle.0.speed-out`, `spindle.0.speed-in` | rpm; the sim's encoder feeds `speed-in` |
| Spindle revolutions (twin angle) | — | HAL `spindle.0.revs` | IntuiCAM's C1 twin uses revs |
| Spindle load | — | HAL `spindle-load.percent` | not a pin of LinuxCNC: the machine's own, on `linuxcnc-lathe-sim`'s Intui lathe an estimate from the cut; oracle there is `run_sim.py`'s `spindle_load_peak_percent` (#83) |
| Coolant flood / mist | `flood`, `mist` | rsh `get flood`, `get mist` | |
| Tool in spindle | `tool_in_spindle` | rsh `get tool` | |
| Tool offset in use | `tool_offset` | HAL `motion.tooloffset.*` | rsh `get tool_offset` gives only Z |
| Tool table | `tool_table` | the `.tbl` file named by rsh `get inifile` and `get ini TOOL_TABLE EMCIO` (`parse::tool_table`, #59) | wear is no part of LinuxCNC's table: the share is in `tool.tbl.wear` beside it (`wear.rs`, #137) |
| Program file | `file` | rsh `get program` | |
| Program line (executing) | `motion_line`, `current_line` | HAL `motion.program-line`; rsh `get program_line` | |
| Active G codes / M codes | `gcodes`, `mcodes` | rsh `get program_codes` | |
| Units | `linear_units`, `program_units` | rsh `get program_units`, `get user_linear_units` | |
| Soft / hard limit hit | `limit` | rsh `get joint_limit` | |
| Joint faults | joint `fault` | rsh `get joint_fault` | |
| Optional stop, block delete | `optional_stop`, `block_delete` | rsh `get optional_stop`; block delete **gap** | |
| Probe tripped / value | `probe_tripped`, `probe_val` | rsh `get probe_tripped`, `get probe_value` | |
| Errors | `linuxcnc.error_channel` | rsh `get error` | polled; IntuiGUI must be the only error reader (owner decision on #18, 2026-12-13): a second reader takes errors away |
| Operator messages (`MSG`, `DEBUG`) | `linuxcnc.error_channel` (text kinds) | rsh `get operator_display`, `get operator_text` | the kind of the next entry is looked up first on the message server, so none is lost (issue #71) |
| Machine name | — | rsh `get ini MACHINE EMC` | picks the 3D model (#83) |
| Ini values | `ini_filename` + ini reader | rsh `get ini`, `get inifile` | |

## Commands

| Command | Oracle (`linuxcnc.command`) | Our path |
| --- | --- | --- |
| Take control of the session | — | rsh `hello`, `set enable` |
| E-stop / reset | `state(STATE_ESTOP / STATE_ESTOP_RESET)` | rsh `set estop on/off` |
| Machine on / off | `state(STATE_ON / STATE_OFF)` | rsh `set machine on/off` |
| Mode | `mode(MODE_MANUAL / AUTO / MDI)` | rsh `set mode` |
| Home / unhome | `home(j)`, `unhome(j)` | rsh `set joint_home`, `set joint_unhome`, `set joint_wait_homed` |
| Jog continuous / increment / stop | `jog(JOG_CONTINUOUS / JOG_INCREMENT / JOG_STOP, …)` | rsh `set jog`, `set jog_incr`, `set jog_stop` |
| MDI | `mdi(text)` | rsh `set mdi` |
| Open program | `program_open(path)` | rsh `set open` |
| Run (from line) | `auto(AUTO_RUN, line)` | rsh `set run [line]` |
| Pause / resume / step | `auto(AUTO_PAUSE / RESUME / STEP)` | rsh `set pause`, `set resume`, `set step` |
| Abort | `abort()` | rsh `set abort` |
| Feed / spindle override | `feedrate(f)`, `spindleoverride(f)` | rsh `set feed_override`, `set spindle_override` |
| Rapid override | `rapidrate(f)` | **gap** (`halui` pins, if loaded) |
| Spindle on / off / faster / slower | `spindle(…)` | rsh `set spindle` |
| Manual machining by hand wheel (#196) | none | `halcmd setp` on the component `wheel` of `linuxcnc-lathe-sim`; its state is read with the other pins |
| Coolant | `flood(…)`, `mist(…)` | rsh `set flood`, `set mist` |
| Tool offset / reload table | `tool_offset(…)`, `load_tool_table()` | rsh `set tool_offset`, `set load_tool_table` |
| Tool in place, tool values, touch-off, zero points | `mdi(text)` | rsh `set mdi` with `M61`, `G43`, `G10 L1` / `L10` / `L20`, `G54` … `G59.3` (#96) |
| Optional stop | `set_optional_stop(b)` | rsh `set optional_stop` |
| Override limits | `override_limits()` | rsh `set override_limits` |
| Wait for completion | `wait_complete()` | rsh `set wait_mode done`, `set wait done` |

## Result

Everything phase 3 needs is covered by rsh plus HAL, except: rapid override (through
`halui` pins), distance to go (derived), block delete, and listing the tool table (read
from the file). None needs NML, so the D2 fallback (a clean-room NML reader) is not
started, except for one read-only look at the kind of the next operator message (issue #71). To be confirmed by the field-by-field comparisons of phase 1.3.

Things to measure in 1.3/1.5 before relying on rsh: its reply latency per request (done,
1–2 ms). Errors: LinuxCNC has one error queue and every reader removes what it reads
(observed, `linuxcnc-observed.md`), so a polled `get error` sees every error only while no
other program reads the queue. Decision (#18): IntuiGUI is the only error reader on the
machine; this is documented in the README, and test oracles run without reading errors
(linuxcnc-grpc with `--error-channel off` while the backend runs).
