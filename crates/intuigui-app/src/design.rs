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
