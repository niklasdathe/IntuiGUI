//! The folders and files of the program page (roadmap 3.3, issue #148): what the program
//! folder holds, its subfolders, and what is new in it.
//!
//! The operator never gets above the program folder: what is there is no program, and a
//! folder reached by mistake is one press from home. The list follows the folder by itself,
//! so a program sent to the machine shows up without a button to press.
//!
//! A USB stick shows up at the top of the list (issue #172). A file pressed there is copied
//! into the program folder and opened from there: the machine never runs a file on a stick.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::SystemTime;

use egui::{Button, Color32, Rect, RichText, ScrollArea, Ui, pos2, vec2};
use intuigui_words::tr;

use crate::design::{self, space, text};
use crate::glance::{Glance, Glances, PICTURE};
use crate::program::{is_program, list_programs};
use crate::stick::{self, Brought, Listing, Stick, Sticks};
use crate::tools::{button, note};

/// How often the folder is looked at.
const LOOK_EVERY: web_time::Duration = web_time::Duration::from_secs(1);

/// A folder changed this recently may change again within its time stamp's precision (two
/// seconds on FAT, Microsoft's "File Times"), so it is read again.
const SETTLED: std::time::Duration = std::time::Duration::from_secs(3);

/// Files written within this time belong to one job.
const TOGETHER: std::time::Duration = std::time::Duration::from_secs(5);

/// The files of the program page.
#[derive(Default)]
pub struct Files {
    /// The program folder. Nothing above it is shown.
    root: Option<PathBuf>,
    /// The folder shown: `root` or below it.
    here: PathBuf,
    folders: Vec<PathBuf>,
    /// Sorted by name.
    files: Vec<PathBuf>,
    /// The same, the latest first.
    latest: Vec<PathBuf>,
    newest_first: bool,
    error: Option<String>,
    /// The files are held in memory: there are no folders, and nothing changes by itself.
    fixed: bool,
    looked: Option<web_time::Instant>,
    /// When the folder last changed, as of the last read.
    changed: Option<SystemTime>,
    /// The USB sticks plugged in.
    sticks: Sticks,
    /// The stick shown in place of the program folder.
    visit: Option<Visit>,
    /// What became of the last file from a stick.
    news: Option<String>,
    glances: Glances,
}

/// A stick being looked through.
struct Visit {
    stick: Stick,
    /// Its top folder.
    top: PathBuf,
    /// The folder shown: `top` or below it.
    here: PathBuf,
    /// The folder is being read.
    reading: Option<Receiver<Result<Listing, String>>>,
    listing: Listing,
    /// A file on its way into the program folder.
    bringing: Option<Bringing>,
    /// A file whose name is taken there, with every name that is.
    taken: Option<(PathBuf, Vec<String>)>,
    error: Option<String>,
}

struct Bringing {
    file: PathBuf,
    /// No program ran when it was pressed.
    idle: bool,
    end: Receiver<Brought>,
}

impl Visit {
    fn new(stick: Stick, top: PathBuf) -> Visit {
        let mut v = Visit {
            stick,
            here: top.clone(),
            top,
            reading: None,
            listing: Listing::default(),
            bringing: None,
            taken: None,
            error: None,
        };
        v.go(v.top.clone());
        v
    }

    fn go(&mut self, to: PathBuf) {
        self.reading = Some(stick::list(to.clone()));
        self.here = to;
        self.listing = Listing::default();
        self.error = None;
    }

    /// `to`: the program folder, and the one in it that the file goes to.
    fn bring(&mut self, file: PathBuf, to: &(PathBuf, PathBuf), replace: bool, idle: bool) {
        self.taken = None;
        self.error = None;
        self.bringing = Some(Bringing {
            end: stick::bring(file.clone(), to.0.clone(), to.1.clone(), replace),
            file,
            idle,
        });
    }

