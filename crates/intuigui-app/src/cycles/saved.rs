//! Lists of steps kept in files (issue #143): the one on the screen comes back after a
//! restart, and a list can be saved under a name for the next batch.
//!
//! They are in the folder `.cycles` beside the programs. A saved list says which lathe, tools
//! and program it was made with, so that a part made again a year later is either the same
//! program, byte for byte, or the page says what is different.
//!
//! No standard exists for such a list (ISO 14649-12 workingsteps would need the finished
//! contour, not the numbers typed), so the format is our own.

use std::path::{Path, PathBuf};

use egui::Ui;
use intuicam_tooling::{Tool, ToolLibrary};
use intuigui_words::tr;
use serde::{Deserialize, Serialize};

use super::{CyclesPage, Own, Shown, Typed, entry, label};
use crate::design::{Role, space};
use crate::pad::{self, Keys, Side};
use crate::scan::{action, button, error_note, mm, muted, number};

const FORMAT: &str = "intuigui-cycles";
const VERSION: u32 = 1;

/// The list on the screen. Saved ones end in [`EXTENSION`], so no name can hit it.
const CURRENT: &str = "current.json";
const EXTENSION: &str = ".cycles.json";

/// Longest name, letters.
const LONGEST: usize = 60;

/// All that the operator chose and typed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct List {
    material: Option<String>,
    /// The lathe, if one was picked by hand.
    lathe: Option<String>,
    /// The set of tools, if one was picked by hand.
    tool_set: Option<String>,
    bar: String,
    out: String,
    front: String,
    steps: Vec<Typed>,
}

/// A tool as it was when the list was saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct ToolWas {
    id: String,
    name: String,
    sha256: String,
}

impl ToolWas {
    fn of(t: &Tool) -> ToolWas {
        let all = serde_json::to_string(t).unwrap_or_default();
        ToolWas {
            id: t.id.clone(),
            name: format!("T{} {}", t.number, t.name),
            sha256: intuicam_job::sha256_hex(all.as_bytes()),
        }
    }
}

/// What the list became when it was saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct MadeWith {
    lathe: String,
    tools: Vec<ToolWas>,
    program_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct File {
    format: String,
    version: u32,
    /// For the list on the screen: the name it was last saved or opened under.
    name: Option<String>,
    list: List,
    /// None while the list gives no program.
    made_with: Option<MadeWith>,
}

impl File {
    fn read(path: &Path) -> Result<File, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        let f: File = serde_json::from_str(&text)
            .map_err(|_| tr!("it is not a list that this version of IntuiGUI can read"))?;
        if f.format != FORMAT || f.version != VERSION {
            return Err(tr!("it is from another version of IntuiGUI").into());
        }
        Ok(f)
    }
}

/// Writes a file so that the old one stays whole until the new one is.
fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let part = path.with_extension(format!("{}.part", std::process::id()));
    std::fs::write(&part, text)?;
    std::fs::rename(&part, path)
}

/// The name as it is used, or why it cannot be a file's.
fn usable_name(typed: &str) -> Result<&str, &'static str> {
    let name = typed.trim();
    if name.is_empty() {
        return Err(tr!("Type a name for the list."));
    }
    let fits = |c: char| c.is_alphanumeric() || " -_.+".contains(c);
    if !name.chars().all(fits) || name.starts_with('.') {
        return Err(tr!("Use letters, digits, spaces, - and _ in the name."));
    }
    if name.chars().count() > LONGEST {
        return Err(tr!("This name is too long."));
    }
    Ok(name)
}

/// A question that waits for a second tap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    Clear,
    Delete,
}

/// The saved lists and what the page needs to know of them.
#[derive(Default)]
pub(super) struct Shelf {
    /// None where nothing can be kept, such as in a browser.
    dir: Option<PathBuf>,
    /// [`CURRENT`] as last written.
    written: String,
    /// The saved list that is on the screen, as in its file.
    open: Option<(String, File)>,
    /// It was just saved, and its program is still being worked out.
    unfinished: bool,
    name: String,
    /// The lists there are and what is in them.
    names: Option<Vec<(String, String)>>,
    picked: Option<String>,
    ask: Option<Ask>,
    trouble: Option<String>,
}

