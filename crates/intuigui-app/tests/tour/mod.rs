//! Leads through every page of IntuiGUI on the stand-in lathe and shows each view to `see`,
//! for the tests of the portrait screen and of the languages.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use egui::Rect;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use intuigui_app::{IntuiGui, design};
use intuigui_backend_mock::{MockConfig, MockLathe};
use intuigui_protocol::MachineStatus;

pub type H = Harness<'static, IntuiGui>;

/// A folder with one of each kind of file the program page opens.
fn folder() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("intuigui-tour-{}-{n}", std::process::id()));
    for d in ["Customer parts", ".stick"] {
        std::fs::create_dir_all(dir.join(d)).unwrap_or_else(|e| panic!("{e}"));
    }
    for (from, to) in [
        ("tests/programs/jobs/collar.ngc", "collar.ngc"),
        ("tests/programs/jobs/collar.intuijob", "collar.intuijob"),
        ("tests/programs/jobs/collar_unsafe.ngc", "collar_unsafe.ngc"),
        (
            "tests/programs/jobs/collar_unsafe.intuijob",
            "collar_unsafe.intuijob",
        ),
        ("tests/programs/faults/no_feed.ngc", "plain.ngc"),
        ("tests/programs/scans/collar_shaft.json", "scanned.json"),
        ("tests/programs/steps/showcase_shaft.step", "shaft.step"),
        // on the stick
        ("tests/programs/jobs/collar.ngc", ".stick/shaft_24.ngc"),
        ("tests/programs/faults/no_feed.ngc", ".stick/collar.ngc"),
    ] {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join(from);
        std::fs::copy(&from, dir.join(to)).unwrap_or_else(|e| panic!("{}: {e}", from.display()));
    }
    dir
}

pub fn open(size: egui::Vec2) -> H {
    let mut gui = IntuiGui::new(Box::new(MockLathe::new(MockConfig::intui_lathe())));
    let dir = folder();
    let stick = |name: &str, folder| intuigui_app::stick::Stick {
        name: name.into(),
        folder,
    };
    let sticks = vec![
        stick("INTUI", Some(dir.join(".stick"))),
        stick("Ultra Fit", None),
    ];
    gui.machine.set_program_dir(dir);
    gui.machine
        .set_sticks(std::sync::Arc::new(std::sync::Mutex::new(sticks)));
    gui.machine
        .set_scanner(intuigui_app::scan_cycle::Scanner::simulated());
    let mut h = Harness::builder()
        .with_size(size)
        .with_context_setup(design::install)
        .with_theme(egui::Theme::Light)
        .with_render_cursor(false)
        .build_ui_state(|ui, app: &mut IntuiGui| app.ui(ui), gui);
    h.step();
    h
}

pub fn steps(h: &mut H, n: usize) {
    for _ in 0..n {
        h.step();
    }
}

/// Presses what is labelled so, scrolled into view first.
pub fn press(h: &mut H, label: &str) {
    let there = h.query_all_by_label(label).count();
    assert!(there == 1, "{there} of \"{label}\" in {:?}", words(h));
    h.get_by_label(label).scroll_to_me();
    // the page glides there
    let mut before = Rect::NOTHING;
    while h.get_by_label(label).rect() != before {
        before = h.get_by_label(label).rect();
        steps(h, 3);
    }
    h.get_by_label(label).click();
    steps(h, 3);
}

pub fn choose(h: &mut H, menu: &str, entry: &str) {
    press(h, menu);
    h.get_by_label_contains(entry).click_accesskit();
    steps(h, 3);
}

/// What the screen says: the names of its controls and its plain texts, which AccessKit has as
/// the value of a label.
pub fn words(h: &H) -> Vec<String> {
    let all = h.query_all_by_label_contains("");
    all.filter_map(|n| {
        let n = n.accesskit_node();
        let text = (n.role() == egui::accesskit::Role::Label).then(|| n.value());
        text.flatten().or_else(|| n.label())
    })
    .collect()
}