    /// Takes what the reading and copying beside the screen came to; the copy, once it is
    /// there, with the called files that are missing and whether no program ran when it was
    /// asked for.
    fn take(&mut self) -> Option<(PathBuf, Vec<String>, bool)> {
        match self.reading.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => {}
            Some(end) => {
                self.reading = None;
                match end {
                    Ok(Ok(l)) => self.listing = l,
                    Ok(Err(e)) => self.error = Some(tr!("This folder cannot be read: {e}")),
                    Err(e) => self.error = Some(tr!("This folder cannot be read: {e}")),
                }
            }
        }
        let end = match self.bringing.as_ref()?.end.try_recv() {
            Err(TryRecvError::Empty) => return None,
            Err(e) => Brought::Failed(e.to_string()),
            Ok(end) => end,
        };
        let b = self.bringing.take()?;
        match end {
            Brought::Here(p, missing) => return Some((p, missing, b.idle)),
            Brought::Taken(names) => self.taken = Some((b.file, names)),
            Brought::Failed(e) => self.error = Some(tr!("Not copied. {e}")),
        }
        None
    }
}

pub(crate) fn name(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("?")
}

/// The folders in `dir`, sorted by name, without hidden ones.
pub(crate) fn list_folders(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir() && !name(p).starts_with('.'))
        .collect();
    v.sort_by_key(|p| name(p).to_lowercase());
    Ok(v)
}

impl Files {
    /// The files of `root` and the folders below it.
    pub fn new(root: Option<PathBuf>) -> Files {
        let mut f = Files {
            here: root.clone().unwrap_or_default(),
            root,
            ..Files::default()
        };
        f.read();
        f
    }

    /// Files held in memory, as if they were in the folder `root`.
    pub fn in_memory(root: PathBuf, mut files: Vec<PathBuf>) -> Files {
        files.sort();
        Files {
            here: root.clone(),
            root: Some(root),
            latest: files.clone(),
            files,
            fixed: true,
            ..Files::default()
        }
    }

    /// The newest file of the folder shown, to open by itself (issue #220). The programs of one
    /// job are written together, so of those the first by name: the first set-up, and not the
    /// one that parts off.
    pub fn newest(&self) -> Option<PathBuf> {
        let changed = |p: &PathBuf| Some((std::fs::metadata(p).ok()?.modified().ok()?, p.clone()));
        let all: Vec<_> = self.files.iter().filter_map(changed).collect();
        let last = all.iter().map(|(t, _)| *t).max()?;
        all.into_iter()
            .filter(|(t, _)| last.duration_since(*t).is_ok_and(|d| d <= TOGETHER))
            .map(|(_, p)| p)
            .min()
    }

    /// The program folder.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Shows the folder `file` lies in, if it is there and in the program folder.
    pub fn show(&mut self, file: &Path) -> bool {
        let inside = self.root.as_ref().is_some_and(|r| file.starts_with(r));
        let there = !self.fixed && inside && file.is_file();
        if let Some(folder) = file.parent().filter(|f| there && *f != self.here) {
            self.go(folder.into());
        }
        there
    }

    /// A file was just written to the program folder: it is listed at once.
    pub fn added(&mut self, file: &Path) {
        if !self.fixed {
            self.read();
        } else if !self.files.iter().any(|f| f == file) {
            self.files.push(file.to_path_buf());
            self.files.sort();
            self.latest.insert(0, file.to_path_buf());
        }
    }

    fn read(&mut self) {
        let Some(root) = self.root.clone().filter(|_| !self.fixed) else {
            return;
        };
        // a folder taken away while it shows: back to the nearest one that is left
        while self.here != root && !self.here.is_dir() {
            if !self.here.pop() {
                self.here.clone_from(&root);
            }
        }
        let changed = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        self.changed = changed(&self.here);
        match list_folders(&self.here) {
            Ok(folders) => {
                self.folders = folders;
                self.files = list_programs(&self.here);
                self.error = None;
            }
            Err(e) => {
                self.folders.clear();
                self.files.clear();
                self.error = Some(tr!("This folder cannot be read: {e}"));
            }
        }
        self.latest.clone_from(&self.files);
        self.latest
            .sort_by_cached_key(|p| std::cmp::Reverse(changed(p)));
        self.glances.list(&self.files);
        self.looked = Some(web_time::Instant::now());
    }

