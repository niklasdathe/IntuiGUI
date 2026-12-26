//! IntuiGUI's front end: our own screens and widgets on egui (roadmap decision D4).

#![forbid(unsafe_code)]

pub mod by_hand;
pub mod closing;
pub mod cycles;
pub mod demo;
mod files;
#[cfg(not(target_arch = "wasm32"))]
pub mod lathe_model;
mod layout;
pub mod log;
pub mod machine;
pub mod pad;
pub mod part;
#[cfg(not(target_arch = "wasm32"))]
pub mod phone;
pub mod program;
pub mod report;
pub mod scan;
pub mod scan_cycle;
pub mod scan_turret;
mod set_tools;
#[cfg(not(target_arch = "wasm32"))]
pub mod settings;
pub mod stick;
pub mod stop;
pub mod tips;
pub mod tools;
mod twin;
#[cfg(not(target_arch = "wasm32"))]
mod twin_shapes;
mod words;

use intuigui_controller::Controller;
/// Drawn alike on the lathe's screen and on the viewer's page.
pub use intuigui_viewer::{backplot, design};
use intuigui_words::{Language, language, set_language, tr};

/// The user's theme file (IntuiCAM's `docs/theme.md`).
#[cfg(not(target_arch = "wasm32"))]
type ThemeFile = intuicam_theme::file::Watcher;

/// In the browser there is no theme file: the built-in theme only.
#[cfg(target_arch = "wasm32")]
type ThemeFile = NoThemeFile;

/// Stands for the theme file in the browser, where there is none.
#[cfg(target_arch = "wasm32")]
struct NoThemeFile {
    error: Option<String>,
}

#[cfg(target_arch = "wasm32")]
impl NoThemeFile {
    fn poll(&mut self, _ctx: &egui::Context) {}
    fn save_preference(&mut self, _p: intuicam_theme::Preference) {}
}

/// The application: for now one page, the machine page.
pub struct IntuiGui {
    /// The machine page.
    pub machine: machine::MachinePage,
    /// The user's theme file, shared with IntuiCAM, when the app reads one.
    theme: Option<ThemeFile>,
    closing: closing::Closing,
    /// Where the choices of this screen are kept, and what is there now.
    #[cfg(not(target_arch = "wasm32"))]
    kept: Option<(std::path::PathBuf, settings::Settings)>,
    /// Lets phones and browsers in the network watch.
    #[cfg(not(target_arch = "wasm32"))]
    pub phone: phone::Phone,
}

/// What the operator sees instead of the pages when there is no controller to work with:
/// LinuxCNC opens IntuiGUI without a terminal, so a message there would go unseen.
pub fn no_controller(ui: &mut egui::Ui, reason: &str) {
    design::alarm(ui, 16.0, |ui, ink| {
        ui.set_width(ui.available_width());
        ui.label(
            egui::RichText::new(tr!("IntuiGUI cannot control this machine"))
                .heading()
                .color(ink),
        );
    });
    ui.add_space(16.0);
    ui.label(reason);
    ui.label(tr!(
        "The machine itself may still be on. Close this window when you have read this."
    ));
}

impl IntuiGui {
    /// The app on a controller with the built-in theme. Call [`design::install`] on the
    /// context once.
    pub fn new(controller: Box<dyn Controller>) -> IntuiGui {
        IntuiGui {
            machine: machine::MachinePage::new(controller),
            theme: None,
            closing: closing::Closing::default(),
            #[cfg(not(target_arch = "wasm32"))]
            kept: None,
            #[cfg(not(target_arch = "wasm32"))]
            phone: phone::Phone::default(),
        }
    }