pub fn enter(h: &mut H, label: &str, value: &str) {
    h.get_by_label(label).focus();
    h.step();
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.step();
    h.get_by_label(label).type_text(value);
    h.step();
    h.key_press(egui::Key::Escape);
    steps(h, 2);
}

pub fn wait_for(h: &mut H, label: &str) {
    let t0 = Instant::now();
    while h.query_all_by_label_contains(label).next().is_none() {
        assert!(
            t0.elapsed() < Duration::from_secs(120),
            "no \"{label}\" in {:?}",
            words(h)
        );
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    steps(h, 3);
}

fn until(h: &mut H, what: &str, is: impl Fn(&MachineStatus) -> bool) {
    let t0 = Instant::now();
    while !h.state().machine.status().is_some_and(&is) {
        assert!(t0.elapsed() < Duration::from_secs(30), "{what}");
        std::thread::sleep(Duration::from_millis(20));
        h.step();
    }
    steps(h, 3);
}

/// Goes through the pages; `see` gets every view with a name for it. `t` gives the words on
/// the screen for the English ones.
pub fn tour(
    h: &mut H,
    t: impl Fn(&'static str) -> &'static str,
    see: &mut dyn FnMut(&mut H, &str),
) {
    see(h, "machine-estop");
    press(h, t("Reset emergency stop"));
    press(h, t("Switch on"));
    see(h, "machine-not-homed");
    press(h, t("Home all axes"));
    until(h, "homing", |s| s.homed.iter().all(|(_, x)| *x));
    see(h, "machine-plain");
    press(h, t("Settings of this screen"));
    see(h, "settings");
    press(h, t("Shown"));
    press(h, t("Machine"));
    press(h, t("Forward"));
    enter(h, t("Command"), "G0 X60 Z40");
    press(h, t("Run command"));
    until(h, "moving", |s| s.velocity.unwrap_or(0.0) > 0.0);
    until(h, "moved", |s| s.velocity.unwrap_or(0.0) == 0.0);
    see(h, "machine-ready");
    press(h, t("Speed"));
    see(h, "machine-pad-speed");
    press(h, t("Done"));
    press(h, t("Command"));
    see(h, "machine-pad-command");
    press(h, t("Done"));
    press(h, t("Stop"));
    press(h, t("Manual machining"));
    see(h, "by-hand");
    press(h, t("New bar, not turned yet"));
    press(h, t("Safe mode is on"));
    see(h, "by-hand-safe-mode");
    press(h, t("Keep safe mode"));
    press(h, t("End manual machining"));

    press(h, t("Program"));
    see(h, "program-empty");
    h.get_by_label_contains("INTUI").click();
    wait_for(h, "shaft_24.ngc");
    see(h, "program-stick");
    press(h, "collar.ngc");
    wait_for(h, t("Keep what is there"));
    see(h, "program-stick-replace");
    press(h, t("Keep what is there"));
    press(h, "shaft_24.ngc");
    wait_for(h, "collar_unsafe.ngc");
    see(h, "program-stick-copied");
    press(h, "collar.ngc");
    see(h, "program-checked");
    press(h, t("Change"));
    press(h, t("Delete line"));
    see(h, "program-edit");
    press(h, t("Save as"));
    see(h, "program-edit-name");
    press(h, t("Back"));
    press(h, t("Discard"));
    h.state_mut().machine.set_expert(false);
    steps(h, 2);
    see(h, "program-checked-plain");
    h.state_mut().machine.set_expert(true);
    press(h, "collar_unsafe.ngc");
    see(h, "program-blocked");
    let notes = t("Read {n} notes").replace("{n}", "7");
    press(h, &notes);
    see(h, "program-notes");
    press(h, "plain.ngc");
    see(h, "program-plain");
    press(h, "scanned.json");
    see(h, "scan-hold");
    enter(h, t("Front face to jaws"), "60");
    enter(h, t("In the jaws"), "25");
    press(h, t("Solid"));
    choose(h, t("Material"), "C45 (");
    press(h, t("Held like this"));
    see(h, "scan-held");
    h.get_by_label_contains("Ø19.99").click();
    steps(h, 3);
    see(h, "scan-surface");

    press(h, "shaft.step");
    wait_for(h, t("Plan the part"));
    see(h, "part-set-up");
    h.get_by_label_contains("Ø20 k5").click();
    steps(h, 3);
    see(h, "part-fits");
    press(h, t("Back to the set-up"));
    choose(h, t("Material"), "C45 (");
    press(h, t("Plan the part"));
    wait_for(h, t("Set-up"));
    see(h, "part-hold");
    press(h, t("Operations"));
    see(h, "part-operations");
    let notes = t("Read {n} notes").replace("{n}", "8");
    press(h, &notes);
    see(h, "part-notes");

    press(h, t("Cycles"));
    see(h, "cycles-bar");
    choose(h, t("Material"), "C45 (");
    enter(h, t("Bar Ø"), "20");
    enter(h, t("Out of the jaws"), "60");
    press(h, t("Add a step"));
    see(h, "cycles-add");
    press(h, t("Face"));
    press(h, t("Add a step"));
    press(h, t("Turn"));
    enter(h, t("To Ø"), "10");
    enter(h, t("Length"), "30");
    wait_for(h, t("Take it to the program page"));
    see(h, "cycles-turn");
    press(h, t("Length"));
    see(h, "cycles-pad");
    press(h, t("Done"));

    press(h, t("Tools"));
    std::thread::sleep(Duration::from_millis(250));
    steps(h, 3);
    see(h, "tools-touch-off");
    press(h, t("Values"));
    see(h, "tools-values");
    press(h, t("Name"));
    see(h, "tools-pad-name");
    press(h, t("Done"));
    press(h, t("Set all"));
    see(h, "tools-set-all");
    press(h, t("Touch off"));
    press(h, t("Add a tool"));
    see(h, "tools-add");
    press(h, t("Cancel"));

    press(h, t("Messages"));
    see(h, "messages");
    press(h, t("3D twin"));
    see(h, "twin");
}

/// Writes `docs/images/<kind>-<name>.png`, or into `INTUIGUI_TOUR_DIR` when that is set.
pub fn picture(h: &mut H, kind: &str, name: &str) {
    let to = match std::env::var_os("INTUIGUI_TOUR_DIR") {
        Some(d) => PathBuf::from(d),
        None if std::env::var_os("INTUIGUI_SCREENSHOTS").is_some() => {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images")
        }
        None => return,
    };
    let img = h.render().unwrap_or_else(|e| panic!("render: {e}"));
    img.save(to.join(format!("{kind}-{name}.png")))
        .unwrap_or_else(|e| panic!("save: {e}"));
}

/// What can be pressed or typed into: its layer, its name, the part of it that is shown (a
/// scroll area cuts the rest off) and how much of its width is not.
fn targets(h: &H) -> Vec<(egui::LayerId, String, Rect, f32)> {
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
                let cut = r.rect.width() - r.interact_rect.width();
                Some((layer, name.clone(), r.interact_rect, cut))
            })
            .collect()
    })
}

/// Notes in `wrong` what leaves the page or lies over another target of the same layer.
pub fn fits(h: &H, name: &str, wrong: &mut Vec<String>) {
    let screen = h.ctx.content_rect().size();
    let all = targets(h);
    assert!(all.len() > 6, "{name}: {all:?}");
    for (i, (layer, a, ra, cut)) in all.iter().enumerate() {
        // a pad may lie in the page's margin
        let side = if name.contains("pad") { 8.0 } else { 24.0 };
        if ra.left() < side || ra.right() > screen.x - side || ra.bottom() > screen.y - side {
            wrong.push(format!("{name}: {a} at {ra:?} leaves the page"));
        }
        if *cut > 1.0 {
            wrong.push(format!("{name}: {a} is cut off sideways by {cut} px"));
        }
        for (other, b, rb, _) in &all[i + 1..] {
            if layer == other && ra.shrink(1.0).intersects(rb.shrink(1.0)) {
                wrong.push(format!("{name}: {a} {ra:?} and {b} {rb:?}"));
            }
        }
    }
}