impl Shelf {
    fn path(&self, name: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("{name}{EXTENSION}")))
    }

    fn read_names(&mut self) {
        let Some(dir) = &self.dir else { return };
        let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
        let mut all: Vec<(String, String)> = files
            .filter_map(|f| {
                let name = f.file_name().into_string().ok()?;
                let data = match File::read(&f.path()) {
                    Ok(f) => about(&f.list),
                    Err(_) => tr!("cannot be read").into(),
                };
                Some((name.strip_suffix(EXTENSION)?.to_string(), data))
            })
            .collect();
        all.sort_by_key(|(n, _)| n.to_lowercase());
        self.names = Some(all);
    }
}

/// A list in short.
fn about(l: &List) -> String {
    let bar = number(&l.bar).map_or_else(|| "…".into(), mm);
    match l.steps.len() {
        1 => tr!("Ø{bar}, 1 step"),
        n => tr!("Ø{bar}, {n} steps"),
    }
}

impl CyclesPage {
    /// Keeps the lists in the folder `.cycles` of `programs`, and takes up the one that was on
    /// the screen last.
    pub fn set_dir(&mut self, programs: &Path) {
        let dir = programs.join(".cycles");
        let current = dir.join(CURRENT);
        self.shelf = Shelf {
            dir: Some(dir),
            ..Shelf::default()
        };
        if !current.exists() {
            return;
        }
        match File::read(&current) {
            Ok(f) => {
                if let Some(name) = f.name {
                    let path = self.shelf.path(&name);
                    let saved = path.and_then(|p| File::read(&p).ok());
                    self.shelf.open = saved.map(|s| (name.clone(), s));
                    self.shelf.name = name;
                }
                self.put(&f.list);
            }
            Err(e) => self.shelf.trouble = Some(tr!("The last list is lost: {e}.")),
        }
    }

    pub(super) fn can_keep(&self) -> bool {
        self.shelf.dir.is_some()
    }

    fn list_now(&self) -> List {
        let mut steps = self.steps.clone();
        for s in &mut steps {
            // suggested, not typed: worked out again
            s.last = None;
            for v in [&mut s.speed, &mut s.feed, &mut s.depth, &mut s.finish] {
                if !v.own {
                    *v = Own::default();
                }
            }
        }
        List {
            material: self.material.map(|i| self.materials[i].id.clone()),
            lathe: self.machine.map(|i| self.machines[i].id.clone()),
            tool_set: self.tools.map(|i| self.libraries[i].id.clone()),
            bar: self.bar.clone(),
            out: self.out.clone(),
            front: self.front.clone(),
            steps,
        }
    }

    /// Puts a list on the screen.
    fn put(&mut self, l: &List) {
        let mut gone = Vec::new();
        let mut find = |ids: Vec<&str>, wanted: &Option<String>, what: &str| {
            let id = wanted.as_deref()?;
            let at = ids.iter().position(|i| *i == id);
            if at.is_none() {
                gone.push(tr!("the {what} \"{id}\""));
            }
            at
        };
        let ids = self.materials.iter().map(|m| m.id.as_str()).collect();
        self.material = find(ids, &l.material, tr!("material"));
        let ids = self.machines.iter().map(|m| m.id.as_str()).collect();
        self.machine = find(ids, &l.lathe, tr!("lathe"));
        let ids = self.libraries.iter().map(|m| m.id.as_str()).collect();
        self.tools = find(ids, &l.tool_set, tr!("tool set"));
        self.bar.clone_from(&l.bar);
        self.out.clone_from(&l.out);
        self.front.clone_from(&l.front);
        self.steps.clone_from(&l.steps);
        self.shown = if l.steps.is_empty() {
            Shown::Bar
        } else {
            Shown::Step(0)
        };
        // the numbers IntuiCAM suggests are filled in again
        self.made_for.clear();
        self.working = None;
        if !gone.is_empty() {
            self.shelf.trouble = Some(tr!(
                "IntuiGUI no longer has {}. Choose again.",
                gone.join(tr!(" and "))
            ));
        }
    }

