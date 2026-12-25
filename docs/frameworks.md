# Frameworks for IntuiGUI: use, adapt or write

Research of 2026-12-12 for the roadmap's decisions D2–D4. The aim, set by the owner: as
much Rust as possible, in a `MIT OR Apache-2.0` code base, with nothing from the 2025
QtVCP screen. Versions and dates are from crates.io and the projects' repositories on
that day. Per layer: the candidates, the assessment, the recommendation.

> **Revised 2026-12-12, after this research.** The owner set a new direction: IntuiGUI
> is proprietary (all rights reserved) for now, and we **take inspiration from these
> frameworks but write our own implementations where possible**, each tested against a
> known good, proven implementation. So the frameworks below change role:
>
> | Layer | Ours | Inspiration | Test oracle (CI only, never shipped) |
> | --- | --- | --- | --- |
> | LinuxCNC link | `intuigui-backend-linuxcnc`: `linuxcncrsh` protocol client + `halcmd` | linuxcnc-grpc's status/command model | linuxcnc-grpc, LinuxCNC's Python `linuxcnc` module |
> | HAL / I/O | in `intuigui-backend-linuxcnc`: `halcmd`'s documented command mode over a pipe (a native binding only if latency needs it) | linuxcnc-hal-rs | `linuxcnc.stat`, HAL pins read directly |
| Controller interface | `intuigui-controller` trait, LinuxCNC one backend among several | linuxcnc-grpc's proto, grblHAL's protocol | conformance suite recorded from LinuxCNC |
> | Widgets, design system, touch, keypad | ours | egui, Slint, iced, Material/Apple guidelines | usability tests (phase U); egui where behaviour should match |
> | UI toolkit base | egui/wgpu as the drawing and input base (D4, decided 2026-12-12) | iced, Slint | egui's own widgets where behaviour should match |
> | G-code, preview | IntuiCAM `intuicam-nc` (already ours) | — | LinuxCNC `rs274` |
> | 3D mouse | own HID decoder from the USB HID Usage Tables | `solidcraft-space-mouse` | `solidcraft-space-mouse` on recorded reports |
> | Viewer feed | own read-only WebSocket feed | — | the touch screen's own snapshots |
>
> Linking LinuxCNC's GPL libraries (the old "phase 1b" with a `cxx` shim) is excluded by
> the proprietary licence. Slint stays excluded. Permissive crates that remain
> dependencies are allowed by the licence allowlist in the roadmap ("Licence and legal").
> The assessment below is kept as the research record.

**Use** = depend on it as is. **Adapt** = depend on it, with our own layer or a fork.
**Write** = our own code. **Reject** = not used, with the reason.

## Summary

| Layer | Recommendation |
| --- | --- |
| UI toolkit | **Use egui 0.38 / eframe** (as IntuiCAM). **Write** the design system and touch widgets on top. |
| 3D and lathe views | **Use** IntuiCAM's views (split into `intuicam-view`); **adapt** SolidCraft's viewport crates later. |
| Status and commands to LinuxCNC | **Use linuxcnc-grpc** (MIT) first, from a Rust client. **Write** a Rust server for the same proto later, compared with it. |
| HAL pins | **Adapt** `linuxcnc-hal-sys` (refresh for LinuxCNC 2.10). MPG stays wired in HAL. |
| G-code reading and preview | **Use** IntuiCAM's `intuicam-nc` (checked against `rs274`). |
| Touch, kiosk, Pi | egui touch + **own** numeric keypad; **cage** as the kiosk compositor (system package, not Rust); wgpu on Vulkan (v3dv). |
| Phone / browser viewer | **Use** eframe's wasm build; **write** a read-only WebSocket feed (tokio-tungstenite). |
| Camera, 3D mouse, i18n, tests, packaging | nokhwa/v4l, `solidcraft-space-mouse` + own hidraw reader, fluent-rs, egui_kittest, cargo-deb. |

Non-Rust parts left: LinuxCNC itself (C/C++, GPL), the linuxcnc-grpc server (Python,
until our Rust server replaces it), cage (C) and Mesa (C). None is linked into IntuiGUI.

## 1. UI toolkit

