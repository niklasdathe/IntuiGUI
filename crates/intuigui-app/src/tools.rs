//! The tools page (roadmap phases 4.1 and 4.2, issue #96): the controller's tool table,
//! which tool is in place, touching a tool off and setting the zero point on the part.
//!
//! It sees only the protocol: [`Command::ToolInPlace`], [`Command::SetTool`],
//! [`Command::TouchOffTool`], [`Command::SelectWorkOffset`] and [`Command::TouchOffWork`].
//! [`Command::AddTool`], [`Command::RemoveTool`] and [`Command::RenameTool`] change which
//! tools the table holds (issue #101).
//! The page says what an offset will become before the operator sets it.
//!
//! The usual order on a lathe: the zero point's X stays on the spindle axis, so a measured
//! diameter gives the tool its X offset; Z zero is the part's finished front face (ISO 841
//! axes; IntuiCAM's programs start from it).

use egui::{Button, Frame, RichText, ScrollArea, Sense, Ui, Vec2};
use intuigui_protocol::{
    Axis, Command, HIGHEST_TOOL, MachineStatus, ToolEntry, ToolValues, WORK_OFFSETS,
};
use intuigui_words::tr;

use crate::design::{self, Role, space, text};
use crate::layout;
use crate::pad::{self, Clear, Keys, Side};

/// Offsets that differ by less than this are the same (the tool table holds 1 nm steps in
/// millimetres, LinuxCNC's status six decimals).
pub(crate) const SAME: f64 = 1e-4;

/// Height of a tool in the list, logical points.
const ROW: f32 = 60.0;

/// Which way a tool tip points, as `(z, x)` with ISO 841 signs, for the orientations 1 to
/// 8 of a lathe tool table; `None` for 9 (the nose centre) and 0 (drills).
///
/// Reference: LinuxCNC documentation, "Lathe User Information", figure "Lathe Tool
/// Orientations": 2 is a tool right of and outside its corner, so its tip points towards
/// the chuck (Z−) and the axis (X−).
pub fn tip(orientation: u8) -> Option<(i8, i8)> {
    Some(match orientation {
        1 => (1, -1),
        2 => (-1, -1),
        3 => (-1, 1),
        4 => (1, 1),
        5 => (1, 0),
        6 => (0, -1),
        7 => (-1, 0),
        8 => (0, 1),
        _ => return None,
    })
}

/// The orientations as they lie around the nose, X+ up and Z+ to the right.
const TIP_GRID: [[u8; 3]; 3] = [[3, 8, 4], [7, 9, 5], [2, 6, 1]];

/// The tip direction in words.
pub fn tip_words(orientation: u8) -> String {
    let Some((z, x)) = tip(orientation) else {
        return match orientation {
            9 => tr!("Set to the centre of the nose").into(),
            _ => tr!("On the axis (drills)").into(),
        };
    };
    let along = match z {
        -1 => Some(tr!("the chuck")),
        1 => Some(tr!("the tailstock")),
        _ => None,
    };
    let across = match x {
        -1 => Some(tr!("the axis")),
        1 => Some(tr!("the outside")),
        _ => None,
    };
    let to: Vec<&str> = along.into_iter().chain(across).collect();
    tr!("Cuts towards {}", to.join(tr!(" and ")))
}

/// A typed number; a decimal comma counts as a point.
pub(crate) fn number(typed: &str) -> Option<f64> {
    typed
        .trim()
        .replace(',', ".")
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
}

/// A tool's own offset, followed by its wear with its sign, if it has any.
fn own_and_wear(own: f64, wear: f64) -> String {
    match show(wear).as_str() {
        "0.000" => show(own),
        w if w.starts_with('-') => format!("{} {w}", show(own)),
        w => format!("{} +{w}", show(own)),
    }
}

pub(crate) fn show(v: f64) -> String {
    // no "-0.000"
    let r = (v * 1000.0).round() / 1000.0 + 0.0;
    format!("{r:.3}")
}

pub(crate) fn value(values: &[(Axis, f64)], axis: Axis) -> f64 {
    values
        .iter()
        .find(|(a, _)| *a == axis)
        .map_or(0.0, |(_, v)| *v)
}

fn offset(tool: &ToolEntry, axis: Axis) -> f64 {
    match axis {
        Axis::X => tool.x_offset,
        _ => tool.z_offset,
    }
}

/// The tool offset that makes the present position read `position` (`X` as a radius).
pub fn new_tool_offset(s: &MachineStatus, axis: Axis, position: f64) -> f64 {
    value(&s.machine_position, axis) - value(&s.work_offset, axis) - position
}

/// The work offset that makes the present position read `position` with `tool` in place.
pub fn new_work_offset(
    s: &MachineStatus,
    tool: Option<&ToolEntry>,
    axis: Axis,
    position: f64,
) -> f64 {
    value(&s.machine_position, axis) - tool.map_or(0.0, |t| offset(t, axis)) - position
}

/// Whether the position is shown with the offsets `tool` has in the table.
pub fn offsets_in_use(s: &MachineStatus, tool: &ToolEntry) -> bool {
    [Axis::X, Axis::Z].into_iter().all(|a| {
        let used =
            value(&s.machine_position, a) - value(&s.work_offset, a) - value(&s.work_position, a);
        (used - offset(tool, a)).abs() < SAME
    })
}

