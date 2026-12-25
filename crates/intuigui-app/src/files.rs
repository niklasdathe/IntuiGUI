//! The folders and files of the program page (roadmap 3.3, issue #148): what the program
//! folder holds, its subfolders, and what is new in it.
//!
//! The operator never gets above the program folder: what is there is no program, and a
//! folder reached by mistake is one press from home. The list follows the folder by itself,
//! so a program sent to the machine shows up without a button to press.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use egui::{Button, Color32, Rect, RichText, ScrollArea, Ui, pos2, vec2};
use intuigui_words::tr;

use crate::design::{self, space, text};
use crate::program::list_programs;

/// How often the folder is looked at.
const LOOK_EVERY: web_time::Duration = web_time::Duration::from_secs(1);

/// A folder changed this recently may change again within its time stamp's precision (two
/// seconds on FAT, Microsoft's "File Times"), so it is read again.
const SETTLED: std::time::Duration = std::time::Duration::from_secs(3);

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
}

fn name(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("?")
}

/// The folders in `dir`, sorted by name, without hidden ones.
fn list_folders(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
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

    /// The program folder.
    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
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
        self.looked = Some(web_time::Instant::now());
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
        let below = self.here.strip_prefix(root).unwrap_or(Path::new(""));
        let mut out = first.to_string();
        for part in below {
            out.push_str("  ›  ");
            out.push_str(&part.to_string_lossy());
        }
        out
    }

    /// Draws the list in at most `height`; returns the file pressed.
    pub fn ui(&mut self, ui: &mut Ui, height: f32, picked: Option<&Path>) -> Option<PathBuf> {
        self.look();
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
                    if row(ui, name(f), picked == Some(f), None) {
                        pick = Some(f.clone());
                    }
                }
                if let Some(e) = &self.error {
                    ui.label(e);
                } else if self.files.is_empty() && self.folders.is_empty() {
                    ui.label(tr!("No programs in this folder."));
                }
            });
        if let Some(to) = go {
            self.go(to);
        }
        ui.add_space(space::S);
        pick
    }
}

#[derive(Clone, Copy)]
enum Sign {
    Folder,
    Up,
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

/// A folder with its tab, or an arrow to the left.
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
