# Third-party notices

IntuiGUI is proprietary, all rights reserved (see [`LICENSE`](LICENSE)).

The repository contains no third-party source code; its Rust dependencies are listed below. The 2025 Python/QtVCP screen,
which contained files copied from or built on LinuxCNC QtVCP (GPL), was removed from
`main`; it remains in the git history (up to commit `3a306d2`) under the GNU General
Public License version 3, as section 4 of the licence says.

## Rust dependencies

Only permissive licences on the roadmap's allowlist are accepted ("Licence and legal");
`cargo-deny` checks this on every PR. The full licence texts and copyright lines are
bundled with every release build (roadmap phase 7.2); until then the licence of each crate
is in its repository, linked below.

| Crate | Licence | Repository | Use |
| --- | --- | --- | --- |
| serde, serde_core | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | built in |
| serde_derive | MIT OR Apache-2.0 | https://github.com/serde-rs/serde | build time (macro) |
| proc-macro2 | MIT OR Apache-2.0 | https://github.com/dtolnay/proc-macro2 | build time |
| quote | MIT OR Apache-2.0 | https://github.com/dtolnay/quote | build time |
| syn | MIT OR Apache-2.0 | https://github.com/dtolnay/syn | build time |
| unicode-ident | (MIT OR Apache-2.0) AND Unicode-3.0 | https://github.com/dtolnay/unicode-ident | build time |
| serde_json | MIT OR Apache-2.0 | https://github.com/serde-rs/json | tests only |
| itoa | MIT OR Apache-2.0 | https://github.com/dtolnay/itoa | tests only |
| memchr | Unlicense OR MIT (used under MIT) | https://github.com/BurntSushi/memchr | tests only |
| zmij | MIT | https://github.com/dtolnay/zmij | tests only |

## Programs IntuiGUI works with but does not contain

| Program | Licence | How IntuiGUI uses it |
| --- | --- | --- |
| LinuxCNC (incl. `linuxcncrsh`, `halcmd`) | GPL-2.0 | Separate programs; IntuiGUI's LinuxCNC backend talks to `linuxcncrsh` over a local socket and to `halcmd` over a pipe, and never links them. |
| GNU coreutils `stdbuf` | GPL-3.0 | Separate program, may wrap `halcmd` to line-buffer its output; not shipped with IntuiGUI. |
| linuxcnc-grpc 1.1.0 (Python, with grpcio and protobuf) | MIT (grpcio Apache-2.0, protobuf BSD-3-Clause) | Test oracle only: installed in CI next to the simulator and queried by `tests/oracle/grpc_oracle.py`; never shipped. |