| Candidate | Licence, version | Fit | Verdict |
| --- | --- | --- | --- |
| **egui / eframe** | MIT OR Apache-2.0; 0.38.0, 2026-12-01; 12.9 M recent downloads | IntuiCAM and SolidCraft already use it, so the viewport, lathe view and twin come over as they are. wgpu, Wayland/X11, the same code runs in the browser (wasm), AccessKit, and `egui_kittest` for headless UI tests with snapshots. It is immediate mode: the screen is redrawn only when something changes, but each redraw rebuilds the frame, which needs a CPU-time budget on the Pi. Default widgets are desktop-sized and plain, so a touch design system has to be written. | **Use**; write the design system (phase U.3) |
| Slint | GPL-3.0 OR Slint Royalty-free 2.0 OR commercial; 1.19.1 | Technically the best match for a machine panel (declarative UI, touch, a Linux KMS backend with no compositor, designer tooling). But the royalty-free licence says: *"The License does not permit the use of the Software within Embedded Systems … a computer system designed to perform a specific task within a larger mechanical or electrical system."* A lathe's operator panel is that. That leaves GPL-3.0, which conflicts with D1, or a paid licence. | **Reject** (licence) |
| iced | MIT; 0.14.0, 2025-12-07 | Mature Elm-style toolkit on wgpu with a shader widget for 3D and touch events. Choosing it means rewriting IntuiCAM's egui views, and giving up the shared code with IntuiCAM and SolidCraft. | **Reject** (no sharing) |
| Dioxus (Blitz native) | MIT OR Apache-2.0; 0.7.10 | HTML/CSS model, good for forms. The native renderer (Blitz) is young, and the web-view mode brings a browser engine. A live wgpu 3D view inside it is indirect. | **Reject** |
| Freya | MIT; 0.5.4 | Dioxus-style on Skia, which is C++: against "pure Rust". | **Reject** |
| GPUI (Zed) | Apache-2.0; 0.3.0 | Fast desktop UI, but desktop-first, no wasm target, no touch focus. | **Reject** |
| Xilem / Masonry | Apache-2.0; 0.5.0 | Promising but early; API still moving. | **Reject** for now; watch |
| Makepad | MIT OR Apache-2.0; 1.0.0, 2025-05 | Shader-driven, good on touch and mobile, but its own DSL and ecosystem; nothing shared with IntuiCAM. | **Reject** |
| SolidCraft `ui-kit`, `theme` | MIT OR Apache-2.0 (code); brand licence for name, logo, icons | Tokenised egui controls, panels, theme tokens, colour-vision support. Desktop CAD layout, not touch; builds on a vendored egui 0.37 (IntuiCAM: 0.38). | **Adapt later**: borrow the token approach and controls once the egui versions match; never the icons |

## 2. 3D viewport, lathe view, machine twin

- **IntuiCAM's views** (`view3d.rs`, `lathe_view.rs`, `select.rs` in `intuicam-app`, egui +
  egui-wgpu) and the twin (`intuicam-io::machine_model`, checked against Vismach at the
  C1 gate). **Use**, after splitting them into an `intuicam-view` crate (roadmap 0.3).
- **SolidCraft `viewport`, `viewport-gpu`, `viewport-egui`**: orbit camera, picking,
  shading models, section hatches, a headless CPU rasterizer (useful for CI pictures
  without a GPU) and wgpu pipelines in egui paint callbacks. Better than ours in places,
  but tied to egui 0.37 and to SolidCraft's display plans. **Adapt later**, in IntuiCAM
  first so both apps gain; IntuiCAM issue to be filed when phase 2 starts.
- Writing our own renderer: **reject**; there is no gap that needs it.

## 3. Status and commands to LinuxCNC (decision D2)

LinuxCNC's task controller is reached over NML. Its libraries (`libnml`, `liblinuxcnc`,
`emcrsh`) are GPL-2; `hal_lib` is LGPL-2 (file headers at LinuxCNC commit `f6d2c4e`).

