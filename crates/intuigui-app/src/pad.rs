//! Text fields that can be filled in on a touch screen without a keyboard (issue #92): a
//! tap on the field opens a pad beside it, with the keys that field needs.
//!
//! The pad writes into the same text a keyboard would, so a field works with either. It
//! never covers its own field, and the page chooses the side it opens on, so that it stays
//! off the buttons that stop the machine.
//!
//! Digits lie as on a calculator and on machine control panels, 7 8 9 at the top (the
//! numeric section of ISO/IEC 9995-4; clause **unverified**). Letters for names lie as on a
//! keyboard (the QWERTY arrangement ISO/IEC 9995-2 builds on; clause **unverified**), beside
//! the digits (in German the QWERTZ arrangement of DIN 2137-1, with ä ö ü ß; clause
//! **unverified**), because tool names such as `SCLCR1212-06` mix the two (issue #119).

use egui::{Button, Id, Pos2, Rect, Response, RichText, Stroke, TextEdit, Ui, Vec2};
use intuicam_project::FitRequest;
use intuigui_words::{is_german, tr};

use crate::design::{self, Role, space, text};

/// Width of the pad's keys together, px: three wide columns, or for a command letters
/// beside digits, seven columns of the smallest touch target; thirteen for words.
fn keys_width(keys: Keys) -> f32 {
    let columns = |n: f32| n * design::TOUCH_MIN + (n - 1.0) * space::S;
    match keys {
        Keys::Command => columns(7.0),
        Keys::Words => columns(13.0),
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
    /// A name or remark.
    Words,
}

/// Where the pad opens, unless it would cover its field or a place kept free
/// ([`keep_clear`]) there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// At the foot of the page's left column, below the state bar and the position.
    Left,
    /// Beside the field's own column, to the right.
    Right,
    /// Under the field, or over it where there is no room under it.
    Under,
}

/// Why a place on the page stays free while a pad is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clear {
    /// It stops the machine.
    Stops,
    /// It shows the machine's state or where the tool is.
    Shows,
}

/// The places to keep free, of the pass drawn now and of the one before.
#[derive(Debug, Clone, Default)]
struct Kept {
    pass: u64,
    now: Vec<(Rect, Clear)>,
    before: Vec<(Rect, Clear)>,
}

fn kept(ctx: &egui::Context, add: Option<(Rect, Clear)>) -> Vec<(Rect, Clear)> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let k = d.get_temp_mut_or_default::<Kept>(Id::unique("intuigui-pad-clear"));
        if k.pass != pass {
            k.before = std::mem::take(&mut k.now);
            k.pass = pass;
        }
        k.now.extend(add);
        k.before.clone()
    })
}

/// Says that a pad must not lie on `rect`. Called in every frame that shows it.
pub fn keep_clear(ctx: &egui::Context, rect: Rect, why: Clear) {
    kept(ctx, Some((rect, why)));
}

/// The first of `places` for a pad of `size` that covers neither its `field` nor a place to
/// keep free; where there is none, the one that covers the least, a stop button last.
fn free_place(
    places: &[Pos2],
    size: Vec2,
    screen: Rect,
    field: Rect,
    kept: &[(Rect, Clear)],
) -> Pos2 {
    let covers = |at: Pos2| {
        let pad = Rect::from_min_size(at, size);
        let over = |r: Rect| {
            let i = pad.intersect(r.intersect(screen));
            if i.is_positive() { i.area() } else { 0.0 }
        };
        let others = kept.iter().map(|(r, why)| {
            over(*r)
                * match why {
                    Clear::Stops => 1000.0,
                    Clear::Shows => 1.0,
                }
        });
        over(field) * 1000.0 + others.sum::<f32>()
    };
    let mut best = (f32::INFINITY, screen.min);
    for at in places {
        let at = at.min(screen.max - size).max(screen.min);
        let c = covers(at);
        if c < best.0 {
            best = (c, at);
        }
    }
    best.1
}

