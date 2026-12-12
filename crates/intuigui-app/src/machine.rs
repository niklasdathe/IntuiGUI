//! The machine page, first prototype (roadmap phases U.2 and 3.1–3.2): what the machine
//! is doing, where the tool is, and the one obvious next step.
//!
//! It sees only the `Controller` trait and protocol types, so it runs unchanged on the
//! mock backend and on LinuxCNC. Words are plain language, not controller jargon
//! (roadmap, "Intuitive by design"); colours carry their IEC 60073 meaning only.

use egui::{Align, Button, Frame, Layout, RichText, Ui};
use intuigui_controller::Controller;
use intuigui_protocol::{
    Axis, Command, Event, MachineState, MachineStatus, OperatingMode, ProgramState,
    SpindleDirection,
};

use crate::design::{self, Role, space, text};

/// How the machine is, in the operator's words.
#[derive(Debug, Clone, PartialEq)]
pub struct Headline {
    /// IEC 60073 meaning.
    pub role: Role,
    /// One or two words.
    pub title: &'static str,
    /// One sentence on what it means.
    pub detail: &'static str,
}

/// An action the operator can take now.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    /// Button text.
    pub label: &'static str,
    /// Commands sent, in order.
    pub commands: Vec<Command>,
}

fn all_homed(s: &MachineStatus) -> bool {
    !s.homed.is_empty() && s.homed.iter().all(|(_, h)| *h)
}

/// The headline for a status.
pub fn headline(s: &MachineStatus) -> Headline {
    match (s.state, s.program_state) {
        (MachineState::EmergencyStop, _) => Headline {
            role: Role::Emergency,
            title: "Emergency stop",
            detail: "Release the emergency stop button, then reset.",
        },
        (MachineState::Off, _) => Headline {
            role: Role::Neutral,
            title: "Switched off",
            detail: "The drives are off. Switch on to move the machine.",
        },
        (MachineState::On, ProgramState::Running) => Headline {
            role: Role::Normal,
            title: if s.mode == OperatingMode::Automatic {
                "Running program"
            } else {
                "Moving"
            },
            detail: "The machine is working.",
        },
        (MachineState::On, ProgramState::Paused) => Headline {
            role: Role::Abnormal,
            title: "Paused",
            detail: "Motion is held. Continue, or stop the program.",
        },
        (MachineState::On, ProgramState::Idle) if !all_homed(s) => Headline {
            role: Role::Abnormal,
            title: "Not homed",
            detail: "The machine does not know where it is yet. Home all axes.",
        },
        (MachineState::On, ProgramState::Idle) => Headline {
            role: Role::Normal,
            title: "Ready",
            detail: "Switched on and homed.",
        },
    }
}

/// The one obvious next step, if there is one.
pub fn next_step(s: &MachineStatus) -> Option<Action> {
    let a = |label, commands| Some(Action { label, commands });
    match (s.state, s.program_state) {
        (MachineState::EmergencyStop, _) => {
            a("Reset emergency stop", vec![Command::ResetEmergencyStop])
        }
        (MachineState::Off, _) => a("Switch on", vec![Command::PowerOn]),
        (MachineState::On, ProgramState::Running) => a("Pause", vec![Command::Pause]),
        (MachineState::On, ProgramState::Paused) => a("Continue", vec![Command::Resume]),
        (MachineState::On, ProgramState::Idle) if !all_homed(s) => a(
            "Home all axes",
            vec![Command::SetMode(OperatingMode::Manual), Command::HomeAll],
        ),
        (MachineState::On, ProgramState::Idle) => None,
    }
}

/// Other actions that fit the state, less prominent than the next step.
pub fn other_actions(s: &MachineStatus) -> Vec<Action> {
    match (s.state, s.program_state) {
        (MachineState::On, ProgramState::Paused | ProgramState::Running) => vec![Action {
            label: "Stop program",
            commands: vec![Command::Abort],
        }],
        (MachineState::On, ProgramState::Idle) => vec![Action {
            label: "Switch off",
            commands: vec![Command::PowerOff],
        }],
        _ => Vec::new(),
    }
}

/// The operating mode in plain words.
pub fn mode_words(m: OperatingMode) -> &'static str {
    match m {
        OperatingMode::Manual => "Manual",
        OperatingMode::Automatic => "Program",
        OperatingMode::ManualDataInput => "Commands",
    }
}

/// The machine page and the controller it drives.
pub struct MachinePage {
    controller: Box<dyn Controller>,
    status: Result<MachineStatus, String>,
    messages: Vec<(Role, String)>,
}

