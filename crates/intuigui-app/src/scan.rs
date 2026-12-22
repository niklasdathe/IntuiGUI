//! An existing part, read from its scan and changed on the program page (roadmap backlog 8,
//! steps 8.2 to 8.4; issue #67): see the surfaces with their measured sizes, tap one,
//! change it, and get a program that cuts only the difference.
//!
//! The scan is IntuiSCAN's `profile-v1.json`. Reading it as surfaces and planning the
//! change are IntuiCAM's (`intuicam_project::scan_part`, `intuicam_project::rework`); this
//! page asks for the holding and the change, and shows what is cut. The program goes
//! through the same release gate as a program posted from an IntuiCAM project.
//!
//! The screen takes one step at a time: how the part is held (the scanner cannot see the
//! jaws), then the surface, then its new size.

use std::path::Path;

use egui::{Align2, Button, Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2};
use intuicam_geom::lathe::Zr;
use intuicam_project::rework::{self, Clamping, Edit, Rework, ReworkError};
use intuicam_project::scan::MeasuredProfile;
use intuicam_project::scan_part::{ScannedFeature, ScannedPart};
use intuicam_project::{FitRequest, Settings};

use crate::design::{self, Role, space, text};

/// What marks a file as a scan: IntuiSCAN's `format` value, near the start of the file.
const FORMAT: &str = "intuiscan-profile";

/// Width of a number field, px.
const FIELD: f32 = 96.0;

/// Whether the `.json` file at `path` is a scan (its first bytes name IntuiSCAN's format).
pub fn is_scan(path: &Path) -> bool {
    use std::io::Read as _;
    let json = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("json"));
    if !json {
        return false;
    }
    let mut head = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(512).read_to_end(&mut head))
        .is_ok()
        && String::from_utf8_lossy(&head).contains(FORMAT)
}

/// A program made from the changes, with the manifest its release gate reads.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    /// File name of the program. It differs for every program text, so a controller that
    /// holds an earlier version is never taken to hold this one.
    pub file: String,
    /// The program.
    pub text: String,
    /// IntuiCAM's manifest of it (`.intuijob`).
    pub manifest: String,
}

/// A new groove as typed.
#[derive(Debug, Clone, Default)]
struct GrooveForm {
    from: String,
    width: String,
    floor: String,
}

/// A scanned part open on the program page.
pub struct OpenScan {
    /// The scan as read, to tell a new scan of the same name from this one.
    json: String,
    part: ScannedPart,
    settings: Settings,
    stem: String,
    /// Distance of the jaws from the front face and the length they grip, as typed.
    jaws: String,
    gripped: String,
    held: Option<Clamping>,
    selected: Option<usize>,
    size: String,
    groove: Option<GrooveForm>,
    edits: Vec<Edit>,
    rework: Option<Rework>,
    error: Option<String>,
    /// Show the part and its changes; otherwise the toolpath and the program.
    pub show_part: bool,
}

/// A number typed with a point or a comma.
fn number(s: &str) -> Option<f64> {
    s.trim()
        .replace(',', ".")
        .parse()
        .ok()
        .filter(|v: &f64| v.is_finite())
}

/// A size as typed for the surface `feature`: a diameter (`19.6`) or a fit (`19 h6`).
fn size_edit(feature: usize, typed: &str) -> Option<Edit> {
    let bare = typed.trim().trim_start_matches(['Ø', 'ø', '⌀']);
    match number(bare) {
        Some(diameter) => Some(Edit::Diameter { feature, diameter }),
        None => {
            FitRequest::parse(&format!("Ø{}", bare.trim())).map(|fit| Edit::Fit { feature, fit })
        }
    }
}

fn feature_of(e: &Edit) -> Option<usize> {
    match e {
        Edit::Diameter { feature, .. } | Edit::Fit { feature, .. } => Some(*feature),
        Edit::Groove { .. } => None,
    }
}

