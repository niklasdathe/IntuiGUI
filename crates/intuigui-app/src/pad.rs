//! Text fields that can be filled in on a touch screen without a keyboard (issue #92): a
//! tap on the field opens a pad beside it, with the keys that field needs.
//!
//! The pad writes into the same text a keyboard would, so a field works with either. It
//! never covers its own field, and the page chooses the side it opens on, so that it stays
//! off the buttons that stop the machine.
//!
//! Digits lie as on a calculator and on machine control panels, 7 8 9 at the top (the
//! numeric section of ISO/IEC 9995-4; clause **unverified**).

use egui::{Button, Id, Pos2, Rect, Response, RichText, Stroke, TextEdit, Ui, Vec2};
use intuicam_project::FitRequest;

use crate::design::{self, Role, space, text};

/// Width of the pad's keys together, px: three wide columns, or for a command letters
/// beside digits, seven columns of the smallest touch target.
fn keys_width(keys: Keys) -> f32 {
    match keys {
        Keys::Command => 7.0 * design::TOUCH_MIN + 6.0 * space::S,
        Keys::Number | Keys::Signed | Keys::Size { .. } => 252.0,
    }
}

/// The tolerance classes offered for a diameter: common shaft classes for a sliding or
/// locating fit in an H7 bore (ISO 286-1 names the classes; the choice is ours).
const FITS: [&str; 3] = ["h6", "h7", "g6"];

/// What a field takes, which decides the pad's keys.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Keys {
    /// A number.
    Number,
    /// A number that may be negative, such as an offset.
    Signed,
    /// A diameter (mm) or a fit such as `19 h6`.
    Size {
        /// The largest diameter that is possible, offered as one key, as shown.
        largest: f64,
    },
    /// A line of G-code.
    Command,
}

/// Where the pad opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// At the foot of the page's left column, below the state bar and the position.
    Left,
    /// Beside the field's own column, to the right.
    Right,
}

/// One key.
#[derive(Debug, Clone, PartialEq)]
enum Key {
    Char(char),
    /// Take the last character back.
    Delete,
    Clear,
    /// The whole value.
    Set(String),
    /// A tolerance class for the size typed.
    Fit(&'static str),
    Done,
}

impl Key {
    fn label(&self) -> String {
        match self {
            Key::Char(c) => c.to_string(),
            Key::Delete => "Delete".into(),
            Key::Clear => "Clear".into(),
            Key::Set(v) => format!("Largest: Ø{v}"),
            Key::Fit(c) => (*c).into(),
            Key::Done => "Done".into(),
        }
    }
}

/// The pad that is open: its field, and whether nothing was pressed on it yet.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Open {
    field: Id,
    fresh: bool,
}

fn open_id() -> Id {
    Id::unique("intuigui-pad")
}

fn rows(keys: Keys) -> Vec<Vec<Key>> {
    let chars = |s: &str| s.chars().map(Key::Char).collect::<Vec<_>>();
    let digits = || {
        vec![
            chars("789"),
            chars("456"),
            chars("123"),
            vec![Key::Char('.'), Key::Char('0'), Key::Delete],
            vec![Key::Clear, Key::Done],
        ]
    };
    match keys {
        Keys::Number => digits(),
        Keys::Signed => vec![
            chars("789"),
            chars("456"),
            chars("123"),
            chars("-0."),
            vec![Key::Clear, Key::Delete, Key::Done],
        ],
        Keys::Size { largest } => {
            let mut v = vec![
                vec![Key::Set(crate::scan::largest_shown(largest))],
                FITS.map(Key::Fit).to_vec(),
            ];
            v.extend(digits());
            v
        }
        Keys::Command => vec![
            chars("GMXZ789"),
            chars("SFTL456"),
            chars("PRIK123"),
            vec![
                Key::Clear,
                Key::Delete,
                Key::Char('-'),
                Key::Char('0'),
                Key::Char('.'),
                Key::Done,
            ],
        ],
    }
}

/// `19` of `19 h6`: the size without its tolerance class.
fn without_class(value: &str) -> &str {
    let bare = value.trim().trim_start_matches(['Ø', 'ø', '⌀']);
    let end = bare.find(char::is_alphabetic).unwrap_or(bare.len());
    bare[..end].trim()
}

fn with_class(value: &str, class: &str) -> String {
    format!("{} {class}", without_class(value))
}