| Candidate | What it is | Verdict |
| --- | --- | --- |
| **linuxcnc-grpc** ([repo](https://github.com/dougcalobrisi/linuxcnc-grpc)) | MIT; 1.1.0, last commit 2026-12-05. A gRPC server (Python, on LinuxCNC's `linuxcnc` module) with two protos: `linuxcnc.proto` (full status, about 30 commands incl. jog, home, MDI, program run/pause/step, overrides, tool offsets, tool table reload, errors stream, status stream at a chosen interval, G-code file upload/list) and `hal.proto` (read-only HAL queries and watches). Client crates for Rust (`linuxcnc-grpc`, tonic 0.12 / prost 0.13), Go, Python, Node. LinuxCNC 2.9 or newer. No auth or TLS: bind to `127.0.0.1`. | **Use for phase 1.** It is a known working implementation, maintained, and it already covers phase 3's needs. IntuiGUI only speaks gRPC from Rust, so no GPL code is linked. |
| Our own Rust server for the same proto | A Rust binary that links LinuxCNC's C++ NML libraries through a small `cxx` shim and serves `linuxcnc.proto` with tonic. As a linked work of GPL-2 libraries, this binary must be GPL-2 and lives in its own crate with its own licence; IntuiGUI still talks to it only over the socket. | **Write later (phase 1b)**, when the Python server limits us (latency, deployment on the Pi). Verified differentially: same requests, same answers as linuxcnc-grpc on the sim. |
| `linuxcncrsh` | LinuxCNC's own text protocol over TCP, polled. | **Reject**: fewer status fields, polling, text parsing. |
| Pure-Rust NML | Reading the status buffer and writing commands by reimplementing NML's CMS layer and the C++ structure layouts. | **Reject**: those layouts are internal, not documented, and change between LinuxCNC versions; a mismatch fails silently. |
| Our own Python adapter | A small script on the `linuxcnc` module. | **Reject**: linuxcnc-grpc already is this, with tests and a typed API. |

Speed: linuxcnc-grpc samples status every 100 ms by default; the stream interval is
configurable. The DRO and the live twin need a measured budget (phase 1.2); if 20–50 ms
is not reached, that triggers phase 1b.

## 4. HAL pins

- **MPG and hardware buttons stay in HAL** (encoder → `joint.N.jog-counts`, the standard
  LinuxCNC way); the screen only selects axis and increment through its own pins.
- **`linuxcnc-hal` / `linuxcnc-hal-sys`** (MIT OR Apache-2.0, jamwaffles): a userspace
  HAL component in Rust, linking `hal_lib` (LGPL-2) dynamically. Last release 0.3.0 in
  2022; builds against LinuxCNC headers through bindgen. **Adapt**: check it against
  2.10's `hal.h`; fork and refresh if needed (spike in phase 1.4).
- linuxcnc-grpc's HAL service is read-only (by design), so it serves monitoring only.

## 5. G-code reading, preview, cycles

- **`intuicam-nc`** (IntuiCAM): a strict reader with motion semantics, compared with
  LinuxCNC's `rs274` within 1 µm on every canonical move. **Use** for preview, backplot
  and the pre-run check.
- `gcode` crate (MIT OR Apache-2.0, 0.7.0): a syntax parser only, no modal semantics.
  **Reject.**
- Conversational cycles: **write** on `intuicam-post` (roadmap phase 6).

## 6. Touch, kiosk and the Raspberry Pi

- Touch input: winit delivers touch events, and egui handles taps, drags and pinch zoom.
  **Write** the rest: large-target widgets, a numeric keypad (no usable Rust on-screen
  keyboard exists for egui; numeric entry is the main need), touch navigation in the 3D view.
- Kiosk: **cage** (MIT, C; Wayland kiosk compositor, Debian package) runs the one
  fullscreen app. It is installed on the machine, not shipped in our build. A Rust
  kiosk compositor on Smithay is possible but nothing mature exists; backlog.
- GPU: the Raspberry Pi 5's V3DV driver is Vulkan 1.3 conformant since Mesa 24.3
  (Phoronix), so wgpu can run on Vulkan, with GL as fallback. Frame-time budget measured
  on the Pi (roadmap 7.1).
- Async and services: tokio; packages with cargo-deb; systemd units.

## 7. Phone and browser viewer

- **eframe's wasm build** (as IntuiCAM's web app) of a read-only viewer: status, progress,
  twin, camera snapshot. **Use.**
- Feed: browsers cannot speak plain gRPC. **Write** a read-only WebSocket feed
  (tokio-tungstenite, MIT) in the IntuiGUI app or bridge, carrying `intuigui-protocol`
  snapshots (serde). The viewer build has no command path at all.
- PWA manifest as in IntuiCAM backlog 11.

## 8. Other pieces

| Need | Pick | Notes |
| --- | --- | --- |
| Camera | `nokhwa` (Apache-2.0, 0.10.11) or `v4l` (MIT, 0.14, 2023) | USB UVC cameras over V4L2. Pi CSI cameras need libcamera (C++): prefer a USB camera. |
| 3D mouse | `solidcraft-space-mouse` (pure Rust, no I/O) + our own hidraw reader | HID Multi-axis Controller per the USB HID Usage Tables; IntuiCAM issue #5 shares it. |
| Translations | our own `tr!` on a gettext PO file (`intuigui-words`) instead of `fluent` | English and German; checked while compiling, nothing to load. |
| UI tests | `egui_kittest` 0.38 | Headless, AccessKit queries, wgpu snapshots; drives the sim CI job (phase 3.5). |
| Tool table, ini | IntuiCAM `intuicam-tooling::linuxcnc` | Already checked against LinuxCNC's `inivar`. |

## Sources

- crates.io API, 2026-12-12: egui, iced, slint, freya, dioxus, gpui, xilem, makepad-widgets,
  linuxcnc-grpc, linuxcnc-hal(-sys), egui_kittest, nokhwa, v4l, fluent, tokio-tungstenite, gcode.
- Slint Royalty-free Desktop, Mobile, and Web Applications License 2.0, §3 Limitations
  (`LICENSES/LicenseRef-Slint-Royalty-free-2.0.md` in slint-ui/slint).
- linuxcnc-grpc README, `proto/linuxcnc.proto`, `proto/hal.proto`, `src/linuxcnc_grpc/hal_service.py`.
- LinuxCNC `src/hal/hal_lib.c` (LGPL-2) and `src/emc/usr_intf/emcrsh.cc` (GPL-2) at `f6d2c4e`.
- SolidCraft `crates/*/Cargo.toml` at `489efc6` (descriptions, egui 0.37 workspace pin), `LICENSE-BRAND`.
- Phoronix, "Raspberry Pi Driver Updated With Vulkan 1.3 Support" (Mesa 24.3 V3DV).
