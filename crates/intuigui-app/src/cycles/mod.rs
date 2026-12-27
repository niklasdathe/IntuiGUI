//! Turning, threading and drilling cycles from a form (roadmap step 6.1, issue #136): the
//! operator says what bar is in the chuck and what to do to it, step by step. [`make`] turns
//! the list into one program, checked before it can be taken to the program page, where the
//! zero, the tools and the run controls are.
//!
//! Every change is worked out at once beside the screen, so the drawing always shows the part
//! that the list makes. Nothing here talks to the controller.

pub mod make;
mod saved;

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Align2, ScrollArea, Sense, Ui, Vec2};
use intuicam_project::Settings;
use intuicam_tooling::thread::{COARSE, FINE, MetricThread};
use intuicam_tooling::{MachineProfile, Material, Tool, ToolLibrary, builtin_materials};
use intuicam_view::lathe::{MaterialCache, Scene, View2};
use intuigui_core::intuicam::say;
use intuigui_protocol::ToolEntry;
use intuigui_words::tr;
use serde::{Deserialize, Serialize};

use crate::design::{self, Role, space, text};
use crate::layout::{self, Main};
use crate::pad::{self, Keys, Side};
use crate::scan::{MENU, action, button, choice_of, error_note, mm, muted, number};
use intuigui_core::holder::same_name;
use make::{Fix, Made, Numbers, Setup, Shape, Step, Used};

/// Width of the labels in front of the fields, px.
const LABEL: f32 = 126.0;

/// Width of a number field, px.
const NUMBER: f32 = 96.0;

/// Height kept for the verdict and the button under the drawing, px.
const VERDICT: f32 = 164.0;

/// Height of a line about the saved list there, px.
const NOTE: f32 = 28.0;

/// The steps on offer, in the order a part is usually made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    Face,
    Turn,
    Centre,
    Drill,
    Bore,
    Chamfer,
    Groove,
    Thread,
    PartOff,
}

impl Kind {
    const ALL: [Kind; 9] = [
        Kind::Face,
        Kind::Turn,
        Kind::Centre,
        Kind::Drill,
        Kind::Bore,
        Kind::Chamfer,
        Kind::Groove,
        Kind::Thread,
        Kind::PartOff,
    ];

    fn name(self) -> &'static str {
        match self {
            Kind::Face => tr!("Face"),
            Kind::Turn => tr!("Turn"),
            Kind::Centre => tr!("Centre drill"),
            Kind::Drill => tr!("Drill"),
            Kind::Bore => tr!("Bore"),
            Kind::Chamfer => tr!("Chamfer"),
            Kind::Groove => tr!("Groove"),
            Kind::Thread => tr!("Thread"),
            Kind::PartOff => tr!("Part off"),
        }
    }

    /// What it does, for the button that adds it.
    fn about(self) -> &'static str {
        match self {
            Kind::Face => tr!("the front, down to the zero"),
            Kind::Turn => tr!("the outside to a diameter"),
            Kind::Centre => tr!("before a drill or a centre"),
            Kind::Drill => tr!("a hole on the axis"),
            Kind::Bore => tr!("a hole to a diameter"),
            Kind::Chamfer => tr!("an edge, outside or inside"),
            Kind::Groove => tr!("square, outside or inside"),
            Kind::Thread => tr!("outside or inside"),
            Kind::PartOff => tr!("cut the part off the bar"),
        }
    }
}

/// A number that follows IntuiCAM's suggestion until the operator types another one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Own {
    text: String,
    own: bool,
}

impl Own {
    fn value(&self, what: &str) -> Result<Option<f64>, String> {
        if !self.own {
            return Ok(None);
        }
        number(&self.text)
            .map(Some)
            .ok_or_else(|| tr!("Type the {what}."))
    }
}

/// A step as typed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Typed {
    kind: Kind,
    inside: bool,
    /// A left-hand thread.
    #[serde(default)]
    left: bool,
    diameter: String,
    /// Length, depth, or where an edge or a groove stands.
    length: String,
    /// Size of a chamfer or width of a groove.
    size: String,
    thread: Option<MetricThread>,
    tool: Option<String>,
    speed: Own,
    feed: Own,
    depth: Own,
    finish: Own,
    /// What the step was last made with: its numbers stay in the form while it has a problem.
    #[serde(skip)]
    last: Option<Used>,
}

impl Typed {
    fn new(kind: Kind) -> Typed {
        Typed {
            kind,
            inside: false,
            left: false,
            diameter: String::new(),
            length: if kind == Kind::Chamfer { "0" } else { "" }.into(),
            size: String::new(),
            thread: None,
            tool: None,
            speed: Own::default(),
            feed: Own::default(),
            depth: Own::default(),
            finish: Own::default(),
            last: None,
        }
    }

