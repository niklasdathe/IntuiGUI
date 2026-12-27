//! Tips on the lathe screen's settings (roadmap backlog 7, issue #201): a `?` beside a
//! setting opens a card with a sentence or two and a drawing of what the setting does,
//! painted by IntuiCAM's shared painter (`intuicam-view::tips`, plan IntuiCAM
//! `docs/plans/setting-tips.md`). The screen has no hover, so the card opens on a press
//! and closes with its own button or a second press. It is a part of the page, not a window
//! over it, so it covers neither the control it explains nor the machine's state.

use egui::{Align, Frame, Layout, RichText, Ui};
use intuicam_geom::lathe::Zr;
use intuicam_tips::{Illustration, Item, Panel, Role, Tip};
use intuigui_words::tr;

use crate::design::{self, TOUCH_MIN, space, text};

/// The settings of the screen that have a tip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenTip {
    /// How far one press of a jog button moves the tool (`MachinePage::jog_step`).
    JogStep,
}

/// What tip `t` says, in the screen's language.
#[must_use]
pub fn tip(t: ScreenTip) -> Tip {
    match t {
        ScreenTip::JogStep => Tip {
            title: tr!("Jog step"),
            standard: "ISO 841",
            summary: tr!(
                "How far one press of an arrow moves the tool. Hold moves it for as long as \
                 you hold the arrow."
            ),
            more: tr!(
                "Z runs along the spindle, X away from its axis. A step in X moves the tool \
                 that far from the axis, so the diameter it turns grows by twice the step. \
                 Take a large step to come close, then smaller ones to touch the part."
            ),
        },
    }
}

/// A tool tip (insert corner) at `at`, drawn `s` mm large: a triangle pointing down and
/// towards the chuck, as a right-hand turning tool stands.
fn insert(at: Zr, s: f64) -> Vec<Zr> {
    vec![
        at,
        Zr::new(at.z + 1.6 * s, at.r + 0.5 * s),
        Zr::new(at.z + 0.6 * s, at.r + 1.6 * s),
    ]
}

/// The drawing of the jog step tip: one press in Z and one in X, at the chosen step
/// (`None`: one second of holding at `speed` mm/s), on a Ø20 bar. Closed form: a step in
/// X moves the tool's radius by the step, its diameter by twice the step (ISO 841, X
/// radial; LinuxCNC's diameter mode `G7` shows X as a diameter).
#[must_use]
pub fn jog_step(step: Option<f64>, speed: f64) -> Illustration {
    let s = step.unwrap_or(speed);
    let r0 = 10.0;
    // the window scales with the step, so every step reads the same
    let u = s * 2.0;
    let bar = |z0: f64, z1: f64| Item::Region {
        rings: vec![vec![
            Zr::new(z0, 0.0),
            Zr::new(z1, 0.0),
            Zr::new(z1, r0),
            Zr::new(z0, r0),
        ]],
        role: Role::Stock,
        outline: true,
    };
    let start = Zr::new(0.0, r0 + u);
    let shown = |q: Zr, now: bool| Item::Region {
        rings: vec![insert(q, u)],
        role: if now { Role::Finish } else { Role::Leftover },
        outline: false,
    };
    let z_to = Zr::new(start.z + s, start.r);
    let x_to = Zr::new(start.z, start.r + s);
    let d0 = 2.0 * start.r;
    let d1 = 2.0 * x_to.r;
    let window = |p: Zr| ((p.z - 1.6 * u, p.z + 2.6 * u), (r0 - 0.6 * u, r0 + 3.2 * u));
    let (zz, zr) = window(start);
    let along_z = Panel {
        caption: format!("Z+ {s} mm"),
        z: zz,
        r: zr,
        exaggerate: 1.0,
        items: vec![
            bar(zz.0 - 1.0, zz.1 + 1.0),
            shown(start, false),
            shown(z_to, true),
            Item::Dim {
                a: Zr::new(start.z, start.r - 0.4 * u),
                b: Zr::new(z_to.z, start.r - 0.4 * u),
                label: format!("{s} mm"),
            },
        ],
    };
    let along_x = Panel {
        caption: tr!("X+ {s} mm: from Ø{d0:.3} to Ø{d1:.3}"),
        z: zz,
        r: zr,
        exaggerate: 1.0,
        items: vec![
            bar(zz.0 - 1.0, zz.1 + 1.0),
            shown(start, false),
            shown(x_to, true),
            Item::Dim {
                a: Zr::new(start.z - 0.6 * u, start.r),
                b: Zr::new(start.z - 0.6 * u, x_to.r),
                label: format!("{s} mm"),
            },
        ],
    };
    Illustration {
        panels: vec![along_z, along_x],
        legend: vec![
            (Role::Leftover, tr!("before")),
            (Role::Finish, tr!("after")),
        ],
        note: match step {
            Some(_) => tr!("One press, at the step chosen now.").to_string(),
            None => tr!("One second of holding, at the speed chosen now.").to_string(),
        },
    }
}