    /// Whether the steps on the screen would be lost without being saved first.
    fn unsaved(&self) -> bool {
        let same = |(_, f): &(String, File)| f.list == self.list_now();
        !self.steps.is_empty() && !self.shelf.open.as_ref().is_some_and(same)
    }

    /// Whether the program that was worked out is the one of the list on the screen.
    fn settled(&self) -> bool {
        self.working.is_none() && !self.made_for.is_empty() && !self.made.files.is_empty()
    }

    fn made_with(&self) -> Option<MadeWith> {
        if !self.settled() {
            return None;
        }
        let library = self.library();
        let mut tools: Vec<ToolWas> = Vec::new();
        for t in self.made.used.iter().filter_map(|u| library.get(&u.tool)) {
            if !tools.iter().any(|w| w.id == t.id) {
                tools.push(ToolWas::of(t));
            }
        }
        Some(MadeWith {
            lathe: self.machines[self.on()].id.clone(),
            tools,
            program_sha256: self.program_sha256()?,
        })
    }

    fn program_sha256(&self) -> Option<String> {
        let (_, text) = self.made.files.first()?;
        Some(intuicam_job::sha256_hex(text.as_bytes()))
    }

    fn file(&self, name: Option<String>, made_with: Option<MadeWith>) -> File {
        File {
            format: FORMAT.into(),
            version: VERSION,
            name,
            list: self.list_now(),
            made_with,
        }
    }

    /// Keeps the list on the screen in its file. Called with every frame; writes on a change.
    pub(super) fn keep(&mut self) {
        let Some(dir) = self.shelf.dir.clone() else {
            return;
        };
        if self.shelf.unfinished && self.settled() {
            self.shelf.unfinished = false;
            // (not for a list that has changed since)
            if !self.unsaved()
                && let Some((name, _)) = self.shelf.open.clone()
            {
                self.save(&name);
            }
        }
        let name = self.shelf.open.as_ref().map(|(n, _)| n.clone());
        let Ok(text) = serde_json::to_string_pretty(&self.file(name, None)) else {
            return;
        };
        if text == self.shelf.written || (self.shelf.written.is_empty() && self.is_empty()) {
            return;
        }
        if let Err(e) = write(&dir.join(CURRENT), &text) {
            self.shelf.trouble = Some(tr!("The steps cannot be kept: {e}."));
        }
        // once for each change, also when the disk is full
        self.shelf.written = text;
    }

    fn is_empty(&self) -> bool {
        self.steps.is_empty() && self.material.is_none() && self.bar.is_empty()
    }

    fn save(&mut self, name: &str) {
        let Some(path) = self.shelf.path(name) else {
            return;
        };
        let file = self.file(None, self.made_with());
        let written = serde_json::to_string_pretty(&file)
            .map_err(|e| e.to_string())
            .and_then(|t| write(&path, &t).map_err(|e| e.to_string()));
        self.shelf.names = None;
        match written {
            Ok(()) => {
                self.shelf.trouble = None;
                self.shelf.unfinished = file.made_with.is_none();
                self.shelf.name = name.to_string();
                self.shelf.open = Some((name.to_string(), file));
            }
            Err(e) => self.shelf.trouble = Some(tr!("\"{name}\" is not saved: {e}.")),
        }
    }

    fn open(&mut self, name: &str) {
        let Some(path) = self.shelf.path(name) else {
            return;
        };
        self.shelf.trouble = None;
        match File::read(&path) {
            Ok(f) => {
                self.put(&f.list);
                self.shelf.unfinished = false;
                self.shelf.name = name.to_string();
                self.shelf.open = Some((name.to_string(), f));
            }
            Err(e) => self.shelf.trouble = Some(tr!("\"{name}\" cannot be opened: {e}.")),
        }
    }