/// The values of a tool while they are changed, as typed.
#[derive(Debug, Clone, PartialEq)]
struct Draft {
    /// The table's values the draft started from.
    from: ToolEntry,
    name: String,
    x: String,
    z: String,
    x_wear: String,
    z_wear: String,
    radius: String,
    orientation: u8,
}

impl Draft {
    fn new(from: &ToolEntry) -> Draft {
        Draft {
            name: from.comment.clone(),
            x: show(from.own_offset(Axis::X)),
            z: show(from.own_offset(Axis::Z)),
            x_wear: show(from.x_wear),
            z_wear: show(from.z_wear),
            radius: show(from.nose_radius),
            orientation: from.orientation.unwrap_or(0),
            from: from.clone(),
        }
    }

    /// Takes the table's new values where the operator changed nothing.
    fn follow(&mut self, now: &ToolEntry) {
        if *now == self.from {
            return;
        }
        let old = Draft::new(&self.from);
        let new = Draft::new(now);
        if self.name == old.name {
            self.name = new.name;
        }
        if self.x == old.x {
            self.x = new.x;
        }
        if self.z == old.z {
            self.z = new.z;
        }
        if self.x_wear == old.x_wear {
            self.x_wear = new.x_wear;
        }
        if self.z_wear == old.z_wear {
            self.z_wear = new.z_wear;
        }
        if self.radius == old.radius {
            self.radius = new.radius;
        }
        if self.orientation == old.orientation {
            self.orientation = new.orientation;
        }
        self.from = now.clone();
    }

    fn renamed(&self) -> bool {
        self.name.trim() != self.from.comment
    }

    fn values_changed(&self) -> bool {
        let old = Draft::new(&self.from);
        Draft {
            name: old.name.clone(),
            ..self.clone()
        } != old
    }

    /// The values to write, or what is wrong. A value not touched keeps all its decimals.
    fn values(&self) -> Result<ToolValues, &'static str> {
        let read = |typed: &str, from: f64, what: &'static str| {
            if typed == show(from) {
                Ok(from)
            } else {
                number(typed).ok_or(what)
            }
        };
        let nose_radius = read(
            &self.radius,
            self.from.nose_radius,
            tr!("The nose radius is not a number."),
        )?;
        if nose_radius < 0.0 {
            return Err(tr!("The nose radius cannot be negative."));
        }
        let own = |axis| self.from.own_offset(axis);
        let x = read(&self.x, own(Axis::X), tr!("The X offset is not a number."))?;
        let z = read(&self.z, own(Axis::Z), tr!("The Z offset is not a number."))?;
        let x_wear = read(
            &self.x_wear,
            self.from.x_wear,
            tr!("The X wear is not a number."),
        )?;
        let z_wear = read(
            &self.z_wear,
            self.from.z_wear,
            tr!("The Z wear is not a number."),
        )?;
        let typed = (x_wear, z_wear) != (self.from.x_wear, self.from.z_wear);
        if typed && crate::set_tools::too_worn(x_wear, z_wear) {
            return Err(tr!("That is too much for wear. Touch the tool off again."));
        }
        Ok(ToolValues {
            number: self.from.number,
            x_offset: x + x_wear,
            z_offset: z + z_wear,
            x_wear,
            z_wear,
            nose_radius,
            orientation: self.orientation,
        })
    }
}

/// What the middle column shows of the picked tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Task {
    TouchOff,
    Values,
    SetAll,
}

/// A tool that is being added, as typed.
#[derive(Debug, Clone, PartialEq)]
struct NewTool {
    number: String,
    name: String,
}

impl NewTool {
    /// The first number after the highest one in the table.
    fn after(table: &[ToolEntry]) -> NewTool {
        let highest = table.iter().map(|t| t.number).max().unwrap_or(0);
        NewTool {
            number: (highest + 1).min(HIGHEST_TOOL).to_string(),
            name: String::new(),
        }
    }

    /// The number to add, or what is wrong with it.
    fn number(&self, table: &[ToolEntry]) -> Result<u32, String> {
        let n = self.number.trim().parse().ok();
        let Some(n) = n.filter(|n| (1..=HIGHEST_TOOL).contains(n)) else {
            return Err(tr!("The number has to be from 1 to {HIGHEST_TOOL}."));
        };
        match table.iter().any(|t| t.number == n) {
            true => Err(tr!("T{n} is already in the table.")),
            false => Ok(n),
        }
    }
}

/// Commands to send, with what to call them when one is refused.
pub(crate) type Out = Vec<(String, Vec<Command>)>;

/// The tools page's own state.
pub struct ToolsPage {
    table: Option<Result<Vec<ToolEntry>, String>>,
    /// Picked tool; the one in place until the operator picks another.
    picked: Option<u32>,
    task: Task,
    draft: Option<Draft>,
    adding: Option<NewTool>,
    /// A tool just added, until the list shows it.
    added: Option<u32>,
    /// The tool the operator is asked about before it goes.
    removing: Option<u32>,
    diameter: String,
    face: String,
    front: String,
    set_all: crate::set_tools::SetTools,
    correction: crate::set_tools::Correction,
    /// Folder of the programs and scans.
    dir: Option<std::path::PathBuf>,
}

