//! An IntuiCAM project on the program page (roadmap phase 2.1): the part and its plan in
//! IntuiCAM's shared lathe view, and the program posted from it, ready to run.
//!
//! Reference: IntuiCAM's own CLI at the pinned commit (`tests/programs/parts/SOURCE.md`).
//! The program IntuiGUI posts from the project must equal the one IntuiCAM posted from
//! it, byte for byte.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/project-page.png`.

use std::path::{Path, PathBuf};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};

type H = Harness<'static, IntuiGui>;

fn parts() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/programs/parts")
}

fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    h.step();
    h.step();
}

#[test]
fn a_project_shows_its_part_and_posts_what_intuicam_posts() {
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(MockConfig::modulathe_v2())));
    gui.machine.set_program_dir(parts());
    let mut h = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    press(&mut h, "Program");
    press(&mut h, "collar_shaft.intuicam");
    h.get_by_label("Plan");
    // the steps IntuiCAM planned
    h.get_by_label_contains("collar_shaft.ngc  ·  5 steps");
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        img.save(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/project-page.png"))
            .unwrap_or_else(|e| panic!("save: {e}"));
    }

    let want = std::fs::read_to_string(parts().join("collar_shaft.ngc")).unwrap_or_default();
    let posted =
        std::fs::read_to_string(std::env::temp_dir().join("intuigui-projects/collar_shaft.ngc"))
            .unwrap_or_default();
    assert!(!want.is_empty());
    assert_eq!(
        posted, want,
        "IntuiGUI posted a different program than IntuiCAM"
    );

    press(&mut h, "Toolpath");
    if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() {
        h.step();
        let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
        img.save(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/project-toolpath.png"),
        )
        .unwrap_or_else(|e| panic!("save: {e}"));
    }
}
