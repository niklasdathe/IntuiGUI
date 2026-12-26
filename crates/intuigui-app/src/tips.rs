//! Tips on the lathe screen's settings (roadmap backlog 7, issue #201): a `?` beside a
//! setting opens a card with a sentence or two and a drawing of what the setting does,
//! drawn by IntuiCAM's shared card (`intuicam-view::tips`, plan IntuiCAM
//! `docs/plans/setting-tips.md`). The screen has no hover, so the card opens on a press
//! and closes with its own button or a second press; it stands at the bottom right, away
//! from the control it explains and from the machine-state banner.

use egui::{RichText, Ui};
use intuicam_geom::lathe::Zr;
use intuicam_tips::{Illustration, Item, Panel, Role, Tip};
use intuigui_words::tr;

use crate::design::TOUCH_MIN;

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

/// The open tip, if any, at the bottom right of the screen.
pub fn show(
    ctx: &egui::Context,
    open: &mut Option<ScreenTip>,
    ill: impl Fn(ScreenTip) -> Illustration,
) {
    let Some(t) = *open else {
        return;
    };
    let tip = tip(t);
    let ill = ill(t);
    let mut keep = true;
    egui::Window::new(tip.title)
        .id(egui::Id::unique("screen tip"))
        .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -12.0))
        .resizable(false)
        .collapsible(false)
        .title_bar(false)
        .show(ctx, |ui| {
            intuicam_view::tips::card(ui, &tip, Some(&ill), true);
            ui.add_space(4.0);
            if ui
                .add(
                    egui::Button::new(tr!("Close"))
                        .min_size(egui::vec2(TOUCH_MIN * 2.0, TOUCH_MIN)),
                )
                .clicked()
            {
                keep = false;
            }
        });
    if !keep || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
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