impl Default for ToolsPage {
    fn default() -> Self {
        ToolsPage {
            table: None,
            picked: None,
            task: Task::TouchOff,
            draft: None,
            adding: None,
            added: None,
            removing: None,
            diameter: String::new(),
            face: "0".into(),
            front: "0".into(),
            set_all: crate::set_tools::SetTools::new(),
            correction: crate::set_tools::Correction::default(),
            dir: None,
        }
    }
}

impl ToolsPage {
    /// Where the programs and scans lie.
    pub fn set_dir(&mut self, dir: std::path::PathBuf) {
        self.set_all.set_dir(dir.clone());
        self.dir = Some(dir);
    }

    /// Takes the controller's tool table, read by the machine page.
    pub fn set_tool_table(&mut self, table: Result<Vec<ToolEntry>, String>) {
        self.table = Some(table);
    }

    /// Draw the page. `why_not` says why nothing can be set now; `mode` holds the commands
    /// that put the controller in the mode the set-up commands need.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        s: &MachineStatus,
        why_not: Option<&str>,
        mode: Vec<Command>,
        out: &mut Out,
    ) {
        let table = match &self.table {
            None => {
                ui.label(tr!("Reading the tool table."));
                return;
            }
            Some(Err(e)) => {
                design::marked(ui, Role::Abnormal, space::M, |ui, ink| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(tr!("The tool table cannot be read: {e}")).color(ink));
                });
                return;
            }
            Some(Ok(t)) => t.clone(),
        };
        let in_place = s.tool.and_then(|n| table.iter().find(|t| t.number == n));
        let picked = self
            .picked
            .and_then(|n| table.iter().find(|t| t.number == n))
            .or(in_place)
            .or(table.first());

        let mut set: Vec<(String, Command)> = Vec::new();
        let area = ui.available_rect_before_wrap();
        // upright: the list over the zero point, beside the picked tool; the test cuts of
        // "Set all" need the whole width
        let upright = layout::upright(ui.ctx());
        let (list_at, work_at, zero_at) = if !upright {
            let [l, r] = layout::columns(area, [0.36, 0.64]);
            (l, r, None)
        } else if self.task == Task::SetAll {
            let (l, r) = area.split_top_bottom_at_fraction(0.28);
            (l, r.with_min_y(l.bottom() + space::M), None)
        } else {
            let [side, r] = layout::columns(area, [0.44, 0.56]);
            let (l, z) = side.split_top_bottom_at_fraction(0.5);
            (l, r, Some(z.with_min_y(l.bottom() + space::M)))
        };

        let mut list = layout::part(ui, "tools list", list_at);
        ScrollArea::vertical()
            .id_salt("tool list")
            .auto_shrink([false, false])
            .show(&mut list, |ui| {
                ui.spacing_mut().item_spacing.y = space::S;
                let bar = ui.spacing().scroll.allocated_width().max(space::S);
                ui.set_width(ui.available_width() - bar);
                if table.is_empty() {
                    ui.label(tr!("The tool table is empty."));
                }
                self.add_tool(ui, &table, why_not.is_none(), &mut set);
                for t in &table {
                    let is_picked = picked.is_some_and(|p| p.number == t.number);
                    let row = tool_row(ui, t, is_picked, s.tool == Some(t.number));
                    if self.added == Some(t.number) {
                        row.scroll_to_me(None);
                        self.added = None;
                    }
                    if row.clicked() {
                        self.picked = Some(t.number);
                        self.draft = None;
                        self.removing = None;
                        self.diameter.clear();
                        self.correction.clear();
                    }
                }
            });

        if let Some(at) = zero_at {
            ScrollArea::vertical()
                .id_salt("zero point")
                .auto_shrink([false, false])
                .show(&mut layout::part(ui, "tools zero", at), |ui| {
                    let bar = ui.spacing().scroll.allocated_width().max(space::S);
                    ui.set_width(ui.available_width() - bar);
                    ui.spacing_mut().item_spacing.x = space::S;
                    position(ui, s);
                    ui.add_space(space::S);
                    self.zero_point(ui, s, in_place, why_not.is_none(), &mut set);
                });
        }

        let mut rest = layout::part(ui, "tools work", work_at);
        ScrollArea::vertical()
            .id_salt("tool work")
            .auto_shrink([false, false])
            .show(&mut rest, |ui| {
                let bar = ui.spacing().scroll.allocated_width().max(space::S);
                ui.set_width(ui.available_width() - bar);
                let wide = ui.available_width();
                if crate::lock::gate(ui, wide) {
                    ui.add_space(space::S);
                }
                if let Some(why) = why_not {
                    design::marked(ui, Role::Abnormal, space::S, |ui, ink| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(tr!("Nothing can be set now. {why}")).color(ink));
                    });
                    ui.add_space(space::S);
                }
                let can = why_not.is_none();
                if self.task == Task::SetAll {
                    ui.spacing_mut().item_spacing.x = space::S;
                    self.task_choice(ui);
                    self.set_all.ui(ui, s, &table, why_not, out);
                    return;
                }
                if upright {
                    if let Some(t) = picked {
                        ui.spacing_mut().item_spacing.x = space::S;
                        self.tool_column(ui, s, t, can, &mut set);
                    }
                    return;
                }
                ui.spacing_mut().item_spacing.x = space::M;
                ui.columns(2, |cols| {
                    // not justified, as egui's columns are
                    let start = egui::Layout::top_down(egui::Align::Min);
                    if let Some(t) = picked {
                        cols[0].with_layout(start, |ui| {
                            ui.spacing_mut().item_spacing.x = space::S;
                            self.tool_column(ui, s, t, can, &mut set);
                        });
                    }
                    cols[1].with_layout(start, |ui| {
                        ui.spacing_mut().item_spacing.x = space::S;
                        position(ui, s);
                        ui.add_space(space::S);
                        self.zero_point(ui, s, in_place, can, &mut set);
                    });
                });
            });
        ui.allocate_rect(area, Sense::hover());

        for (label, command) in set {
            let mut commands = mode.clone();
            commands.push(command);
            out.push((label, commands));
        }
    }

    /// The button to add a tool, or the new tool's number and name.
    fn add_tool(
        &mut self,
        ui: &mut Ui,
        table: &[ToolEntry],
        can: bool,
        set: &mut Vec<(String, Command)>,
    ) {
        let Some(new) = &mut self.adding else {
            if button(ui, tr!("Add a tool"), false, can).clicked() {
                self.adding = Some(NewTool::after(table));
            }
            return;
        };
        let mut close = false;
        card(ui, tr!("New tool"), |ui| {
            tool_number(ui, &mut new.number, can);
            words(ui, tr!("New name"), &mut new.name, can, Side::Right);
            let number = new.number(table);
            if let Err(why) = &number {
                note(ui, why);
            }
            let label = match &number {
                Ok(n) => tr!("Add T{n}"),
                Err(_) => tr!("Add").into(),
            };
            if button(ui, &label, true, can && number.is_ok()).clicked()
                && let Ok(number) = number
            {
                let name = new.name.trim().to_string();
                set.push((tr!("T{number} added"), Command::AddTool { number, name }));
                // its nose radius and tip direction come next
                self.picked = Some(number);
                self.added = Some(number);
                self.task = Task::Values;
                close = true;
            }
            close |= button(ui, tr!("Cancel"), false, true).clicked();
        });
        if close {
            self.adding = None;
        }
    }

    /// The picked tool: put it in place, touch it off, change its values.
    fn tool_column(
        &mut self,
        ui: &mut Ui,
        s: &MachineStatus,
        t: &ToolEntry,
        can: bool,
        set: &mut Vec<(String, Command)>,
    ) {
        let n = t.number;
        let in_place = s.tool == Some(n);
        card(ui, &tr!("Tool {n}"), |ui| {
            ui.label(if t.comment.is_empty() {
                tr!("No name")
            } else {
                t.comment.as_str()
            });
            if !in_place {
                if button(ui, &tr!("T{n} is in the toolpost"), true, can).clicked() {
                    set.push((tr!("T{n} in place"), Command::ToolInPlace(n)));
                }
            } else if offsets_in_use(s, t) {
                ui.label(
                    RichText::new(tr!("In the toolpost, its offsets are in use"))
                        .font(text::small())
                        .color(design::palette(ui.ctx()).ink_muted),
                );
            } else {
                note(
                    ui,
                    tr!("The position is shown without this tool's offsets."),
                );
                if button(ui, &tr!("Use the offsets of T{n}"), true, can).clicked() {
                    set.push((tr!("Offsets of T{n}"), Command::ToolInPlace(n)));
                }
            }
        });
        ui.add_space(space::S);
        self.task_choice(ui);
        match self.task {
            Task::TouchOff => self.touch_off(ui, s, t, can && in_place, set),
            Task::Values => {
                self.values(ui, t, can, set);
                ui.add_space(space::S);
                self.remove_tool(ui, t, can, in_place, set);
            }
            Task::SetAll => {}
        }
        if self.task == Task::TouchOff {
            ui.add_space(space::S);
            if let Some(v) = self.correction.ui(ui, t, self.dir.as_ref(), can) {
                set.push((tr!("Wear of T{n}"), Command::SetTool(v)));
            }
        }
    }

    fn task_choice(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 2.0 * space::S) / 3.0;
            for (task, label) in [
                (Task::TouchOff, tr!("Touch off")),
                (Task::Values, tr!("Values")),
                (Task::SetAll, tr!("Set all")),
            ] {
                if choice(ui, label, self.task == task, w).clicked() {
                    self.task = task;
                }
            }
        });
        ui.add_space(space::S);
    }

    fn touch_off(
        &mut self,
        ui: &mut Ui,
        s: &MachineStatus,
        t: &ToolEntry,
        can: bool,
        set: &mut Vec<(String, Command)>,
    ) {
        let n = t.number;
        if s.tool != Some(n) {
            card(ui, tr!("Touch off"), |ui| {
                ui.label(tr!(
                    "Put T{n} in the toolpost and press the button above first."
                ));
            });
            return;
        }
        card(
            ui,
            tr!("X: turn a diameter, move away along Z, measure it"),
            |ui| {
                let radius = number(&self.diameter)
                    .filter(|d| *d >= 0.0)
                    .map(|d| d / 2.0);
                let pressed = field_and_set(
                    ui,
                    tr!("Measured Ø"),
                    &mut self.diameter,
                    tr!("Set X"),
                    can,
                    radius,
                );
                preview(
                    ui,
                    Axis::X,
                    t.own_offset(Axis::X),
                    radius.map(|r| new_tool_offset(s, Axis::X, r)),
                );
                wear_goes(ui, tr!("X wear"), t.x_wear, radius.is_some());
                if let Some(position) = pressed {
                    let axis = Axis::X;
                    set.push((tr!("X of T{n}"), Command::TouchOffTool { axis, position }));
                    // the next cut has another diameter
                    self.diameter.clear();
                }
            },
        );
        ui.add_space(space::S);
        card(ui, tr!("Z: touch a face whose Z you know"), |ui| {
            let z = number(&self.face);
            let pressed = field_and_set(
                ui,
                tr!("Z of the face"),
                &mut self.face,
                tr!("Set Z"),
                can,
                z,
            );
            preview(
                ui,
                Axis::Z,
                t.own_offset(Axis::Z),
                z.map(|z| new_tool_offset(s, Axis::Z, z)),
            );
            wear_goes(ui, tr!("Z wear"), t.z_wear, z.is_some());
            if let Some(position) = pressed {
                let axis = Axis::Z;
                set.push((tr!("Z of T{n}"), Command::TouchOffTool { axis, position }));
            }
        });
    }

    /// Take the tool out of the table, after a second press.
    fn remove_tool(
        &mut self,
        ui: &mut Ui,
        t: &ToolEntry,
        can: bool,
        in_place: bool,
        set: &mut Vec<(String, Command)>,
    ) {
        let n = t.number;
        if in_place {
            return;
        }
        if self.removing != Some(n) {
            if button(ui, &tr!("Remove T{n} from the table"), false, can).clicked() {
                self.removing = Some(n);
            }
            return;
        }
        card(ui, &tr!("Remove T{n}?"), |ui| {
            ui.label(tr!(
                "Its offsets are lost. Programs that call it will not run."
            ));
            if button(ui, &tr!("Remove T{n}"), false, can).clicked() {
                set.push((tr!("T{n} removed"), Command::RemoveTool(n)));
                self.removing = None;
            }
            if button(ui, &tr!("Keep T{n}"), true, true).clicked() {
                self.removing = None;
            }
        });
    }

    /// Name, nose radius, tip direction and offsets by hand.
    fn values(&mut self, ui: &mut Ui, t: &ToolEntry, can: bool, set: &mut Vec<(String, Command)>) {
        let draft = self.draft.get_or_insert_with(|| Draft::new(t));
        if draft.from.number != t.number {
            *draft = Draft::new(t);
        }
        draft.follow(t);
        card(ui, tr!("Values in the tool table"), |ui| {
            words(ui, tr!("Name"), &mut draft.name, can, Side::Under);
            field(ui, tr!("Nose radius"), &mut draft.radius, can);
            field(ui, tr!("X offset"), &mut draft.x, can);
            field(ui, tr!("X wear"), &mut draft.x_wear, can);
            field(ui, tr!("Z offset"), &mut draft.z, can);
            field(ui, tr!("Z wear"), &mut draft.z_wear, can);
            ui.horizontal(|ui| {
                egui::Grid::new("tip")
                    .spacing(Vec2::splat(4.0))
                    .show(ui, |ui| {
                        for row in TIP_GRID {
                            for o in row {
                                if tip_button(ui, o, draft.orientation == o, can).clicked() {
                                    draft.orientation = o;
                                }
                            }
                            ui.end_row();
                        }
                    });
                ui.vertical(|ui| {
                    ui.label(RichText::new(tip_words(draft.orientation)).font(text::small()));
                    ui.label(
                        RichText::new(tr!("Orientation {}", draft.orientation))
                            .font(text::small())
                            .color(design::palette(ui.ctx()).ink_muted),
                    );
                });
            });
            let values = draft.values();
            if let Err(why) = values {
                note(ui, why);
            }
            let (renamed, changed) = (draft.renamed(), draft.values_changed());
            let ready = can && (renamed || changed) && values.is_ok();
            if button(ui, tr!("Save values"), false, ready).clicked()
                && let Ok(v) = values
            {
                let number = v.number;
                if renamed {
                    let name = draft.name.trim().to_string();
                    set.push((
                        tr!("Name of T{number}"),
                        Command::RenameTool { number, name },
                    ));
                }
                if changed {
                    set.push((tr!("Values of T{number}"), Command::SetTool(v)));
                }
            }
        });
    }

    /// The active zero point and setting it on the part's front face.
    fn zero_point(
        &mut self,
        ui: &mut Ui,
        s: &MachineStatus,
        in_place: Option<&ToolEntry>,
        can: bool,
        set: &mut Vec<(String, Command)>,
    ) {
        let active = s.work_offset_number();
        card(ui, tr!("Zero point of the part"), |ui| {
            // G59.1 to G59.3 only show when one of them is active
            let shown = active.map_or(6, |n| usize::from(n).max(6));
            for (r, row) in WORK_OFFSETS[..shown].chunks(3).enumerate() {
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 2.0 * space::S) / 3.0;
                    for (i, word) in row.iter().enumerate() {
                        let n = (3 * r + i + 1) as u8;
                        let r = ui.add_enabled_ui(can, |ui| choice(ui, word, active == Some(n), w));
                        if r.inner.clicked() && active != Some(n) {
                            set.push((tr!("Zero point {word}"), Command::SelectWorkOffset(n)));
                        }
                    }
                });
            }
            if in_place.is_none() {
                note(ui, tr!("Say which tool is in the toolpost first."));
            }
            let can = can && in_place.is_some();
            field(ui, tr!("Z of the front face"), &mut self.front, can);
            let z = number(&self.front);
            let now = value(&s.work_offset, Axis::Z);
            let new = |p| new_work_offset(s, in_place, Axis::Z, p);
            preview(ui, Axis::Z, now, z.filter(|_| in_place.is_some()).map(new));
            if button(
                ui,
                tr!("Set the zero point here"),
                false,
                can && z.is_some(),
            )
            .clicked()
                && let Some(position) = z
            {
                set.push((
                    tr!("Zero point").into(),
                    Command::TouchOffWork {
                        axis: Axis::Z,
                        position,
                    },
                ));
            }
            // A zero point off the axis makes every diameter wrong; programs expect X zero
            // on the spindle axis (ISO 841, IntuiCAM's posts).
            let x = value(&s.work_offset, Axis::X);
            if x.abs() >= SAME {
                note(ui, &tr!("X zero is {} mm off the spindle axis.", show(x)));
                if button(ui, tr!("Put X zero on the axis"), false, can).clicked() {
                    set.push((
                        tr!("Zero point X").into(),
                        Command::TouchOffWork {
                            axis: Axis::X,
                            position: new_work_offset(s, in_place, Axis::X, 0.0),
                        },
                    ));
                }
            }
        });
    }
}

