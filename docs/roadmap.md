# Roadmap: IntuiGUI, a Rust operator screen for LinuxCNC lathes

IntuiGUI is the screen the operator stands at: it shows the machine, runs the program and
sets up the job. This file collects everything IntuiGUI is meant to become, says what the
existing repository already holds, and orders the work. It follows IntuiCAM's
[`docs/roadmap.md`](https://github.com/niklasdathe/IntuiCAM/blob/main/docs/roadmap.md):
every step names **the outside authority it is verified against** (a standard, a closed
form, a known working implementation compared on the same input, or trusted published
data). A step without one is not done.

## Direction

- **Start fresh.** The rewrite is designed from the operator's tasks, not from the 2025
  Python/QtVCP screen. Its code, page layout, widgets and style are **not** a model or a
  starting point for the new implementation (owner, 2026-12-12). They are kept only as a
  tag (`qtvcp-2025`) and as the record below of what was tried; the code leaves `main`.
- **Intuitive to use** is a requirement with its own tests, not a hope (see
  "Intuitive by design" below).
- **Share IntuiCAM's crates, not copy them.** The 3D viewport, the 2D lathe view, the
  machine twin (`intuicam-io::machine_model`), the program reader (`intuicam-nc`) and
  the job pipeline (`intuicam-cam`, `-post`) come from IntuiCAM as git dependencies at
  a pinned commit. IntuiGUI adds what only a machine screen needs.
- **Talk to LinuxCNC only through a small local bridge.** IntuiGUI never links
  LinuxCNC's GPL code. A separate server process, linuxcnc-grpc (MIT) to start with,
  speaks to LinuxCNC; IntuiGUI talks to it in gRPC on `127.0.0.1`. The same server serves
  IntuiCAM's phase 5 ("LinuxCNC status and HAL telemetry through a small local
  adapter"), so there is one adapter, not two.
- **As much Rust as possible**: every part we write is Rust; existing frameworks are
  used where they are known to work and fit the licence ([`frameworks.md`](frameworks.md)).
- **Never in the safety chain.** E-stop, feed hold, limits and probe triggering stay in
  LinuxCNC and in hardware (ISO 13850 emergency stop; IEC 60204-1 stop categories). The
  screen requests; LinuxCNC decides. Losing the screen or the bridge must leave the
  machine in a safe state (LinuxCNC keeps running or stops by its own rules).
- **Test against the virtual lathe first.** There is no physical lathe yet. Every
  feature is verified on [`linuxcnc-lathe-sim`](https://github.com/niklasdathe/linuxcnc-lathe-sim)
  (ModuLathe v2 by default, the 6-station turret lathe for tool changes), in CI.
- **Pure Rust in every shipped build, `MIT OR Apache-2.0`** like IntuiCAM and the sim
  (decision D1 below, decided).

## What exists today (record of the 2025 repository, not a design input)

Last commit 2025-05-18. QtVCP screen for LinuxCNC 2.9 on a Raspberry Pi 5 with a
Waveshare 10.1" 1280 × 800 DSI touchscreen in portrait, Mesa 7c81 FPGA card over SPI.
About 5,600 lines: one `.ui` file (680), a handler (548), a stylesheet (546), two
QtVCP widget plug-ins, two custom widgets, LinuxCNC configs and a deploy workflow.

![The seven pages of the 2025 QtVCP screen](images/legacy-qtvcp-screens.png)

*Render of `IntuiGUI/IntuiGUI.ui` with PyQt5 at 800 × 1280 (portrait). QtVCP widgets
(DRO, file manager, offset views, backplot, camera, log) are drawn as dashed placeholders
because QtVCP is not installed in the render; the stylesheet's CSS variables were removed,
since Qt style sheets do not support them. Left to right: Home, Control, CAM Wizard steps
1–5, Tools, Makros, Settings, Status.*

| Part | What it did | Fate |
| --- | --- | --- |
| Home page | App-like tiles: Control, CAM Wizard, Status, Tools, Makros, Settings; top bar with machine state ("OPERATIONAL"), user ("User1") and Home | Replaced |
| Control page | X/Z DRO, spindle speed slider, jog increment (0.1/0.5/1.0), MPG mode, Select Axis, Jog X±/Z±, Rotate Toolchanger, laser micrometer "Measure Diameter" | Replaced; all handlers were placeholders (`pass`) |
| CAM Wizard | 5 steps with a side menu: 1 file manager, 2 tool offsets, 3 origin offsets (zero point), 4 settings, 5 simulation; green progress colours | Replaced; job setup is redesigned in phase 5 |
| Tools, Makros, Settings | Empty pages ("Tools Interface", ...) | Replaced |
| Status page | G-code display, camera view, touch backplot, machine log | Replaced |
| Handler | Page switching, keyboard jog/E-stop/power/home bindings (QtVCP `ACTION`), Vismach lathe model from primitives, **random numbers as DRO values** | Replaced (#6): real status from LinuxCNC; twin from IntuiCAM |
| `touch_gcode_graphics.py` | Pinch zoom, two-finger rotate, double-tap reset on LinuxCNC's `qt5_graphics` backplot | Dropped; derived from GPL LinuxCNC code |
| `touch_file_manager.py` | Touch file browser with back button | Dropped |
| `plugins/*.py` | QtVCP Designer plug-in boilerplate | Dropped |
| `IntuiGUI.qss` | Dark theme: bg `#121820`, text `#E4E9F2`, primary `#3B82F6`, accent `#F97316`, success/warning/error `#10B981`/`#FBBF24`/`#EF4444`, 8 px radius, 24 px Roboto | Dropped; its CSS variables never parsed in Qt (#5) |
| `IntuiGUI_Config/IntuiGUI.ini` | A 3-axis XYZ mill sim (`trivkins`, end mills in `sim.tbl`), not a lathe | Replaced by the sim repo's lathe configs (#6) |
| `7c81.ini/.hal`, `setup_mesa_7c81.sh` | 2-axis XZ lathe on a Mesa 7c81 (`hm2_rpspi`), stepgens, PWM spindle | Hardware facts only (board, SPI driver); the config is rewritten in phase 7 |
| `deploy-to-pi.yml` | Self-hosted runner on the Pi pulls `main` and runs a deploy script on every push | Replaced by release packages (phase 7; #4) |
| `agents.md` | Hardware, goals, page list; also the Pi's SSH password in clear text | Removed (#3) |

Goals stated in the 2025 files, which still hold as goals (not as designs): a minimal but complete workflow first; simplify
lathe job setup; remove sources of human error; deterministic, stable, reliable software
for production lathes; later a custom board around the Raspberry Pi Compute Module 5.

## Capabilities wanted (from the old repo, IntuiCAM and the sim)

What the operator must be able to do, grouped by area; each is placed in a phase below or
in the backlog. This is a list of capabilities, not of screens: how they are laid out
comes from the task analysis and usability tests in phase U.

- **Machine control**: DRO (X as diameter, ISO 841 axes, work and machine frames), homing,
  jog (continuous and incremental, touch buttons, hardware MPG, USB pendant, 3D mouse),
  spindle on/off/speed/CSS (`G96`), feed/spindle/rapid overrides, MDI with history,
  coolant, E-stop and machine-on state, soft-limit display.
- **Program**: load G-code (touch file browser, USB stick, network share), run, pause,
  step, resume from line, abort; line highlight; backplot with touch navigation; the posted program read back by `intuicam-nc` before it runs (critical
  findings block cycle start, as IntuiCAM's release gate does).
- **Machine twin**: the full ModuLathe v2 B-rep from IntuiCAM, driven live by LinuxCNC's
  positions and spindle angle, replacing Vismach; chuck, jaws, stock, tool; the material
  removed shown as it is cut.
- **Tools and offsets**: tool table with ISO 13399 names and LinuxCNC lathe orientations
  1–9; IntuiCAM's tool library (ISO 1832 inserts, ISO 5608 holders, drills with their
  chucks); touch-off and wear offsets; tool setter and workpiece probing (`G38.x`,
  IntuiCAM's `intuicam-nc::probe`); QCTP manual change prompts and the 6-station turret
 .
- **CAM at the machine**: STEP or IntuiCAM project in, plan, simulate, post, run, all on
  the screen (the IntuiDATHE vision: CAD to chips without leaving the GUI): part, tools,
  zero point, settings, simulation.
- **Makros / conversational cycles**: facing, turning, grooving, chamfers, threading
  (`G76`), drilling (`G83`), parting, without a CAM job; each generated program read
  back and simulated before it runs.
- **Status and monitoring**: job progress, predicted vs actual cycle time (IntuiCAM
  `intuicam-nc::timing`), spindle load, live camera, machine log and error history.
- **Measurement**: laser micrometer diameter after a cut; later wear offsets from it.
- **Input devices**: SpaceMouse for the viewport and jogging (SolidCraft's pure-Rust
  `solidcraft-space-mouse` HID decoder, IntuiCAM issue #5); MPG encoder on the Mesa card;
  USB pendants.
- **Remote / phone**: watch the machine from a phone or browser on the LAN (status,
  progress, camera), from the same wasm build IntuiCAM uses for its web app (IntuiCAM
  backlog 11, issue #254). Read-only; no motion from a phone.
- **Target hardware**: Raspberry Pi 5, Waveshare 10.1" portrait touch, kiosk start, Mesa
  7c81; later a CM5 board.
- **Users**: operator, setter, admin roles ("User1" in the old top bar).
- **Settings**: units, theme, language, machine (from the LinuxCNC ini, read-only first).

## Architecture

```
 IntuiGUI (Rust, egui/eframe, MIT OR Apache-2.0)          linuxcnc-lathe-sim / real machine
 ┌──────────────────────────────────────────┐            ┌──────────────────────────────┐
 │ screens (designed in phase U): machine,  │            │ LinuxCNC 2.10 (task, motion, │
 │ program, tools, job, cycles, status      │            │ HAL, iocontrol)              │
 │ intuicam-view: 3D viewport, lathe view,  │  gRPC on   │      ▲ NML        ▲ HAL      │
 │   twin  (shared with IntuiCAM)           │  127.0.0.1 │      │            │ (LGPL)   │
 │ intuicam-cam/-post/-nc (job, readback)   │◄─────────► │ linuxcnc-grpc server         │
 │ linuxcnc-grpc client (Rust, tonic)       │            │ (Python, MIT; later our own  │
 │ intuigui-hal (Rust HAL component) ───────┼──────────► │  Rust server, phase 1b)      │
 │ read-only WebSocket feed ──► phone/web   │            └──────────────────────────────┘
 └──────────────────────────────────────────┘
```

Which existing frameworks are used, adapted or written, layer by layer, is assessed in
[`frameworks.md`](frameworks.md). Crates (planned):

- Wire format to LinuxCNC: `linuxcnc.proto` / `hal.proto` of
  [linuxcnc-grpc](https://github.com/dougcalobrisi/linuxcnc-grpc) (MIT), used from Rust
  through its `linuxcnc-grpc` client crate. Not invented again.
- `intuigui-link`: wraps the gRPC client: connection, reconnect, status stream, command
  results; a recorded-session replay backend for tests without LinuxCNC.
- `intuigui-hal`: userspace HAL component `intuigui.*` (axis select, increment, lamps),
  through `linuxcnc-hal-sys` (refreshed for LinuxCNC 2.10 if needed).
- `intuigui-protocol`: read-only snapshots for the phone/browser viewer as serde types; no
  I/O, builds for `wasm32-unknown-unknown`. Versioned.
- Phase 1b, optional: `intuigui-lcnc-server`, our own Rust server for the same protos,
  linking LinuxCNC's NML libraries through a `cxx` shim; GPL-2 because of that linking,
  in its own crate with its own licence.
- `intuigui-core`: screen state machines, command gating (what is allowed in which
  mode), units; no UI toolkit, unit-testable.
- `intuigui-app`: eframe front end, thin.
- From IntuiCAM: `intuicam-view` (to be split out of `intuicam-app`'s `view3d.rs`,
  `lathe_view.rs`, `select.rs`), `intuicam-io` (twin), `intuicam-nc`, `intuicam-cam`,
  `intuicam-post`, `intuicam-tooling`.
- From SolidCraft, where it fits: `solidcraft-space-mouse` (pure Rust, no I/O); maybe
  later `solidcraft-ui-kit` / `-theme` controls. SolidCraft's code is
  `MIT OR Apache-2.0`, but its name, logo and icon artwork are under its brand licence
  and are not used.

Kernel and UI pins: IntuiGUI uses the same solidcore commit as IntuiCAM (it gets it
through IntuiCAM's crates). Current heads checked 2026-12-12: solidcore `41c171a`
(IntuiCAM pins `a03e091`; the move to head is IntuiCAM issue #288), SolidCraft
`489efc6`, release v0.62.0. SolidCraft builds on a vendored egui 0.37, IntuiCAM on
egui 0.38: reusing SolidCraft's egui crates needs the versions aligned first.

## Decisions for the owner

| # | Decision | Recommendation |
| --- | --- | --- |
| D1 | Licence. `LICENSE` is GPL-3.0 but the README says MIT (#2). | **Decided 2026-12-12: `MIT OR Apache-2.0`**, as IntuiCAM and the sim. Possible because the rewrite carries no code from LinuxCNC, and all 2025 commits come from one account (`chickenmcniggels`, the repository's earlier home); the owner confirms they hold the rights. |
| D2 | How IntuiGUI reaches LinuxCNC's task (status and commands). | **Researched ([frameworks.md](frameworks.md) §3):** use **linuxcnc-grpc** (MIT, maintained, Rust client crate, covers phase 3's status and commands) from phase 1; write our own Rust server for the same protos (phase 1b) only if its latency or deployment falls short, verified against it. Rejected: `linuxcncrsh` (polled text, fewer fields), pure-Rust NML (internal, version-dependent layouts), our own Python adapter (linuxcnc-grpc already is one). HAL: Rust component through `linuxcnc-hal-sys`, which links `hal_lib` (LGPL-2) dynamically. |
| D3 | Where the bridge lives. | **Following D2:** the server is linuxcnc-grpc, installed beside LinuxCNC (in the sim CI and on the machine); IntuiGUI holds only the client side (`intuigui-link`) and the HAL component. IntuiCAM phase 5 can use the same protos. A phase 1b Rust server goes in its own GPL-2 crate. |
| D4 | Toolkit. | **Researched ([frameworks.md](frameworks.md) §1):** egui/eframe 0.38, as IntuiCAM: shares the viewport and twin, runs under a Wayland kiosk (cage) and in the browser, headless tests with `egui_kittest`. Slint rejected because its royalty-free licence excludes embedded systems (GPL-3.0 otherwise); iced, Dioxus, Freya, GPUI, Xilem, Makepad rejected (no sharing with IntuiCAM, C++ Skia, no wasm, or too early). The touch design system is written by us (phase U.3). |

## Intuitive by design

"Intuitive" is defined the way ISO 9241-11:2018 defines usability: the specified users
reach their goals with effectiveness, efficiency and satisfaction in the context of use.
Here the users are a hobby or shop operator who has never seen IntuiGUI, standing at the
lathe, possibly with gloves or oily fingers, attention on the machine. Rules:

- **Task first.** Screens follow the operator's real sequence (switch on and home, set up
  tools, set the zero, load or make the job, prove it, run it, measure), worked out as a
  task analysis before any layout. One obvious next step on every screen.
- **Machine state always visible**: what the machine is doing, whether it may move, and
  what the next press will do. Nothing that moves the machine happens without the
  operator seeing what and where (preview on the twin) first.
- **Words and symbols the operator already knows**: ISO 7000 / IEC 60417 graphical
  symbols for machine functions where one exists, ISO 841 axis names, colours with their
  IEC 60073 meanings only, plain language instead of LinuxCNC jargon (no "MDI mode",
  "interp idle" on the main screens). Clauses **unverified** until checked against the texts.
- **Hard to make mistakes, easy to recover**: refuse or warn before, not after
  (ISO 9241-110:2020 error tolerance); undo for every setup edit; confirmations only where
  an action cannot be undone, so they keep their meaning.
- **Consistent**: one place and one gesture for the same thing on every screen; the
  same viewport behaviour as IntuiCAM.
- **Touch first, also mouse and keyboard**: targets sized for gloved fingers (at least
  Material's 48 dp / Apple's 44 pt, published platform guidance; larger to be measured
  in tests), no hover-only information, no precision drags for anything that moves the
  machine.

Verified against (rule 1): moderated usability tests with first-time users on the sim
(tasks timed, errors and assists counted, ISO 9241-11 measures), the System Usability
Scale (Brooke 1996, a widely used published questionnaire) with a target score set before
the first test, and heuristic review against ISO 9241-110:2020's seven interaction
principles. Results and the task list live in `docs/usability/`.

### Phase U: design (before and alongside phases 2–6)

| # | Step | Verified against |
|---|------|------------------|
| U.1 | Task analysis: the operator's goals and steps from switch-on to finished part, both with and without a CAM job; the frequent and the dangerous steps marked. | Reviewed with the owner; ISO 9241-210:2019 (human-centred design) activities. |
| U.2 | Low-fidelity prototypes of the main flows (clickable, on the target screen size), tested with at least three people who have not seen IntuiGUI. | ISO 9241-11 measures; SUS. |
| U.3 | Design system: type scale, spacing, touch target size, colour roles, symbol set, states (enabled, active, alarm). Written down, used by every screen. | IEC 60073 colour meanings; ISO 7000 / IEC 60417 symbols; WCAG 2.2 contrast (4.5:1 text) for legibility on a bright shop floor. |
| U.4 | Each later phase with a visible screen ends with a usability test of its tasks on the sim; the score must not fall below the target. | The same SUS and task measures, kept per release in `docs/usability/`. |

## Order of work, each with its reference

### Phase 0: clean slate and CI

| # | Step | Verified against |
|---|------|------------------|
| 0.1 | Tag the 2025 code `qtvcp-2025`, remove it from `main`; remove `agents.md` and the self-hosted deploy workflow; licence per D1; README and `CLAUDE.md` with IntuiCAM's rules 1 and 2, plus "start fresh: the 2025 code is not context for new work" and the usability rules below. | n/a (housekeeping). |
| 0.2 | Cargo workspace (`intuigui-protocol`, `-core`, `-app`, `-link`, `-hal`), IntuiCAM as a git dependency at a pinned commit; CI fast job: fmt, clippy `-D warnings`, tests, wasm build of `intuigui-protocol`. | CI green; `cargo tree` shows no C++ and no LinuxCNC library in `intuigui-app`. |
| 0.3 | IntuiCAM: split `intuicam-view` out of `intuicam-app` (IntuiCAM issue + PR). | IntuiCAM's own screenshots and tests unchanged before and after the split. |

### Phase 1: the link to LinuxCNC

| # | Step | Verified against |
|---|------|------------------|
| 1.1 | linuxcnc-grpc server beside LinuxCNC in the sim (install, start with the headless ini); Rust client in `intuigui-link`; measure the status latency reachable (target 20–50 ms for DRO and twin, to be confirmed in phase U). | Coverage table of `linuxcnc.proto` against LinuxCNC's Python interface documentation (`linuxcnc.stat` attributes, `linuxcnc.command` methods) at the pinned LinuxCNC commit. |
| 1.2 | Status: mode, state, homed, positions (machine and `G5x`), velocities, spindle, overrides, tool, program line, interpreter state, active G/M codes; errors and operator messages. | **LinuxCNC on the sim**: each field equal to what `linuxcnc.stat` reports in the same instant, over a scripted run of `nc_files/01_facing_and_od_turn.ngc` (modulathe_v2 headless). |
| 1.3 | Commands: E-stop reset, machine on, home, mode, jog, MDI, program open/run/pause/step/abort, overrides. Commands refused in the wrong mode come back as errors, not silence. | The same commands sent through `linuxcnc.command` on the sim give the same resulting state (differential). |
| 1.4 | HAL component `intuigui.*` (axis select, increment, lamps) via `linuxcnc-hal-sys`; MPG counts wired in HAL as standard; pin reads through linuxcnc-grpc's HAL service. | `halcmd show pin` on the sim equal to what IntuiGUI reports. |
| 1b | Optional: our own Rust server for `linuxcnc.proto` (`cxx` shim to LinuxCNC's NML libraries, GPL-2 crate), when 1.1's latency or the Pi deployment needs it. | Differential: same requests, same answers as linuxcnc-grpc on the sim, field by field. |
| 1.5 | Mock backend that replays a recorded session, for UI tests without LinuxCNC. | Replays recorded from 1.2 on the sim. |

### Phase 2: the shared viewport and the live twin

| # | Step | Verified against |
|---|------|------------------|
| 2.1 | `intuicam-view` in IntuiGUI: lathe view (2D, `(z, r)`), 3D view; touch navigation as chosen in phase U. | Rendered images compared with IntuiCAM's app on the same part and camera. |
| 2.2 | Machine twin driven by the status stream's positions and spindle revolutions. | IntuiCAM's C1 gate: twin poses equal LinuxCNC's own `vismach.py` scene within 10 µm (`runner/vismach_poses.py`) at the same machine positions. |
| 2.3 | Toolpath preview and backplot from `intuicam-nc`'s readback; live tool trace from the status stream. | Every canonical move equal to LinuxCNC's `rs274` within 1 µm (IntuiCAM step 2); the live trace within the sim's `trace_check.py` tolerance of the canon. |

### Phase 3: operator core (minimal complete workflow on the sim)

| # | Step | Verified against |
|---|------|------------------|
| 3.1 | Main navigation and the always-visible machine state, as designed in phase U. Portrait 800 × 1280 and landscape layouts. | Layout snapshot tests; the design system of U.3; usability test U.4. |
| 3.2 | Machine page: DRO (X diameter, `G7`), homing, jog (continuous and increments 0.001–1 mm), spindle, overrides, MDI with history, coolant. | LinuxCNC on the sim: after each action IntuiGUI's state equals `linuxcnc.stat`; DRO equal to the HAL pins `joint.N.pos-fb`/`axis.x.pos-cmd` (ISO 841 signs). |
| 3.3 | Program page: open (touch file browser), run, pause, step, abort, line highlight, backplot, cycle start blocked on critical readback findings. | The program run from IntuiGUI on the sim ends in the same state and observed X/Z bounds as `runner/run_sim.py` on the same program (differential); critical findings as in IntuiCAM's release gate (ISO 12100). |
| 3.4 | Messages and log: LinuxCNC errors, operator messages (`MSG`, `M0`), history. | Every error the sim's runner reports for the sabotage programs appears in the GUI log. |
| 3.5 | **Sim CI job**: LinuxCNC 2.10 uspace (cached build, as in the sim repo), the sim at a pinned commit, a new `*_intuigui.ini` target in `linuxcnc-lathe-sim`, the linuxcnc-grpc server, and IntuiGUI driven headless (`egui_kittest`) through home → jog → MDI → run → abort; screenshots as CI artifacts and in PRs. | The checks of 3.2–3.4 run on every PR. |

### Phase 4: tools, offsets, setup

| # | Step | Verified against |
|---|------|------------------|
| 4.1 | Tool table editor: LinuxCNC `.tbl`, orientations 1–9, ISO 13399 names, IntuiCAM library entries. | LinuxCNC's own tool-table reader on the sim (written table read back equal); orientation per LinuxCNC's `interp_queue.cc` `latheorigin_x/z` (as IntuiCAM step 3). |
| 4.2 | Touch-off X and Z, `G54`–`G59`, wear offsets. | `#5221…` parameters and `stat.g5x_offset` on the sim after the GUI action. |
| 4.3 | Tool changes: QCTP prompt (`manual_toolchange.hal`), 6-station turret (`turret_6station.hal`). | The sim's tool-change handshake: `iocontrol.0.tool-changed` and `stat.tool_in_spindle` after each `M6`. |
| 4.4 | Probing: workpiece Z, OD, tool setter (`G38.2`–`G38.5`). | IntuiCAM `intuicam-nc::probe` predictions equal the sim with `probe_sim.hal` (`#5061`/`#5063`/`#5070`); ISO 230-10 repeatability. |

### Phase 5: CAM at the machine (job setup)

| # | Step | Verified against |
|---|------|------------------|
| 5.1 | Job setup (flow from phase U), part: STEP or IntuiCAM project or plain G-code. | IntuiCAM's STEP and project tests on the same files. |
| 5.2 | Tools: program tools matched to the tool table / turret; missing tools named. | IntuiCAM's tool library and the tool table of 4.1. |
| 5.3 | Workholding and zero: stock, grip length, chuck, `G54` (or probe). | IntuiCAM workholding checks (DIN EN 1550 / VDI 3106) on the same setup. |
| 5.4 | Settings and overrides (vc, fn, ap, allowance, strategy). | IntuiCAM's overrides: every edit re-plans, re-posts and reads back. |
| 5.5 | Simulation and release: the twin plays the program; findings and the release gate decide; then run. | The posted program byte-identical to IntuiCAM's CLI on the same input; IntuiCAM's verification verdict shown as it is (that work happens in IntuiCAM, not here). |

### Phase 6: Makros (conversational cycles)

| # | Step | Verified against |
|---|------|------------------|
| 6.1 | Facing, OD/ID turning, chamfer, groove, part-off, drill (`G83`), thread (`G76`) from a form. | Output read back by `intuicam-nc`; turning and threading compared with LinuxCNC's own `G71`/`G70`/`G76` expansions on the same inputs (IntuiCAM's recorded canon files); ISO 6983 words; ISO 261 / ISO 965 thread values. |

### Phase 7: target hardware (Raspberry Pi; machine-independent parts first)

| # | Step | Verified against |
|---|------|------------------|
| 7.1 | aarch64 build, kiosk start on the Pi 5 (Wayland compositor, fullscreen, portrait), Waveshare 10.1" touch. | Runs on the Pi with LinuxCNC's sim configs; frame time and input latency within the budgets of IntuiCAM backlog 8 (measured, not guessed). |
| 7.2 | Packages (`.deb` arm64/amd64) from CI releases instead of the self-hosted deploy. | Install on a clean Raspberry Pi OS / Debian 12 image. |
| 7.3 | Inputs: MPG on the Mesa 7c81 encoder (new config, written from Mesa's documentation), USB pendant, SpaceMouse via `solidcraft-space-mouse` (hidraw). | HID Usage Tables (USB-IF, Generic Desktop page, Multi-axis Controller) for the 3D mouse; HAL `joint.N.jog-counts` on the sim for the MPG. |
| 7.4 | Mesa 7c81 lathe config in `linuxcnc-lathe-sim` (text only), checked with `inivar`. | LinuxCNC's `inivar` and `halcmd` dry run; Mesa's `hm2_rpspi` documentation. Live test waits for the board. |

### Phase 8: remote viewer (phone and browser)

| # | Step | Verified against |
|---|------|------------------|
| 8.1 | Read-only LAN viewer: status, progress, twin, camera; wasm build served by IntuiGUI's read-only WebSocket feed; installable (PWA) like IntuiCAM backlog 11. | Same protocol snapshots as the touch screen (differential); W3C Web App Manifest; no command path exists in the viewer build (checked in CI by the protocol's read-only role). |

### Phase 9: on the real machine (waits for a lathe)

Live camera on the status page (V4L2), spindle load and predicted vs measured cycle time
(IntuiCAM phase 5), laser micrometer reading and wear offsets from it, user roles,
the CM5 board. Each accepted only after comparison with a measurement on the machine.
IntuiCAM's closed-loop C4/C5 work is done elsewhere; IntuiGUI only shows its results.

## Status

| Step | Status |
|------|--------|
| Inventory and roadmap | this file (#1) |
| Phase 0 | not started; waits for the owner's approval of this roadmap (D1 decided: `MIT OR Apache-2.0`) |
| Phases U, 1–9 | not started |

## Backlog (outside the phases, in rough order)

1. Language switch (English, German), all strings in one table.
2. User roles and a lock for setup functions.
3. Program editor on the screen (touch keyboard), with live readback.
4. Network share / USB stick import with a file filter.
5. SolidCraft UI-kit controls and theme tokens, once the egui versions match.
6. A second front end for IntuiCAM's phase 5 telemetry on the desktop, from the same
   protocol.

## Verification rules (same as IntuiCAM)

- Each test names its reference in a comment (`// Reference: ...`).
- Expected values come from the reference (LinuxCNC on the sim, a standard, a closed form),
  never from running IntuiGUI.
- LinuxCNC is compared by output only, never copied.
- Small features run small scoped tests; the sim CI job runs on every PR once phase 3.5
  exists.
- Every GitHub issue and PR with a visible change carries a screenshot or render.