    /// For a saved list on the screen: whether it still gives the program it was saved with
    /// (`Ok`), or what is different. None when there is nothing to compare.
    pub(super) fn since_saved(&self) -> Option<Result<String, String>> {
        let (name, file) = self.shelf.open.as_ref()?;
        let was = file.made_with.as_ref()?;
        if self.unsaved() || self.working.is_some() || self.made_for.is_empty() {
            return None;
        }
        if self.program_sha256().as_ref() == Some(&was.program_sha256) {
            return Some(Ok(tr!("The same program as when \"{name}\" was saved.")));
        }
        let mut why = Vec::new();
        if self.machines[self.on()].id != was.lathe {
            let known = self.machines.iter().find(|m| m.id == was.lathe);
            let name = known.map_or(was.lathe.as_str(), |m| m.name.as_str());
            why.push(tr!("it was saved for the {name}"));
        }
        why.extend(changed(&was.tools, &self.library()));
        if why.is_empty() {
            why.push(tr!("IntuiCAM plans it in another way now").into());
        }
        Some(Err(tr!(
            "Not the program that \"{name}\" was saved with: {}. Look through the steps, then \
             save it again.",
            why.join(", ")
        )))
    }

    /// The way to the saved lists, under the steps.
    pub(super) fn shelf_entry(&mut self, ui: &mut Ui) {
        let data = match &self.shelf.open {
            Some((n, _)) if self.unsaved() => tr!("{n}, changed"),
            Some((n, _)) => n.clone(),
            None => String::new(),
        };
        if entry(
            ui,
            tr!("Saved lists"),
            &data,
            self.shown == Shown::Lists,
            false,
        ) {
            self.shown = Shown::Lists;
            self.shelf.names = None;
            self.shelf.picked = None;
            self.shelf.ask = None;
        }
    }

    pub(super) fn lists_form(&mut self, ui: &mut Ui) {
        if self.shelf.names.is_none() {
            self.shelf.read_names();
        }
        let names = self.shelf.names.clone().unwrap_or_default();
        if let Some(t) = &self.shelf.trouble {
            error_note(ui, Some(t), "");
            ui.add_space(space::S);
        }
        let unsaved = self.unsaved();
        ui.horizontal(|ui| {
            let l = label(ui, tr!("Name"));
            let width = ui.available_width() - space::S;
            let name = &mut self.shelf.name;
            pad::field(ui, tr!("Name"), name, width, Keys::Words, Side::Left).labelled_by(l.id);
        });
        let name = usable_name(&self.shelf.name).map(str::to_string);
        let its_own = |n: &str| self.shelf.open.as_ref().is_some_and(|(o, _)| o == n);
        let hint = match &name {
            _ if self.steps.is_empty() => tr!("Steps that are added can be saved here."),
            Err(_) if self.shelf.name.is_empty() => tr!("Type a name to save the steps."),
            Err(why) => why,
            Ok(n) if its_own(n) && !unsaved => tr!("Saved."),
            Ok(n) if !its_own(n) && names.iter().any(|(o, _)| o == n) => {
                tr!("There is a list of this name. Choose another name, or delete that one first.")
            }
            Ok(_) => "",
        };
        if !hint.is_empty() {
            muted(ui, hint);
        }
        if action(ui, tr!("Save the steps"), hint.is_empty())
            && let Ok(n) = &name
        {
            self.save(n);
        }
        if !self.steps.is_empty() {
            self.clear_form(ui, unsaved);
        }
        ui.add_space(space::M);
        if names.is_empty() {
            muted(ui, tr!("No list is saved yet."));
        }
        for (n, data) in &names {
            let on = self.shelf.picked.as_ref() == Some(n);
            if entry(ui, n, data, on, false) {
                self.shelf.picked = (!on).then(|| n.clone());
                self.shelf.ask = None;
            }
            if on {
                self.picked_form(ui, n, unsaved);
            }
        }
    }