    /// The pictures beside the names. Their times are for the machine set here.
    pub fn glances(&mut self) -> &mut Glances {
        &mut self.glances
    }

    /// Reads the folder again when it changed.
    fn look(&mut self) {
        if self.fixed || self.looked.is_some_and(|t| t.elapsed() < LOOK_EVERY) {
            return;
        }
        self.looked = Some(web_time::Instant::now());
        let now = std::fs::metadata(&self.here).and_then(|m| m.modified());
        let fresh = |t: &SystemTime| t.elapsed().is_ok_and(|e| e < SETTLED);
        if now.as_ref().ok() != self.changed.as_ref() || now.as_ref().is_ok_and(fresh) {
            self.read();
        }
    }

    fn go(&mut self, to: PathBuf) {
        self.here = to;
        self.read();
    }

    /// The folder shown, from the program folder on.
    fn trail(&self) -> String {
        let Some(root) = &self.root else {
            return String::new();
        };
        let first = root.file_name().and_then(|n| n.to_str()).unwrap_or("/");
        below(first, root, &self.here)
    }

    /// The list of sticks that is kept up to date by [`stick::watch`].
    pub fn set_sticks(&mut self, sticks: Sticks) {
        self.sticks = sticks;
    }

    /// Follows the stick shown; returns the file that has just been copied from it, if it is
    /// to be opened.
    fn follow(&mut self, sticks: &[Stick], idle: bool) -> Option<PathBuf> {
        let v = self.visit.as_mut()?;
        if let Some((file, missing, was_idle)) = v.take() {
            self.visit = None;
            self.read();
            self.news = Some(if missing.is_empty() {
                tr!("{} is copied. You can pull the stick out.", name(&file))
            } else {
                tr!(
                    "{} is copied, but it does not run without {}, which is not beside it on \
                     the stick.",
                    name(&file),
                    missing.join(", ")
                )
            });
            // a program started in the meantime stays on the screen
            return (idle == was_idle).then_some(file);
        }
        if !sticks.contains(&v.stick) {
            self.news = v.bringing.as_ref().map(|b| {
                tr!(
                    "The stick was pulled out before {} was copied.",
                    name(&b.file)
                )
            });
            self.visit = None;
        }
        None
    }