/// Where the tool is, small: what a touch-off starts from.
fn position(ui: &mut Ui, s: &MachineStatus) {
    let top = ui.cursor().min;
    card(ui, tr!("Tool position (work, mm)"), |ui| {
        ui.horizontal(|ui| {
            for (name, v) in [
                ("X Ø", 2.0 * value(&s.work_position, Axis::X)),
                ("Z", value(&s.work_position, Axis::Z)),
            ] {
                ui.label(RichText::new(name).color(design::palette(ui.ctx()).ink_muted));
                ui.label(RichText::new(show(v)).font(text::title()));
                ui.add_space(space::S);
            }
        });
    });
    let shown = egui::Rect::from_min_max(top, egui::pos2(ui.max_rect().right(), ui.cursor().top()));
    pad::keep_clear(ui.ctx(), shown, Clear::Shows);
}

/// What an offset is and what it will become.
pub(crate) fn preview(ui: &mut Ui, axis: Axis, now: f64, new: Option<f64>) {
    preview_of(ui, &tr!("{} offset", axis.letter()), now, new);
}

/// Says that a touch-off sets the wear back to 0, where there is any.
fn wear_goes(ui: &mut Ui, name: &str, wear: f64, measured: bool) {
    if wear != 0.0 {
        preview_of(ui, name, wear, measured.then_some(0.0));
    }
}

