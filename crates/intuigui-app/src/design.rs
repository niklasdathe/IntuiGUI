//! Design system v0 (roadmap phase U.3): colour roles, type scale, spacing and touch
//! sizes, used by every screen. Written down in `docs/design-system.md`.
//!
//! Colour meanings follow IEC 60073:2002 (coding principles for indicators and
//! actuators; red = emergency, yellow = abnormal, green = normal, blue = mandatory action,
//! white/grey = no specific meaning; clause and table **unverified**, the text could not be
//! checked). Text contrast follows WCAG 2.2 success criterion 1.4.3 (at least 4.5:1).

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId};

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

    /// The role's colours (sRGB).
    pub fn swatch(self) -> Swatch {
        match self {
            Role::Emergency => Swatch {
                fill: Color32::from_rgb(0xC6, 0x28, 0x28),
                text: Color32::WHITE,
            },
            Role::Abnormal => Swatch {
                fill: Color32::from_rgb(0xFF, 0xC1, 0x07),
                text: INK,
            },
            Role::Normal => Swatch {
                fill: Color32::from_rgb(0x2E, 0x7D, 0x32),
                text: Color32::WHITE,
            },
            Role::Mandatory => Swatch {
                fill: Color32::from_rgb(0x15, 0x65, 0xC0),
                text: Color32::WHITE,
            },
            Role::Neutral => Swatch {
                fill: Color32::from_rgb(0xE3, 0xE5, 0xE8),
                text: INK,
            },
        }
    }
}

/// Body text.
pub const INK: Color32 = Color32::from_rgb(0x1A, 0x1C, 0x1E);
/// Secondary text (labels, units).
pub const INK_MUTED: Color32 = Color32::from_rgb(0x4A, 0x50, 0x58);
/// Page background: light, for a bright shop floor.
pub const PAGE: Color32 = Color32::from_rgb(0xF4, 0xF5, 0xF7);
/// Cards and panels on the page.
pub const SURFACE: Color32 = Color32::WHITE;
/// Lines between areas.
pub const LINE: Color32 = Color32::from_rgb(0xC8, 0xCC, 0xD2);

/// Smallest touch target, logical points. Platform guidance: Material Design 48 dp,
/// Apple HIG 44 pt; the larger one, to be raised if usability tests (U.4) show misses
/// with gloves.
pub const TOUCH_MIN: f32 = 48.0;
/// Height of a button that starts or changes machine motion.
pub const TOUCH_MOTION: f32 = 64.0;

/// Spacing scale, logical points.
pub mod space {
    /// Inside a control.
    pub const S: f32 = 8.0;
    /// Between controls.
    pub const M: f32 = 16.0;
    /// Between areas.
    pub const L: f32 = 24.0;
}

/// Type scale (Roboto), logical points.
pub mod text {
    use super::{FontFamily, FontId};

    /// Units, secondary labels.
    pub fn small() -> FontId {
        FontId::new(16.0, FontFamily::Proportional)
    }
    /// Body and button text.
    pub fn body() -> FontId {
        FontId::new(20.0, FontFamily::Proportional)
    }
    /// The machine state and page titles.
    pub fn title() -> FontId {
        FontId::new(28.0, FontFamily::Name("medium".into()))
    }
    /// Position readout (Roboto's figures are tabular, so digits do not jump).
    pub fn readout() -> FontId {
        FontId::new(48.0, FontFamily::Name("medium".into()))
    }
}

/// Our fonts only: Roboto 2.138 (Apache-2.0, `assets/fonts/LICENSE-Roboto`). egui's
/// bundled fonts are not used (roadmap decision D4).
pub fn fonts() -> FontDefinitions {
    let mut f = FontDefinitions::empty();
    f.font_data.insert(
        "roboto".into(),
        std::sync::Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Roboto-Regular.ttf"
        ))),
    );
    f.font_data.insert(
        "roboto-medium".into(),
        std::sync::Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Roboto-Medium.ttf"
        ))),
    );
    f.families
        .insert(FontFamily::Proportional, vec!["roboto".into()]);
    f.families
        .insert(FontFamily::Monospace, vec!["roboto".into()]);
    f.families.insert(
        FontFamily::Name("medium".into()),
        vec!["roboto-medium".into()],
    );
    f
}

/// Install fonts and the base style on a context.
pub fn install(ctx: &egui::Context) {
    ctx.set_fonts(fonts());
    ctx.set_visuals(egui::Visuals::light());
    ctx.all_styles_mut(|s| {
        s.visuals.panel_fill = PAGE;
        s.visuals.override_text_color = Some(INK);
        s.spacing.interact_size.y = TOUCH_MIN;
        s.spacing.button_padding = egui::vec2(space::M, space::S);
        s.spacing.item_spacing = egui::vec2(space::S, space::S);
        // Fields need a visible edge on white cards.
        s.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, LINE);
        s.visuals.extreme_bg_color = PAGE;
        s.text_styles.insert(egui::TextStyle::Body, text::body());
        s.text_styles.insert(egui::TextStyle::Button, text::body());
        s.text_styles.insert(egui::TextStyle::Small, text::small());
        s.text_styles
            .insert(egui::TextStyle::Heading, text::title());
    });
}

/// WCAG 2.2 relative luminance of an sRGB colour ("relative luminance" in the WCAG 2.2
/// glossary, with the sRGB linearisation of IEC 61966-2-1).
pub fn relative_luminance(c: Color32) -> f64 {
    let lin = |v: u8| {
        let s = f64::from(v) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
}

/// WCAG 2.2 contrast ratio ("contrast ratio" in the WCAG 2.2 glossary).
pub fn contrast(a: Color32, b: Color32) -> f64 {
    let (la, lb) = (relative_luminance(a), relative_luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: WCAG 2.2 glossary, "contrast ratio": black on white is 21:1 and a
    // colour against itself is 1:1 (closed form).
    #[test]
    fn contrast_formula_matches_wcag_end_points() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 1e-9);
        assert!((contrast(INK, INK) - 1.0).abs() < 1e-12);
    }

    // Reference: WCAG 2.2 success criterion 1.4.3 (contrast minimum, 4.5:1 for text).
    #[test]
    fn every_role_and_page_text_meets_wcag_aa() {
        for r in Role::ALL {
            let s = r.swatch();
            let c = contrast(s.fill, s.text);
            assert!(c >= 4.5, "{r:?}: {c:.2}:1");
        }
        for (bg, name) in [(PAGE, "page"), (SURFACE, "surface")] {
            for (fg, what) in [(INK, "ink"), (INK_MUTED, "muted")] {
                let c = contrast(bg, fg);
                assert!(c >= 4.5, "{what} on {name}: {c:.2}:1");
            }
        }
    }

    // Reference: IEC 60073 hue meanings (unverified clause): red, yellow, green and blue
    // must be told apart by hue, so each role's dominant channel is the named one.
    #[test]
    fn roles_keep_their_iec_60073_hues() {
        let e = Role::Emergency.swatch().fill;
        assert!(e.r() > e.g() && e.r() > e.b());
        let a = Role::Abnormal.swatch().fill;
        assert!(a.r() > a.b() && a.g() > a.b());
        let n = Role::Normal.swatch().fill;
        assert!(n.g() > n.r() && n.g() > n.b());
        let m = Role::Mandatory.swatch().fill;
        assert!(m.b() > m.r() && m.b() > m.g());
    }
}
