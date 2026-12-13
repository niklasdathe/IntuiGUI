//! `intuigui`: the operator screen.
//!
//! `intuigui` runs on the mock controller (a stand-in for demos); `intuigui --linuxcnc`
//! connects to a running LinuxCNC through `linuxcncrsh` on 127.0.0.1:5007 and `halcmd`.
//! `--programs DIR` lists the programs of `DIR` on the program page (default: the
//! current folder).

use std::time::Duration;

use intuigui_app::IntuiGui;
use intuigui_controller::Controller;

struct App(IntuiGui);

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.0.ui(ui);
        ui.ctx().request_repaint_after(Duration::from_millis(50));
    }
}

fn controller() -> Result<Box<dyn Controller>, String> {
    if std::env::args().any(|a| a == "--linuxcnc") {
        let c = intuigui_backend_linuxcnc::LinuxCnc::connect(
            &intuigui_backend_linuxcnc::LinuxCncConfig::default(),
        )
        .map_err(|e| format!("cannot connect to LinuxCNC: {e}"))?;
        Ok(Box::new(c))
    } else {
        Ok(Box::new(intuigui_backend_mock::MockLathe::new(
            intuigui_backend_mock::MockConfig::modulathe_v2(),
        )))
    }
}

fn program_dir() -> std::path::PathBuf {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == "--programs")
        .and_then(|i| args.get(i + 1))
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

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
            intuigui_app::design::install(&cc.egui_ctx);
            let mut gui = IntuiGui::new(controller);
            gui.machine.set_program_dir(program_dir());
            Ok(Box::new(App(gui)))
        }),
    )
    .map_err(|e| e.to_string())
}