pub(crate) fn preview_of(ui: &mut Ui, name: &str, now: f64, new: Option<f64>) {
    let line = match new {
        Some(v) => tr!("{name}: {} now, will be {}", show(now), show(v)),
        None => tr!("{name}: {} now", show(now)),
    };
    ui.label(
        RichText::new(line)
            .font(text::small())
            .color(design::palette(ui.ctx()).ink_muted),
    );
}

pub(crate) fn field(ui: &mut Ui, label: &str, typed: &mut String, enabled: bool) {
    labelled_row(ui, label, 120.0 + UNIT, |ui, l| {
        ui.label(RichText::new("mm").color(design::palette(ui.ctx()).ink_muted));
        typed_number(ui, label, typed, enabled, 120.0).labelled_by(l);
    });
}

/// Room for "mm" and the gaps beside a number.
const UNIT: f32 = 48.0;

/// A label and, at the right edge, what `add` draws from right to left in `width`. Where both
/// do not fit beside each other, the label stands on a line of its own.
fn labelled_row(ui: &mut Ui, label: &str, width: f32, add: impl FnOnce(&mut Ui, egui::Id)) {
    let words =
        ui.painter()
            .layout_no_wrap(label.to_string(), text::body(), egui::Color32::PLACEHOLDER);
    let right = egui::Layout::right_to_left(egui::Align::Center);
    if words.size().x + space::S + width <= ui.available_width() {
        ui.horizontal(|ui| {
            let l = ui.label(label).id;
            ui.with_layout(right, |ui| add(ui, l));
        });
    } else {
        let l = ui.label(label).id;
        let row = egui::vec2(ui.available_width(), design::TOUCH_MIN);
        ui.allocate_ui_with_layout(row, right, |ui| add(ui, l));
    }
}