    /// Draws the stick shown, in at most `height`.
    fn stick_ui(&mut self, ui: &mut Ui, height: f32, idle: bool) {
        let to = self.trail();
        let target = self.here.clone();
        let to_folders = (
            self.root.clone().unwrap_or_else(|| target.clone()),
            target.clone(),
        );
        let Some(v) = &mut self.visit else { return };
        let muted = design::palette(ui.ctx()).ink_muted;
        let small = |t: String| RichText::new(t).font(text::small()).color(muted);
        let top = ui.cursor().top();
        let trail = below(&v.stick.name, &v.top, &v.here);
        ui.add(egui::Label::new(small(tr!("USB stick: {trail}"))).truncate());
        if let Some(b) = &v.bringing {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr!("Copying {}", name(&b.file)));
            });
            return;
        }
        if let Some((file, names)) = v.taken.clone() {
            note(
                ui,
                &tr!(
                    "{to} already holds a different {}. Replace it with the one from the stick?",
                    names.join(", ")
                ),
            );
            if !idle {
                ui.label(tr!("Wait until the running program has ended."));
            }
            if button(ui, tr!("Keep what is there"), true, true).clicked() {
                v.taken = None;
            }
            if button(ui, tr!("Replace"), false, idle).clicked() {
                v.bring(file, &to_folders, true, idle);
            }
            return;
        }
        let mut go = None;
        let mut leave = false;
        if v.here == v.top {
            leave = row(ui, &tr!("Back to {}", name(&target)), false, Some(Sign::Up));
        } else {
            let up = v.here.parent().unwrap_or(&v.top).to_path_buf();
            let back = if up == v.top {
                &v.stick.name
            } else {
                name(&up)
            };
            if row(ui, &tr!("Back to {}", back), false, Some(Sign::Up)) {
                go = Some(up);
            }
        }
        if let Some(e) = &v.error {
            note(ui, e);
        } else if v.reading.is_some() {
            ui.spinner();
        } else if v.listing.files.is_empty() && v.listing.folders.is_empty() {
            ui.label(tr!("No programs in this folder."));
        } else if !v.listing.files.is_empty() {
            ui.label(small(tr!("Press a file to copy it to {to} and open it.")));
        }
        let mut pick = None;
        ScrollArea::vertical()
            .id_salt(("stick-files", &v.here))
            .max_height((height - (ui.cursor().top() - top)).max(design::TOUCH_MIN))
            .show(ui, |ui| {
                for f in &v.listing.folders {
                    if row(ui, name(f), false, Some(Sign::Folder)) {
                        go = Some(f.clone());
                    }
                }
                for f in &v.listing.files {
                    if row(ui, name(f), false, None) {
                        pick = Some(f.clone());
                    }
                }
            });
        if let Some(to) = go {
            v.go(to);
        } else if let Some(f) = pick {
            v.bring(f, &to_folders, false, idle);
        } else if leave {
            self.visit = None;
        }
    }

    /// Draws the list in at most `height`; returns the file pressed, or copied from a stick.
    /// `idle`: no program runs.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        height: f32,
        picked: Option<&Path>,
        idle: bool,
    ) -> Option<PathBuf> {
        self.look();
        if self.glances.follow() {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        let sticks = stick::now(&self.sticks);
        let copied = self.follow(&sticks, idle);
        if self.visit.is_some() {
            self.stick_ui(ui, height, idle);
            ui.add_space(space::S);
            return None;
        }
        let muted = design::palette(ui.ctx()).ink_muted;
        let Some(root) = self.root.clone() else {
            ui.label(tr!("No program folder set (start with --programs DIR)."));
            return None;
        };
        let trail = RichText::new(tr!("Folder: {}", self.trail()))
            .font(text::small())
            .color(muted);
        ui.add(egui::Label::new(trail).truncate());
        let top = ui.cursor().top();
        if let Some(n) = &self.news {
            ui.label(RichText::new(n).font(text::small()));
        }
        let mut go = None;
        if self.here != root {
            let up = self.here.parent().unwrap_or(&root).to_path_buf();
            if row(ui, &tr!("Back to {}", name(&up)), false, Some(Sign::Up)) {
                go = Some(up);
            }
        }
        if !self.fixed && self.files.len() > 1 {
            ui.horizontal(|ui| {
                let half = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0;
                for (newest, label) in [(false, tr!("By name")), (true, tr!("Newest first"))] {
                    let look = if self.newest_first == newest {
                        design::selected(ui.ctx())
                    } else {
                        design::unselected(ui.ctx())
                    };
                    let b = Button::new(RichText::new(label).font(text::small()).color(look.text))
                        .fill(look.fill)
                        .min_size(vec2(half, design::TOUCH_MIN));
                    if ui.add(b).clicked() {
                        self.newest_first = newest;
                    }
                }
            });
        }
        let mut pick = None;
        ScrollArea::vertical()
            .id_salt(("program-files", &self.here))
            // the buttons above take their part of it
            .max_height((height - (ui.cursor().top() - top)).max(design::TOUCH_MIN))
            .show(ui, |ui| {
                for s in &sticks {
                    let Some(top) = &s.folder else {
                        let n = &s.name;
                        note(
                            ui,
                            &tr!(
                                "The USB stick {n} cannot be read. Use one formatted as FAT32 \
                                 or exFAT."
                            ),
                        );
                        continue;
                    };
                    let label = tr!("USB stick: {}", s.name);
                    if row(ui, &label, false, Some(Sign::Stick)) {
                        self.visit = Some(Visit::new(s.clone(), top.clone()));
                    }
                }
                for f in &self.folders {
                    if row(ui, name(f), false, Some(Sign::Folder)) {
                        go = Some(f.clone());
                    }
                }
                let files = if self.newest_first {
                    &self.latest
                } else {
                    &self.files
                };
                for f in files {
                    let on = picked == Some(f);
                    let pressed = match is_program(f) {
                        true => program_row(ui, name(f), on, self.glances.of(f)),
                        false => row(ui, name(f), on, None),
                    };
                    if pressed {
                        pick = Some(f.clone());
                    }
                }
                if let Some(e) = &self.error {
                    ui.label(e);
                } else if self.files.is_empty() && self.folders.is_empty() {
                    ui.label(tr!("No programs in this folder."));
                }
            });
        if go.is_some() || pick.is_some() || self.visit.is_some() {
            self.news = None;
        }
        if let Some(to) = go {
            self.go(to);
        }
        ui.add_space(space::S);
        pick.or(copied)
    }
}

