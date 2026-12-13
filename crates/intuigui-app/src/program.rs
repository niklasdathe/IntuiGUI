//! The program page (roadmap phase 3.3): pick a program, see it, run it, and see which
//! line the machine is on.
//!
//! Controller-agnostic like the machine page: it sends `OpenProgram`, `Run`, `Pause`,
//! `Resume`, `Step` and `Abort` and reads the program line from the status.

use std::path::{Path, PathBuf};

use egui::{Button, Frame, RichText, ScrollArea, Ui};
use intuigui_protocol::{Command, MachineState, MachineStatus, ProgramState};

use crate::design::{self, Role, space, text};

/// Program files the page lists (ISO 6983 programs by their usual extensions).
pub const EXTENSIONS: [&str; 4] = ["ngc", "nc", "tap", "gcode"];

/// IntuiCAM projects (`.intuicam`): the part, its plan and the program posted from it.
pub const PROJECTS: [&str; 1] = ["intuicam"];

/// An IntuiCAM project opened on the page (roadmap phase 2.1): the job and the shared
/// lathe view of IntuiCAM (`intuicam-view`).
pub struct OpenProject {
    job: Box<intuicam_project::Job>,
    view: intuicam_view::lathe::View2,
    cache: intuicam_view::lathe::MaterialCache,
    /// Show IntuiCAM's plan view; otherwise the toolpath.
    show_plan: bool,
}

impl OpenProject {
    /// The job, as IntuiCAM plans it.
    pub fn job_mut(&mut self) -> &mut intuicam_project::Job {
        &mut self.job
    }
}

/// Open an IntuiCAM project: plan it and post its program for the controller, as
/// IntuiCAM does (`Job::program`, the machine's own dialect). Returns the job and the
/// program text.
pub fn open_project(text: &str) -> Result<(intuicam_project::Job, String), String> {
    let project = intuicam_project::Project::from_json(text).map_err(|e| e.to_string())?;
    let mut job = intuicam_project::Job::from_project(project);
    let program = job.program().map_err(|e| e.to_string())?.text.clone();
    Ok((job, program))
}

/// Width of the line-number column, px.
const LINE_NUMBER_WIDTH: f32 = 40.0;

/// The program page's own state.
pub struct ProgramPage {
    dir: Option<PathBuf>,
    files: Vec<PathBuf>,
    selected: Option<(PathBuf, Vec<String>)>,
    /// The file picked in the list (a project's program is run from another path).
    picked: Option<PathBuf>,
    project: Option<OpenProject>,
    error: Option<String>,
    /// Programs held in memory, read before the file system (the browser demo).
    memory: Vec<(PathBuf, String)>,
    /// The picked program's toolpath and the live trace (roadmap 2.3).
    backplot: Option<crate::backplot::Backplot>,
}

/// List the program files of a folder, sorted by name.
pub fn list_programs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        let e = e.to_ascii_lowercase();
                        EXTENSIONS.contains(&e.as_str()) || PROJECTS.contains(&e.as_str())
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// What the run controls may do now.
#[derive(Debug, Clone, PartialEq)]
pub struct RunControls {
    /// Start the selected program from its start.
    pub run: bool,
    /// Hold motion.
    pub pause: bool,
    /// Continue after a hold.
    pub resume: bool,
    /// One block, then hold.
    pub step: bool,
    /// Stop the program.
    pub stop: bool,
    /// Why Run is not possible, if it is not.
    pub why_not: Option<&'static str>,
}

/// The run controls for a state. Reference for the order: LinuxCNC refuses to run a
/// program before homing and while not in a running-capable state (observed on the sim).
pub fn run_controls(s: &MachineStatus, has_program: bool) -> RunControls {
    let on = s.state == MachineState::On;
    let homed = !s.homed.is_empty() && s.homed.iter().all(|(_, h)| *h);
    let idle = s.program_state == ProgramState::Idle;
    let why_not = if !on {
        Some("Switch the machine on first.")
    } else if !homed {
        Some("Home the machine first.")
    } else if !has_program {
        Some("Pick a program.")
    } else {
        None
    };
    RunControls {
        run: idle && why_not.is_none(),
        pause: s.program_state == ProgramState::Running,
        resume: s.program_state == ProgramState::Paused,
        // A running program can be switched to single block too (LinuxCNC accepts
        // `set step` while running, observed).
        step: why_not.is_none(),
        stop: s.program_state != ProgramState::Idle,
        why_not,
    }
}

impl ProgramPage {
    /// A page listing programs from `dir` (none: nothing listed).
    pub fn new(dir: Option<PathBuf>) -> ProgramPage {
        // Absolute paths, so the file the controller reports can be matched to the list.
        let dir = dir.map(|d| std::fs::canonicalize(&d).unwrap_or(d));
        let files = dir.as_deref().map(list_programs).unwrap_or_default();
        ProgramPage {
            dir,
            files,
            selected: None,
            picked: None,
            project: None,
            error: None,
            memory: Vec::new(),
            backplot: None,
        }
    }

