# IntuiGUI — working rules

## Rule 1: every test is anchored to an outside authority

Test against **a standard, a known working implementation, or a source that holds a lot
of trust**, never only against the author's own expectations. For IntuiGUI the main
references are LinuxCNC itself on `linuxcnc-lathe-sim` (`linuxcnc.stat`, `halcmd`,
`rs274`, Vismach), linuxcnc-grpc as a second implementation of the same status and
commands, the standards named in `docs/roadmap.md`, and usability tests (ISO 9241-11).

- Each test names its reference in a comment (`// Reference: ...`).
- Expected values come from the reference, not from running the code.
- Where no outside reference exists, say so and keep it a regression test.

## Rule 2: follow official standards wherever possible

ISO, EN, DIN and IEC for naming, symbols, colours, axes and file formats (ISO 841 axes,
ISO 6983 G-code, IEC 60073 colours, ISO 7000 / IEC 60417 symbols, ISO 9241 usability).
Cite standard and clause; mark values **unverified** where the text could not be checked.

## Start fresh, our own implementations

- The 2025 Python/QtVCP screen (git history up to `3a306d2`) is **not** context for new
  work: do not use its code, layout or style as a model.
- Other frameworks are studied for ideas only. Where possible we write the part
  ourselves, in Rust, and test it against a proven implementation. Proven
  implementations are test oracles in CI, never shipped.
- It must be intuitive to use: follow "Intuitive by design" in `docs/roadmap.md`.

## Legal (clean room)

- No code, comments, tables or file layouts copied from any other project.
- Do not read GPL/LGPL source (LinuxCNC, QtVCP) to write code; use LinuxCNC's published
  documentation and the running program's behaviour. Record the source of each
  interface in the doc comment.
- Never link LinuxCNC's GPL libraries (`libnml`, `liblinuxcnc`, `librs274`, the
  `linuxcnc` Python module, `liblinuxcnchal`); talk to LinuxCNC through `linuxcncrsh` and
  `halcmd` only, plus the read-only look at the kind of the next operator message on
  LinuxCNC's message server (`queue.rs`, issue #71). Behaviour observed on the running program goes into
  `docs/bridge/linuxcnc-observed.md`.
- Dependencies only under the licence allowlist in `docs/roadmap.md`; every one listed
  in `THIRD_PARTY_NOTICES.md`; `cargo-deny` in CI.
- Licensed standards the owner provides are for checking values only; never commit
  their text or tables.

## Architecture

- Pure Rust in every shipped build. Crates: `intuigui-protocol` (host-independent,
  wasm), `intuigui-controller` (the `Controller` trait and the conformance suite),
  `intuigui-backend-linuxcnc`, `intuigui-backend-mock`, `intuigui-bridge`, `intuigui-core`,
  `intuigui-app`, `intuigui-viewer` (phones and browsers; read-only, never gets the controller
  interface: `scripts/viewer_is_read_only.sh`).
- Controller-agnostic: screens and bridge see only the `Controller` trait and the protocol
  types, never one controller's names. LinuxCNC is one backend; a future Rust controller
  or a serial controller must plug in without touching the screens.
- Shared with IntuiCAM, not copied: viewport, twin, `intuicam-nc`, job pipeline.
- Axes per ISO 841: `Z` along the spindle, `X` radial; G-code `X` is a diameter.

## Working agreements

- Workflow: a GitHub issue and a linked PR per change, merged when CI is green; renders
  or screenshots on visible changes; every bug or gap found gets an issue.
- Commits authored as the repository owner, with no assistant names, `Co-Authored-By`
  or session trailers; no Claude session or project-thread links on any GitHub item.
- Never force-push or rewrite pushed history without the owner's go-ahead.
- Open work and its order: `docs/roadmap.md`.