/// The folder `here`, from `top` on, which is called `first`.
fn below(first: &str, top: &Path, here: &Path) -> String {
    let mut out = first.to_string();
    for part in here.strip_prefix(top).unwrap_or(Path::new("")) {
        out.push_str("  ›  ");
        out.push_str(&part.to_string_lossy());
    }
    out
}

#[derive(Clone, Copy)]
enum Sign {
    Folder,
    Up,
    Stick,
}

/// One row of the list; `true` when it is pressed.
fn row(ui: &mut Ui, label: &str, on: bool, sign: Option<Sign>) -> bool {
    let look = if on {
        design::selected(ui.ctx())
    } else {
        design::unselected(ui.ctx())
    };
    let words = RichText::new(label).font(text::body()).color(look.text);
    let size = vec2(ui.available_width(), design::TOUCH_MIN);
    let Some(sign) = sign else {
        let b = Button::new(words).fill(look.fill).min_size(size);
        return ui.add(b).clicked();
    };
    // room for the sign before the words
    let room = egui::Atom::custom(egui::IdSalt::new("sign"), vec2(28.0, 18.0));
    let b = Button::new((room, words)).fill(look.fill).min_size(size);
    let shown = b.atom_ui(ui);
    if let Some(r) = shown.rect(egui::IdSalt::new("sign")) {
        let r = Rect::from_min_size(r.min, vec2(22.0, r.height()));
        draw(ui.painter(), r, sign, look.text);
    }
    shown.response.clicked()
}

/// The row of a program: its name, its time and material under it, and its picture. The row
/// is as high before these are read, so that nothing moves under the finger.
fn program_row(ui: &mut Ui, label: &str, on: bool, glance: Option<&Glance>) -> bool {
    let look = if on {
        design::selected(ui.ctx())
    } else {
        design::unselected(ui.ctx())
    };
    let size = vec2(ui.available_width(), design::TOUCH_MIN + space::S);
    let r = ui.add(Button::new("").fill(look.fill).min_size(size));
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
    let inner = r.rect.shrink2(vec2(space::M, 4.0));
    let picture = Rect::from_center_size(
        pos2(inner.right() - 0.5 * PICTURE.x, inner.center().y),
        PICTURE,
    );
    let words = Rect::from_min_max(inner.min, pos2(picture.left() - space::S, inner.bottom()));
    let said = glance.map(|g| g.said.as_str()).filter(|s| !s.is_empty());
    let line = |ui: &mut Ui, rect: Rect, t: RichText| {
        let l = egui::Label::new(t.color(look.text))
            .truncate()
            .selectable(false);
        let left = egui::Layout::left_to_right(egui::Align::Center);
        ui.scope_builder(egui::UiBuilder::new().max_rect(rect).layout(left), |ui| {
            ui.add(l)
        });
    };
    let (top, bottom) = words.split_top_bottom_at_fraction(if said.is_some() { 0.55 } else { 1.0 });
    // the button already has the name for a screen reader, so here it is only painted
    let name = egui::WidgetText::from(RichText::new(label).font(text::body()));
    let cut = Some(egui::TextWrapMode::Truncate);
    let name = name.into_galley(ui, cut, top.width(), egui::TextStyle::Body);
    let at = pos2(top.left(), top.center().y - 0.5 * name.size().y);
    ui.painter().galley(at, name, look.text);
    if let Some(s) = said {
        line(ui, bottom, RichText::new(s).font(text::small()));
    }
    if let Some(g) = glance {
        g.draw(ui.painter(), picture, look.text.gamma_multiply(0.55));
    }
    r.clicked()
}