    /// A page listing programs held in memory as if they were the folder `dir`, for
    /// the browser, which has no file system. The controller must hold the same
    /// programs under the same paths (the mock's `add_program`).
    pub fn in_memory(dir: PathBuf, programs: Vec<(PathBuf, String)>) -> ProgramPage {
        let mut files: Vec<PathBuf> = programs.iter().map(|(p, _)| p.clone()).collect();
        files.sort();
        ProgramPage {
            dir: Some(dir),
            files,
            selected: None,
            picked: None,
            project: None,
            error: None,
            memory: programs,
            backplot: None,
        }
    }

    fn select(&mut self, path: &Path) {
        self.picked = Some(path.to_path_buf());
        self.project = None;
        let is_project = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| PROJECTS.contains(&e.to_ascii_lowercase().as_str()));
        if is_project {
            self.select_project(path);
            return;
        }
        let held = self.memory.iter().find(|(p, _)| p == path);
        match held.map_or_else(|| std::fs::read_to_string(path), |(_, t)| Ok(t.clone())) {
            Ok(t) => {
                self.backplot = Some(crate::backplot::Backplot::read(&t));
                self.selected = Some((path.to_path_buf(), t.lines().map(String::from).collect()));
                self.error = None;
            }
            Err(e) => self.error = Some(format!("{}: {e}", path.display())),
        }
    }

    fn select_project(&mut self, path: &Path) {
        let opened = std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|t| open_project(&t))
            .and_then(|(job, program)| {
                // The controller runs files: the posted program goes next to the others
                // in the temporary folder, named after the project.
                let dir = std::env::temp_dir().join("intuigui-projects");
                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                let stem = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("project");
                let out = dir.join(format!("{stem}.ngc"));
                std::fs::write(&out, &program).map_err(|e| e.to_string())?;
                Ok((job, program, out))
            });
        match opened {
            Ok((job, program, out)) => {
                self.backplot = Some(crate::backplot::Backplot::read(&program));
                self.selected = Some((out, program.lines().map(String::from).collect()));
                self.project = Some(OpenProject {
                    job: Box::new(job),
                    view: intuicam_view::lathe::View2::default(),
                    cache: intuicam_view::lathe::MaterialCache::default(),
                    show_plan: true,
                });
                self.error = None;
            }
            Err(e) => {
                self.selected = None;
                self.backplot = None;
                self.error = Some(format!("{}: {e}", path.display()));
            }
        }
    }

    /// The picked program's toolpath and trace.
    pub fn backplot(&self) -> Option<&crate::backplot::Backplot> {
        self.backplot.as_ref()
    }

    /// Feed a status read to the toolpath's trace, while the picked program is the one
    /// the controller has loaded.
    pub fn observe(&mut self, status: &MachineStatus) {
        let picked = self.selected.as_ref().map(|(p, _)| p.display().to_string());
        if picked.is_some()
            && status.program == picked
            && let Some(b) = &mut self.backplot
        {
            b.observe(status);
        }
    }

    /// The open IntuiCAM project, if a project was picked.
    pub fn project_mut(&mut self) -> Option<&mut OpenProject> {
        self.project.as_mut()
    }

    /// Draw the page. `to_auto` are the commands that put the controller into its
    /// program mode first (empty when it is there already).
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        status: &MachineStatus,
        to_auto: Vec<Command>,
        out: &mut Vec<(String, Vec<Command>)>,
    ) {
        let loaded = status.program.as_deref();
        let selected_path = self.selected.as_ref().map(|(p, _)| p.display().to_string());
        let controls = run_controls(status, self.selected.is_some());
        let gap = space::M;
        let total = ui.available_width() - 2.0 * gap;
        let widths = [total * 0.24, total * 0.50, total * 0.26];
        let height = ui.available_height();
        let top = ui.cursor().min;
        let mut x = top.x;
        let mut cols: Vec<Ui> = Vec::new();
        for (i, w) in widths.iter().enumerate() {
            let rect = egui::Rect::from_min_size(egui::pos2(x, top.y), egui::vec2(*w, height));
            cols.push(
                ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt(("program-column", i))
                        .max_rect(rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                ),
            );
            x += w + gap;
        }

        // Left: the programs in the folder.
        card(&mut cols[0], "Programs", |ui| {
            match &self.dir {
                Some(d) => {
                    let name = d.file_name().and_then(|n| n.to_str()).unwrap_or("/");
                    ui.label(
                        RichText::new(format!("Folder: {name}"))
                            .font(text::small())
                            .color(design::palette(ui.ctx()).ink_muted),
                    );
                }
                None => {
                    ui.label("No program folder set (start with --programs DIR).");
                }
            }
            let mut pick = None;
            ScrollArea::vertical()
                .id_salt("program-files")
                .max_height(height - 120.0)
                .show(ui, |ui| {
                    for f in &self.files {
                        let name = f.file_name().and_then(|n| n.to_str()).unwrap_or("?");
                        let sel = self.picked.as_ref() == Some(f);
                        let b = Button::new(RichText::new(name).font(text::body()).color(if sel {
                            Role::Mandatory.swatch(ui.ctx()).text
                        } else {
                            design::palette(ui.ctx()).ink
                        }))
                        .fill(if sel {
                            Role::Mandatory.swatch(ui.ctx()).fill
                        } else {
                            design::palette(ui.ctx()).surface
                        })
                        .min_size(egui::vec2(ui.available_width(), design::TOUCH_MIN));
                        if ui.add(b).clicked() {
                            pick = Some(f.clone());
                        }
                    }
                });
            if let Some(f) = pick {
                self.select(&f);
            }
        });

        // Middle: the toolpath (or the project's plan) above, the program text below,
        // the machine's line highlighted in both.
        let line = status.program_line as usize;
        let running_this = loaded.is_some() && loaded == selected_path.as_deref();
        let title = if self.project.is_some() {
            "Part and program"
        } else {
            "Program"
        };
        let project = &mut self.project;
        let backplot = &mut self.backplot;
        card(&mut cols[1], title, |ui| {
            let Some((path, lines)) = &self.selected else {
                ui.label("Pick a program on the left.");
                return;
            };
            let view_h = (ui.available_height() * 0.55).max(160.0);
            if let Some(p) = project {
                ui.horizontal(|ui| {
                    for (plan, label) in [(true, "Plan"), (false, "Toolpath")] {
                        let on = p.show_plan == plan;
                        let s = if on {
                            Role::Mandatory.swatch(ui.ctx())
                        } else {
                            Role::Neutral.swatch(ui.ctx())
                        };
                        let b = Button::new(RichText::new(label).font(text::body()).color(s.text))
                            .fill(s.fill)
                            .min_size(egui::vec2(140.0, design::TOUCH_MIN));
                        if ui.add(b).clicked() {
                            p.show_plan = plan;
                        }
                    }
                    let name = p.job.part_name().to_string();
                    let what = match p.job.plan() {
                        Ok(plan) => format!("{name}  ·  {} operations", plan.operations.len()),
                        Err(e) => e.to_string(),
                    };
                    ui.label(
                        RichText::new(what)
                            .font(text::small())
                            .color(design::palette(ui.ctx()).ink_muted),
                    );
                });
            }
            let view_rect = egui::Rect::from_min_size(
                ui.cursor().min,
                egui::vec2(ui.available_width(), view_h),
            );
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(view_rect),
                |ui| match project.as_mut().filter(|p| p.show_plan) {
                    Some(p) => {
                        if let Ok(plan) = p.job.plan() {
                            intuicam_view::lathe::show(
                                ui,
                                &mut p.view,
                                &mut p.cache,
                                &intuicam_view::lathe::Scene {
                                    plan,
                                    selected: None,
                                    scrub: 0.0,
                                },
                            );
                        }
                    }
                    None => {
                        if let Some(b) = backplot {
                            b.ui(ui, if running_this { line as u32 } else { 0 });
                        }
                    }
                },
            );
            ui.add_space(space::S);
            ui.label(
                RichText::new(format!(
                    "{}  ·  {} lines{}",
                    path.file_name().and_then(|n| n.to_str()).unwrap_or("?"),
                    lines.len(),
                    if running_this && line > 0 {
                        format!("  ·  line {line}")
                    } else {
                        String::new()
                    }
                ))
                .font(text::small())
                .color(design::palette(ui.ctx()).ink_muted),
            );
            ScrollArea::vertical()
                .id_salt("program-text")
                .max_height(ui.available_height() - space::M)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let row_h = ui.text_style_height(&egui::TextStyle::Body) + 4.0;
                    // Text rows, not touch targets: no 48 px minimum height here.
                    ui.spacing_mut().interact_size.y = row_h;
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (i, l) in lines.iter().enumerate() {
                        let n = i + 1;
                        let current = running_this && n == line;
                        let (fill, ink, muted) = if current {
                            let s = Role::Mandatory.swatch(ui.ctx());
                            (s.fill, s.text, s.text)
                        } else {
                            (
                                egui::Color32::TRANSPARENT,
                                design::palette(ui.ctx()).ink,
                                design::palette(ui.ctx()).ink_muted,
                            )
                        };
                        let r = Frame::new()
                            .fill(fill)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.add_sized(
                                        [LINE_NUMBER_WIDTH, row_h],
                                        egui::Label::new(
                                            RichText::new(n.to_string())
                                                .font(text::small())
                                                .color(muted),
                                        ),
                                    );
                                    ui.add_space(space::S);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(l).font(text::body()).color(ink),
                                        )
                                        .truncate(),
                                    );
                                });
                            })
                            .response;
                        if current && status.program_state != ProgramState::Idle {
                            r.scroll_to_me(Some(egui::Align::Center));
                        }
                    }
                });
        });

        // Right: run controls.
        let ui = &mut cols[2];
        let sel = self.selected.as_ref().map(|(p, _)| p.display().to_string());
        let open_first = |sel: &Option<String>| -> Vec<Command> {
            let mut v = to_auto.clone();
            if let Some(p) = sel
                && loaded != Some(p.as_str())
            {
                v.push(Command::OpenProgram(p.clone()));
            }
            v
        };
        if let Some(why) = controls.why_not {
            ui.label(RichText::new(why).color(design::palette(ui.ctx()).ink_muted));
        }
        if controls.resume {
            if big(ui, "Continue", Role::Mandatory, true).clicked() {
                out.push(("Continue".into(), vec![Command::Resume]));
            }
        } else if controls.pause {
            if big(ui, "Pause", Role::Mandatory, true).clicked() {
                out.push(("Pause".into(), vec![Command::Pause]));
            }
        } else if big(ui, "Run program", Role::Mandatory, controls.run).clicked() {
            let mut v = open_first(&sel);
            v.push(Command::Run { from_line: None });
            out.push(("Run program".into(), v));
        }
        ui.add_space(space::S);
        if big(ui, "One line", Role::Neutral, controls.step).clicked() {
            let mut v = if status.program_state == ProgramState::Idle {
                open_first(&sel)
            } else {
                Vec::new()
            };
            v.push(Command::Step);
            out.push(("One line".into(), v));
        }
        ui.add_space(space::S);
        if big(ui, "Stop program", Role::Neutral, controls.stop).clicked() {
            out.push(("Stop program".into(), vec![Command::Abort]));
        }
        if let Some(e) = &self.error {
            ui.add_space(space::M);
            ui.label(RichText::new(e).color(Role::Emergency.swatch(ui.ctx()).fill));
        }
    }
}