    /// A step with the sizes of `shape`.
    fn of(shape: &Shape) -> Typed {
        let with = |kind, diameter: f64, length: f64| Typed {
            diameter: mm(diameter),
            length: mm(length),
            ..Typed::new(kind)
        };
        match *shape {
            Shape::Turn { diameter, length } => with(Kind::Turn, diameter, length),
            Shape::Bore { diameter, depth } => with(Kind::Bore, diameter, depth),
            Shape::Face => Typed::new(Kind::Face),
            Shape::Centre => Typed::new(Kind::Centre),
            Shape::Drill { depth } => with(Kind::Drill, 0.0, depth),
            Shape::PartOff { length } => with(Kind::PartOff, 0.0, length),
            Shape::Chamfer { inside, size, at } => Typed {
                inside,
                size: mm(size),
                ..with(Kind::Chamfer, 0.0, at)
            },
            Shape::Groove {
                inside,
                diameter,
                from,
                width,
            } => Typed {
                inside,
                size: mm(width),
                ..with(Kind::Groove, diameter, from)
            },
            Shape::Thread { thread, length } => Typed {
                inside: thread.internal,
                left: thread.left_hand,
                thread: Some(thread),
                ..with(Kind::Thread, 0.0, length)
            },
        }
    }

    fn shape(&self) -> Result<Shape, String> {
        let get = |s: &str, what: &str| {
            number(s).ok_or_else(|| tr!("{}: type the {what}.", self.kind.name()))
        };
        let diameter = || get(&self.diameter, tr!("diameter"));
        Ok(match self.kind {
            Kind::Face => Shape::Face,
            Kind::Centre => Shape::Centre,
            Kind::Turn => Shape::Turn {
                diameter: diameter()?,
                length: get(&self.length, tr!("length"))?,
            },
            Kind::Drill => Shape::Drill {
                depth: get(&self.length, tr!("depth"))?,
            },
            Kind::Bore => Shape::Bore {
                diameter: diameter()?,
                depth: get(&self.length, tr!("depth"))?,
            },
            Kind::Chamfer => Shape::Chamfer {
                inside: self.inside,
                size: get(&self.size, tr!("size"))?,
                at: get(&self.length, tr!("place of the edge"))?,
            },
            Kind::Groove => Shape::Groove {
                inside: self.inside,
                diameter: diameter()?,
                from: get(&self.length, tr!("place where it starts"))?,
                width: get(&self.size, tr!("width"))?,
            },
            Kind::Thread => Shape::Thread {
                thread: self.thread.ok_or(tr!("Thread: choose which one."))?,
                length: get(&self.length, tr!("length"))?,
            },
            Kind::PartOff => Shape::PartOff {
                length: get(&self.length, tr!("length of the part"))?,
            },
        })
    }

    fn step(&self) -> Result<Step, String> {
        Ok(Step {
            shape: self.shape()?,
            tool: self.tool.clone(),
            numbers: Numbers {
                speed: self.speed.value(tr!("cutting speed"))?,
                feed: self.feed.value(tr!("feed"))?,
                depth: self.depth.value(tr!("depth of cut"))?,
                finish: self.finish.value(tr!("finishing feed"))?,
            },
        })
    }

    /// The sizes in short, for the list.
    fn sizes(&self) -> String {
        match self.shape() {
            Err(_) => "…".into(),
            Ok(Shape::Face | Shape::Centre) => String::new(),
            Ok(Shape::Turn { diameter, length }) => format!("Ø{} × {}", mm(diameter), mm(length)),
            Ok(Shape::Bore { diameter, depth }) => format!("Ø{} × {}", mm(diameter), mm(depth)),
            Ok(Shape::Chamfer { inside, size, .. }) => {
                format!(
                    "{} × 45°{}",
                    mm(size),
                    if inside { tr!(" inside") } else { "" }
                )
            }
            Ok(Shape::Groove {
                inside,
                diameter,
                width,
                ..
            }) => {
                let side = if inside { tr!(" inside") } else { "" };
                format!("Ø{} × {}{side}", mm(diameter), mm(width))
            }
            Ok(Shape::Drill { depth }) => tr!("{} deep", mm(depth)),
            Ok(Shape::Thread { thread, length }) => {
                format!("{} × {}", thread.designation(), mm(length))
            }
            Ok(Shape::PartOff { length }) => tr!("at {}", mm(length)),
        }
    }
}

/// What the right column shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Bar,
    Step(usize),
    Add,
    Lists,
}