impl MachinePage {
    /// A page for a controller.
    pub fn new(controller: Box<dyn Controller>) -> MachinePage {
        MachinePage {
            controller,
            status: Err("not read yet".into()),
            messages: Vec::new(),
        }
    }

    /// The last status read.
    pub fn status(&self) -> Option<&MachineStatus> {
        self.status.as_ref().ok()
    }

    /// The controller, for tests that advance a mock's clock.
    pub fn controller_mut(&mut self) -> &mut dyn Controller {
        self.controller.as_mut()
    }

    /// Read status and events from the controller.
    pub fn poll(&mut self) {
        self.status = self.controller.status().map_err(|e| e.to_string());
        if let Ok(events) = self.controller.events() {
            for e in events {
                self.messages.push(match e {
                    Event::Error(m) => (Role::Emergency, m),
                    Event::Message(m) => (Role::Neutral, m),
                });
            }
            let n = self.messages.len();
            if n > 3 {
                self.messages.drain(..n - 3);
            }
        }
    }

    fn send(&mut self, action: &Action) {
        for c in &action.commands {
            if let Err(e) = self.controller.command(c) {
                self.messages
                    .push((Role::Abnormal, format!("{}: {e}", action.label)));
                break;
            }
        }
        self.poll();
    }

    /// Draw the page (polls first).
    pub fn ui(&mut self, ui: &mut Ui) {
        self.poll();
        let status = match &self.status {
            Ok(s) => s.clone(),
            Err(e) => {
                let e = e.clone();
                banner(
                    ui,
                    &Headline {
                        role: Role::Emergency,
                        title: "No connection",
                        detail: "IntuiGUI cannot reach the controller.",
                    },
                    &self.controller.capabilities().controller.clone(),
                );
                ui.label(RichText::new(e).font(text::small()));
                return;
            }
        };
        let caps = self.controller.capabilities().controller.clone();
        banner(
            ui,
            &headline(&status),
            &format!("{} · {caps}", mode_words(status.mode)),
        );
        ui.add_space(space::M);

        ui.columns(2, |cols| {
            positions(&mut cols[0], &status);
            let mut pressed = None;
            cols[1].vertical(|ui| {
                if let Some(a) = next_step(&status) {
                    let s = Role::Mandatory.swatch();
                    let b = Button::new(RichText::new(a.label).color(s.text).font(text::body()))
                        .fill(s.fill)
                        .min_size(egui::vec2(ui.available_width(), design::TOUCH_MOTION));
                    if ui.add(b).clicked() {
                        pressed = Some(a);
                    }
                    ui.add_space(space::S);
                }
                for a in other_actions(&status) {
                    let b = Button::new(RichText::new(a.label).font(text::body()))
                        .fill(design::SURFACE)
                        .min_size(egui::vec2(ui.available_width(), design::TOUCH_MIN));
                    if ui.add(b).clicked() {
                        pressed = Some(a);
                    }
                }
                ui.add_space(space::L);
                machine_values(ui, &status);
            });
            if let Some(a) = pressed {
                self.send(&a);
            }
        });

        if !self.messages.is_empty() {
            ui.add_space(space::L);
            ui.label(
                RichText::new("Messages")
                    .font(text::small())
                    .color(design::INK_MUTED),
            );
            for (role, m) in self.messages.iter().rev() {
                let s = role.swatch();
                Frame::new()
                    .fill(s.fill)
                    .inner_margin(space::S)
                    .corner_radius(4.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(m).color(s.text));
                    });
            }
        }
    }
}

/// The always-visible machine state.
fn banner(ui: &mut Ui, h: &Headline, right: &str) {
    let s = h.role.swatch();
    Frame::new()
        .fill(s.fill)
        .inner_margin(space::M)
        .corner_radius(6.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(h.title).font(text::title()).color(s.text));
                    ui.label(RichText::new(h.detail).color(s.text));
                });
                ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                    ui.label(RichText::new(right).font(text::small()).color(s.text));
                });
            });
        });
}

