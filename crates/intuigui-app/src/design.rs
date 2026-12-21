//! Design system (roadmap phase U.3): IntuiGUI's colour roles and sizes, on the Intui
//! theme shared with IntuiCAM (`intuicam-theme`, see IntuiCAM's `docs/theme.md`). The
//! look and the theme file are IntuiCAM's; IntuiGUI adds the touch density (48 pt
//! targets, 20 pt text) and asks for colours by role. Written down in
//! `docs/design-system.md`.
//!
//! Colour meanings follow IEC 60073:2002 (coding principles for indicators and
//! actuators; red = emergency, yellow = abnormal, green = normal, blue = mandatory action,
//! white/grey = no specific meaning; clause and table **unverified**, the text could not be
//! checked). Text contrast follows WCAG 2.2 success criterion 1.4.3 (at least 4.5:1),
//! tested in `intuicam-theme` for both the light and the dark variant.

use egui::Color32;
pub use intuicam_theme::{TOUCH_MIN, TOUCH_MOTION, contrast, space, text};

/// An IEC 60073 colour meaning, as a role a widget asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Emergency: a hazardous state, act now (IEC 60073 red).
    Emergency,
    /// Abnormal: needs attention soon (IEC 60073 yellow).
    Abnormal,
    /// Normal: safe, as expected (IEC 60073 green).
    Normal,
    /// Mandatory: the operator has to do this (IEC 60073 blue).
    Mandatory,
    /// No specific meaning (IEC 60073 white / grey).
    Neutral,
}

/// Fill and text colour of a role.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swatch {
    /// Background fill.
    pub fill: Color32,
    /// Text and symbols on the fill.
    pub text: Color32,
}

impl Role {
    /// All roles, for tests and the design-system page.
    pub const ALL: [Role; 5] = [
        Role::Emergency,
        Role::Abnormal,
        Role::Normal,
        Role::Mandatory,
        Role::Neutral,
    ];

    /// The role's colours in the theme showing now.
    pub fn swatch(self, ctx: &egui::Context) -> Swatch {
        let t = intuicam_theme::current(ctx);
        let s = match self {
            Role::Emergency => t.status.emergency,
            Role::Abnormal => t.status.abnormal,
            Role::Normal => t.status.normal,
            Role::Mandatory => t.status.mandatory,
            Role::Neutral => t.status.neutral,
        };
        Swatch {
            fill: s.fill.c(),
            text: s.text.c(),
        }
    }
}

/// The page colours of the theme showing now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    /// Page background.
    pub page: Color32,
    /// Cards and panels on the page.
    pub surface: Color32,
    /// Body text.
    pub ink: Color32,
    /// Secondary text (labels, units).
    pub ink_muted: Color32,
    /// Lines between areas.
    pub line: Color32,
}

/// The page colours of the theme showing now.
pub fn palette(ctx: &egui::Context) -> Palette {
    let u = intuicam_theme::current(ctx).ui;
    Palette {
        page: u.page.c(),
        surface: u.surface.c(),
        ink: u.ink.c(),
        ink_muted: u.ink_muted.c(),
        line: u.line.c(),
    }
}

/// The colours of a picked item (a page tab, a step size, a program, the current
/// line): IntuiCAM's light selection, not a status colour, so a pick does not read
/// as a machine state.
pub fn selected(ctx: &egui::Context) -> Swatch {
    let u = intuicam_theme::current(ctx).ui;
    Swatch {
        fill: u.selection.c(),
        text: u.selection_ink.c(),
    }
}

/// The colours of an item that is not picked, next to [`selected`] ones.
pub fn unselected(ctx: &egui::Context) -> Swatch {
    let p = palette(ctx);
    Swatch {
        fill: p.surface,
        text: p.ink,
    }
}

/// How a button with a role looks, in IntuiCAM's quiet style: the mandatory next step
/// is a grey button with an accent outline instead of a solid blue one; emergency keeps
/// its red fill (IEC 60073, a hazard must stand out); the others are grey.
pub fn button_look(ctx: &egui::Context, role: Role) -> (Swatch, egui::Stroke) {
    let u = intuicam_theme::current(ctx).ui;
    let grey = Role::Neutral.swatch(ctx);
    match role {
        Role::Emergency => (role.swatch(ctx), egui::Stroke::NONE),
        Role::Mandatory => (grey, egui::Stroke::new(2.0, u.selection_ink.c())),
        _ => (grey, egui::Stroke::NONE),
    }
}

/// A box filled with the emergency red, for the one place a hazard has to shout: the
/// machine-state bar when the machine is in emergency stop or unreachable.
pub fn alarm<R>(
    ui: &mut egui::Ui,
    margin: f32,
    add: impl FnOnce(&mut egui::Ui, Color32) -> R,
) -> egui::InnerResponse<R> {
    let s = Role::Emergency.swatch(ui.ctx());
    egui::Frame::new()
        .fill(s.fill)
        .inner_margin(margin)
        .corner_radius(4.0)
        .show(ui, |ui| add(ui, s.text))
}

/// Width of the status stripe of [`marked`], logical points.
pub const STRIPE: f32 = 6.0;