/// A length without trailing zeros, to 1 µm.
fn mm(v: f64) -> String {
    let s = format!("{v:.3}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The largest size that cleans up, rounded down, so the size shown is always accepted.
fn largest_shown(v: f64) -> String {
    mm((v * 1e3).floor() / 1e3)
}

impl OpenScan {
    /// Reads a scan.
    ///
    /// # Errors
    ///
    /// Why the text is not a usable scan.
    pub fn read(name: &str, json: &str) -> Result<OpenScan, String> {
        let profile = MeasuredProfile::from_json(json).map_err(|e| e.to_string())?;
        let part = ScannedPart::from_profile(&profile).map_err(|e| e.to_string())?;
        let mut settings = Settings::default();
        settings.post.program_name = format!("{}_REWORK", name.to_ascii_uppercase());
        Ok(OpenScan {
            json: json.to_string(),
            part,
            settings,
            stem: name.to_string(),
            jaws: String::new(),
            gripped: String::new(),
            held: None,
            selected: None,
            size: String::new(),
            groove: None,
            edits: Vec::new(),
            rework: None,
            error: None,
            show_part: true,
        })
    }

    /// Whether this was read from the same scan.
    pub fn is_of(&self, json: &str) -> bool {
        self.json == json
    }

    /// The program of the changes made so far, planned again.
    pub fn remake(&mut self) -> Option<Made> {
        let edits = self.edits.clone();
        self.plan(self.held?, edits).flatten()
    }

    /// The part as scanned.
    pub fn part(&self) -> &ScannedPart {
        &self.part
    }

    /// The changes so far.
    pub fn edits(&self) -> &[Edit] {
        &self.edits
    }

    /// The planned change.
    pub fn rework(&self) -> Option<&Rework> {
        self.rework.as_ref()
    }

    /// What has to be done next before there is a program to run.
    pub fn next_step(&self) -> &'static str {
        if self.held.is_none() {
            "Say how the part is held."
        } else {
            "Change a surface of the part."
        }
    }

    /// Plans `edits` held as `held` and posts the program. Keeps the state as it was
    /// when that is not possible, and says why.
    fn plan(&mut self, held: Clamping, edits: Vec<Edit>) -> Option<Option<Made>> {
        let made = if edits.is_empty() {
            Ok(None)
        } else {
            rework::plan(&self.settings, &self.part, held, &edits)
                .map_err(|e| match e {
                    ReworkError::TooLarge { asked, largest, .. } => format!(
                        "Ø{} is too large: turning only removes material. Ø{} is the \
                         largest it can become",
                        mm(asked),
                        largest_shown(largest)
                    ),
                    e => e.to_string(),
                })
                .and_then(|r| {
                    let (program, readback) = r.post(&self.settings).map_err(|e| e.to_string())?;
                    let file = format!(
                        "{}-{}.ngc",
                        self.stem,
                        &intuicam_job::sha256_hex(program.text.as_bytes())[..12]
                    );
                    let manifest = r
                        .manifest(&self.settings, &file, &program, &readback)
                        .to_json();
                    let text = program.text.clone();
                    Ok(Some((
                        r,
                        Made {
                            file,
                            text,
                            manifest,
                        },
                    )))
                })
        };
        match made {
            Ok(made) => {
                self.held = Some(held);
                self.edits = edits;
                self.error = None;
                let (rework, made) = made.unzip();
                self.rework = rework;
                Some(made)
            }
            Err(e) => {
                self.error = Some(sentence(&e));
                None
            }
        }
    }

    /// The edits with `new` in place of an earlier one of the same surface.
    fn with(&self, new: Edit) -> Vec<Edit> {
        let mut v = self.edits.clone();
        let same = feature_of(&new).and_then(|f| v.iter().position(|e| feature_of(e) == Some(f)));
        match same {
            Some(i) => v[i] = new,
            None => v.push(new),
        }
        v
    }

    fn describe(&self, e: &Edit) -> String {
        let old = |f: usize| {
            self.part
                .features
                .get(f)
                .map_or_else(String::new, |f| mm(f.d_front))
        };
        match e {
            Edit::Diameter { feature, diameter } => {
                format!("Ø{} to Ø{}", old(*feature), mm(*diameter))
            }
            Edit::Fit { feature, fit } => format!("Ø{} to {fit}", old(*feature)),
            Edit::Groove {
                z_front,
                z_back,
                diameter,
            } => format!(
                "Groove Ø{}, {} wide, {} from the front",
                mm(*diameter),
                mm(z_front - z_back),
                mm(-z_front)
            ),
        }
    }

    /// The list of changes, each with a button that takes it back. `Some` when the
    /// program changed.
    pub fn changes(&mut self, ui: &mut Ui, enabled: bool) -> Option<Option<Made>> {
        let mut undo = None;
        for (i, e) in self.edits.iter().enumerate() {
            let what = self.describe(e);
            ui.label(RichText::new(&what).font(text::body()));
            let b = Button::new(RichText::new("Undo").font(text::body()))
                .min_size(egui::vec2(ui.available_width(), design::TOUCH_MIN));
            let r = ui.add_enabled(enabled, b);
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, enabled, format!("Undo {what}"))
            });
            if r.clicked() {
                undo = Some(i);
            }
            ui.add_space(space::S);
        }
        let i = undo?;
        let held = self.held?;
        let mut edits = self.edits.clone();
        edits.remove(i);
        self.plan(held, edits)
    }

    /// The part above, the next step below. `Some` when the program changed. `enabled` is
    /// false while a program runs.
    pub fn ui(&mut self, ui: &mut Ui, enabled: bool) -> Option<Option<Made>> {
        let h = (ui.available_height() * 0.52).max(150.0);
        self.drawing(ui, h, enabled);
        ui.add_space(space::S);
        let mut out = None;
        egui::ScrollArea::vertical()
            .id_salt("scan-step")
            .max_height(ui.available_height() - space::S)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if !enabled {
                    ui.label("The part can be changed again when the program has ended.");
                    return;
                }
                out = if self.held.is_none() {
                    self.holding(ui)
                } else {
                    self.change(ui)
                };
            });
        out
    }

    /// Why the last step was refused; otherwise `hint`.
    fn error_or(&self, ui: &mut Ui, hint: &str) {
        match &self.error {
            Some(e) => {
                design::marked(ui, Role::Abnormal, space::S, |ui, ink| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(e).font(text::small()).color(ink));
                });
            }
            None if hint.is_empty() => {}
            None => {
                muted(ui, hint);
            }
        }
    }

    /// Step 1: the jaws and the material.
    fn holding(&mut self, ui: &mut Ui) -> Option<Option<Made>> {
        ui.label("The scanner cannot see the jaws. How is the part held?");
        self.error_or(ui, "");
        ui.horizontal(|ui| {
            field(ui, "Front face to jaws", &mut self.jaws, "mm");
            ui.add_space(space::S);
            field(ui, "In the jaws", &mut self.gripped, "mm");
        });
        ui.horizontal(|ui| {
            muted(ui, "Material");
            egui::ComboBox::from_id_salt("scan-material")
                .selected_text(self.settings.material.name.clone())
                .width(ui.available_width() - space::M)
                .show_ui(ui, |ui| {
                    for m in intuicam_tooling::builtin_materials() {
                        let on = m.id == self.settings.material.id;
                        if ui.selectable_label(on, &m.name).clicked() {
                            self.settings.material = m;
                        }
                    }
                });
        });
        let typed = number(&self.jaws).zip(number(&self.gripped));
        let ok = typed.is_some_and(|(j, g)| j > 0.0 && g > 0.0);
        if action(ui, "Held like this", ok)
            && let Some((jaws, gripped_mm)) = typed
        {
            let held = Clamping {
                chuck_face_z: -jaws,
                gripped_mm,
            };
            return self.plan(held, self.edits.clone());
        }
        None
    }

    /// Steps 2 and 3: a surface and its new size.
    fn change(&mut self, ui: &mut Ui) -> Option<Option<Made>> {
        let Some((i, f)) = self
            .selected
            .and_then(|i| Some((i, self.part.features.get(i)?.clone())))
        else {
            ui.label("Tap a surface to change it.");
            if let Some(r) = &self.rework {
                muted(
                    ui,
                    &format!(
                        "Red is cut away ({:.0} mm³). Every other surface stays as it is.",
                        r.removed_mm3
                    ),
                );
            }
            let b = Button::new(RichText::new("Held differently").font(text::body()))
                .min_size(egui::vec2(180.0, design::TOUCH_MIN));
            if ui.add(b).clicked() {
                self.held = None;
            }
            return None;
        };
        let Some(m) = f.measured.filter(|_| editable(&f)) else {
            ui.label(RichText::new(name(&f)).font(text::body()).strong());
            muted(
                ui,
                "This edge was estimated, not measured, and changes only with the surfaces \
                 beside it.",
            );
            return None;
        };
        ui.label(
            RichText::new(format!(
                "{}, measured to ±{} mm",
                name(&f),
                mm(m.uncertainty_mm)
            ))
            .font(text::body())
            .strong(),
        );
        if self.groove.is_some() {
            self.error_or(ui, "");
        }
        if let Some(g) = &mut self.groove {
            ui.horizontal(|ui| {
                field(ui, "From the front", &mut g.from, "");
                field(ui, "Width", &mut g.width, "");
                field(ui, "Down to Ø", &mut g.floor, "mm");
            });
            let edit = number(&g.from)
                .zip(number(&g.width))
                .zip(number(&g.floor))
                .filter(|((_, w), d)| *w > 0.0 && *d > 0.0)
                .map(|((from, width), diameter)| Edit::Groove {
                    z_front: -from,
                    z_back: -from - width,
                    diameter,
                });
            let (cut, back) = two(ui, "Cut this groove", edit.is_some(), "Back");
            if back {
                self.groove = None;
                self.error = None;
            } else if cut
                && let Some(e) = edit
                && let Some(held) = self.held
            {
                let done = self.plan(held, self.with(e));
                if done.is_some() {
                    self.groove = None;
                    self.selected = None;
                }
                return done;
            }
            return None;
        }
        let hint = format!(
            "It runs out by {} mm. Ø{} is the largest it can become.",
            mm(m.runout_mm),
            largest_shown(m.cleans_up_at_mm)
        );
        self.error_or(ui, &hint);
        ui.horizontal(|ui| {
            field(
                ui,
                "New diameter",
                &mut self.size,
                "mm, or a fit such as 19 h6",
            );
        });
        let edit = size_edit(i, &self.size);
        let groove = f.depth <= 0.0;
        let (turn, add) = two(
            ui,
            "Change it",
            edit.is_some(),
            if groove { "Add a groove" } else { "" },
        );
        if add {
            self.groove = Some(GrooveForm::default());
            self.error = None;
        } else if turn
            && let Some(e) = edit
            && let Some(held) = self.held
        {
            let done = self.plan(held, self.with(e));
            if done.is_some() {
                self.selected = None;
            }
            return done;
        }
        None
    }

    fn select(&mut self, i: usize) {
        self.selected = Some(i);
        self.groove = None;
        self.error = None;
        self.size = self
            .edits
            .iter()
            .find(|e| feature_of(e) == Some(i))
            .map_or_else(String::new, |e| match e {
                Edit::Diameter { diameter, .. } => mm(*diameter),
                Edit::Fit { fit, .. } => fit.to_string().replace('Ø', ""),
                Edit::Groove { .. } => String::new(),
            });
    }

    /// The half section: metal, what is cut in red, the jaws, and where the scanner saw
    /// nothing. Each surface is a touch target over the full height of the part.
    fn drawing(&mut self, ui: &mut Ui, height: f32, enabled: bool) {
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let th = intuicam_theme::current(ui.ctx()).view;
        let ink = design::palette(ui.ctx()).ink;
        let red = Role::Emergency.swatch(ui.ctx()).fill;
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 0.0, th.background.c());

        let held = self.held;
        let back = held
            .map_or(self.part.z_back, |h| h.chuck_face_z - h.gripped_mm)
            .min(self.part.z_back);
        let top = self.part.contour.iter().map(|q| q.r).fold(1.0, f64::max);
        let area = Rect::from_min_max(
            rect.min + Vec2::new(16.0, 62.0),
            rect.max - Vec2::new(24.0, 24.0),
        );
        let k = (area.width() / -back as f32).min(area.height() / top as f32);
        let x = |z: f64| area.right() + (z as f32) * k;
        let y = |r: f64| area.bottom() - (r as f32) * k;

        // one mesh per area, so neighbouring pieces leave no seam
        let solid = |c: &[Zr], fill: Color32| {
            let mut m = egui::Mesh::default();
            for q in c {
                let n = m.vertices.len() as u32;
                m.colored_vertex(Pos2::new(x(q.z), y(0.0)), fill);
                m.colored_vertex(Pos2::new(x(q.z), y(q.r)), fill);
                if n > 0 {
                    m.add_triangle(n - 2, n - 1, n);
                    m.add_triangle(n - 1, n, n + 1);
                }
            }
            p.add(Shape::mesh(m));
        };
        let metal = th.stock.c();
        // the length in the jaws, not seen by the scanner
        if let Some(last) = self.part.contour.last()
            && back < last.z
        {
            solid(&[*last, Zr { z: back, r: last.r }], metal);
        }
        match &self.rework {
            Some(r) => {
                solid(&self.part.contour, red);
                solid(&r.contour, metal);
            }
            None => solid(&self.part.contour, metal),
        }
        let now = self
            .rework
            .as_ref()
            .map_or(&self.part.contour, |r| &r.contour);
        p.add(Shape::line(
            now.iter().map(|q| Pos2::new(x(q.z), y(q.r))).collect(),
            Stroke::new(1.5, th.section.c()),
        ));
        for u in &self.part.unknown {
            let r = Rect::from_min_max(Pos2::new(x(u[1]), y(top)), Pos2::new(x(u[0]), y(0.0)));
            p.rect_filled(
                r,
                0.0,
                Role::Abnormal.swatch(ui.ctx()).fill.gamma_multiply(0.5),
            );
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "not seen",
                text::small(),
                ink,
            );
        }
        if let Some(h) = held {
            let r = self.part.radius_at(h.chuck_face_z);
            let jaw = Rect::from_min_max(
                Pos2::new(x(back), rect.top() + 30.0),
                Pos2::new(x(h.chuck_face_z), y(r)),
            );
            p.rect(
                jaw,
                0.0,
                th.jaw.c(),
                Stroke::new(1.0, th.chuck_line.c()),
                egui::StrokeKind::Inside,
            );
        }
        p.add(Shape::dashed_line(
            &[
                Pos2::new(rect.left(), y(0.0)),
                Pos2::new(rect.right(), y(0.0)),
            ],
            Stroke::new(1.0, th.axis.c()),
            8.0,
            4.0,
        ));

        p.text(
            Pos2::new(x(0.0), y(0.0) + 3.0),
            Align2::RIGHT_TOP,
            "front",
            text::small(),
            th.caption.c(),
        );

        // Touch targets: narrow surfaces last, so they lie on top of their neighbours.
        let mut order: Vec<usize> = (0..self.part.features.len()).collect();
        let width = |f: &ScannedFeature| f.z_front - f.z_back;
        order.sort_by(|a, b| {
            let (a, b) = (&self.part.features[*a], &self.part.features[*b]);
            (editable(a), width(b))
                .partial_cmp(&(editable(b), width(a)))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut tapped = None;
        let mut labels: Vec<Rect> = Vec::new();
        for i in order {
            let f = &self.part.features[i];
            let (l, r) = (x(f.z_back), x(f.z_front));
            let least = if editable(f) { design::TOUCH_MIN } else { 0.0 };
            let grow = ((least - (r - l)) / 2.0).max(0.0);
            let target = Rect::from_min_max(
                Pos2::new(l - grow, rect.top()),
                Pos2::new(r + grow, rect.bottom()),
            )
            .intersect(rect);
            let sense = if enabled && held.is_some() {
                Sense::click()
            } else {
                Sense::hover()
            };
            let resp = ui.interact(target, ui.scope_id().with(("surface", i)), sense);
            resp.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::Button,
                    enabled && held.is_some(),
                    self.selected == Some(i),
                    name(f),
                )
            });
            if resp.clicked() {
                tapped = Some(i);
            }
            let on = self.selected == Some(i);
            if on || resp.hovered() {
                let line: Vec<Pos2> = vec![
                    Pos2::new(l, y(f.d_back / 2.0)),
                    Pos2::new(r, y(f.d_front / 2.0)),
                ];
                let c = if on { th.picked.c() } else { th.hovered.c() };
                p.add(Shape::line(line, Stroke::new(5.0, c)));
            }
            if editable(f) {
                let new = self
                    .edits
                    .iter()
                    .find(|e| feature_of(e) == Some(i))
                    .map(|e| match e {
                        Edit::Fit { fit, .. } => fit.to_string(),
                        Edit::Diameter { diameter, .. } => format!("Ø{}", mm(*diameter)),
                        Edit::Groove { .. } => String::new(),
                    });
                let changed = new.is_some();
                let what = new.unwrap_or_else(|| format!("Ø{:.2}", f.d_front));
                let galley = p.layout_no_wrap(what, text::small(), if changed { red } else { ink });
                let left = (l + r - galley.size().x) / 2.0;
                let over = [left - 3.0, left + galley.size().x + 3.0]
                    .map(|px| self.part.radius_at(f64::from((px - area.right()) / k)));
                let highest = over.into_iter().fold(f.d_front / 2.0, f64::max);
                let mut at = Rect::from_min_size(
                    Pos2::new(left, y(highest) - galley.size().y - 6.0),
                    galley.size(),
                );
                while labels.iter().any(|o| o.expand(3.0).intersects(at)) {
                    at = at.translate(Vec2::new(0.0, -galley.size().y - 2.0));
                }
                p.galley(at.min, galley, ink);
                labels.push(at);
            }
        }
        if let Some(i) = tapped {
            self.select(i);
        }
        if self.part.simulated() {
            p.text(
                rect.left_top() + Vec2::new(8.0, 6.0),
                Align2::LEFT_TOP,
                "Simulated scan, not a real part",
                text::small(),
                ink,
            );
        }
    }
}