/// A folder with its tab, an arrow to the left, or a stick with its plug.
fn draw(painter: &egui::Painter, r: Rect, sign: Sign, ink: Color32) {
    let stroke = egui::Stroke::new(1.8, ink);
    let at = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y * r.height());
    let line = match sign {
        Sign::Folder => {
            let p = [
                (0.0, 0.1),
                (0.4, 0.1),
                (0.5, 0.3),
                (1.0, 0.3),
                (1.0, 0.95),
                (0.0, 0.95),
            ];
            let p = p.map(|(x, y)| at(x, y)).to_vec();
            painter.add(egui::Shape::closed_line(p, stroke));
            return;
        }
        Sign::Stick => {
            for (a, b) in [((0.0, 0.15), (0.65, 0.85)), ((0.65, 0.3), (1.0, 0.7))] {
                let r = Rect::from_min_max(at(a.0, a.1), at(b.0, b.1));
                painter.rect_stroke(r, 1.0, stroke, egui::StrokeKind::Middle);
            }
            return;
        }
        Sign::Up => [at(0.95, 0.5), at(0.05, 0.5)],
    };
    painter.line_segment(line, stroke);
    for y in [0.1, 0.9] {
        painter.line_segment([at(0.05, 0.5), at(0.4, y)], stroke);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("intuigui-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        dir
    }

    fn write(p: &Path) {
        std::fs::write(p, "M30\n").unwrap_or_else(|e| panic!("{e}"));
    }

    fn names(v: &[PathBuf]) -> Vec<&str> {
        v.iter().map(|p| name(p)).collect()
    }

    // Reference: the file system itself: what is put there shows, what is taken away goes.
    #[test]
    fn the_list_follows_the_folder() {
        let dir = folder("follow");
        write(&dir.join("b.ngc"));
        std::fs::create_dir_all(dir.join("Shafts/old")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(dir.join(".git")).unwrap_or_else(|e| panic!("{e}"));
        std::fs::write(dir.join("notes.txt"), "x").unwrap_or_else(|e| panic!("{e}"));
        let mut f = Files::new(Some(dir.clone()));
        assert_eq!(
            (names(&f.folders), names(&f.files)),
            (vec!["Shafts"], vec!["b.ngc"])
        );

        std::thread::sleep(std::time::Duration::from_millis(1100));
        write(&dir.join("a.ngc"));
        f.look();
        assert_eq!(names(&f.files), ["a.ngc", "b.ngc"]);
        assert_eq!(names(&f.latest), ["a.ngc", "b.ngc"], "a was written last");

        f.go(dir.join("Shafts/old"));
        assert!(f.trail().ends_with("  ›  Shafts  ›  old"));
        std::fs::remove_dir_all(dir.join("Shafts")).unwrap_or_else(|e| panic!("{e}"));
        f.read();
        assert_eq!(f.here, dir, "the folder shown is gone");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
