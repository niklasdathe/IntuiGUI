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
  starting point for the new implementation (owner, 2026-12-12). They are kept only in
  the git history (last commit `3a306d2`) and as the record below of what was tried; the
  code has left `main`.
- **Intuitive to use** is a requirement with its own tests, not a hope (see
  "Intuitive by design" below).
- **Share IntuiCAM's crates, not copy them.** The 3D viewport, the 2D lathe view, the
  machine twin (`intuicam-io::machine_model`), the program reader (`intuicam-nc`) and
  the job pipeline (`intuicam-cam`, `-post`) come from IntuiCAM as git dependencies at
  a pinned commit. IntuiGUI adds what only a machine screen needs.
- **Our own implementations, inspired by others, tested against proven ones** (owner,
  2026-12-12). Other frameworks are studied for ideas only; where it is possible, we
  write the part ourselves, in Rust. Every part we write is tested against a known good,
  trusted, proven implementation on the same input (LinuxCNC itself, linuxcnc-grpc,
  `halcmd`, `rs274`, egui where a widget behaves like one). Proven implementations are
  **test oracles**, run in CI, never shipped. Per layer in [`frameworks.md`](frameworks.md).
- **Controller-agnostic** (owner, 2026-12-12). IntuiGUI talks to *a controller*, not to
  LinuxCNC: one controller interface (machine state, motion and program commands,
  errors and messages, named I/O signals, capabilities) with LinuxCNC as the first
  backend. A future Rust controller that replaces LinuxCNC, or a serial controller in
  the grblHAL style, plugs in as another backend without touching the screens.
- **Talk to LinuxCNC only through our own small backend** (`intuigui-backend-linuxcnc`,
  Rust). It never links LinuxCNC's GPL code: it speaks LinuxCNC's documented
  `linuxcncrsh` protocol and `halcmd` over local pipes and sockets. The same bridge
  serves IntuiCAM's phase 5 ("LinuxCNC status and HAL telemetry through a small local
  adapter"), so there is one adapter, not two.
- **Legal first**: proprietary licence, clean-room rules, a dependency licence allowlist
  checked in CI, notices shipped (see "Licence and legal" below).
- **Never in the safety chain.** E-stop, feed hold, limits and probe triggering stay in
  LinuxCNC and in hardware (ISO 13850 emergency stop; IEC 60204-1 stop categories). The
  screen requests; LinuxCNC decides. Losing the screen or the bridge must leave the
  machine in a safe state (LinuxCNC keeps running or stops by its own rules).