    /// The app on a controller with the user's theme file (IntuiCAM's `docs/theme.md`):
    /// installs it on the context and follows changes to it, so IntuiGUI and IntuiCAM
    /// look the same.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_theme_file(controller: Box<dyn Controller>, ctx: &egui::Context) -> IntuiGui {
        let watcher = intuicam_theme::file::Watcher::install(
            ctx,
            intuicam_theme::Density::Touch,
            egui::FontDefinitions::empty(),
        );
        IntuiGui {
            machine: machine::MachinePage::new(controller),
            theme: Some(watcher),
            closing: closing::Closing::default(),
            #[cfg(not(target_arch = "wasm32"))]
            kept: None,
            #[cfg(not(target_arch = "wasm32"))]
            phone: phone::Phone::default(),
        }
    }

    /// Keeps the language chosen and the commands typed in the file at `path`, and offers
    /// the commands it has.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn keep_settings(&mut self, path: std::path::PathBuf) {
        let settings = settings::Settings::load(&path);
        self.machine.set_history(settings.commands.clone());
        self.kept = Some((path, settings));
    }

    /// Writes the settings when `language` was chosen or a command was typed.
    #[cfg(not(target_arch = "wasm32"))]
    fn save_settings(&mut self, language: Option<Language>) {
        let Some((path, now)) = &mut self.kept else {
            return;
        };
        let new = settings::Settings {
            language: language
                .map(|l| l.code().into())
                .or_else(|| now.language.clone()),
            commands: self.machine.history().to_vec(),
        };
        if new != *now {
            // Tried once: a full disk must not be written to in every frame.
            if let Err(e) = new.save(path) {
                self.machine
                    .note(&tr!("The choices of this screen are not saved: {e}."));
            }
            *now = new;
        }
    }

    /// Draw one frame.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        if let Some(w) = &mut self.theme {
            w.poll(ui.ctx());
        }
        egui::Frame::new()
            .fill(design::palette(ui.ctx()).page)
            .inner_margin(design::space::L)
            .show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                egui::Panel::bottom("screen")
                    .show_separator_line(false)
                    .frame(egui::Frame::new())
                    .show(ui, |ui| self.screen_choice(ui));
                self.machine.ui(ui);
                #[cfg(not(target_arch = "wasm32"))]
                self.save_settings(None);
                #[cfg(not(target_arch = "wasm32"))]
                {
                    self.phone.publish(&mut self.machine);
                    self.phone.panel(ui.ctx());
                }
                self.closing.ui(ui, &mut self.machine);
            });
    }

    /// The language, and light, dark or like the system, at the foot of the page. Saved to the theme
    /// file, so IntuiCAM follows.
    fn screen_choice(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // everything in one row on the upright screen
            ui.spacing_mut().button_padding.x = 10.0;
            // right to left: the choices in reverse, then their label
            let now = intuicam_theme::themes(ui.ctx()).preference;
            for p in intuicam_theme::Preference::ALL.iter().rev() {
                if ui
                    .selectable_label(now == *p, words::preference(*p))
                    .clicked()
                    && now != *p
                {
                    intuicam_theme::set_preference(ui.ctx(), *p);
                    if let Some(w) = &mut self.theme {
                        w.save_preference(*p);
                    }
                }
            }
            ui.label(
                egui::RichText::new(tr!("Screen"))
                    .font(design::text::small())
                    .color(design::palette(ui.ctx()).ink_muted),
            );
            ui.add_space(design::space::M);
            // named in itself, so that whoever cannot read the screen finds it
            for l in Language::ALL.into_iter().filter(|l| *l != language()) {
                if ui.selectable_label(false, l.name()).clicked() {
                    set_language(l);
                    #[cfg(not(target_arch = "wasm32"))]
                    self.save_settings(Some(l));
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                ui.add_space(design::space::M);
                self.phone.button(ui);
            }
            if let Some(e) = self.theme.as_ref().and_then(|w| w.error.as_ref()) {
                ui.label(
                    egui::RichText::new(tr!("Theme file: {e}"))
                        .font(design::text::small())
                        .color(design::Role::Emergency.swatch(ui.ctx()).fill),
                );
            }
        });
    }
}