/// `value` after `key`. On a pad just opened (`fresh`) the first digit replaces the old
/// number, as on a calculator; a command is only ever added to.
fn pressed(value: &str, key: &Key, keys: Keys, fresh: bool) -> String {
    match key {
        Key::Char(c) if keys == Keys::Command => {
            let gap = c.is_ascii_alphabetic() && !value.is_empty() && !value.ends_with(' ');
            format!("{value}{}{c}", if gap { " " } else { "" })
        }
        // changes the sign of what stands there, as on a calculator
        Key::Char('-') => match value.trim().strip_prefix('-') {
            Some(v) => v.into(),
            None => format!("-{}", value.trim()),
        },
        Key::Char(c) => {
            // a digit after `19 h6` starts a new size, it does not change the class
            let old = if fresh || value.contains(char::is_alphabetic) {
                ""
            } else {
                value
            };
            if *c == '.' && old.contains(['.', ',']) {
                return old.into();
            }
            let zero = if *c == '.' && old.trim_matches('-').is_empty() {
                "0"
            } else {
                ""
            };
            format!("{old}{zero}{c}")
        }
        Key::Delete if keys != Keys::Command && value.contains(char::is_alphabetic) => {
            without_class(value).into()
        }
        Key::Delete => {
            let mut v = value.trim_end().to_string();
            v.pop();
            v.trim_end().into()
        }
        Key::Clear => String::new(),
        Key::Set(v) => v.clone(),
        Key::Fit(class) => with_class(value, class),
        Key::Done => value.into(),
    }
}

/// A single-line text field `width` wide, with a pad for it on `side` once it is tapped.
/// `title` stands on the pad. Escape, *Done* and a tap elsewhere close the pad.
pub fn field(
    ui: &mut Ui,
    title: &str,
    value: &mut String,
    width: f32,
    keys: Keys,
    side: Side,
) -> Response {
    let hint = if keys == Keys::Command {
        "e.g. G0 X20 Z2"
    } else {
        ""
    };
    let r = ui.add_sized(
        egui::vec2(width, design::TOUCH_MIN),
        TextEdit::singleline(value)
            .font(text::body())
            .align(egui::Align2::LEFT_CENTER)
            .hint_text(hint),
    );
    let ctx = ui.ctx().clone();
    let mut open: Option<Open> = ctx.data(|d| d.get_temp(open_id()));
    let mine = |o: &Option<Open>| o.is_some_and(|o| o.field == r.id);
    if !ui.is_enabled() {
        if mine(&open) {
            ctx.data_mut(|d| d.remove::<Open>(open_id()));
        }
        return r;
    }
    if (r.clicked() || r.gained_focus()) && !mine(&open) {
        open = Some(Open {
            field: r.id,
            fresh: true,
        });
        ctx.data_mut(|d| {
            d.insert_temp(
                open_id(),
                Open {
                    field: r.id,
                    fresh: true,
                },
            )
        });
    }
    let Some(now) = open.filter(|o| o.field == r.id) else {
        return r;
    };

    let rows = rows(keys);
    let across = keys_width(keys);
    let margin = space::M;
    let size = Vec2::new(
        across + 2.0 * margin,
        rows.len() as f32 * (design::TOUCH_MIN + space::S) + 24.0 + 2.0 * margin,
    );
    let screen = ctx.content_rect().shrink(space::S);
    let column = ui.max_rect();
    let at = match side {
        Side::Left => Pos2::new(screen.left() + space::L, screen.bottom() - size.y),
        Side::Right => Pos2::new(column.right() + space::L, r.rect.center().y - size.y / 2.0),
    };
    let at = at.min(screen.max - size).max(screen.min);
    let mut key = None;
    let shown = egui::Area::new(r.id.with("pad"))
        .order(egui::Order::Foreground)
        .fixed_pos(at)
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style())
                .inner_margin(margin)
                .show(ui, |ui| {
                    ui.set_width(across);
                    ui.spacing_mut().button_padding.x = 4.0;
                    ui.spacing_mut().item_spacing = Vec2::splat(space::S);
                    ui.label(
                        RichText::new(format!("{title}:"))
                            .font(text::small())
                            .color(design::palette(ui.ctx()).ink_muted),
                    );
                    for row in &rows {
                        let n = row.len() as f32;
                        let w = (across - (n - 1.0) * space::S) / n;
                        ui.horizontal(|ui| {
                            for k in row {
                                if key_button(ui, k, w, value) {
                                    key = Some(k.clone());
                                }
                            }
                        });
                    }
                });
        });

    let mut close =
        ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::Enter));
    if let Some(k) = key {
        *value = pressed(value, &k, keys, now.fresh);
        close |= k == Key::Done;
        if close {
            r.surrender_focus();
        } else {
            ctx.data_mut(|d| {
                d.insert_temp(
                    open_id(),
                    Open {
                        field: r.id,
                        fresh: false,
                    },
                )
            });
            // a keyboard goes on where the pad stopped
            r.request_focus();
            cursor_to_end(&ctx, r.id, value);
        }
    }
    let pad = shown.response.rect;
    close |= ctx.input(|i| {
        i.pointer.any_pressed()
            && i.pointer
                .interact_pos()
                .is_some_and(|p| !pad.contains(p) && !r.rect.contains(p))
    });
    if close {
        ctx.data_mut(|d| d.remove::<Open>(open_id()));
    }
    r
}