/// The cycles page.
pub struct CyclesPage {
    machines: Vec<MachineProfile>,
    libraries: Vec<ToolLibrary>,
    materials: Vec<Material>,
    material: Option<usize>,
    /// Picked by hand; else the controller's.
    machine: Option<usize>,
    /// The lathe of the controller, or IntuiCAM's usual one.
    here: usize,
    /// Picked by hand; else the set most like the machine's tool table.
    tools: Option<usize>,
    in_table: Option<usize>,
    table: Vec<ToolEntry>,
    bar: String,
    out: String,
    front: String,
    steps: Vec<Typed>,
    shown: Shown,
    /// What the list was last made into, and the choices it was made for.
    made: Made,
    made_for: String,
    fresh: bool,
    working: Option<(String, Receiver<Made>)>,
    view: View2,
    cache: MaterialCache,
    shelf: saved::Shelf,
}

impl Default for CyclesPage {
    fn default() -> CyclesPage {
        let machines: Vec<MachineProfile> = MachineProfile::builtin()
            .into_iter()
            .filter(|m| m.post == "linuxcnc")
            .collect();
        let usual = Settings::for_new_part().machine.id;
        CyclesPage {
            here: machines.iter().position(|m| m.id == usual).unwrap_or(0),
            machines,
            libraries: ToolLibrary::builtin(),
            materials: builtin_materials(),
            material: None,
            machine: None,
            tools: None,
            in_table: None,
            table: Vec::new(),
            bar: String::new(),
            out: String::new(),
            front: "1".into(),
            steps: Vec::new(),
            shown: Shown::Bar,
            made: Made::default(),
            made_for: String::new(),
            fresh: false,
            working: None,
            view: View2::default(),
            cache: MaterialCache::default(),
            shelf: saved::Shelf::default(),
        }
    }
}

impl CyclesPage {
    /// Takes the name of the lathe that the controller drives.
    pub fn set_machine(&mut self, name: Option<&str>) {
        if let Some(i) = self
            .machines
            .iter()
            .position(|m| Some(m.name.as_str()) == name)
        {
            self.here = i;
        }
    }

    /// Takes the machine's tool table: only tools that are in the machine are offered, and
    /// the set that is most like it is taken.
    pub fn set_tool_table(&mut self, table: &[ToolEntry]) {
        if self.table == table {
            return;
        }
        self.table = table.to_vec();
        let alike = |l: &ToolLibrary| l.tools.iter().filter(|t| self.in_machine(t)).count();
        let counted = self.libraries.iter().map(alike).enumerate();
        // of sets that are equally like it, the first
        let best = counted.rev().max_by_key(|(_, n)| *n);
        self.in_table = best.filter(|(_, n)| *n > 0).map(|(i, _)| i);
    }

    fn in_machine(&self, t: &Tool) -> bool {
        let mut there = self.table.iter().filter(|e| e.number == t.number);
        there.any(|e| same_name(&e.comment, &t.name))
    }

    fn on(&self) -> usize {
        self.machine.unwrap_or(self.here)
    }

    fn tool_set(&self) -> usize {
        let own = || {
            let intui = self.machines[self.on()].id == "intui-lathe";
            self.libraries
                .iter()
                .position(|l| intui && l.id == "intui-standard")
        };
        self.tools.or(self.in_table).or_else(own).unwrap_or(0)
    }

    /// The tools that may be used: those of the set that are in the machine, or all when the
    /// machine's table names none of them.
    fn library(&self) -> ToolLibrary {
        let mut l = self.libraries[self.tool_set()].clone();
        if l.tools.iter().any(|t| self.in_machine(t)) {
            l.tools.retain(|t| self.in_machine(t));
        }
        l
    }