/// The number of a new tool. Its pad opens beside the list, clear of the button to add it.
fn tool_number(ui: &mut Ui, typed: &mut String, enabled: bool) {
    ui.horizontal(|ui| {
        let l = ui.label(tr!("Number"));
        let width = ui.available_width();
        ui.add_enabled_ui(enabled, |ui| {
            pad::field(ui, tr!("Number"), typed, width, Keys::Number, Side::Right).labelled_by(l.id)
        });
    });
}

/// A field for words, as wide as its place.
fn words(ui: &mut Ui, label: &str, typed: &mut String, enabled: bool, side: Side) {
    ui.horizontal(|ui| {
        let l = ui.label(label);
        let width = ui.available_width();
        ui.add_enabled_ui(enabled, |ui| {
            pad::field(ui, label, typed, width, Keys::Words, side).labelled_by(l.id)
        });
    });
}

/// A field in millimetres with its button beside it; gives `position` when pressed.
fn field_and_set(
    ui: &mut Ui,
    label: &str,
    typed: &mut String,
    button: &str,
    enabled: bool,
    position: Option<f64>,
) -> Option<f64> {
    let mut pressed = false;
    labelled_row(ui, label, 90.0 + UNIT + 88.0, |ui, l| {
        let s = Role::Neutral.swatch(ui.ctx());
        let b = Button::new(RichText::new(button).font(text::body()).color(s.text))
            .fill(s.fill)
            .min_size(egui::vec2(80.0, design::TOUCH_MIN));
        pressed = ui.add_enabled(enabled && position.is_some(), b).clicked();
        ui.label(RichText::new("mm").color(design::palette(ui.ctx()).ink_muted));
        typed_number(ui, label, typed, enabled, 90.0).labelled_by(l);
    });
    position.filter(|_| pressed)
}