fn big(ui: &mut Ui, label: &str, role: Role, enabled: bool) -> egui::Response {
    let s = role.swatch(ui.ctx());
    let b = Button::new(RichText::new(label).font(text::body()).color(s.text))
        .fill(s.fill)
        .min_size(egui::vec2(ui.available_width(), design::TOUCH_MOTION));
    ui.add_enabled(enabled, b)
}

fn card(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    Frame::new()
        .fill(design::palette(ui.ctx()).surface)
        .stroke(egui::Stroke::new(1.0, design::palette(ui.ctx()).line))
        .inner_margin(space::M)
        .corner_radius(6.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new(title)
                    .font(text::small())
                    .color(design::palette(ui.ctx()).ink_muted),
            );
            body(ui);
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use intuigui_protocol::{Axis, OperatingMode};

    fn status(state: MachineState, homed: bool, ps: ProgramState) -> MachineStatus {
        MachineStatus {
            state,
            mode: OperatingMode::Automatic,
            program_state: ps,
            homed: vec![(Axis::X, homed), (Axis::Z, homed)],
            machine_position: Vec::new(),
            work_position: Vec::new(),
            work_offset: Vec::new(),
            velocity: None,
            feed_override_percent: 100.0,
            rapid_override_percent: None,
            spindles: Vec::new(),
            flood: false,
            mist: false,
            tool: None,
            program: None,
            program_line: 0,
            active_codes: Vec::new(),
        }
    }

    // Reference: LinuxCNC refuses `run` before homing ("all joints must be homed",
    // observed on the sim) and while not on; the page must not offer it then.
    #[test]
    fn run_only_when_on_homed_and_picked() {
        let s = status(MachineState::On, false, ProgramState::Idle);
        assert!(!run_controls(&s, true).run);
        let s = status(MachineState::Off, true, ProgramState::Idle);
        assert!(!run_controls(&s, true).run);
        let s = status(MachineState::On, true, ProgramState::Idle);
        assert!(!run_controls(&s, false).run);
        assert!(run_controls(&s, true).run);
        let s = status(MachineState::On, true, ProgramState::Running);
        let c = run_controls(&s, true);
        assert!(!c.run && c.pause && c.stop && c.step);
    }

    // Reference: ISO 6983 program files by their usual extensions; regression test of
    // the filter.
    #[test]
    fn lists_program_files_only() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../intuigui-controller/tests/reference/conformance");
        let names: Vec<String> = list_programs(&dir)
            .iter()
            .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(String::from))
            .collect();
        assert_eq!(names, vec!["turn.ngc".to_string()]);
    }
}