/// Tool position in work coordinates; X as a diameter (ISO 841 axes; lathe G-code X is a
/// diameter, LinuxCNC "Lathe user information", G7).
fn positions(ui: &mut Ui, s: &MachineStatus) {
    Frame::new()
        .fill(design::SURFACE)
        .stroke(egui::Stroke::new(1.0, design::LINE))
        .inner_margin(space::M)
        .corner_radius(6.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("Tool position (work, mm)")
                    .font(text::small())
                    .color(design::INK_MUTED),
            );
            for (axis, v) in &s.work_position {
                let (name, value) = match axis {
                    Axis::X => ("X Ø", v * 2.0),
                    a => (axis_name(*a), *v),
                };
                let homed = s.homed.iter().any(|(a, h)| a == axis && *h);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(name)
                            .font(text::title())
                            .color(design::INK_MUTED),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format!("{value:9.3}")).font(text::readout()));
                        if !homed {
                            let w = Role::Abnormal.swatch();
                            Frame::new()
                                .fill(w.fill)
                                .inner_margin(4.0)
                                .corner_radius(4.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new("not homed")
                                            .font(text::small())
                                            .color(w.text),
                                    );
                                });
                        }
                    });
                });
            }
        });
}

fn axis_name(a: Axis) -> &'static str {
    match a {
        Axis::X => "X",
        Axis::Y => "Y",
        Axis::Z => "Z",
        Axis::A => "A",
        Axis::B => "B",
        Axis::C => "C",
        Axis::U => "U",
        Axis::V => "V",
        Axis::W => "W",
    }
}

fn machine_values(ui: &mut Ui, s: &MachineStatus) {
    let row = |ui: &mut Ui, k: &str, v: String| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(k).color(design::INK_MUTED));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(v);
            });
        });
    };
    let spindle = s.spindles.first();
    let turning = match spindle.map(|sp| sp.direction) {
        Some(SpindleDirection::Clockwise) => "turning (M3)",
        Some(SpindleDirection::CounterClockwise) => "turning (M4)",
        _ => "stopped",
    };
    let rpm = spindle
        .and_then(|sp| sp.actual_rpm)
        .map(|r| format!(", {r:.0} rpm"))
        .unwrap_or_default();
    row(ui, "Spindle", format!("{turning}{rpm}"));
    row(
        ui,
        "Feed override",
        format!("{:.0} %", s.feed_override_percent),
    );
    row(
        ui,
        "Coolant",
        if s.flood || s.mist { "on" } else { "off" }.to_string(),
    );
    row(
        ui,
        "Tool",
        match s.tool {
            Some(t) if t > 0 => format!("T{t}"),
            _ => "none".to_string(),
        },
    );
    if let Some(p) = &s.program {
        let name = p.rsplit('/').next().unwrap_or(p);
        row(ui, "Program", format!("{name}, line {}", s.program_line));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use intuigui_backend_mock::{MockConfig, MockLathe};

    fn status_after(cmds: &[Command]) -> MachineStatus {
        let mut m = MockLathe::with_manual_clock(MockConfig::modulathe_v2());
        for c in cmds {
            let _ = m.command(c);
        }
        m.advance(std::time::Duration::from_secs(1));
        m.status().unwrap_or_else(|e| panic!("{e}"))
    }

    // Reference: the start-up sequence LinuxCNC enforces and the conformance recording
    // shows (E-stop reset, then drives on, then homing); the mock reproduces it. The next
    // step offered must be the one LinuxCNC accepts next.
    #[test]
    fn next_step_follows_the_start_up_sequence() {
        let s = status_after(&[]);
        assert_eq!(
            next_step(&s).map(|a| a.commands),
            Some(vec![Command::ResetEmergencyStop])
        );
        let s = status_after(&[Command::ResetEmergencyStop]);
        assert_eq!(
            next_step(&s).map(|a| a.commands),
            Some(vec![Command::PowerOn])
        );
        let s = status_after(&[Command::ResetEmergencyStop, Command::PowerOn]);
        let home = next_step(&s).map(|a| a.commands).unwrap_or_default();
        assert_eq!(home.last(), Some(&Command::HomeAll));
        let s = status_after(&[
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ]);
        assert_eq!(next_step(&s), None);
        assert_eq!(headline(&s).title, "Ready");
    }

    // Reference: IEC 60073 meanings (clause unverified): emergency stop red, not homed
    // and paused yellow (abnormal), ready green.
    #[test]
    fn headline_colours_keep_their_meaning() {
        assert_eq!(headline(&status_after(&[])).role, Role::Emergency);
        let s = status_after(&[Command::ResetEmergencyStop, Command::PowerOn]);
        assert_eq!(headline(&s).role, Role::Abnormal);
        let s = status_after(&[
            Command::ResetEmergencyStop,
            Command::PowerOn,
            Command::HomeAll,
        ]);
        assert_eq!(headline(&s).role, Role::Normal);
    }
}