    fn setup(&self) -> Result<Setup, &'static str> {
        let material = self.material.ok_or(tr!("Choose the material."))?;
        let positive = |s: &str| number(s).filter(|v| *v > 0.0);
        Ok(Setup {
            material: self.materials[material].clone(),
            machine: self.machines[self.on()].clone(),
            tools: self.library(),
            bar: positive(&self.bar).ok_or(tr!("Type the diameter of the bar."))?,
            out: positive(&self.out).ok_or(tr!("Type how far the bar stands out of the jaws."))?,
            front: number(&self.front).ok_or(tr!(
                "Type how far the bar's end stands in front of the zero."
            ))?,
        })
    }

    /// Works the list out again when something changed, beside the screen.
    fn refresh(&mut self, ctx: &egui::Context) {
        if let Some((key, rx)) = &self.working {
            match rx.try_recv() {
                Ok(m) => {
                    self.fresh = true;
                    self.made = m;
                    self.made_for = key.clone();
                    self.working = None;
                    self.cache.clear();
                }
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                    return;
                }
                Err(TryRecvError::Disconnected) => {
                    self.made = Made {
                        problem: Some(make::Problem {
                            step: None,
                            text: tr!("IntuiCAM stopped while it worked on this list.").into(),
                            fix: None,
                        }),
                        ..Made::default()
                    };
                    self.made_for = key.clone();
                    self.working = None;
                }
            }
        }
        let steps: Vec<Result<Step, String>> = self.steps.iter().map(Typed::step).collect();
        let Ok(setup) = self.setup() else {
            self.made = Made::default();
            self.made_for.clear();
            return;
        };
        let key = format!(
            "{} {} {:?} {} {} {} {steps:?}",
            setup.material.id,
            setup.machine.id,
            setup.tools.tools.iter().map(|t| &t.id).collect::<Vec<_>>(),
            setup.bar,
            setup.out,
            setup.front,
        );
        if key == self.made_for {
            // (not for a list that has changed since)
            if std::mem::take(&mut self.fresh) {
                for (s, u) in self.steps.iter_mut().zip(&self.made.used) {
                    s.last = Some(u.clone());
                }
            }
            return;
        }
        let (tx, rx) = channel();
        let run = move || {
            // the page may be gone by then
            let _ = tx.send(make::make(&setup, &steps));
        };
        #[cfg(not(target_arch = "wasm32"))]
        std::thread::spawn(run);
        #[cfg(target_arch = "wasm32")]
        run();
        self.working = Some((key, rx));
        ctx.request_repaint();
    }

    /// Draws the page. Returns the program and its job file when the operator takes them to
    /// the program page; `idle` says that no program runs there.
    pub fn ui(&mut self, ui: &mut Ui, idle: bool) -> Option<Vec<(String, String)>> {
        self.refresh(ui.ctx());
        // upright: the part over the steps and their form
        let upright = layout::upright(ui.ctx());
        let area = ui.available_rect_before_wrap();
        let shares = [0.25, 0.44, 0.31];
        let parts = layout::three(area, upright, shares, Main::Above(0.45));
        let mut cols = [0, 1, 2].map(|i| layout::part(ui, ("cycles-column", i), parts[i]));
        crate::tools::card(&mut cols[0], tr!("Steps"), |ui| self.list(ui));
        self.drawing(&mut cols[1]);
        let taken = self.verdict(&mut cols[1], idle);
        let title = match self.shown {
            Shown::Bar => tr!("The bar").to_string(),
            Shown::Add => tr!("Add a step").to_string(),
            Shown::Lists => tr!("Saved lists").to_string(),
            Shown::Step(i) => self
                .steps
                .get(i)
                .map_or_else(String::new, |s| tr!("Step {}: {}", i + 1, s.kind.name())),
        };
        crate::tools::card(&mut cols[2], &title, |ui| {
            let step = match self.shown {
                Shown::Step(i) => Some(i),
                _ => None,
            };
            // what moves and removes the step stays in sight under what scrolls
            let below = step.map_or(0.0, |_| design::TOUCH_MIN + space::M);
            ScrollArea::vertical()
                .id_salt(("cycles-form", &title))
                .max_height(ui.available_height() - below - space::S)
                .show(ui, |ui| {
                    // the bar floats over the right edge
                    ui.set_max_width(ui.available_width() - space::M);
                    match self.shown {
                        Shown::Bar => self.bar_form(ui),
                        Shown::Add => self.add(ui),
                        Shown::Lists => self.lists_form(ui),
                        Shown::Step(i) => self.step_form(ui, i),
                    }
                });
            if let Some(i) = step {
                ui.add_space(space::S);
                self.order(ui, i);
            }
        });
        self.keep();
        taken
    }

    /// The bar, the steps and the button that adds one.
    fn list(&mut self, ui: &mut Ui) {
        let bad = self.made.problem.as_ref().map(|p| p.step);
        let bar = number(&self.bar).map_or_else(|| "…".into(), |d| format!("Ø{}", mm(d)));
        if entry(
            ui,
            tr!("The bar"),
            &bar,
            self.shown == Shown::Bar,
            bad == Some(None) && !self.steps.is_empty(),
        ) {
            self.shown = Shown::Bar;
        }
        // the buttons under the list
        let below = if self.can_keep() { 2.0 } else { 1.0 };
        let room = ui.available_height() - below * (design::TOUCH_MIN + space::S) - space::S;
        ScrollArea::vertical()
            .id_salt("cycles-steps")
            .max_height(room.max(design::TOUCH_MIN))
            .show(ui, |ui| {
                for i in 0..self.steps.len() {
                    let s = &self.steps[i];
                    let name = format!("{}  {}", i + 1, s.kind.name());
                    let on = self.shown == Shown::Step(i);
                    if entry(ui, &name, &s.sizes(), on, bad == Some(Some(i))) {
                        self.shown = Shown::Step(i);
                    }
                }
            });
        let w = ui.available_width() - space::S;
        if button(
            ui,
            tr!("Add a step"),
            Role::Neutral,
            w,
            self.setup().is_ok(),
        ) {
            self.shown = Shown::Add;
        }
        if self.can_keep() {
            self.shelf_entry(ui);
        }
    }

    fn drawing(&mut self, ui: &mut Ui) {
        let note = self
            .since_saved()
            .map_or(0.0, |s| if s.is_ok() { NOTE } else { 3.0 * NOTE });
        let h = (ui.available_height() - VERDICT - note - space::S).max(110.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        let Some(plan) = &self.made.plan else {
            let p = ui.painter();
            p.rect_filled(rect, 4.0, design::palette(ui.ctx()).surface);
            p.text(
                rect.center(),
                Align2::CENTER_CENTER,
                tr!("The part shows here."),
                text::body(),
                design::palette(ui.ctx()).ink_muted,
            );
            return;
        };
        let of = |i: usize| self.made.owner.iter().position(|o| *o == i);
        let selected = match self.shown {
            Shown::Step(i) => of(i),
            _ => None,
        };
        let scene = Scene {
            plan,
            selected,
            scrub: 1.0,
            playback: None,
            language: intuigui_core::intuicam::language(),
        };
        intuicam_view::lathe::show(&mut ui, &mut self.view, &mut self.cache, &scene);
    }

    /// What is wrong, or that all is well and the way on.
    fn verdict(&mut self, ui: &mut Ui, idle: bool) -> Option<Vec<(String, String)>> {
        ui.add_space(space::S);
        if let Err(why) = self.setup() {
            ui.label(why);
            return None;
        }
        if self.working.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr!("IntuiCAM works out the program and checks it."));
            });
            return None;
        }
        match self.since_saved() {
            Some(Ok(same)) => {
                muted(ui, &same);
            }
            Some(Err(other)) => error_note(ui, Some(&other), ""),
            None => {}
        }
        if let Some(p) = self.made.problem.clone() {
            if self.steps.is_empty() && p.step.is_none() && self.made.plan.is_some() {
                ui.label(tr!("Add the first step."));
                return None;
            }
            let at = p.step.map_or_else(String::new, |i| tr!("Step {}. ", i + 1));
            error_note(ui, Some(&format!("{at}{}", p.text)), "");
            let label = match p.fix {
                Some(Fix::Diameter { step, diameter }) => {
                    tr!("Make step {} Ø{} mm", step + 1, mm(diameter))
                }
                Some(Fix::Insert { shape, .. }) => {
                    let s = Typed::of(&shape);
                    tr!("Add: {} {} before it", s.kind.name(), s.sizes())
                }
                None => return None,
            };
            if action(ui, &label, true) {
                self.fix(p.fix);
            }
            return None;
        }
        if let Some(first) = self.made.critical.first() {
            let more = match self.made.critical.len() - 1 {
                0 => String::new(),
                n => tr!(" And {n} more."),
            };
            error_note(ui, Some(&tr!("This must not run. {first}{more}")), "");
            return None;
        }
        let minutes = self.made.plan.as_ref().map_or(0.0, |p| p.cycle_time_s) / 60.0;
        ui.label(tr!(
            "Simulated: no tool hits the bar or the jaws. It takes about {:.0} min.",
            minutes.max(1.0)
        ));
        let front = number(&self.front).unwrap_or(0.0);
        let zero = if front.abs() < 5e-4 {
            tr!("Set the zero on its end.").to_string()
        } else {
            tr!("Set the zero {} mm behind its end.", mm(front))
        };
        muted(
            ui,
            &tr!(
                "Let the bar stand out {} mm from the jaws. {zero}",
                mm(number(&self.out).unwrap_or(0.0))
            ),
        );
        if !idle {
            muted(
                ui,
                tr!("A program runs. This one can be taken when it has ended."),
            );
        }
        let go = action(ui, tr!("Take it to the program page"), idle);
        (go && !self.made.files.is_empty()).then(|| self.made.files.clone())
    }

    fn fix(&mut self, fix: Option<Fix>) {
        match fix {
            Some(Fix::Diameter { step, diameter }) => {
                if let Some(s) = self.steps.get_mut(step) {
                    s.diameter = mm(diameter);
                    self.shown = Shown::Step(step);
                }
            }
            Some(Fix::Insert { before, shape }) => {
                let at = before.min(self.steps.len());
                self.steps.insert(at, Typed::of(&shape));
                self.shown = Shown::Step(at);
            }
            None => {}
        }
    }

    fn bar_form(&mut self, ui: &mut Ui) {
        let chosen = self.material.and_then(|i| self.materials.get(i));
        let chosen = chosen.map_or(tr!("Choose it").into(), |m| say(&m.name));
        let names = self.materials.iter().map(|m| say(&m.name));
        if let Some(i) = menu(ui, tr!("Material"), &chosen, self.material, names) {
            self.material = Some(i);
        }
        size(ui, tr!("Bar Ø"), &mut self.bar, "mm");
        size(ui, tr!("Out of the jaws"), &mut self.out, "mm");
        size(ui, tr!("Left to face"), &mut self.front, "mm");
        muted(
            ui,
            tr!(
                "Left to face is how far the bar's end stands in front of the zero. All lengths and \
             depths count from the zero."
            ),
        );
        ui.add_space(space::S);
        let on = self.on();
        let names = self.machines.iter().map(|m| m.name.as_str());
        let now = self.machines[on].name.as_str();
        if let Some(i) = menu(ui, tr!("Lathe"), now, Some(on), names) {
            self.machine = Some(i);
        }
        let on = self.tool_set();
        let names = self.libraries.iter().map(|l| l.name.as_str());
        let now = self.libraries[on].name.as_str();
        if let Some(i) = menu(ui, tr!("Tool set"), now, Some(on), names) {
            self.tools = Some(i);
            for s in &mut self.steps {
                s.tool = None;
            }
        }
        let l = &self.libraries[self.tool_set()];
        let there = l.tools.iter().filter(|t| self.in_machine(t)).count();
        if there > 0 && there < l.tools.len() {
            muted(
                ui,
                &tr!(
                    "{there} of its {} tools are in the machine's tool table. Only those are used.",
                    l.tools.len()
                ),
            );
        }
    }

    fn add(&mut self, ui: &mut Ui) {
        // so that all of them show at once on the usual panel
        ui.spacing_mut().item_spacing.y = space::S / 2.0;
        for kind in Kind::ALL {
            if entry(ui, kind.name(), kind.about(), false, false) {
                let last = self.steps.last().map(|s| s.kind);
                // parting off stays the last step
                let at = self.steps.len() - usize::from(last == Some(Kind::PartOff));
                self.steps.insert(at, Typed::new(kind));
                self.shown = Shown::Step(at);
            }
        }
    }

    fn step_form(&mut self, ui: &mut Ui, i: usize) {
        let library = self.library();
        let bar = number(&self.bar).unwrap_or(f64::INFINITY);
        let Some(s) = self.steps.get_mut(i) else {
            self.shown = Shown::Bar;
            return;
        };
        let used = s.last.clone();
        if matches!(s.kind, Kind::Chamfer | Kind::Groove | Kind::Thread) {
            ui.horizontal(|ui| {
                for (inside, label) in [(false, tr!("Outside")), (true, tr!("Inside"))] {
                    if choice_of(ui, label, s.inside == inside, 120.0) && s.inside != inside {
                        s.inside = inside;
                        s.tool = None;
                        s.thread = None;
                        s.last = None;
                    }
                }
            });
        }
        if s.kind == Kind::Thread {
            ui.horizontal(|ui| {
                for (left, label) in [(false, tr!("Right-hand")), (true, tr!("Left-hand"))] {
                    if choice_of(ui, label, s.left == left, 120.0) {
                        s.left = left;
                        if let Some(t) = &mut s.thread {
                            t.left_hand = left;
                        }
                    }
                }
            });
        }
        match s.kind {
            Kind::Centre => {
                muted(
                    ui,
                    tr!("A centre hole of ISO 6411. The tool decides its size and depth."),
                );
            }
            Kind::Face => {
                muted(ui, tr!("Cuts the bar's end down to the zero."));
            }
            Kind::Turn => {
                size(ui, tr!("To Ø"), &mut s.diameter, "mm");
                size(ui, tr!("Length"), &mut s.length, "mm");
            }
            Kind::Bore => {
                size(ui, tr!("To Ø"), &mut s.diameter, "mm");
                size(ui, tr!("Depth"), &mut s.length, "mm");
            }
            Kind::Drill => {
                size(ui, tr!("Depth to the tip"), &mut s.length, "mm");
            }
            Kind::Chamfer => {
                size(ui, tr!("Size"), &mut s.size, "mm × 45°");
                size(ui, tr!("Edge at"), &mut s.length, "mm");
            }
            Kind::Groove => {
                size(ui, tr!("Floor Ø"), &mut s.diameter, "mm");
                size(ui, tr!("Starts at"), &mut s.length, "mm");
                size(ui, tr!("Width"), &mut s.size, "mm");
                let taken = s.tool.as_ref().or(used.as_ref().map(|u| &u.tool));
                let tool = taken.and_then(|id| library.get(id));
                if s.inside && tool.is_some_and(|t| !make::hole_known(t)) {
                    muted(
                        ui,
                        tr!(
                            "How thick the tool's bar is, is not known here. Try whether it goes into \
                         the hole."
                        ),
                    );
                }
            }
            Kind::Thread => {
                let all = threads(&library, s.inside, s.left, bar);
                let names: Vec<String> = all.iter().map(MetricThread::designation).collect();
                let now = s
                    .thread
                    .map_or(tr!("Choose it").into(), |t| t.designation());
                let on = all.iter().position(|t| Some(*t) == s.thread);
                if let Some(n) = menu(
                    ui,
                    tr!("Thread"),
                    &now,
                    on,
                    names.iter().map(String::as_str),
                ) {
                    s.thread = Some(all[n]);
                }
                size(ui, tr!("Length"), &mut s.length, "mm");
                if s.left {
                    muted(
                        ui,
                        tr!(
                            "Cut from a groove behind the thread to the front, the spindle turning \
                         forward. Use a shim for left-hand threads under the insert."
                        ),
                    );
                }
            }
            Kind::PartOff => {
                size(ui, tr!("Part's length"), &mut s.length, "mm");
            }
        }
        ui.add_space(space::S);
        // which tools suit does not depend on the sizes, so an unfinished form has them too
        let probe = s.shape().unwrap_or(match s.kind {
            Kind::Turn | Kind::Face => Shape::Face,
            Kind::Bore => Shape::Bore {
                diameter: 1.0,
                depth: 1.0,
            },
            Kind::Chamfer => Shape::Chamfer {
                inside: s.inside,
                size: 1.0,
                at: 0.0,
            },
            Kind::Centre => Shape::Centre,
            Kind::Groove => Shape::Groove {
                inside: s.inside,
                diameter: 1.0,
                from: 1.0,
                width: 1.0,
            },
            Kind::Drill => Shape::Drill { depth: 1.0 },
            Kind::Thread => Shape::Thread {
                thread: s
                    .thread
                    .unwrap_or_else(|| MetricThread::new(10.0, 1.5, s.inside)),
                length: 1.0,
            },
            Kind::PartOff => Shape::PartOff { length: 1.0 },
        });
        let suiting: Vec<&Tool> = library
            .tools
            .iter()
            .filter(|t| make::suits(t, &probe))
            .collect();
        let taken = s
            .tool
            .clone()
            .or_else(|| used.as_ref().map(|u| u.tool.clone()));
        let on = suiting.iter().position(|t| Some(&t.id) == taken.as_ref());
        let named: Vec<String> = suiting
            .iter()
            .map(|t| format!("T{} {}", t.number, t.name))
            .collect();
        let now = on.map_or(tr!("Best for it"), |n| named[n].as_str());
        if let Some(n) = menu(ui, tr!("Tool"), now, on, named.iter().map(String::as_str)) {
            s.tool = Some(suiting[n].id.clone());
        }
        if let Some(u) = &used {
            let n = &u.suggested;
            let deep = if s.kind == Kind::Drill {
                tr!("Clears chips every")
            } else {
                tr!("Depth of cut")
            };
            own(ui, tr!("Speed"), &mut s.speed, n.speed, 0, "m/min");
            own(ui, tr!("Feed"), &mut s.feed, n.feed, 3, tr!("mm a turn"));
            own(ui, deep, &mut s.depth, n.depth, 2, "mm");
            own(
                ui,
                tr!("Last pass"),
                &mut s.finish,
                n.finish,
                3,
                tr!("mm a turn"),
            );
            if [&s.speed, &s.feed, &s.depth, &s.finish]
                .iter()
                .any(|v| v.own)
                && button(
                    ui,
                    tr!("Back to the suggested numbers"),
                    Role::Neutral,
                    0.0,
                    true,
                )
            {
                for v in [&mut s.speed, &mut s.feed, &mut s.depth, &mut s.finish] {
                    *v = Own::default();
                }
            }
        }
    }

    fn order(&mut self, ui: &mut Ui, i: usize) {
        let count = self.steps.len();
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 3.0 * space::S) / 3.0;
            if button(ui, tr!("Earlier"), Role::Neutral, w, i > 0) {
                self.steps.swap(i, i - 1);
                self.shown = Shown::Step(i - 1);
            }
            if button(ui, tr!("Later"), Role::Neutral, w, i + 1 < count) {
                self.steps.swap(i, i + 1);
                self.shown = Shown::Step(i + 1);
            }
            if button(ui, tr!("Remove"), Role::Neutral, w, true) {
                self.steps.remove(i);
                self.shown = match i.min(self.steps.len()) {
                    0 if self.steps.is_empty() => Shown::Bar,
                    0 => Shown::Step(0),
                    n => Shown::Step(n - 1),
                };
            }
        });
    }
}