    /// Takes all steps off the screen, for a new list.
    fn clear_form(&mut self, ui: &mut Ui, unsaved: bool) {
        let w = ui.available_width() - space::S;
        let mut clear = false;
        if self.shelf.ask == Some(Ask::Clear) {
            muted(ui, tr!("These steps are not saved."));
            clear = button(ui, tr!("Drop them"), Role::Neutral, w, true);
            if button(ui, tr!("Keep them"), Role::Neutral, w, true) {
                self.shelf.ask = None;
            }
        } else if button(ui, tr!("Start a new list"), Role::Neutral, w, true) {
            clear = !unsaved;
            self.shelf.ask = unsaved.then_some(Ask::Clear);
        }
        if clear {
            self.steps.clear();
            self.shelf.ask = None;
            self.shelf.open = None;
            self.shelf.name.clear();
            self.shown = Shown::Bar;
        }
    }

    /// What can be done with the saved list that was tapped.
    fn picked_form(&mut self, ui: &mut Ui, name: &str, unsaved: bool) {
        let w = (ui.available_width() - 2.0 * space::S) / 2.0;
        if self.shelf.ask == Some(Ask::Delete) {
            muted(ui, tr!("It cannot be brought back."));
            ui.horizontal(|ui| {
                if button(ui, tr!("Delete it"), Role::Neutral, w, true) {
                    self.delete(name);
                }
                if button(ui, tr!("Keep it"), Role::Neutral, w, true) {
                    self.shelf.ask = None;
                }
            });
            return;
        }
        if unsaved {
            muted(
                ui,
                tr!("The steps on the screen are not saved. Opening this list drops them."),
            );
        }
        ui.horizontal(|ui| {
            if button(ui, tr!("Open"), Role::Mandatory, w, true) {
                self.open(name);
            }
            if button(ui, tr!("Delete"), Role::Neutral, w, true) {
                self.shelf.ask = Some(Ask::Delete);
            }
        });
    }

    fn delete(&mut self, name: &str) {
        let Some(path) = self.shelf.path(name) else {
            return;
        };
        self.shelf.ask = None;
        self.shelf.picked = None;
        self.shelf.names = None;
        self.shelf.trouble = None;
        match std::fs::remove_file(&path) {
            Ok(()) if self.shelf.open.as_ref().is_some_and(|(n, _)| n == name) => {
                self.shelf.open = None;
            }
            Ok(()) => {}
            Err(e) => self.shelf.trouble = Some(tr!("\"{name}\" cannot be deleted: {e}.")),
        }
    }
}

/// The tools that are no longer as they were.
fn changed(was: &[ToolWas], now: &ToolLibrary) -> Vec<String> {
    was.iter()
        .filter_map(|w| match now.get(&w.id) {
            None => Some(tr!("{} is not in the machine now", w.name)),
            Some(t) if ToolWas::of(t).sha256 != w.sha256 => {
                Some(tr!("{} has other sizes now", w.name))
            }
            Some(_) => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference: POSIX.1-2017 3.282, the portable filename character set, and its rule that `/`
    // separates folders; letters of other alphabets are our addition.
    #[test]
    fn a_name_never_leaves_the_folder() {
        for bad in ["", "  ", "../x", "a/b", "a\\b", ".hidden", "a\nb", "c:x"] {
            assert!(usable_name(bad).is_err(), "{bad:?}");
        }
        for good in ["Pin M10", "shaft_2-b.v3", "Hülse"] {
            assert_eq!(usable_name(good), Ok(good));
        }
        assert_eq!(usable_name(" pin "), Ok("pin"));
        assert!(usable_name(&"x".repeat(LONGEST + 1)).is_err());
    }

    // Regression: our own rule. A tool is compared by all its data, not by its number.
    #[test]
    fn a_changed_or_missing_tool_is_named() {
        let library = &ToolLibrary::builtin()[0];
        let was: Vec<ToolWas> = library.tools.iter().take(2).map(ToolWas::of).collect();
        assert!(changed(&was, library).is_empty());
        let mut other = library.clone();
        other.tools[0].name.push('x');
        other.tools.remove(1);
        let said = changed(&was, &other);
        assert_eq!(said.len(), 2);
        assert!(said[0].ends_with("has other sizes now"), "{said:?}");
        assert!(said[1].ends_with("is not in the machine now"), "{said:?}");
    }
}