/// A box that carries a status quietly, the way IntuiCAM marks its notes: the page
/// colour with a stripe of the role's IEC 60073 colour on the left, and body text in
/// ink. The machine-state bar fills red for an emergency instead ([`alarm`]).
pub fn marked<R>(
    ui: &mut egui::Ui,
    role: Role,
    margin: f32,
    add: impl FnOnce(&mut egui::Ui, Color32) -> R,
) -> egui::InnerResponse<R> {
    let s = role.swatch(ui.ctx());
    let p = palette(ui.ctx());
    let r = egui::Frame::new()
        .fill(p.page)
        .stroke(egui::Stroke::new(1.0, p.line))
        .inner_margin(egui::Margin {
            left: (margin + STRIPE) as i8,
            right: margin as i8,
            top: margin as i8,
            bottom: margin as i8,
        })
        .corner_radius(4.0)
        .show(ui, |ui| add(ui, p.ink));
    let rect = r.response.rect;
    let stripe = egui::Rect::from_min_max(rect.min, egui::pos2(rect.min.x + STRIPE, rect.max.y));
    ui.painter().rect_filled(
        stripe,
        egui::CornerRadius {
            nw: 4,
            sw: 4,
            ne: 0,
            se: 0,
        },
        s.fill,
    );
    r
}

/// Installs the built-in Intui theme with the touch density and our fonts only (egui's
/// bundled fonts are not used, roadmap decision D4). For tests and screenshots: the app
/// itself reads the user's theme file ([`crate::IntuiGui::with_theme_file`]).
pub fn install(ctx: &egui::Context) {
    intuicam_theme::install(
        ctx,
        &intuicam_theme::Themes::default(),
        intuicam_theme::Density::Touch,
        egui::FontDefinitions::empty(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: IEC 60073 hue meanings (unverified clause): each role takes the
    // theme's colour of the same meaning, in both variants, so red, yellow, green and
    // blue stay told apart by hue.
    #[test]
    fn roles_keep_their_iec_60073_hues_in_both_variants() {
        let ctx = egui::Context::default();
        install(&ctx);
        for p in [
            intuicam_theme::Preference::Light,
            intuicam_theme::Preference::Dark,
        ] {
            intuicam_theme::set_preference(&ctx, p);
            let e = Role::Emergency.swatch(&ctx).fill;
            assert!(e.r() > e.g() && e.r() > e.b());
            let a = Role::Abnormal.swatch(&ctx).fill;
            assert!(a.r() > a.b() && a.g() > a.b());
            let n = Role::Normal.swatch(&ctx).fill;
            assert!(n.g() > n.r() && n.g() > n.b());
            let m = Role::Mandatory.swatch(&ctx).fill;
            assert!(m.b() > m.r() && m.b() > m.g());
        }
    }

    // Reference: WCAG 2.2 success criterion 1.4.3 (4.5:1): the picked item's text on the
    // selection colour, and a quiet button's text, in both variants.
    #[test]
    fn selection_and_quiet_buttons_meet_wcag_aa() {
        let ctx = egui::Context::default();
        install(&ctx);
        let rgba = |c: Color32| intuicam_theme::Rgba(c.to_srgba_unmultiplied());
        for p in [
            intuicam_theme::Preference::Light,
            intuicam_theme::Preference::Dark,
        ] {
            intuicam_theme::set_preference(&ctx, p);
            for s in [selected(&ctx), unselected(&ctx)] {
                let c = contrast(rgba(s.fill), rgba(s.text));
                assert!(c >= 4.5, "{p:?}: {c:.2}:1");
            }
            for r in Role::ALL {
                let (s, _) = button_look(&ctx, r);
                assert!(contrast(rgba(s.fill), rgba(s.text)) >= 4.5, "{p:?} {r:?}");
            }
        }
    }

    // Reference: IEC 60073 (unverified clause): a hazard stays red, so the emergency
    // role keeps its fill; the mandatory action is told by its outline, not by a fill.
    #[test]
    fn only_emergency_buttons_keep_a_status_fill() {
        let ctx = egui::Context::default();
        install(&ctx);
        assert_eq!(
            button_look(&ctx, Role::Emergency).0,
            Role::Emergency.swatch(&ctx)
        );
        let (m, stroke) = button_look(&ctx, Role::Mandatory);
        assert_eq!(m, Role::Neutral.swatch(&ctx));
        assert!(stroke.width > 1.0);
    }

    // Reference: WCAG 2.2 success criterion 1.4.3 (4.5:1): every role's text on its fill
    // and the page text, in the theme IntuiGUI installs.
    #[test]
    fn installed_theme_meets_wcag_aa() {
        let ctx = egui::Context::default();
        install(&ctx);
        let rgba = |c: Color32| intuicam_theme::Rgba(c.to_srgba_unmultiplied());
        for r in Role::ALL {
            let s = r.swatch(&ctx);
            let c = contrast(rgba(s.fill), rgba(s.text));
            assert!(c >= 4.5, "{r:?}: {c:.2}:1");
        }
        let p = palette(&ctx);
        for bg in [p.page, p.surface] {
            for fg in [p.ink, p.ink_muted] {
                assert!(contrast(rgba(bg), rgba(fg)) >= 4.5);
            }
        }
    }
}