/// The threads of ISO 261 that a tool of the set cuts and that fit on (or in) the bar.
fn threads(tools: &ToolLibrary, inside: bool, left: bool, bar: f64) -> Vec<MetricThread> {
    let fine = FINE.iter().flat_map(|(d, ps)| ps.iter().map(|p| (*d, *p)));
    let all = COARSE.iter().copied().chain(fine);
    let mut v: Vec<MetricThread> = all
        .map(|(d, p)| MetricThread {
            left_hand: left,
            ..MetricThread::new(d, p, inside)
        })
        .filter(|t| t.diameter <= bar)
        .filter(|t| {
            let shape = Shape::Thread {
                thread: *t,
                length: 1.0,
            };
            tools.tools.iter().any(|tool| make::suits(tool, &shape))
        })
        .collect();
    v.sort_by(|a, b| {
        let by_size = a.diameter.total_cmp(&b.diameter);
        by_size.then(b.pitch.total_cmp(&a.pitch))
    });
    v
}

/// The label in front of a field.
fn label(ui: &mut Ui, what: &str) -> egui::Response {
    ui.allocate_ui_with_layout(
        Vec2::new(LABEL, design::TOUCH_MIN),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(LABEL);
            muted(ui, what)
        },
    )
    .inner
}

/// A size with its label.
fn size(ui: &mut Ui, what: &str, value: &mut String, unit: &str) {
    ui.horizontal(|ui| {
        let l = label(ui, what);
        pad::field(ui, what, value, NUMBER, Keys::Number, Side::Left).labelled_by(l.id);
        muted(ui, unit);
    });
}