/// A number field. Its pad opens over the list of tools, clear of the position.
fn typed_number(
    ui: &mut Ui,
    label: &str,
    typed: &mut String,
    enabled: bool,
    width: f32,
) -> egui::Response {
    // a diameter and a radius are never negative, a place along an axis may be
    let keys = if label.ends_with('Ø') || label.ends_with("radius") {
        Keys::Number
    } else {
        Keys::Signed
    };
    ui.add_enabled_ui(enabled, |ui| {
        pad::field(ui, label, typed, width, keys, Side::Left)
    })
    .inner
}

pub(crate) fn note(ui: &mut Ui, words: &str) {
    design::marked(ui, Role::Abnormal, space::S, |ui, ink| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(words).font(text::small()).color(ink));
    });
}

pub(crate) fn button(ui: &mut Ui, label: &str, next_step: bool, enabled: bool) -> egui::Response {
    let role = if next_step {
        Role::Mandatory
    } else {
        Role::Neutral
    };
    let (s, stroke) = design::button_look(ui.ctx(), role);
    let b = Button::new(RichText::new(label).font(text::body()).color(s.text))
        .fill(s.fill)
        .stroke(stroke)
        .min_size(egui::vec2(ui.available_width(), design::TOUCH_MIN));
    ui.add_enabled(enabled, b)
}

pub(crate) fn choice(ui: &mut Ui, label: &str, picked: bool, width: f32) -> egui::Response {
    let s = if picked {
        design::selected(ui.ctx())
    } else {
        design::unselected(ui.ctx())
    };
    ui.add(
        Button::new(RichText::new(label).color(s.text))
            .fill(s.fill)
            .min_size(egui::vec2(width, design::TOUCH_MIN)),
    )
}

pub(crate) fn card(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(design::palette(ui.ctx()).surface)
        .stroke(egui::Stroke::new(1.0, design::palette(ui.ctx()).line))
        .inner_margin(space::M)
        .corner_radius(6.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = space::S;
            ui.label(
                RichText::new(title)
                    .font(text::small())
                    .color(design::palette(ui.ctx()).ink_muted),
            );
            body(ui);
        });
}

/// One tool of the list: number, name, values and the direction its tip points.
fn tool_row(ui: &mut Ui, t: &ToolEntry, picked: bool, in_place: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), Sense::click());
    r.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            picked,
            format!("T{} {}", t.number, t.comment),
        )
    });
    let p = design::palette(ui.ctx());
    let s = if picked {
        design::selected(ui.ctx())
    } else {
        design::unselected(ui.ctx())
    };
    let quiet = if picked { s.text } else { p.ink_muted };
    let painter = ui.painter_at(rect);
    painter.rect(
        rect,
        4.0,
        s.fill,
        egui::Stroke::new(1.0, p.line),
        egui::StrokeKind::Inside,
    );
    let line = |words: String, font: egui::FontId, color: egui::Color32, width: f32| {
        let mut job = egui::text::LayoutJob::simple_singleline(words, font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        painter.layout_job(job)
    };
    let icon = egui::Rect::from_center_size(
        egui::pos2(rect.right() - space::S - 16.0, rect.center().y),
        Vec2::splat(32.0),
    );
    draw_tip(&painter, icon, t.orientation.unwrap_or(0), quiet);
    let left = rect.left() + design::STRIPE + space::S;
    let number = line(format!("T{}", t.number), text::body(), s.text, 44.0);
    painter.galley(
        egui::pos2(left, rect.center().y - number.size().y / 2.0),
        number,
        s.text,
    );
    let x = left + 44.0;
    let width = icon.left() - space::S - x;
    let name = line(t.comment.clone(), text::small(), s.text, width);
    let values = format!(
        "{}r {}  X {}  Z {}",
        if in_place { tr!("In place  ") } else { "" },
        show(t.nose_radius),
        own_and_wear(t.own_offset(Axis::X), t.x_wear),
        own_and_wear(t.own_offset(Axis::Z), t.z_wear)
    );
    let values = line(values, text::small(), quiet, width);
    let top = rect.center().y - (name.size().y + values.size().y) / 2.0;
    let second = top + name.size().y;
    painter.galley(egui::pos2(x, top), name, s.text);
    painter.galley(egui::pos2(x, second), values, quiet);
    if in_place {
        // the tool in use, told by the same stripe as the machine's state (IEC 60073
        // green, normal) and by the words
        let stripe = egui::Rect::from_min_max(
            rect.min,
            egui::pos2(rect.left() + design::STRIPE, rect.bottom()),
        );
        painter.rect_filled(stripe, 2.0, Role::Normal.swatch(ui.ctx()).fill);
    }
    r
}

