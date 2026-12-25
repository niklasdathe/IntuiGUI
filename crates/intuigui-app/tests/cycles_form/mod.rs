//! Filling in the form of the cycles page, for the tests on the stand-in lathe and on LinuxCNC.
#![allow(dead_code)]

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::IntuiGui;

pub type H = Harness<'static, IntuiGui>;

/// The button that hands the program on.
pub const TAKE: &str = "Take it to the program page";

pub fn press(h: &mut H, label: &str) {
    h.get_by_label(label).click();
    for _ in 0..3 {
        h.step();
    }
}

pub fn enter(h: &mut H, label: &str, value: &str) {
    h.get_by_label(label).focus();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.step();
    h.get_by_label(label).type_text(value);
    h.step();
    h.key_press(egui::Key::Escape);
    h.step();
    h.step();
}

pub fn choose(h: &mut H, menu: &str, entry: &str) {
    press(h, menu);
    // (it may be further down in the menu)
    h.get_by_label_contains(entry).click_accesskit();
    h.step();
    h.step();
}

pub fn wait_for(h: &mut H, label: &str) {
    let t0 = Instant::now();
    while h.query_by_label_contains(label).is_none() {
        if t0.elapsed() > Duration::from_secs(20) {
            let shown: Vec<_> = h
                .query_all_by_label_contains("")
                .filter_map(|n| {
                    let n = n.accesskit_node();
                    n.label().or(n.value())
                })
                .collect();
            panic!("no \"{label}\" in {shown:#?}");
        }
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    h.step();
    h.step();
}

pub fn add(h: &mut H, kind: &str) {
    press(h, "Add a step");
    press(h, kind);
}

/// Presses the button that puts the missing groove in.
fn take_offer(h: &mut H) {
    h.get_by_label_contains("Add: Groove").click();
    for _ in 0..3 {
        h.step();
    }
}

pub fn bar(h: &mut H, material: &str, diameter: &str, out: &str) {
    choose(h, "Material", material);
    enter(h, "Bar Ø", diameter);
    enter(h, "Out of the jaws", out);
}

/// A short pin with a hole and a thread, every kind of cycle in it that the roadmap names
/// for the outside: `tests/programs/cycles/pin.ngc.expected`.
pub fn pin(h: &mut H) {
    press(h, "Cycles");
    // the tool table is read while the page shows
    std::thread::sleep(Duration::from_millis(50));
    h.step();
    bar(h, "Aluminium EN AW-6082", "14", "40");
    add(h, "Face");
    add(h, "Turn");
    enter(h, "To Ø", "9.968");
    enter(h, "Length", "15");
    add(h, "Chamfer");
    enter(h, "Size", "1");
    add(h, "Drill");
    enter(h, "Depth to the tip", "20");
    choose(h, "Tool", "Ø5 ");
    add(h, "Groove");
    enter(h, "Floor Ø", "8");
    enter(h, "Starts at", "11");
    enter(h, "Width", "4");
    add(h, "Thread");
    choose(h, "Thread", "M10-6g");
    enter(h, "Length", "8");
    add(h, "Part off");
    enter(h, "Part's length", "18");
    wait_for(h, TAKE);
}

/// A sleeve with left-hand threads outside and inside and the grooves they start in, as the
/// page offers them: `tests/programs/cycles/left.ngc.expected`. Its set of tools has a blade for
/// grooves in a hole.
pub fn left(h: &mut H) {
    press(h, "Cycles");
    std::thread::sleep(Duration::from_millis(50));
    h.step();
    choose(h, "Tool set", "Generic 25 mm");
    bar(h, "Aluminium EN AW-6082", "40", "50");
    add(h, "Face");
    add(h, "Turn");
    enter(h, "To Ø", "35.968");
    enter(h, "Length", "25");
    add(h, "Thread");
    press(h, "Left-hand");
    choose(h, "Thread", "M36x1.5-6g-LH");
    enter(h, "Length", "10");
    wait_for(h, "It needs a groove behind it");
    take_offer(h);
    add(h, "Drill");
    choose(h, "Tool", "Ø20 ");
    enter(h, "Depth to the tip", "38");
    add(h, "Bore");
    enter(h, "To Ø", "22.376");
    enter(h, "Depth", "28");
    add(h, "Thread");
    press(h, "Inside");
    press(h, "Left-hand");
    choose(h, "Thread", "M24x1.5-6H-LH");
    enter(h, "Length", "10");
    wait_for(h, "It needs a groove behind it");
    take_offer(h);
    wait_for(h, TAKE);
}