- **Test against the virtual lathe first.** There is no physical lathe yet. Every
  feature is verified on [`linuxcnc-lathe-sim`](https://github.com/niklasdathe/linuxcnc-lathe-sim)
  (ModuLathe v2 by default, the 6-station turret lathe for tool changes), in CI.
- **Pure Rust in every shipped build, proprietary (all rights reserved) for now**, like
  IntuiCAM and the sim, until the owner decides otherwise (owner, 2026-12-12).

## Direction since January 2027: four results, not operations

The [product vision](https://github.com/niklasdathe/IntuiDATHE/blob/main/docs/vision.md) of all Intui repositories puts the part at the centre, not the program
([architecture](https://github.com/niklasdathe/IntuiDATHE/blob/main/docs/architecture.md)). For the screen this means: people say what they want, and the lathe leads
them there. The phases further down stay valid; **new work follows this table.**

![Concept of the first page: make, modify, copy, measure](https://raw.githubusercontent.com/niklasdathe/IntuiDATHE/main/docs/images/vision/home.png)

*Concept drawing, not the program.*

| Vision phase | Here | Builds on |
|---|---|---|
| **1 Prove it** | one card before the start ([#246](https://github.com/niklasdathe/IntuiGUI/issues/246)) | phase 5 |
| | nobody types a zero ([#247](https://github.com/niklasdathe/IntuiGUI/issues/247)) | backlog 8, 4.2 |
| | run a correction for one place in place of the whole program ([IntuiCAM #738](https://github.com/niklasdathe/IntuiCAM/issues/738)) | step 8.5 |
| | try it with people who have never seen it ([#206](https://github.com/niklasdathe/IntuiGUI/issues/206)) | phase U |
| **2 Change parts** | first page with *Make*, *Modify*, *Copy*, *Measure* ([#245](https://github.com/niklasdathe/IntuiGUI/issues/245)) | phases 5 and 6, backlog 8 |
| | show the surface being cut, and keep the record of the part in place of `part.changes.json` ([#251](https://github.com/niklasdathe/IntuiGUI/issues/251), [order of work](https://github.com/niklasdathe/IntuiDATHE/issues/48)) | backlog 8, `motion_line`, [IntuiCAM #755](https://github.com/niklasdathe/IntuiCAM/issues/755) |
| **4 Looks after itself** | save where the part stands, lead back after a stop ([#248](https://github.com/niklasdathe/IntuiGUI/issues/248)) | [#233](https://github.com/niklasdathe/IntuiGUI/issues/233), [#236](https://github.com/niklasdathe/IntuiGUI/issues/236) |

Rules this adds to "Intuitive by design":

- **No cutting value, coordinate or tool offset has to be typed** for a part the lathe supports.
  Every one of them can still be changed by someone who wants to.
- **From file to start in two presses** when the lathe is ready.
- **Every face of a part that exists is to be kept** until the operator picks it.
- **After a stop, go on with the part**, not at a line of a program.

**Later than this:** the phone page beyond watching (phase 8, [#146](https://github.com/niklasdathe/IntuiGUI/issues/146)), controllers other
than LinuxCNC, and lifelike playback.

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
 IntuiGUI (Rust, proprietary)
 ┌──────────────────────────────────────────┐   intuigui-protocol    ┌──────────────────────────────┐
 │ screens (designed in phase U), own       │◄──────────────────────►│ intuigui-bridge              │
 │ touch widgets + design system on egui    │   (Unix socket)        │  hosts one Controller:       │
 │ intuicam-view: viewport, lathe view, twin│                        │  ├ backend-linuxcnc ─────────┼──► linuxcncrsh (socket)
 │ intuicam-cam/-post/-nc (job, readback)   │                        │  │                  ─────────┼──► halcmd (pipe)
 │ read-only feed ──► phone/web viewer      │                        │  ├ backend-mock (tests, demo)│      LinuxCNC 2.10, GPL,
 └──────────────────────────────────────────┘                        │  └ later: serial, own Rust   │      run as is, never linked
                                                                     └──────────────────────────────┘
 CI only (oracles, not shipped): linuxcnc-grpc, LinuxCNC's Python `linuxcnc` module,
 halcmd, rs274, Vismach.
```

Crates (planned), all ours:

- `intuigui-protocol`: the controller interface's data: machine status, commands,
  events (errors, operator messages), named I/O values and a capability list, as serde
  types, versioned; no I/O, builds for `wasm32-unknown-unknown` (phone viewer).
  Controller-neutral words (ISO 841 axis letters, ISO 6983 program terms), not one
  controller's field names; each backend documents its mapping.
- `intuigui-controller`: the `Controller` trait every backend implements (status
  snapshot, command with a result, event stream, I/O read/write, capabilities), and the
  **conformance suite**: one scripted scenario (reset, power on, home, jog, MDI, open,
  run, pause, resume, abort) with the state every backend must reach after each step.
- `intuigui-backend-linuxcnc`: Linux only. Task status and commands through LinuxCNC's
  documented `linuxcncrsh` protocol (man page `linuxcncrsh(1)`) on `127.0.0.1`; fast
  values (positions, velocities, spindle, program line) and I/O through `halcmd`'s
  documented interactive mode (`halcmd(1)`), one long-running process on a pipe.
- `intuigui-backend-mock`: a lightweight stand-in controller in Rust (state machine, axes
  moving at the commanded feed) for fast UI tests and demos on any OS or in the browser.
  It is a test double, not a machine simulator: `linuxcnc-lathe-sim` (real LinuxCNC on
  virtual machines) stays the reference, and the mock must pass the conformance suite
  recorded there. Both are kept (owner, 2026-12-12).
- Later, each when needed: a serial backend for grblHAL-style controllers (written from
  their published protocol documentation), and a backend for our own Rust controller.
- `intuigui-bridge`: read-only snapshots for viewers on the local network, switched on by
  the operator, as a one-way stream (phase 8). Built without the `Controller` interface. The
  screen holds its backend itself; a bridge that hosts it behind a Unix socket comes when
  a second program needs it, as a crate of its own.
- `intuigui-viewer`: the viewer's page (wasm), and the parts the screen draws the same way
  (toolpath, colours, the machine's state in words).
- `intuigui-core`: screen state machines, command gating (what is allowed in which
  mode), units; no UI toolkit, unit-testable.
- `intuigui-app`: the front end (toolkit per decision D4).
- From IntuiCAM (same owner, same licence): `intuicam-view` (to be split out of
  `intuicam-app`), `intuicam-io` (twin), `intuicam-nc`, `intuicam-cam`, `intuicam-post`,
  `intuicam-tooling`.
- From SolidCraft (`MIT OR Apache-2.0`, notices shipped; never its name, logo or icons,
  which are under its brand licence): possibly `solidcraft-space-mouse`, or our own HID
  decoder written from the USB HID Usage Tables and tested against it.

Kernel and UI pins: IntuiGUI uses the same solidcore commit as IntuiCAM (it gets it
through IntuiCAM's crates). Current heads checked 2026-12-12: solidcore `41c171a`
(IntuiCAM pins `a03e091`; the move to head is IntuiCAM issue #288), SolidCraft
`489efc6`, release v0.62.0. SolidCraft builds on a vendored egui 0.37, IntuiCAM on
egui 0.38: reusing SolidCraft's egui crates needs the versions aligned first.

## Decisions for the owner

| # | Decision | State |
| --- | --- | --- |
| D1 | Licence. | **Decided 2026-12-12: proprietary, all rights reserved, for now**, as all Intui repositories (supersedes the earlier `MIT OR Apache-2.0` choice). The 2025 QtVCP code stays under GPL-3.0 in its history (up to commit `3a306d2`). |
| D2 | How IntuiGUI reaches LinuxCNC. | **Own Rust backend behind a controller-neutral interface** (owner: own implementations where possible; controller-agnostic): `linuxcncrsh` protocol + `halcmd` interactive mode (a native HAL binding only if latency needs it: the 2.10 HAL API uses opaque pin types with getters, so a binding would depend on header details), tested field by field against linuxcnc-grpc and LinuxCNC's Python module on the sim. If phase 1.1's coverage table shows status that neither path gives, the fallback is a clean-room reader of NML's TCP wire format (studied by observation, for interoperability), decided then. Issue #71 needed a small part of it: a read-only look at the kind of the next operator message, whose text still comes from `linuxcncrsh`. Linking LinuxCNC's GPL libraries is excluded by D1. |
| D3 | Where the bridge lives. | In IntuiGUI: `intuigui-controller` (trait + conformance suite), one crate per backend, `intuigui-bridge` hosting one of them; IntuiCAM phase 5 depends on `intuigui-protocol`. |
| D4 | UI toolkit. | **Decided 2026-12-12: egui/wgpu as the base** (MIT OR Apache-2.0, notices shipped) for drawing, text and input; every screen, widget, the touch keypad and the design system are ours, tested against usability tests and, where behaviour should match, against egui's own widgets. egui's bundled fonts are not used (their licences include OFL-1.1 and the Ubuntu Font Licence); the design system picks fonts whose licences pass review. Slint stays excluded (its royalty-free licence excludes embedded systems). |

## Licence and legal

IntuiGUI is proprietary (D1). What follows keeps it legal; it is an engineering summary,
not legal advice, and should be checked by a lawyer before any commercial release.

**Clean-room rules for everything we write**

- Other projects are studied for **ideas and behaviour only**: their documentation,
  published interfaces, and how they behave when run. No code, comments, data tables or
  file layouts are copied from them into IntuiGUI, whatever their licence.
- **GPL / LGPL source (LinuxCNC, QtVCP, the 2025 IntuiGUI) is not read to write code.**
  Interfaces are taken from LinuxCNC's published documentation (man pages, the
  integrator and developer manuals) and from observing the running program. EU law
  allows observing and testing a program to find the ideas behind it, and reproducing
  interfaces for interoperability (Directive 2009/24/EC Art. 5(3) and 6; German UrhG
  §69d(3), §69e).
- Each new module records where its knowledge came from (document and section, or the
  observation) in its doc comment, as IntuiCAM's rule 1 already asks for references.
- Permissive projects (MIT, Apache-2.0, BSD) may be read for inspiration; if anything is
  ever taken over, its notice comes with it and it is listed in `THIRD_PARTY_NOTICES.md`.

**Running GPL programs beside IntuiGUI**

- LinuxCNC runs as its own program. IntuiGUI's LinuxCNC backend talks to it only
  through `linuxcncrsh` (a separate GPL program, over a local socket) and `halcmd` (a
  separate GPL program, over a pipe), plus a read-only look at the kind of the next
  operator message on LinuxCNC's message server (a local socket, written from observation,
  issue #71). IntuiGUI never links `libnml`, `liblinuxcnc`,
  `librs274`, `liblinuxcnchal` or the `linuxcnc` Python module.
- Should a native HAL binding ever be needed (phase 1.6), it would load the LGPL
  `hal_lib` unmodified at run time so the user can replace it (LGPL §6), and its notice
  would name it and where its source is.
- If a future machine image ships LinuxCNC together with IntuiGUI, LinuxCNC keeps its
  GPL terms in that image (source offer for LinuxCNC); IntuiGUI stays a separate program.
- Test oracles (linuxcnc-grpc, LinuxCNC's Python module, `halcmd`, `rs274`, Vismach) run
  only in CI and are never distributed with IntuiGUI.

**Dependencies**

- Allowed licences for anything compiled into IntuiGUI: MIT, Apache-2.0, BSD-2/3-Clause,
  ISC, Zlib, Unicode-3.0, BSL-1.0, CC0-1.0. MPL-2.0 only unmodified and after review.
  GPL, AGPL, LGPL (statically linked), SSPL and "non-commercial" licences are refused.
- `cargo-deny` checks licences, sources and advisories in CI on every PR (phase 0.2).
- `THIRD_PARTY_NOTICES.md` lists every dependency with its licence text and copyright,
  generated from `cargo metadata` and shipped with every build (MIT and Apache-2.0
  require the notices; Apache-2.0 also its `NOTICE` files).
- IntuiCAM and solidcore: IntuiCAM is the owner's own; solidcore is Apache-2.0
  (derived from NVIDIA SMLib), notices carried through.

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
| 0.1 | Remove the 2025 code from `main` (kept in history at `3a306d2`); remove `agents.md` and the self-hosted deploy workflow; proprietary `LICENSE` per D1 (same wording as IntuiCAM) and `THIRD_PARTY_NOTICES.md`; README and `CLAUDE.md` with IntuiCAM's rules 1 and 2, the clean-room rules, "start fresh", "own implementations, tested against proven ones" and the usability rules. | n/a (housekeeping). |
| 0.2 | Cargo workspace (`intuigui-protocol`, `-core`, `-bridge`, `-hal`, `-app`), all `license = "LicenseRef-Proprietary"`, `publish = false`; CI fast job: fmt, clippy `-D warnings`, tests, wasm build of `intuigui-protocol`, `cargo-deny` licence check. | CI green; `cargo deny check licenses` passes with the allowlist above; `cargo tree` shows no LinuxCNC library. |
| 0.3 | IntuiCAM: split `intuicam-view` out of `intuicam-app` (IntuiCAM issue + PR). | IntuiCAM's own screenshots and tests unchanged before and after the split. |

### Phase 1: the controller interface and the LinuxCNC backend

| # | Step | Verified against |
|---|------|------------------|
| 1.1 | Coverage table: every status value and command phase 3 needs, and which path gives it (`linuxcncrsh`, HAL, neither). **Done** ([`bridge/coverage.md`](bridge/coverage.md)). | LinuxCNC's documentation of `linuxcncrsh(1)` and of the Python interface (`linuxcnc.stat`, `linuxcnc.command`) at the pinned LinuxCNC commit. |
| 1.2 | Controller interface: `intuigui-protocol` types, `Controller` trait, capabilities, and the conformance scenario with its expected states. | The expected states are recorded from LinuxCNC on the sim (through `linuxcnc.stat`), so LinuxCNC is the reference every backend is held to. |
| 1.3 | LinuxCNC backend, status: state, mode, homed, positions (machine and work), spindle, overrides, tool, program line, interpreter state, active codes; errors and operator messages. | **Field by field against `linuxcnc.stat` and linuxcnc-grpc** on the sim, over a scripted run of `nc_files/01_facing_and_od_turn.ngc` (modulathe_v2 headless). |
| 1.4 | LinuxCNC backend, commands: reset, power, home, mode, jog, MDI, program open/run/pause/step/abort, overrides; refused commands come back as errors. Passes the conformance suite. | The same command through linuxcnc-grpc on a second sim run gives the same state (differential). |
| 1.5 | Mock backend (stand-in for UI tests and demos): passes the same conformance suite. | The suite's LinuxCNC-recorded states. |
| 1.6 | Latency: status age at the screen; target 20–50 ms for DRO and twin (confirmed in phase U). If `halcmd` cannot reach it, a native HAL binding is decided then. | Timestamps against HAL's servo-thread time on the sim. |
| 1.7 | Only if 1.1 shows gaps that matter: clean-room NML TCP reader (decision D2 fallback). | The same oracles, field by field. |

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
| 3.4 | Messages and log: LinuxCNC errors, operator messages (`MSG`, `M0`), history. IntuiGUI is the only error reader on the machine (#18); the CI linuxcnc-grpc server runs with `--error-channel off`. | Every error the sim's runner reports for the sabotage programs appears in the GUI log. |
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
| 7.2 | Packages (`.deb` arm64/amd64) from CI releases instead of the self-hosted deploy. They load the firewall rule `packaging/firewall/intuigui.nft` at every start, before the network; `intuigui --setup` sets own `linuxcncrsh` passwords per machine (issue #78). Done: `packaging/build-deb.sh`, workflow `Package`, test `packaging/test/debian12.sh`. Left: a try on Raspberry Pi OS (with 7.1). | Install on a clean Raspberry Pi OS / Debian 12 image; after a restart a second computer cannot open ports 5005 and 5007 (as in `tests/network.rs`). |
| 7.3 | Inputs: MPG on the Mesa 7c81 encoder (new config, written from Mesa's documentation), USB pendant, SpaceMouse via `solidcraft-space-mouse` (hidraw). | HID Usage Tables (USB-IF, Generic Desktop page, Multi-axis Controller) for the 3D mouse; HAL `joint.N.jog-counts` on the sim for the MPG. |
| 7.4 | Mesa 7c81 lathe config in `linuxcnc-lathe-sim` (text only), checked with `inivar`. | LinuxCNC's `inivar` and `halcmd` dry run; Mesa's `hm2_rpspi` documentation. Live test waits for the board. |

### Phase 8: remote viewer (phone and browser)

| # | Step | Verified against |
|---|------|------------------|
| 8.1 | Read-only LAN viewer: status, progress, twin, camera; wasm build served by IntuiGUI's read-only one-way feed; installable (PWA) like IntuiCAM backlog 11. | Same protocol snapshots as the touch screen (differential); W3C Web App Manifest; no command path exists in the viewer build (checked in CI by the protocol's read-only role). |

### Phase 9: on the real machine (waits for a lathe)

Live camera on the status page (V4L2), spindle load and predicted vs measured cycle time
(IntuiCAM phase 5), laser micrometer reading and wear offsets from it, user roles,
the CM5 board. Each accepted only after comparison with a measurement on the machine.
IntuiCAM's closed-loop C4/C5 work is done elsewhere; IntuiGUI only shows its results.

## Status

| Step | Status |
|------|--------|
| Inventory and roadmap | this file (#1) |
| Phase 0 | 0.1 and 0.2 done (PR 10, PR 12); 0.3 (IntuiCAM view split) when phase 2 starts |
| Phase 1 | 1.1 coverage table done ([`bridge/coverage.md`](bridge/coverage.md)); 1.2 interface types and trait done; 1.3–1.4 LinuxCNC backend matches `linuxcnc.stat` (`live_sim`) and linuxcnc-grpc 1.1.0 (`grpc_oracle`: status field by field, and the conformance session sent through gRPC gives the recorded checkpoints) on the sim, CI job `linuxcnc-live`; 1.5 mock backend passes the conformance suite, whose expected states are recorded from LinuxCNC (`conformance_reference`, re-checked in CI); 1.6 status age 1–2 ms on the sim (p95 2 ms, `latency` test in CI, [`bridge/linuxcnc-observed.md`](bridge/linuxcnc-observed.md)), so no native HAL binding |
| Phase U | U.1 task analysis drafted for review ([`usability/task-analysis.md`](usability/task-analysis.md)); U.3 design system v0 ([`design-system.md`](design-system.md): IEC 60073 roles with WCAG contrast tests, Roboto, touch sizes); U.2 tests with people not started; the machine page is the prototype for U.2 |
| Phase 3 | 3.1/3.2 prototype: machine page with the always-visible state, position (X Ø), next-step button, jog (hold and 0.001–1 mm steps), typed commands with history, spindle (S/M3/M4/M5), coolant, feed and spindle overrides; on LinuxCNC every page action is checked against `linuxcnc.stat` (`machine_page_live`, CI). Every page has a layout for an upright 800 × 1280 screen (#166): the test `portrait` leads through all of them and checks that nothing to press leaves the page or covers another one. A pad opens where it covers no stop button. English and German (#167): every text goes through `tr!`, the German stands in one gettext file (`crates/intuigui-words/po/de.po`), a text without German does not build, and the test `german` leads through every page on both screens; IntuiCAM's sentences come in German from IntuiCAM (`intuigui_core::intuicam::say`, #187); what LinuxCNC says and the names of tools stay English. The keypad has German keys, and typed commands are kept over a restart (#168). 3.3 first part: program page (Machine/Program tabs under the state banner) with the programs of a folder, the program text with the line the machine reports highlighted, Run / Pause / Continue / One line / Stop; on LinuxCNC the page's state, file and line are checked against `linuxcnc.stat` (`program_page_live`, CI). Differential check done: `turn.ngc` run from the page ends idle without errors and covers the same machine X/Z range as `runner/run_sim.py` within 0.05 mm (4 µm locally; `program_run_live`, CI). Cycle start blocked on IntuiCAM's findings (#53): a program IntuiCAM posted has its job file (`.intuijob`, IntuiCAM `docs/job-handoff.md`) beside it, and an IntuiCAM project opened on the page is checked the same way (`Job::manifest`); the page shows IntuiCAM's check (IEC 60073 colours, the findings worst first) and Run and One line stay off while IntuiCAM's own gate (`intuicam-job`) blocks it: a critical finding, or a file changed since the check (SHA-256, re-read at the press) (`job_gate` tests on jobs written by IntuiCAM's CLI, `intuigui-core::job`). The page browses the subfolders of the program folder, follows changes in it and can put the newest first (#148). Each program in the list has a small picture of the outline its cuts leave, its time and its material, read beside the screen (#227, `glance.rs`). A USB stick that is plugged in shows up at the top of the list; a file pressed there is copied into the program folder with its job file, or its saved choices, and opened from there, a different file of the same name is replaced only when the operator says so, and the stick is opened read-only through udisks2 (#172, `usb_stick`; with USB sticks on a Linux kernel in `scripts/usb_stick_vm.sh`). A plain program is read back with `intuicam-nc` when it is picked and again at the press, against this machine's limits, zero point, tool offsets, tool table and top speed (`intuigui-core::readback`, #148): a move past a limit or a tool that is not in the table blocks the start; a cut with the spindle stopped, a speed above the top speed and `G96` without `D` warn; a program the reader does not know says so and may start. The reader follows what an operator writes (#151; IntuiCAM #597, held against `rs274` there): subroutines, loops, parameters and expressions, `G43 H`, `G91`, `G20`, `G28`/`G30`, `G92`, `G33.1`, and a program that sets no modes is read with the modes LinuxCNC reports. Roughing and drilling cycles, `G41`/`G42`, `G10`, block delete and subroutines in files of their own are still open (IntuiCAM #604). A program IntuiCAM checked is held against the machine's limits with its zero point and tool offsets as well (#150): a move past a limit blocks the start until the zero point fits, and while a part's or a scan's zero point is still to be set nothing is said (`job_gate`). LinuxCNC stops every program blocked in the test, on the line named where its message has one, and runs the others to their end (`readback_live`, CI). Given the bar's diameter and how far it stands out of the jaws, the page follows the tool tip of a plain program and blocks the start when it goes into the jaws, or at rapid into what is left of the bar, with the line (#197, `intuigui-core::crash`; programs IntuiCAM checked itself must pass it). Tools that one of IntuiCAM's sets has under the number and name in the tool table are followed with their holder: one that reaches the jaws, touches the bar or is too thick for its hole blocks the start as well (#229, `intuigui-core::holder`). The slide, the tailstock and the other tools in the turret are not checked for plain programs, of a tool that is not known only the tip is, and without the two sizes nothing is; the page says so. Where G-code is shown, a program can be changed on the page with the pad (#200): lines changed, added and taken out, each step undone, read and checked after every change, and saved as a new file, never over the old one (`edit_page`). Before a program runs, the page asks for the bar and the zero, once for each blank (#221): the bar's size comes from the job file, the place of the raw front end from the facing step, and Run stays off until the operator says it is held like that (`job_gate`). Found on the way: #38 (resume, fixed), #39 (single block, fixed in PR 44), #40 (line after stop, fixed), #43 (line before the first motion in single block). 3.4: Messages page (log of controller errors, operator messages and refused commands, newest first, with a "new errors" badge on the other pages); on LinuxCNC every error and message `runner/run_sim.py` reports for the fault programs in `crates/intuigui-app/tests/programs/faults/` appears in the log (`messages_live`, CI). IntuiGUI is the only error reader (#18) |
| Phase 4 | 4.1/4.2 first part (#96): Tools page with the controller's tool table, the tool in place, touch-off in X (measured diameter) and Z, the zero points `G54` to `G59`, and nose radius, tip direction and offsets by hand. On LinuxCNC every action is checked against `linuxcnc.stat` and its tool table (`tool_table`, `tools_page_live`, CI), and the mock is held to the recorded set-up session. Tools can be added, removed and renamed, and their names stay whole although LinuxCNC cuts them (#101, `tool_names`). "Set all" sets the tools from test cuts on a scrap bar, measured by hand or by IntuiSCAN, with IntuiCAM's tool library and calculation (#116, `set_tools`; on LinuxCNC `set_tools_live`, CI; not tried on metal), and a part that is not to size corrects its tool. Wear in X and Z stands apart from the tool's own offset; LinuxCNC's table holds the sum (#137) |
| Phase 2 | 2.1 first part: the program page opens IntuiCAM projects (`.intuicam`) with IntuiCAM's shared crates (`intuicam-view`, `intuicam-project`, pinned to one IntuiCAM commit): the part and its plan in the lathe view, and the program posted from the project, which equals IntuiCAM's own CLI output byte for byte (`project_page`). 2.3 toolpath and live trace: the program page draws the program read by `intuicam-nc` (pinned likewise), with the moves done faded and the current line in bold, and the tool trace from the status. Every move drawn equals `rs274`'s canonical move within 1 µm (`backplot`, canon recorded in `crates/intuigui-app/tests/reference/backplot/`). On the sim, the page's trace stays within P + 1 µm of `rs274`'s path, checked by the sim's `trace_check.py` (`backplot_live`). `;` comments are removed before reading until IntuiCAM#348 is fixed. A program with a job file shows the work instead (#226): the bar, what the program has cut of it so far, the outline it ends with and the tool, worked out by IntuiCAM's simulation from the shapes in the job file and the controller's line and position. 2.2 (#139, #165): the 3D twin page draws the Intui lathe from its exact solids (STEP files of `linuxcnc-lathe-sim`, read by IntuiCAM) with SolidCraft's viewport (through `intuicam-view`), finer where the view comes close, moved by the controller's X, Z, spindle revolutions and the turret station of the tool in use; its parts stand within 10 µm of LinuxCNC's `vismach.py` at 11 recorded positions (`twin.rs`, CI). Without the model's folder (`--models`, or the one `--ini` lies in) and in the browser it draws simple shapes. Still to come: tools and part as they are, the image comparison with IntuiCAM's app, touch navigation |
| Phase 5 | First version (#127): a STEP or STL part opened on the program page, planned by IntuiCAM's own crates, checked, held, zeroed and run, all on the screen. 5.1: the page asks only for what the file does not say (material, lathe, tool set, threads, bar, finish) and takes fits from the file; others are picked from the classes of ISO 286-1 (#130). The choices are saved beside the part and come back when it is opened again (#129). A long, thin part can be held in the tailstock: not at all, where IntuiCAM fits it, or at a place on its scale; where it has to stand is said beside the length to let out (#132). 5.2: the tool set follows the controller's tool table; every tool that is missing from it, or differs, is named where the part is held, and LinuxCNC refuses the same tool (`program_run_live`, CI) (#131). 5.3: one picture of the bar in the chuck with the length to let out, the zero of `G54` (and `G55` for the second side), and no start before the operator says it is held like that. 5.4: speed, feed and depth per operation, or the operation left out; every edit plans, posts and reads back again. 5.5: programs and job files are byte-identical to IntuiCAM's CLI on the same part (`part_page`, CI), a plan IntuiCAM does not release gives no program, and on LinuxCNC the run covers the same range as `runner/run_sim.py` (`program_run_live`, CI). The browser demo cannot read STEP files. |
| Phase 6 | First version (#136): the Cycles page makes a program for LinuxCNC from a list of steps on a bar: face, turn, bore, chamfer, groove, drill (`G83`'s moves), thread (`G76`) and part off. IntuiCAM's own crates plan, cut in simulation, post and read back, and only a program without a critical finding goes to the program page, with its job file. Checked against LinuxCNC's `G71`/`G70`/`G76`/`G83` on the same inputs, ISO 965-1 and Pappus (`cycles`), and on LinuxCNC the run covers the same range as `runner/run_sim.py` (`program_run_live`, CI). The steps are kept over a restart and saved under a name in the hidden folder `.cycles` beside the programs; a saved list says whether it still gives the same program, and if not, why (#143, `cycles_page`). Inside grooves, centre holes (ISO 6411 form A) and left-hand threads (cut from a groove away from the chuck, compared with `G76`) are steps too (#144); the Intui set cuts retaining ring grooves (#157) |
| Phase 7 | 7.3 first part (#196): manual machining with the hand wheel on the simulated Intui lathe. The machine page becomes a readout (X Ø and Z, work zero or own zero, preset) and says in plain words why the safe mode holds the wheel; the limits themselves are the machine's (`linuxcnc-lathe-sim`, `hal/hand_wheel.py`). Checked on the mock (`by_hand`) and on LinuxCNC (`wheel`, CI). Never tried on a real wheel. |
| Phase 8 | First version (#138): "Watch on a phone" on the lathe's screen shows a QR code; the page (`intuigui-viewer`, wasm) shows state, progress, position, spindle, toolpath with the live tool and messages, and says when its news is old. The feed is a stream of server-sent events (WHATWG HTML) instead of a WebSocket, because it can only go one way. Status equals the lathe's screen value for value and nothing sent to the server reaches the mock lathe (`phone`); neither the server nor the page is built with the controller interface (`scripts/viewer_is_read_only.sh`, CI). The QR code holds a random key, new every time watching is switched on; without it the server gives out nothing (#155). The page draws the 3D twin with the lathe screen's own code (#146): the shapes go out once as a glTF 2.0 file (ISO/IEC 12113), the placements with every snapshot, and the picture equals the lathe's (`twin.rs`; the file is read by a second glTF reader, `glb`). Tried in Chromium at phone size over a plain network address, not on a phone. To come: the camera (phase 9), installing as an app (needs HTTPS) |
| Rest of phases 7 and 9 | not started, except the Debian package (7.2) |

## Backlog (outside the phases, in rough order)

1. ~~Language switch (English, German), all strings in one table.~~ Done (#167).
2. User roles and a lock for setup functions.
3. Program editor on the screen (touch keyboard), with live readback.
4. Network share with a file filter. (USB stick: done, #172.)
5. SolidCraft UI-kit controls and theme tokens, once the egui versions match.
6. A second front end for IntuiCAM's phase 5 telemetry on the desktop, from the same
   protocol.
7. **Illustrated tips on every setting**, shared with IntuiCAM (IntuiCAM backlog 12,
   plan `docs/plans/setting-tips.md` there): each setting and machine function on the
   operator screen gets a card with a sentence on what it does and a simple drawing of
   its effect, computed rather than painted. IntuiGUI takes IntuiCAM's
   host-independent `intuicam-tips` crate and the `intuicam-view::tips` painter as a git
   dependency pinned to a commit, like the theme and the views, and adds its own tips:
   jog step and continuous jog, feed and spindle overrides (the same move at two
   override values), work offset `G54` and touch-off (the zero on the part, on the
   twin), tool offsets and wear (the nose before and after), diameter mode `G7` (X as
   Ø), single block, run from line. Drawings come from the live twin and the shared lathe
   view where a machine state is involved. Touch first: no hover on the machine screen,
   so a `?` target (48 dp, U.3) beside each setting opens the card, and the card never
   covers the control it explains or the machine state banner (U.3, "no hover-only
   information" above). Every drawing is tested against its reference (LinuxCNC on the
   sim for overrides and offsets, closed forms otherwise); the wording is part of the
   phase U usability tests (ISO 9241-11). After IntuiCAM's phase T0.
8. **Scan, edit, machine** (started 2026-12-22, owner's idea, 2026-12-21, #67): clamp a part that
   already exists, scan it on the lathe, edit its real, measured features on the screen,
   and machine the result. Details below; the planning side is IntuiCAM backlog 15 (IntuiCAM #411).

### Backlog 8: scan, edit, machine

**Goal.** Someone with a part and no drawing or CAD model puts it in the chuck of the
[IntuiLATHE](https://github.com/niklasdathe/IntuiLATHE), presses *Scan*, sees the part as
features with their measured sizes, taps one and changes it (a smaller diameter, a new
groove, a chamfer), and runs the program. Uses: rework, repair, fitting one part to
another.

![Scan, edit, machine in four steps](images/scan-edit-machine.png)

*Concept drawing with invented numbers. Neither the scanner nor the lathe has been built.*

**Who does what.** [IntuiSCAN](https://github.com/niklasdathe/IntuiSCAN) measures the
profile (`profile-v1.json`). IntuiCAM turns it into features and stock, plans, simulates
and posts. IntuiGUI runs the scan, shows and edits the features, and runs the program
through the usual release gate. The part stays clamped from the first scan to the last, so
scan and cut share one spindle axis.

| # | Step | Verified against |
|---|------|------------------|
| 8.1 | *Scan* on the machine page: spindle and carriage move only after the operator confirms the shown path; progress, then the measured profile over the lathe view. | Profiles from IntuiSCAN's end-to-end simulation, whose true contour is known; motion on the sim against `linuxcnc.stat`. |
| 8.2 | The profile as features (IntuiCAM backlog 15): each with its measured size, uncertainty and runout; unseen or flagged regions drawn as such, never filled in by guess. | The simulated part's true features; sizes within the scan's stated uncertainty (k = 2). |
| 8.3 | Edit on the screen: tap a feature, change diameter, length, fit, chamfer or radius; add a groove, chamfer or thread; undo. What will be cut off is shown. An edit that needs material the part does not have is refused, with the reason. | Removed volume against Pappus on closed-form parts; ISO 286 limits for fits; phase U usability test (ISO 9241-11). |
| 8.4 | Plan from the scanned stock, simulate, release gate, run. | The program run on the sim, with the cut part compared with the edited contour as in IntuiCAM's closed loop (backlog 9). |
| 8.5 | Scan again and compare with the edit (`compare-scan`, IntuiCAM #405). | ISO 14253-1 decision rules with the scan's uncertainty. |
| 8.6 | The same on the real lathe. | Diameters checked with a calibrated micrometer. |

**Status (2026-12-22).** A first way through 8.2 to 8.4 works on a *simulated* scan and the
virtual lathe: pick a scan on the program page, say how the part is held, tap a surface, give
it a smaller diameter or a fit, add a groove, break an edge with a chamfer or a radius, cut
the shoulder, run. Neither the scanner nor the lathe has been
built.

![A scanned part with two diameters made smaller and a groove added](images/scan-changed.png)

- The page's program is byte for byte the one IntuiCAM's CLI posts for the same changes, and
  covers the same range on LinuxCNC as the sim's own runner. The cut part is checked in
  IntuiCAM.
- Whether the part is hollow is asked for, never assumed. The bore is drawn, a cut into it is
  refused, and the thinnest wall is shown. Stretches that are not round are marked and cannot
  be picked.
- The material is asked for, never assumed, and shown above *Run program*. Every step fits a
  1280 × 720 panel, and IntuiCAM's notes open in the middle column.
- Holding, material and changes are saved beside the scan (`part.changes.json`). After a
  restart they are offered, never applied unasked, and only while the scan file is the same.
- Every cut is recorded there from its first cutting move on. The page then asks for a new
  scan and runs nothing, unless the operator goes on with the old one.
- The [browser demo](https://niklasdathe.github.io/IntuiGUI/) has a simulated scan to try it on.
- Threads are chosen from the ISO 261 sizes that fit the surface and the threading tools.
- The front end can be faced. The page then moves the work zero to the new face when asked,
  and nothing runs before that.
- A bore is stated in up to three steps, each from the front or from the back. A shoulder is
  moved by a depth or to a length from the front (#204).
- Left in 8.4: the work zero is set by hand on the front face, as for any program. 8.6 is not started.

**Status of 8.1 and 8.5 (2026-12-24, issue #75).** The scan runs from the program page, on a
simulated scanner: no scanner has been built, and none of the sizes below was measured.

![The way of the scan, shown before anything moves](images/cycle-path.png)

![The result: each size with its limits and its decision](images/cycle-report.png)

- *Scan a part* takes the way to the jaws and a name; *Scan the finished part* comes after a
  program that has ended by itself, and asks for the serial number. Nothing moves before
  *Start the scan*. The tools go out first, then the carriage takes the beam from the jaws to
  the front, 1 mm/s, with the stops that geometrical tolerances need (`Job::scan_stops`).
- The profile comes from the folder given with `--scans`, or is simulated from the planned
  part (`--simulated-scanner`). A simulated result says so in the picture, the file and the PDF.
- A part made from its drawing gets IntuiCAM's measurement report as PDF, in `scans/` beside
  the programs. A scanned and changed part is compared with its changes, and the new scan can be
  changed further. Decisions follow ISO 14253-1: a size too near a limit reads *Not sure*.
- A part made in one set-up is scanned on its bar. *Measure, then part off* in its set-up (on by
  itself on a lathe with a scanner) makes parting off a program of its own (IntuiCAM issue 552):
  when the part is turned, the page offers the scan and *Part it off*, and nothing is asked again
  for the second program. The same goes for a project with that setting and for two programs in a
  folder with their job file. The second program does not run for a planned part that was not
  turned; from a folder the page only says which program comes first. A part that one program
  turns and cuts off is not scanned: what holds it, if anything, is a thin web.

  ![The part is turned and still on its bar](images/cycle-turned.png)
- A size outside its limits: the page names the tool that finished it and offers one correction
  of its wear, if that brings every size the tool finished inside (#179). Unless one is too
  small, the whole program then runs again on the same part: it cuts air down to the last pass.
  Not offered for a simulated scan, nor after a program that pulled the bar out.

  ![Three sizes too large, and the correction for them](images/cycle-too-thick.png)
- `report.toml` beside the programs fills in who, when and where (IntuiCAM
  `docs/measurement-report.md`).
- A part that stands out more than about 150 mm is scanned in one go with the scanner pushed
  forward by hand (issue #147, Intui lathe only). Before each such scan the page turns the
  turret to the station where long tools pass beside the scanner, and names a tool that has to
  come out only when there is no such station. Until the operator says that the scanner is back,
  also after a restart, IntuiGUI runs nothing else. The lathe has no switch for the scanner's
  place, so it takes the operator's word.

  ![Before a long scan: the turret turns, the drill stays in](images/cycle-long-turn.png)

- Left: the distance from beam to tools is the design's 109 mm; the angles a stop is really
  seen from are only known once a real scanner writes them.

**Limits to design for**

- The scanner sees the outside silhouette only. Bores, the front face and whatever is in
  the jaws are not measured: the operator enters them, or a probe measures them (4.4).
- Turning only removes material, and only round features can be edited. Flats, hexagons
  and keyways have to be recognised from the profile's change over a turn and kept clear of.
- A part put back in a chuck does not run true. The scan shows the runout; new surfaces are
  true to the spindle, not to the old ones. The screen says so before the cut and warns
  when the runout is larger than the material to be removed.
- The scanner does not share the X slide with the tool, so the tool's X and Z have to be
  tied to the scan (touch-off, or a test cut that is then scanned) before a size can be
  trusted.

**Needs first:** phases 4 and 5 here, IntuiCAM backlog 15. 8.1 to 8.5 can be built on
simulated scans and the virtual lathe; 8.6 waits for a built scanner and lathe.

## Verification rules (same as IntuiCAM)

- Each test names its reference in a comment (`// Reference: ...`).
- Expected values come from the reference (LinuxCNC on the sim, a standard, a closed form),
  never from running IntuiGUI.
- LinuxCNC is compared by output only, never copied; its source is not read to write code (clean-room rules).
- Every part we write names the proven implementation it is tested against.
- Small features run small scoped tests; the sim CI job runs on every PR once phase 3.5
  exists.
- Every GitHub issue and PR with a visible change carries a screenshot or render.
