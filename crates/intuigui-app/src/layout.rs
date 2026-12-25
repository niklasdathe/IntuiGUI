//! Where the parts of a page lie: beside each other on a wide screen, and on an upright one
//! (the lathe's 10.1" panel is 800 × 1280, roadmap phase 3.1) in two rows, so that no part is
//! narrower than a finger and a sentence need (issue #166).

use egui::{Align, Layout, Rect, Ui, UiBuilder, pos2, vec2};

use crate::design::space;

/// Whether the screen stands upright.
pub fn upright(ctx: &egui::Context) -> bool {
    let s = ctx.content_rect();
    s.width() < s.height()
}

/// A part of a page at `rect`, filled from its top.
pub fn part(ui: &mut Ui, name: impl egui::AsIdSalt, rect: Rect) -> Ui {
    ui.new_child(
        UiBuilder::new()
            .id_salt(name)
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    )
}

/// The rects of `shares` of the width of `area`, side by side with a gap between them.
pub fn columns<const N: usize>(area: Rect, shares: [f32; N]) -> [Rect; N] {
    let gap = space::M;
    #[allow(clippy::cast_precision_loss)]
    let room = area.width() - gap * (N as f32 - 1.0);
    let mut x = area.left();
    shares.map(|s| {
        let r = Rect::from_min_size(pos2(x, area.top()), vec2(room * s, area.height()));
        x += room * s + gap;
        r
    })
}

/// What an upright page does with its main part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Main {
    /// Over the full width at the top, this share of the height.
    Above(f32),
    /// Over the full width under the other two, which take this share of the height.
    Below(f32),
}

/// A page of a side part, the main part and another side part, in this order: side by side
/// with these `shares` of the width, or upright the main part in a row of its own.
pub fn three(area: Rect, upright: bool, shares: [f32; 3], main: Main) -> [Rect; 3] {
    if !upright {
        return columns(area, shares);
    }
    let gap = space::M;
    let room = area.height() - gap;
    let first = match main {
        Main::Above(share) | Main::Below(share) => room * share,
    };
    let (mut top, mut bottom) = (area, area);
    top.set_height(first);
    bottom.min.y = top.bottom() + gap;
    let (sides, main) = match main {
        Main::Above(_) => (bottom, top),
        Main::Below(_) => (top, bottom),
    };
    let both = shares[0] + shares[2];
    let [left, right] = columns(sides, [shares[0] / both, shares[2] / both]);
    [left, main, right]
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: closed form: parts beside or under each other never overlap, lie in the area
    // and leave only the gaps free.
    #[test]
    fn the_parts_fill_the_area_without_overlapping() {
        let g = space::M;
        for (w, h, upright) in [(1232.0, 650.0, false), (752.0, 1100.0, true)] {
            let area = Rect::from_min_size(pos2(24.0, 100.0), vec2(w, h));
            for main in [Main::Above(0.4), Main::Below(0.4)] {
                let r = three(area, upright, [0.25, 0.44, 0.31], main);
                for (i, a) in r.iter().enumerate() {
                    assert!(area.expand(0.01).contains_rect(*a), "{a:?}");
                    for b in &r[i + 1..] {
                        assert!(!a.intersects(*b), "{a:?} {b:?}");
                    }
                }
                let filled: f32 = r.iter().map(Rect::area).sum();
                let gaps = if upright {
                    let side = r[0].height();
                    g * w + g * side
                } else {
                    2.0 * g * h
                };
                assert!((filled + gaps - w * h).abs() < 1.0);
            }
        }
    }
}