/// The `?` beside a setting: a touch-sized button that opens or closes its tip.
pub fn button(ui: &mut Ui, open: &mut Option<ScreenTip>, t: ScreenTip) {
    let shown = *open == Some(t);
    let b = egui::Button::new(RichText::new("?").strong())
        .selected(shown)
        .min_size(egui::vec2(TOUCH_MIN, TOUCH_MIN));
    if ui.add(b).on_hover_text(tip(t).title).clicked() {
        *open = if shown { None } else { Some(t) };
    }
}

/// Widest one drawing gets (points), so that a pair stays together on the upright screen.
const DRAWING_WIDTH: f32 = 280.0;

/// The open tip, if any, as a card in the page: it takes the width it is given and moves
/// what follows down, so it covers nothing.
pub fn show(ui: &mut Ui, open: &mut Option<ScreenTip>, ill: impl Fn(ScreenTip) -> Illustration) {
    let Some(t) = *open else {
        return;
    };
    let (tip, ill) = (tip(t), ill(t));
    let muted = design::palette(ui.ctx()).ink_muted;
    let small = |s: &str| RichText::new(s).font(text::small());
    let mut keep = true;
    Frame::new()
        .fill(design::palette(ui.ctx()).surface)
        .stroke(egui::Stroke::new(1.0, design::palette(ui.ctx()).line))
        .inner_margin(space::M)
        .corner_radius(6.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(tip.title).font(text::title()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let close = egui::Button::new(tr!("Close"))
                        .min_size(egui::vec2(TOUCH_MIN * 1.5, TOUCH_MIN));
                    keep = !ui.add(close).clicked();
                    ui.label(small(tip.standard).color(muted));
                });
            });
            ui.label(tip.summary);
            ui.add_space(space::S);
            #[allow(clippy::cast_precision_loss)]
            let n = ill.panels.len().max(1) as f32;
            let width = ((ui.available_width() - (n - 1.0) * space::S) / n).min(DRAWING_WIDTH);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = space::S;
                for p in &ill.panels {
                    ui.allocate_ui_with_layout(
                        egui::vec2(width, 0.0),
                        Layout::top_down(Align::Center),
                        |ui| {
                            let size = egui::vec2(width, width * 0.6);
                            intuicam_view::tips::paint_panel(ui, p, size);
                            ui.label(small(&p.caption));
                        },
                    );
                }
            });
            let view = intuicam_theme::current(ui.ctx()).view;
            // nothing to press here, so no touch-sized row
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal_wrapped(|ui| {
                for (role, name) in &ill.legend {
                    let (r, _) =
                        ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
                    let colour = intuicam_view::tips::colour(*role, &view);
                    ui.painter().rect_filled(r, 2.0, colour);
                    ui.label(small(name));
                }
            });
            ui.label(small(&ill.note).color(muted));
            ui.add_space(space::S);
            ui.label(small(tip.more));
        });
    if !keep || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        *open = None;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn caption_diameters(c: &str) -> (f64, f64) {
        let mut d = c.split('Ø').skip(1).map(|p| {
            p.trim_end_matches(|ch: char| !ch.is_ascii_digit())
                .split(' ')
                .next()
                .unwrap()
                .parse::<f64>()
                .unwrap()
        });
        (d.next().unwrap(), d.next().unwrap())
    }

    // Reference: ISO 841 (X radial, away from the spindle axis) and LinuxCNC's lathe
    // diameter mode `G7` (LinuxCNC G-code reference, "G7 Lathe Diameter Mode": X is shown
    // as a diameter): a radial step s moves the diameter by 2·s. Closed form, for each
    // step the screen offers.
    #[test]
    fn an_x_step_grows_the_diameter_by_twice_the_step() {
        for step in crate::machine::JOG_STEPS.into_iter().flatten() {
            let ill = jog_step(Some(step), 5.0);
            let (d0, d1) = caption_diameters(&ill.panels[1].caption);
            assert!(
                (d1 - d0 - 2.0 * step).abs() < 1e-9,
                "step {step}: Ø{d0} → Ø{d1}"
            );
            let Item::Dim { a, b, .. } = &ill.panels[1].items[3] else {
                panic!()
            };
            assert!(((b.r - a.r) - step).abs() < 1e-12);
            let Item::Dim { a, b, .. } = &ill.panels[0].items[3] else {
                panic!()
            };
            assert!(((b.z - a.z) - step).abs() < 1e-12);
        }
    }

    // Reference: none outside the screen (a regression test): holding draws one second
    // at the chosen speed.
    #[test]
    fn holding_draws_one_second_at_the_speed() {
        let ill = jog_step(None, 20.0);
        assert!(
            ill.panels[0].caption.contains("20"),
            "{}",
            ill.panels[0].caption
        );
    }
}
