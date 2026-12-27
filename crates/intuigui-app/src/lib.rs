//! IntuiGUI's front end: our own screens and widgets on egui (roadmap decision D4).

#![forbid(unsafe_code)]

mod bores;
pub mod by_hand;
pub mod closing;
mod correction;
pub mod cycles;
pub mod demo;
pub mod edit;
mod files;
pub mod glance;
pub mod hold;
#[cfg(not(target_arch = "wasm32"))]
pub mod lathe_model;
mod layout;
pub mod lock;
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
pub mod steps;
pub mod stick;
pub mod stop;
pub mod tips;
pub mod tools;
#[cfg(not(target_arch = "wasm32"))]
mod transport;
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
    /// The red bar that locks the slides while the lathe travels.
    #[cfg(not(target_arch = "wasm32"))]
    transport: transport::Transport,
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
            #[cfg(not(target_arch = "wasm32"))]
            transport: transport::Transport::default(),
        }
    }

    /// With G-code shown, as the settings page switches it on.
    #[must_use]
    pub fn for_experts(mut self) -> IntuiGui {
        self.machine.set_expert(true);
        self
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
            #[cfg(not(target_arch = "wasm32"))]
            transport: transport::Transport::default(),
        }
    }

    /// Keeps the language chosen and the commands typed in the file at `path`, and offers
    /// the commands it has.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn keep_settings(&mut self, path: std::path::PathBuf) {
        let settings = settings::Settings::load(&path);
        self.machine.set_history(settings.commands.clone());
        self.machine.set_expert(settings.expert);
        self.machine.set_last_file(settings.file.clone());
        self.machine.lock.set_code(settings.code.clone());
        self.kept = Some((path, settings));
    }

    /// Whether the page about the transport bar stands in place of all others: on the lathe's
    /// first start, and to pack it.
    #[cfg(not(target_arch = "wasm32"))]
    fn transport_asks(&mut self) -> bool {
        let first = self
            .kept
            .as_ref()
            .is_some_and(|(_, s)| !s.transport_bar_out);
        self.transport.asks(first, &self.machine)
    }

    /// Keeps whether the bar is out for the next start.
    #[cfg(not(target_arch = "wasm32"))]
    fn keep_bar(&mut self, out: bool) {
        if let Some((path, now)) = &mut self.kept {
            now.transport_bar_out = out;
            if let Err(e) = now.save(path) {
                self.machine
                    .note(&tr!("The choices of this screen are not saved: {e}."));
            }
        }
    }

    /// Writes the settings when `language` was chosen, a command was typed or the switch for
    /// experts was turned.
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
            transport_bar_out: now.transport_bar_out,
            file: (self.machine.program_page().picked().map(Into::into))
                .or_else(|| now.file.clone()),
            expert: self.machine.expert(),
            code: self.machine.lock.code().map(Into::into),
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
                // the settings page has them; these pages stand in place of its tab
                #[cfg(not(target_arch = "wasm32"))]
                let alone = self.transport_asks() || self.machine.lost();
                #[cfg(target_arch = "wasm32")]
                let alone = self.machine.lost();
                if alone {
                    egui::Panel::bottom("screen")
                        .show_separator_line(false)
                        .frame(egui::Frame::new())
                        .show(ui, |ui| self.screen_choice(ui));
                }
                #[cfg(not(target_arch = "wasm32"))]
                if self.transport_asks() {
                    if let Some(out) = self.transport.ui(ui, &mut self.machine) {
                        self.keep_bar(out);
                    }
                } else {
                    self.machine.ui(ui);
                }
                #[cfg(target_arch = "wasm32")]
                self.machine.ui(ui);
                if !alone && self.machine.view() == machine::View::Settings {
                    self.settings_page(ui);
                }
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

    /// Takes over the choice of light, dark or like the system. Saved to the theme file, so
    /// IntuiCAM follows.
    fn prefer(&mut self, ctx: &egui::Context, p: intuicam_theme::Preference) {
        intuicam_theme::set_preference(ctx, p);
        if let Some(w) = &mut self.theme {
            w.save_preference(p);
        }
    }

    fn speak(&mut self, l: Language) {
        set_language(l);
        #[cfg(not(target_arch = "wasm32"))]
        self.save_settings(Some(l));
    }

    /// The page behind the gear wheel: what is chosen once and then left alone (issue #222).
    fn settings_page(&mut self, ui: &mut egui::Ui) {
        use machine::{card, choice, plain_button};
        let said = |ui: &mut egui::Ui, text: &str| {
            ui.label(
                egui::RichText::new(text)
                    .font(design::text::small())
                    .color(design::palette(ui.ctx()).ink_muted),
            );
        };
        let area = ui.available_rect_before_wrap();
        let sides = layout::columns(area, [0.5, 0.5]);
        let ui = &mut layout::part(ui, ("settings", 0), sides[0]);
        card(ui, tr!("Language"), |ui| {
            ui.horizontal(|ui| {
                // each named in itself, so that whoever cannot read the screen finds it
                for l in Language::ALL {
                    if choice(ui, l.name(), l == language()).clicked() {
                        self.speak(l);
                    }
                }
            });
        });
        ui.add_space(design::space::M);
        card(ui, tr!("Screen"), |ui| {
            let now = intuicam_theme::themes(ui.ctx()).preference;
            ui.horizontal_wrapped(|ui| {
                for p in intuicam_theme::Preference::ALL {
                    if choice(ui, words::preference(p), now == p).clicked() {
                        self.prefer(ui.ctx(), p);
                    }
                }
            });
            self.theme_error(ui);
        });
        ui.add_space(design::space::M);
        card(ui, tr!("Lock"), |ui| self.machine.lock.settings(ui));
        // which language and how bright stay free: whoever cannot read the screen needs them
        let open = !self.machine.lock.is_locked();
        ui.add_space(design::space::M);
        card(ui, tr!("G-code"), |ui| {
            if !open {
                ui.disable();
            }
            let now = self.machine.expert();
            ui.horizontal(|ui| {
                for (label, on) in [(tr!("Hidden"), false), (tr!("Shown"), true)] {
                    if choice(ui, label, now == on).clicked() {
                        self.machine.set_expert(on);
                    }
                }
            });
            said(
                ui,
                tr!("Shows the lines of a program, One line, and a field for typed commands."),
            );
        });
        #[cfg(not(target_arch = "wasm32"))]
        {
            let ui = &mut layout::part(ui, ("settings", 1), sides[1]);
            if !open {
                ui.disable();
            }
            card(ui, tr!("Phone"), |ui| {
                said(ui, tr!("Phones in the same network can watch this lathe."));
                self.phone.button(ui);
            });
            if transport::has_bar(&self.machine) {
                ui.add_space(design::space::M);
                card(ui, tr!("Moving the lathe to another place"), |ui| {
                    if plain_button(ui, tr!("Put the transport bar in"), true).clicked() {
                        self.transport.pack();
                    }
                });
            }
        }
        #[cfg(target_arch = "wasm32")]
        let _ = plain_button;
    }

    fn theme_error(&self, ui: &mut egui::Ui) {
        if let Some(e) = self.theme.as_ref().and_then(|w| w.error.as_ref()) {
            ui.label(
                egui::RichText::new(tr!("Theme file: {e}"))
                    .font(design::text::small())
                    .color(design::Role::Emergency.swatch(ui.ctx()).fill),
            );
        }
    }

    /// The language, and light, dark or like the system, at the foot of a page without tabs.
    fn screen_choice(&mut self, ui: &mut egui::Ui) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // right to left: the choices in reverse, then their label
            let now = intuicam_theme::themes(ui.ctx()).preference;
            for p in intuicam_theme::Preference::ALL.iter().rev() {
                if ui
                    .selectable_label(now == *p, words::preference(*p))
                    .clicked()
                    && now != *p
                {
                    self.prefer(ui.ctx(), *p);
                }
            }
            ui.label(
                egui::RichText::new(tr!("Screen"))
                    .font(design::text::small())
                    .color(design::palette(ui.ctx()).ink_muted),
            );
            ui.add_space(design::space::M);
            for l in Language::ALL.into_iter().filter(|l| *l != language()) {
                if ui.selectable_label(false, l.name()).clicked() {
                    self.speak(l);
                }
            }
            self.theme_error(ui);
        });
    }
}