/// A number IntuiCAM suggests; none without a suggestion.
fn own(ui: &mut Ui, what: &str, v: &mut Own, suggested: Option<f64>, digits: usize, unit: &str) {
    let Some(n) = suggested else { return };
    if !v.own {
        v.text = format!("{n:.digits$}");
    }
    let before = v.text.clone();
    size(ui, what, &mut v.text, unit);
    v.own |= v.text != before;
}

/// A menu with its label in front; the number of the entry tapped.
fn menu<N: Into<egui::WidgetText>>(
    ui: &mut Ui,
    what: &str,
    chosen: &str,
    on: Option<usize>,
    names: impl Iterator<Item = N>,
) -> Option<usize> {
    let mut taken = None;
    ui.horizontal(|ui| {
        let l = label(ui, what);
        let room = Vec2::new(ui.available_width() - space::S, design::TOUCH_MIN);
        let row = egui::Layout::left_to_right(egui::Align::Center);
        // a box of its own: a long name is cut off there instead of widening the page
        ui.allocate_ui_with_layout(room, row, |ui| {
            egui::ComboBox::from_id_salt(("cycles", what))
                .selected_text(chosen)
                .width(room.x)
                .height(MENU)
                .truncate()
                .show_ui(ui, |ui| {
                    for (i, n) in names.enumerate() {
                        if ui.selectable_label(on == Some(i), n).clicked() {
                            taken = Some(i);
                        }
                    }
                })
                .response
                .labelled_by(l.id);
        });
    });
    taken
}

