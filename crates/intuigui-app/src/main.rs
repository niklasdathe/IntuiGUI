//! `intuigui`: the operator screen.
//!
//! `intuigui` runs on the mock controller (a stand-in for demos); `intuigui --linuxcnc`
//! connects to a running LinuxCNC through `linuxcncrsh` on 127.0.0.1:5007 and `halcmd`.
//! `--ini FILE` reads the port and passwords from the `linuxcncrsh` line of LinuxCNC's INI
//! file (default: port 5007 and LinuxCNC's published passwords).
//! `--programs DIR` lists the programs, IntuiCAM projects and scans of `DIR` on the program page (default: the
//! current folder).
//!
//! In a browser (`trunk serve` in `crates/intuigui-app`) it runs the demo on the mock
//! controller instead, see `web.rs`.
//!
//! The desktop items below are `cfg(not(target_arch = "wasm32"))`: no processes,
//! sockets or folders in a browser.

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(target_arch = "wasm32")]
fn main() {
    web::start();
}

#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

#[cfg(not(target_arch = "wasm32"))]
use intuigui_app::IntuiGui;
#[cfg(not(target_arch = "wasm32"))]
use intuigui_controller::Controller;

#[cfg(not(target_arch = "wasm32"))]
struct App(IntuiGui);

#[cfg(not(target_arch = "wasm32"))]
impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.0.ui(ui);
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn controller() -> Result<Box<dyn Controller>, String> {
    if std::env::args().any(|a| a == "--linuxcnc") {
        let mut config = intuigui_backend_linuxcnc::LinuxCncConfig::default();
        if let Some(ini) = option("--ini") {
            config.rsh = std::fs::read_to_string(&ini)
                .map_err(|e| e.to_string())
                .and_then(|t| intuigui_backend_linuxcnc::rsh::RshConfig::from_ini(&t))
                .map_err(|e| format!("{ini}: {e}"))?;
        }
        let c = intuigui_backend_linuxcnc::LinuxCnc::connect(&config)
            .map_err(|e| format!("cannot connect to LinuxCNC: {e}"))?;
        Ok(Box::new(c))
    } else {
        Ok(Box::new(intuigui_backend_mock::MockLathe::new(
            intuigui_backend_mock::MockConfig::modulathe_v2(),
        )))
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn option(name: &str) -> Option<String> {
    std::env::args().skip_while(|a| a != name).nth(1)
}

#[cfg(not(target_arch = "wasm32"))]
fn program_dir() -> std::path::PathBuf {
    option("--programs").map_or_else(|| ".".into(), std::path::PathBuf::from)
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> Result<(), String> {
    let controller = controller()?;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("IntuiGUI")
            .with_inner_size([1280.0, 800.0]),
        ..Default::default()
    };
    eframe::run_native(
        "IntuiGUI",
        options,
        Box::new(|cc| {
            let mut gui = IntuiGui::with_theme_file(controller, &cc.egui_ctx);
            gui.machine.set_program_dir(program_dir());
            Ok(Box::new(App(gui)))
        }),
    )
    .map_err(|e| e.to_string())
}