/// Whether a surface can be given a new size: a measured cylinder or groove.
fn editable(f: &ScannedFeature) -> bool {
    f.measured.is_some() && (f.d_front - f.d_back).abs() < 1e-9
}

/// A surface by its everyday name and size.
fn name(f: &ScannedFeature) -> String {
    let size = format!("Ø{:.3}", f.d_front);
    if editable(f) && f.depth > 0.0 {
        format!("Groove {size}")
    } else if editable(f) {
        format!("Diameter {size}")
    } else {
        let mut l = f.label();
        if let Some(c) = l.get_mut(0..1) {
            c.make_ascii_uppercase();
        }
        l
    }
}

/// IntuiCAM's message as a sentence.
fn sentence(e: &str) -> String {
    let mut s: String = e
        .char_indices()
        .map(|(i, c)| if i == 0 { c.to_ascii_uppercase() } else { c })
        .collect();
    if !s.ends_with('.') {
        s.push('.');
    }
    s
}

fn muted(ui: &mut Ui, s: &str) -> egui::Response {
    ui.label(
        RichText::new(s)
            .font(text::small())
            .color(design::palette(ui.ctx()).ink_muted),
    )
}

fn field(ui: &mut Ui, label: &str, value: &mut String, unit: &str) {
    let l = muted(ui, label);
    ui.add_sized(
        egui::vec2(FIELD, design::TOUCH_MIN),
        egui::TextEdit::singleline(value).font(text::body()),
    )
    .labelled_by(l.id);
    if !unit.is_empty() {
        muted(ui, unit);
    }
}

