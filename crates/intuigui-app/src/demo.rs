//! The demo set-up of the browser preview: IntuiGUI on the mock controller, with the
//! programs of `demo/` held in memory (a browser has no program folder) and a notice on
//! every page that this is not a machine. LinuxCNC cannot run in a browser.

use std::path::PathBuf;

use crate::IntuiGui;
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_words::tr;

/// Shown above every page of the demo.
#[must_use]
pub fn notice() -> &'static str {
    tr!("Demo: a stand-in lathe, no real machine.")
}

/// The demo's program folder, as the program page shows it.
const DEMO_DIR: &str = "/demo";

/// The demo programs: (file name, text).
pub const PROGRAMS: [(&str, &str); 2] = [
    ("shaft.ngc", include_str!("../demo/shaft.ngc")),
    ("pin.ngc", include_str!("../demo/pin.ngc")),
];

/// A part to change: IntuiSCAN's simulated scan of a shaft (its file says so, and the page
/// shows it), see `tests/programs/scans/SOURCE.md`.
pub const SCAN: (&str, &str) = (
    "scanned_shaft.json",
    include_str!("../tests/programs/scans/collar_shaft.json"),
);

/// The demo app: the mock lathe holding the demo programs, the same programs on the
/// program page, and the demo notice.
pub fn demo_app() -> IntuiGui {
    let mut lathe = MockLathe::new(MockConfig::modulathe_v2());
    let mut programs = Vec::new();
    for (name, text) in PROGRAMS {
        let path = PathBuf::from(DEMO_DIR).join(name);
        lathe.add_program(path.display().to_string(), text);
        programs.push((path, text.to_string()));
    }
    programs.push((PathBuf::from(DEMO_DIR).join(SCAN.0), SCAN.1.to_string()));
    let held = lathe.programs();
    let mut gui = IntuiGui::new(Box::new(lathe));
    gui.machine.set_programs_in_memory(
        PathBuf::from(DEMO_DIR),
        programs,
        Box::new(move |path, text| held.add(path, text)),
    );
    gui.machine
        .set_scanner(crate::scan_cycle::Scanner::simulated());
    gui.machine.notice = Some(notice);
    gui
}
