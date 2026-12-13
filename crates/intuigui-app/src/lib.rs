//! IntuiGUI's front end: our own screens and widgets on egui (roadmap decision D4).

#![forbid(unsafe_code)]

pub mod design;
pub mod machine;
pub mod program;

use intuigui_controller::Controller;

/// The application: for now one page, the machine page.
pub struct IntuiGui {
    /// The machine page.
    pub machine: machine::MachinePage,
}

impl IntuiGui {
    /// The app on a controller. Call [`design::install`] on the context once.
    pub fn new(controller: Box<dyn Controller>) -> IntuiGui {
        IntuiGui {
            machine: machine::MachinePage::new(controller),
        }
    }

    /// Draw one frame.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(design::PAGE)
            .inner_margin(design::space::L)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                self.machine.ui(ui);
            });
    }
}