/// One key.
#[derive(Debug, Clone, PartialEq)]
enum Key {
    Char(char),
    /// Take the last character back.
    Delete,
    Clear,
    /// The next letter is the other case.
    Shift,
    /// The whole value.
    Set(String),
    /// A tolerance class for the size typed.
    Fit(&'static str),
    Done,
}

impl Key {
    fn label(&self) -> String {
        match self {
            Key::Char(' ') => tr!("Space").into(),
            Key::Char(c) => c.to_string(),
            Key::Shift => tr!("Shift").into(),
            Key::Delete => tr!("Delete").into(),
            Key::Clear => tr!("Clear").into(),
            Key::Set(v) => tr!("Largest: Ø{v}"),
            Key::Fit(c) => (*c).into(),
            Key::Done => tr!("Done").into(),
        }
    }

    /// How many columns the key takes in its row.
    fn span(&self, keys: Keys) -> f32 {
        match self {
            Key::Char(' ') => 4.0,
            Key::Char(_) => 1.0,
            _ if keys == Keys::Words => 2.0,
            _ => 1.0,
        }
    }
}

/// The pad that is open: its field, whether nothing was pressed on it yet, and whether the
/// next letter is a capital.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Open {
    field: Id,
    fresh: bool,
    capital: bool,
}

/// Width of each key of a row that fills `across`.
fn widths(row: &[Key], keys: Keys, across: f32) -> Vec<f32> {
    let columns: f32 = row.iter().map(|k| k.span(keys)).sum();
    let one = (across - (columns - 1.0) * space::S) / columns;
    row.iter()
        .map(|k| k.span(keys) * one + (k.span(keys) - 1.0) * space::S)
        .collect()
}