fn button(ui: &mut Ui, label: &str, role: Role, width: f32, enabled: bool) -> bool {
    let (s, stroke) = design::button_look(ui.ctx(), role);
    let b = Button::new(RichText::new(label).font(text::body()).color(s.text))
        .fill(s.fill)
        .stroke(stroke)
        .min_size(egui::vec2(width, design::TOUCH_MIN));
    ui.add_enabled(enabled, b).clicked()
}

fn action(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    button(
        ui,
        label,
        Role::Mandatory,
        ui.available_width() - space::S,
        enabled,
    )
}

/// The next step and, beside it, another choice (none: an empty label).
fn two(ui: &mut Ui, main: &str, enabled: bool, other: &str) -> (bool, bool) {
    if other.is_empty() {
        return (action(ui, main, enabled), false);
    }
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 2.0 * space::S) / 2.0;
        (
            button(ui, main, Role::Mandatory, w, enabled),
            button(ui, other, Role::Neutral, w, true),
        )
    })
    .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: ISO 286-1 notation of a toleranced size (nominal size, then the class,
    // "19 h6"); a plain number is a diameter in mm, with either decimal sign (ISO 80000-1
    // §7.3.2 allows both, clause **unverified**).
    #[test]
    fn sizes_are_read_as_people_write_them() {
        let d = |s: &str| match size_edit(1, s) {
            Some(Edit::Diameter { diameter, .. }) => Some(diameter),
            _ => None,
        };
        assert_eq!(d("19.6"), Some(19.6));
        assert_eq!(d(" Ø19,6 "), Some(19.6));
        for s in ["19 h6", "19h6", "Ø19 h6"] {
            assert!(
                matches!(size_edit(1, s), Some(Edit::Fit { ref fit, .. }) if fit.diameter() == 19.0),
                "{s}"
            );
        }
        assert!(size_edit(1, "").is_none() && size_edit(1, "thin").is_none());
    }
}