fn tip_button(ui: &mut Ui, orientation: u8, picked: bool, enabled: bool) -> egui::Response {
    let s = if picked {
        design::selected(ui.ctx())
    } else {
        design::unselected(ui.ctx())
    };
    let b = Button::new("")
        .fill(s.fill)
        .min_size(Vec2::splat(design::TOUCH_MIN));
    let r = ui.add_enabled(enabled, b);
    r.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, enabled, picked, tip_words(orientation))
    });
    draw_tip(
        ui.painter(),
        egui::Rect::from_center_size(r.rect.center(), Vec2::splat(32.0)),
        orientation,
        s.text,
    );
    r
}

/// A tool nose with its body, X+ up and Z+ to the right, as the jog buttons lie.
fn draw_tip(painter: &egui::Painter, rect: egui::Rect, orientation: u8, color: egui::Color32) {
    let stroke = egui::Stroke::new(2.0, color);
    let c = rect.center();
    let size = rect.width() / 2.0;
    let Some((z, x)) = tip(orientation) else {
        painter.circle_stroke(c, size * 0.4, stroke);
        if orientation == 9 {
            painter.circle_filled(c, 2.0, color);
        } else {
            // a drill: on the axis, seen from the front
            let d = egui::vec2(size * 0.4, 0.0);
            painter.line_segment([c - d, c + d], stroke);
        }
        return;
    };
    let to = egui::vec2(f32::from(z), -f32::from(x)).normalized();
    let side = to.rot90();
    let nose = c + to * size * 0.8;
    let back = c - to * size * 0.6;
    let wide = side * size * 0.6;
    painter.add(egui::Shape::closed_line(
        vec![nose, back + wide, back - wide],
        stroke,
    ));
    painter.circle_filled(nose, 3.0, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: LinuxCNC documentation, "Lathe User Information", figure "Lathe Tool
    // Orientations", read by eye: angle of the tool's centre line for each position, seen
    // with X+ down and turning from Z+ towards X+ (position 2 is at 45°, 1 at 135°). The tip
    // points the opposite way.
    #[test]
    fn tips_point_as_in_linuxcncs_figure() {
        for (orientation, degrees) in [
            (1, 135.0_f64),
            (2, 45.0),
            (3, 315.0),
            (4, 225.0),
            (5, 180.0),
            (6, 90.0),
            (7, 0.0),
            (8, 270.0),
        ] {
            let (x, z) = degrees.to_radians().sin_cos();
            let sign = |v: f64| if v.abs() < 1e-9 { 0 } else { v.signum() as i8 };
            assert_eq!(
                tip(orientation),
                Some((-sign(z), -sign(x))),
                "{orientation}"
            );
        }
        assert_eq!(tip(9), None);
        assert_eq!(tip(0), None);
    }

    // Reference: ISO 841 directions as the jog buttons show them (X+ up, Z+ to the right).
    #[test]
    fn the_grid_lies_as_the_axes_do() {
        for (row, line) in TIP_GRID.iter().enumerate() {
            for (col, o) in line.iter().enumerate() {
                let place = (col as i8 - 1, 1 - row as i8);
                assert_eq!(tip(*o).unwrap_or((0, 0)), place, "{o}");
            }
        }
    }

    // No outside reference: what is typed. Regression test.
    #[test]
    fn typed_values_keep_the_decimals_that_were_not_touched() {
        let entry = ToolEntry {
            number: 3,
            pocket: Some(3),
            x_offset: 1.234_567,
            z_offset: -2.0,
            x_wear: 0.0,
            z_wear: 0.0,
            nose_radius: 0.4,
            orientation: Some(2),
            comment: String::new(),
        };
        let mut d = Draft::new(&entry);
        assert!(!d.values_changed());
        d.z = "-2,5".into();
        assert!(d.values_changed());
        assert_eq!(
            d.values().map(|v| (v.x_offset, v.z_offset)),
            Ok((1.234_567, -2.5))
        );
        // a touch-off meanwhile: the new X comes in, the typed Z stays
        let touched = ToolEntry {
            x_offset: 7.0,
            ..entry
        };
        d.follow(&touched);
        assert_eq!(
            d.values().map(|v| (v.x_offset, v.z_offset)),
            Ok((7.0, -2.5))
        );
        d.radius = "-1".into();
        assert!(d.values().is_err());
        d.radius = "x".into();
        assert!(d.values().is_err());
        assert_eq!(show(-0.0001), "0.000");
    }
}