/// The capital of a letter; `ß` stays, its capital is two letters (or the rare `ẞ`).
fn capital(c: char) -> char {
    let mut upper = c.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(one), None) => one,
        _ => c,
    }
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
        // A German keyboard has z and y changed and four letters more; its signs are in the
        // row of the space here, so that the pad gets no wider.
        Keys::Words if is_german() => vec![
            chars("qwertzuiop789"),
            chars("asdfghjklä456"),
            chars("yxcvbnmöüß123"),
            vec![
                Key::Shift,
                Key::Char(','),
                Key::Char('.'),
                Key::Char('-'),
                Key::Char('/'),
                Key::Char(' '),
                Key::Delete,
                Key::Char('0'),
            ],
            vec![Key::Clear, Key::Done],
        ],
        Keys::Words => vec![
            chars("qwertyuiop789"),
            chars("asdfghjkl-456"),
            chars("zxcvbnm,./123"),
            vec![
                Key::Shift,
                Key::Clear,
                Key::Char(' '),
                Key::Delete,
                Key::Char('0'),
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
        Key::Char(c) if keys == Keys::Words => format!("{value}{c}"),
        Key::Delete if keys == Keys::Words => {
            let mut v = value.to_string();
            v.pop();
            v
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
        Key::Shift | Key::Done => value.into(),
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
        tr!("e.g. G0 X20 Z2")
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
        let new = Open {
            field: r.id,
            fresh: true,
            // a name starts with a capital
            capital: value.is_empty(),
        };
        open = Some(new);
        ctx.data_mut(|d| d.insert_temp(open_id(), new));
    }
    let Some(now) = open.filter(|o| o.field == r.id) else {
        return r;
    };

    let mut rows = rows(keys);
    if now.capital {
        for key in rows.iter_mut().flatten() {
            if let Key::Char(c) = key {
                *c = capital(*c);
            }
        }
    }
    let across = keys_width(keys);
    let margin = space::M;
    let size = Vec2::new(
        across + 2.0 * margin,
        rows.len() as f32 * (design::TOUCH_MIN + space::S) + 24.0 + 2.0 * margin,
    );
    let screen = ctx.content_rect().shrink(space::S);
    let column = ui.max_rect();
    let under = Pos2::new(column.left(), r.rect.bottom() + space::S);
    let over = Pos2::new(column.left(), r.rect.top() - space::S - size.y);
    let beside = r.rect.center().y - size.y / 2.0;
    let first = match side {
        Side::Left => Pos2::new(screen.left() + space::L, screen.bottom() - size.y),
        // letters are wide, so they start level with the field and leave what is above free
        Side::Right if keys == Keys::Words => Pos2::new(column.right() + space::L, r.rect.top()),
        Side::Right => Pos2::new(column.right() + space::L, beside),
        Side::Under => under,
    };
    let places = [
        first,
        under,
        over,
        Pos2::new(r.rect.right() + space::L, beside),
        Pos2::new(r.rect.left() - space::L - size.x, beside),
        screen.left_bottom(),
        screen.right_bottom(),
        screen.right_top(),
        screen.left_top(),
    ];
    let at = free_place(&places, size, screen, r.rect, &kept(&ctx, None));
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
                        ui.horizontal(|ui| {
                            for (k, w) in row.iter().zip(widths(row, keys, across)) {
                                if key_button(ui, k, w, value, now.capital) {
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
            let next = Open {
                field: r.id,
                fresh: false,
                // one capital, then small letters again; a digit or a space changes nothing
                capital: match &k {
                    Key::Shift => !now.capital,
                    Key::Char(c) if c.is_alphabetic() => false,
                    Key::Clear => true,
                    _ => now.capital,
                },
            };
            ctx.data_mut(|d| d.insert_temp(open_id(), next));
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

fn key_button(ui: &mut Ui, key: &Key, width: f32, value: &str, capital: bool) -> bool {
    let enabled = match key {
        Key::Fit(class) => FitRequest::parse(&with_class(value, class)).is_some(),
        _ => true,
    };
    let role = if *key == Key::Done {
        Role::Mandatory
    } else {
        Role::Neutral
    };
    let (mut s, stroke) = design::button_look(ui.ctx(), role);
    if *key == Key::Shift && capital {
        s = design::selected(ui.ctx());
    }
    let label = key.label();
    let drawn = if *key == Key::Delete { "" } else { &label };
    let b = Button::new(RichText::new(drawn).font(text::body()).color(s.text))
        .fill(s.fill)
        .stroke(stroke)
        .min_size(Vec2::new(width, design::TOUCH_MIN));
    let r = ui.add_enabled(enabled, b);
    // named as a key, since pages have buttons called "1" too
    let named = match key {
        Key::Char(c) if *c != ' ' => tr!("Key {c}"),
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

    // Reference: docs/design-system.md: a pad covers neither its field nor what stops the
    // machine; closed form of rectangles that do not overlap.
    #[test]
    fn a_pad_goes_where_nothing_important_is() {
        let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 1280.0));
        let size = Vec2::new(284.0, 340.0);
        let field = Rect::from_min_size(Pos2::new(420.0, 400.0), Vec2::new(100.0, 48.0));
        let stop = Rect::from_min_size(Pos2::new(420.0, 460.0), Vec2::new(340.0, 64.0));
        let under = Pos2::new(420.0, 456.0);
        let left = Pos2::new(24.0, 940.0);
        let at = free_place(&[under, left], size, screen, field, &[(stop, Clear::Stops)]);
        assert_eq!(at, left);
        // nowhere is free: the state is covered before the stop button is
        let state = Rect::from_min_size(Pos2::new(0.0, 900.0), Vec2::new(800.0, 380.0));
        let both = [(stop, Clear::Stops), (state, Clear::Shows)];
        assert_eq!(free_place(&[under, left], size, screen, field, &both), left);
        assert_eq!(free_place(&[under], size, screen, field, &[]), under);
    }

    // Reference: WCAG 2.2 success criterion 2.5.5 (44 px) and docs/design-system.md (48 px).
    #[test]
    fn every_key_is_a_full_touch_target() {
        for keys in [
            Keys::Number,
            Keys::Signed,
            Keys::Size { largest: 19.999 },
            Keys::Command,
            Keys::Words,
        ] {
            for row in rows(keys) {
                for w in widths(&row, keys, keys_width(keys)) {
                    assert!(w >= design::TOUCH_MIN, "{keys:?}: {w}");
                }
            }
        }
    }

    // Reference: the names of the tools in linuxcnc-lathe-sim's `modulathe_v2/tool.tbl`
    // (ISO 5608 holder codes and remarks) need no other key; ISO/IEC 646 letters and digits.
    #[test]
    fn every_name_of_the_sims_tools_can_be_typed() {
        let keys: Vec<char> = rows(Keys::Words)
            .iter()
            .flatten()
            .filter_map(|k| match k {
                Key::Char(c) => Some(*c),
                _ => None,
            })
            .collect();
        for c in ('a'..='z').chain('0'..='9').chain(" -,./".chars()) {
            assert!(keys.contains(&c), "{c:?}");
        }
        let name = "SCLCR1212-06 right, turning";
        assert_eq!(all("", Keys::Words, name), name);
        assert_eq!(all("Boring bar ", Keys::Words, "<<r"), "Boring bar");
    }
}