fn cursor_to_end(ctx: &egui::Context, field: Id, value: &str) {
    use egui::text::{CCursor, CCursorRange};
    if let Some(mut s) = TextEdit::load_state(ctx, field) {
        let end = CCursor::new(value.chars().count());
        s.cursor.set_char_range(Some(CCursorRange::one(end)));
        s.store(ctx, field);
    }
}

fn key_button(ui: &mut Ui, key: &Key, width: f32, value: &str) -> bool {
    let enabled = match key {
        Key::Fit(class) => FitRequest::parse(&with_class(value, class)).is_some(),
        _ => true,
    };
    let role = if *key == Key::Done {
        Role::Mandatory
    } else {
        Role::Neutral
    };
    let (s, stroke) = design::button_look(ui.ctx(), role);
    let label = key.label();
    let drawn = if *key == Key::Delete { "" } else { &label };
    let b = Button::new(RichText::new(drawn).font(text::body()).color(s.text))
        .fill(s.fill)
        .stroke(stroke)
        .min_size(Vec2::new(width, design::TOUCH_MIN));
    let r = ui.add_enabled(enabled, b);
    // named as a key, since pages have buttons called "1" too
    let named = match key {
        Key::Char(c) => format!("Key {c}"),
        _ => label,
    };
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &named));
    if *key == Key::Delete {
        arrow(ui, r.rect, s.text);
    }
    r.clicked()
}

/// An arrow to the left, for *Delete* (Roboto has none).
fn arrow(ui: &Ui, rect: Rect, colour: egui::Color32) {
    let c = rect.center();
    let line = Stroke::new(2.0, colour);
    let tip = c - Vec2::new(10.0, 0.0);
    ui.painter()
        .line_segment([tip, c + Vec2::new(10.0, 0.0)], line);
    for up in [-6.0, 6.0] {
        ui.painter()
            .line_segment([tip, tip + Vec2::new(6.0, up)], line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(start: &str, keys: Keys, typed: &str) -> String {
        let mut fresh = true;
        let mut v = start.to_string();
        for c in typed.chars() {
            let k = if c == '<' { Key::Delete } else { Key::Char(c) };
            v = pressed(&v, &k, keys, fresh);
            fresh = false;
        }
        v
    }

    // Reference: a desk calculator's behaviour: the first digit starts a new number, and a
    // number has one decimal sign.
    #[test]
    fn digits_are_entered_as_on_a_calculator() {
        assert_eq!(all("", Keys::Number, "19.6"), "19.6");
        assert_eq!(all("800", Keys::Number, "1200"), "1200");
        assert_eq!(all("800", Keys::Number, "<"), "80");
        assert_eq!(all("", Keys::Number, ".5.2"), "0.52");
        assert_eq!(all("0", Keys::Signed, "12-"), "-12");
        assert_eq!(all("-12", Keys::Signed, "-"), "12");
        assert_eq!(all("", Keys::Signed, "-.5"), "-0.5");
    }

    // Reference: ISO 286-1 notation of a toleranced size, the nominal size and then the
    // class ("19 h6"), and IntuiCAM's reader of it.
    #[test]
    fn a_class_joins_the_size_typed() {
        let keys = Keys::Size { largest: 19.999 };
        let fit = |v: &str, c| pressed(v, &Key::Fit(c), keys, true);
        assert_eq!(fit("19", "h6"), "19 h6");
        assert_eq!(fit("19 h6", "g6"), "19 g6");
        for c in FITS {
            assert!(FitRequest::parse(&fit("19", c)).is_some(), "{c}");
        }
        assert_eq!(all("19 h6", keys, "<"), "19");
        assert_eq!(pressed("19 h6", &Key::Char('2'), keys, false), "2");
    }

    // Reference: ISO 6983-1 word address format: a block is words of a letter and a number.
    #[test]
    fn commands_are_typed_as_words() {
        assert_eq!(all("", Keys::Command, "G0X20Z-2.5"), "G0 X20 Z-2.5");
        assert_eq!(all("G0 X20", Keys::Command, "Z<"), "G0 X20");
    }

    // Reference: WCAG 2.2 success criterion 2.5.5 (44 px) and docs/design-system.md (48 px).
    #[test]
    fn every_key_is_a_full_touch_target() {
        for keys in [
            Keys::Number,
            Keys::Signed,
            Keys::Size { largest: 19.999 },
            Keys::Command,
        ] {
            for row in rows(keys) {
                let n = row.len() as f32;
                assert!((keys_width(keys) - (n - 1.0) * space::S) / n >= design::TOUCH_MIN);
            }
        }
    }
}