/// An entry of a list over the whole width: what it is and its data, marked when it is the
/// one shown or has a problem.
fn entry(ui: &mut Ui, what: &str, data: &str, on: bool, bad: bool) -> bool {
    let look = if on {
        design::selected(ui.ctx())
    } else {
        design::unselected(ui.ctx())
    };
    let size = Vec2::new(ui.available_width() - space::S, design::TOUCH_MIN);
    let mut b = egui::Button::new("").fill(look.fill).min_size(size);
    if bad {
        let mark = Role::Abnormal.swatch(ui.ctx()).fill;
        b = b.stroke(egui::Stroke::new(3.0, mark));
    }
    let r = ui.add(b);
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, what));
    let mid = r.rect.shrink(space::M);
    let p = ui.painter_at(r.rect);
    let name = p.text(
        mid.left_center(),
        Align2::LEFT_CENTER,
        what,
        text::body(),
        look.text,
    );
    let room = mid.right() - name.right() - space::S;
    let mut job = egui::text::LayoutJob::simple_singleline(data.into(), text::small(), look.text);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(0.0));
    let g = p.layout_job(job);
    let at = egui::pos2(mid.right() - g.size().x, mid.center().y - g.size().y / 2.0);
    p.galley(at, g, look.text);
    r.clicked()
}
