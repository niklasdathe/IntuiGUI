//! Every page on the lathe's own screen, 800 × 1280 and upright (roadmap phase 3.1,
//! issue #166).
//!
//! Reference: WCAG 2.2 success criterion 1.4.10 (reflow: nothing needs scrolling sideways) and
//! 2.5.8 (targets that do not cover each other), and the panel's own size (Waveshare 10.1",
//! 800 × 1280). Rects are closed form.
//!
//! With `INTUIGUI_SCREENSHOTS=1` it also writes `docs/images/portrait-*.png`.

mod tour;

use egui::Rect;
use egui_kittest::kittest::{NodeT, Queryable};
use tour::H;

const PANEL: egui::Vec2 = egui::vec2(800.0, 1280.0);

/// The views whose pictures are in the documents.
const KEPT: [&str; 6] = [
    "machine-ready",
    "machine-pad-speed",
    "program-checked",
    "part-operations",
    "cycles-turn",
    "tools-values",
];

/// What can be pressed or typed into: its layer, its name and the part of it that is shown (a
/// scroll area cuts the rest off).
fn targets(h: &H) -> Vec<(egui::LayerId, String, Rect)> {
    use egui::accesskit::Role;
    let mut named = std::collections::HashMap::new();
    for n in h.query_all_by_label_contains("") {
        let n = n.accesskit_node();
        let what = [Role::Button, Role::TextInput, Role::ComboBox, Role::Slider];
        if what.contains(&n.role()) {
            named.insert(n.locate().0, n.label().unwrap_or_default());
        }
    }
    h.ctx.viewport(|v| {
        let layers = v.prev_pass.widgets.layers();
        layers
            .flat_map(|(layer, rects)| rects.iter().map(move |r| (*layer, r)))
            .filter(|(_, r)| r.visible && r.interact_rect.is_positive())
            .filter_map(|(layer, r)| {
                let name = named.get(&r.id.accesskit_id())?;
                Some((layer, name.clone(), r.interact_rect))
            })
            .collect()
    })
}

#[test]
fn every_page_fits_the_upright_panel() {
    let mut h = tour::open(PANEL);
    let mut wrong = Vec::new();
    tour::tour(&mut h, |s| s, &mut |h, name| {
        if KEPT.contains(&name) {
            tour::picture(h, "portrait", name);
        }
        let all = targets(h);
        assert!(all.len() > 9, "{name}: {all:?}");
        for (i, (layer, a, ra)) in all.iter().enumerate() {
            // a pad may lie in the page's margin
            let side = if name.contains("pad") { 8.0 } else { 24.0 };
            if ra.left() < side || ra.right() > PANEL.x - side || ra.bottom() > PANEL.y - side {
                wrong.push(format!("{name}: {a} at {ra:?} leaves the page"));
            }
            for (other, b, rb) in &all[i + 1..] {
                if layer == other && ra.shrink(1.0).intersects(rb.shrink(1.0)) {
                    wrong.push(format!("{name}: {a} {ra:?} and {b} {rb:?}"));
                }
            }
        }
    });
    assert!(wrong.is_empty(), "{wrong:#?}");
}
