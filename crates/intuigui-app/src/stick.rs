//! USB sticks for the program page (issue #172): which are plugged in, what is on them, and
//! copying a file with what belongs to it into the program folder.
//!
//! A stick is only read. One that the desktop has not opened is opened here through udisks2,
//! read-only, so it can be pulled out at any time. Everything that touches the stick runs
//! beside the screen: a bad stick can keep a read waiting for minutes, and the stop button
//! must not wait with it.
//!
//! Sources: proc_pid_mountinfo(5) for the mounts, the kernel's `Documentation/ABI/testing/
//! sysfs-block` and `sysfs-bus-usb` for the devices, udisksctl(1) for opening a stick.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use intuicam_job::{EXTENSION, Manifest};
use intuigui_words::tr;

use crate::files::{list_folders, name};
use crate::program::{is_program, list_programs};
use crate::{part, scan};

/// A stick that is plugged in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stick {
    /// What the operator knows it by: its label, or its model where it has none.
    pub name: String,
    /// The folder its files are in; `None` when it cannot be read.
    pub folder: Option<PathBuf>,
}

/// The sticks plugged in now, kept up to date by [`watch`].
pub type Sticks = Arc<Mutex<Vec<Stick>>>;

/// The sticks in `s` as they are now.
pub(crate) fn now(s: &Sticks) -> Vec<Stick> {
    s.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// How often the plugged-in devices are looked at.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// The desktop, if there is one, opens a stick by itself within this time.
const DESKTOP_FIRST: Duration = Duration::from_secs(3);

/// Where Linux systems open sticks: the Filesystem Hierarchy Standard 3.0, 3.11 (`/media`)
/// and 3.12 (`/mnt`), and udisks2 (`/run/media`). A USB disk with a folder in use anywhere
/// else belongs to the machine, such as the one it starts from.
const PLACES: [&str; 3] = ["/media", "/run/media", "/mnt"];

/// A part of a USB disk that can hold files.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Volume {
    /// The disk's name in `/sys/class/block`.
    disk: String,
    /// Its own name there: the disk's when it is not divided.
    device: String,
    /// The disk's model, as the stick says it.
    model: String,
    /// Where it is open.
    at: Option<PathBuf>,
}

/// A mount as `/proc/self/mountinfo` lists it.
#[derive(Debug, PartialEq, Eq)]
struct Mount {
    /// `major:minor`.
    number: String,
    at: PathBuf,
}

/// Undoes the octal escapes of space, tab, newline and backslash in a mount point.
fn unescape(s: &str) -> PathBuf {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let code = (b[i] == b'\\')
            .then(|| s.get(i + 1..i + 4))
            .flatten()
            .and_then(|o| u8::from_str_radix(o, 8).ok());
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 4 } else { 1 };
    }
    PathBuf::from(String::from_utf8_lossy(&out).into_owned())
}

fn mounts(mountinfo: &str) -> Vec<Mount> {
    let read = |l: &str| {
        let mut w = l.split(' ');
        Some(Mount {
            number: w.nth(2)?.to_string(),
            at: unescape(w.nth(1)?),
        })
    };
    mountinfo.lines().filter_map(read).collect()
}

/// The first line of a file in sysfs, trimmed.
fn line(p: &Path) -> String {
    let text = std::fs::read_to_string(p).unwrap_or_default();
    text.trim().to_string()
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok().map(|e| e.path())).collect())
        .unwrap_or_default();
    v.sort();
    v
}

/// The volumes of the USB sticks plugged in, from `mountinfo` and the block devices in
/// `class` (`/sys/class/block`).
fn volumes(mountinfo: &str, class: &Path) -> Vec<Volume> {
    let mounts = mounts(mountinfo);
    let mut out = Vec::new();
    for disk in entries(class) {
        // the link leads through the device's place on its bus: .../usb2/2-1/2-1:1.0/...
        let Ok(real) = std::fs::canonicalize(&disk) else {
            continue;
        };
        let on_usb = real.components().any(|c| {
            let c = c.as_os_str().to_string_lossy();
            c.strip_prefix("usb")
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        });
        // an empty card reader has the size 0
        if !on_usb || real.join("partition").exists() || line(&real.join("size")) == "0" {
            continue;
        }
        let mut parts = entries(&real);
        parts.retain(|p| p.join("partition").exists());
        let divided = !parts.is_empty();
        if !divided {
            parts.push(real.clone());
        }
        let model = line(&real.join("device/model"));
        let mut found = Vec::new();
        let mut the_machines_own = !entries(&real.join("holders")).is_empty();
        for p in &parts {
            let number = line(&p.join("dev"));
            let at: Vec<&PathBuf> = mounts
                .iter()
                .filter(|m| m.number == number)
                .map(|m| &m.at)
                .collect();
            the_machines_own |= !entries(&p.join("holders")).is_empty()
                || at.iter().any(|a| !PLACES.iter().any(|x| a.starts_with(x)));
            found.push(Volume {
                disk: name(&real).to_string(),
                device: name(p).to_string(),
                model: model.clone(),
                at: at.first().map(|a| (*a).clone()),
            });
        }
        if !the_machines_own {
            out.extend(found);
        }
    }
    out
}

/// How far opening a volume has got.
enum Opening {
    /// Seen first then.
    Seen(Instant),
    Asked(Child),
    /// Opened, it is in the next list of mounts; if it is not, that failed.
    Answered,
    Failed,
}

/// Watches the sticks: opens those that the desktop leaves closed.
#[derive(Default)]
struct Watcher {
    /// By device name.
    opening: HashMap<String, Opening>,
}

impl Watcher {
    fn look(&mut self, mountinfo: &str, class: &Path) -> Vec<Stick> {
        let volumes = volumes(mountinfo, class);
        self.opening
            .retain(|d, _| volumes.iter().any(|v| &v.device == d && v.at.is_none()));
        for v in volumes.iter().filter(|v| v.at.is_none()) {
            let o = self
                .opening
                .entry(v.device.clone())
                .or_insert_with(|| Opening::Seen(Instant::now()));
            let next = match o {
                Opening::Seen(t) if t.elapsed() >= DESKTOP_FIRST => {
                    open(&v.device).map_or(Opening::Failed, Opening::Asked)
                }
                Opening::Asked(c) => match c.try_wait() {
                    Ok(None) => continue,
                    _ => Opening::Answered,
                },
                Opening::Answered => Opening::Failed,
                _ => continue,
            };
            *o = next;
        }
        let mut out = Vec::new();
        for v in &volumes {
            let of_disk = || volumes.iter().filter(|x| x.disk == v.disk);
            if let Some(at) = &v.at {
                out.push(Stick {
                    name: name(at).to_string(),
                    folder: Some(at.clone()),
                });
            } else if v.device == of_disk().next().map_or("", |x| &x.device)
                && of_disk().all(|x| matches!(self.opening.get(&x.device), Some(Opening::Failed)))
            {
                // once for the whole stick, when nothing on it can be read
                out.push(Stick {
                    name: v.model.clone(),
                    folder: None,
                });
            }
        }
        out
    }
}

/// Asks udisks2 to open a volume, read-only. It answers when the volume is open.
fn open(device: &str) -> std::io::Result<Child> {
    Command::new("udisksctl")
        .args(["mount", "--no-user-interaction", "--options", "ro"])
        .arg("--block-device")
        .arg(Path::new("/dev").join(device))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

/// Keeps the returned list up to date for as long as somebody holds it. The list stays empty
/// on systems other than Linux.
pub fn watch() -> Sticks {
    let sticks = Sticks::default();
    let list = Arc::downgrade(&sticks);
    let look = move || {
        let mut w = Watcher::default();
        while let Some(list) = list.upgrade() {
            let mountinfo = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
            let found = w.look(&mountinfo, Path::new("/sys/class/block"));
            *list.lock().unwrap_or_else(PoisonError::into_inner) = found;
            drop(list);
            std::thread::sleep(LOOK_EVERY);
        }
    };
    // without the thread there are no sticks; the program folder still works
    let _ = std::thread::Builder::new()
        .name("sticks".into())
        .spawn(look);
    sticks
}

/// What a folder on a stick holds.
#[derive(Debug, Default)]
pub(crate) struct Listing {
    pub folders: Vec<PathBuf>,
    pub files: Vec<PathBuf>,
}

/// Folders that Windows and Linux keep for themselves.
const SYSTEM: [&str; 3] = ["System Volume Information", "$RECYCLE.BIN", "lost+found"];

/// Runs `work` beside the screen; its result comes through the channel.
pub(crate) fn beside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (to, from) = channel();
    let run = move || {
        let _ = to.send(work());
    };
    // if it does not start, the channel closes and the caller sees that
    let _ = std::thread::Builder::new().name("stick".into()).spawn(run);
    from
}

/// Reads the folder `dir` of a stick.
pub(crate) fn list(dir: PathBuf) -> Receiver<Result<Listing, String>> {
    beside(move || {
        let mut folders = list_folders(&dir).map_err(|e| e.to_string())?;
        folders.retain(|f| !SYSTEM.contains(&name(f)));
        let mut files = list_programs(&dir);
        // a Mac puts a hidden `._part.ngc` beside each `part.ngc`
        files.retain(|f| !name(f).starts_with('.'));
        Ok(Listing { folders, files })
    })
}

/// The largest file that is copied: more would not open in the lathe's memory either.
const LARGEST: u64 = 256 << 20;

/// How bringing a file ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Brought {
    /// The file is in the program folder, under this path. Called files that are neither on
    /// the stick nor in the program folder are named after it.
    Here(PathBuf, Vec<String>),
    /// Other files of these names are there. Nothing was copied.
    Taken(Vec<String>),
    /// Why it did not work. Nothing that was there has changed, unless a rename failed.
    Failed(String),
}

/// Copies `file` and what belongs to it into `to`, the program folder `top` or one below it.
/// Files that are there and differ are replaced only with `replace`.
pub(crate) fn bring(file: PathBuf, top: PathBuf, to: PathBuf, replace: bool) -> Receiver<Brought> {
    beside(move || copy(&file, &top, &to, replace).unwrap_or_else(Brought::Failed))
}

fn read(p: &Path) -> Result<Vec<u8>, String> {
    let fail = |e: std::io::Error| format!("{}: {e}", name(p));
    let f = std::fs::File::open(p).map_err(fail)?;
    if !f.metadata().map_err(fail)?.is_file() {
        return Err(tr!("{} is not a file.", name(p)));
    }
    let mut out = Vec::new();
    f.take(LARGEST + 1).read_to_end(&mut out).map_err(fail)?;
    if out.len() as u64 > LARGEST {
        return Err(tr!("{} is larger than {} MB.", name(p), LARGEST >> 20));
    }
    Ok(out)
}

/// The names of the job files beside the program `file` that name it, and of the other
/// programs of these jobs: one part is often two programs.
fn job_of(file: &Path) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for job in entries(file.parent().unwrap_or(Path::new(""))) {
        let is_job = job
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION));
        if !is_job || name(&job).starts_with('.') {
            continue;
        }
        let text = String::from_utf8_lossy(&read(&job)?).into_owned();
        match Manifest::from_json(&text) {
            Ok(m) if m.setup_for(name(file)).is_some() => {
                out.push(name(&job).to_string());
                for s in m.setups {
                    // a job file from outside must not reach another folder with `../`
                    let f = s.program.file;
                    if Path::new(&f).file_name() == Some(f.as_ref()) && !f.starts_with('.') {
                        out.push(f);
                    }
                }
            }
            // it blocks the program here as it does on the stick (`job::check_program`)
            Err(_) if text.contains(&format!("\"{}\"", name(file))) => {
                out.push(name(&job).to_string());
            }
            _ => {}
        }
    }
    out.retain(|f| f != name(file));
    out.sort();
    out.dedup();
    Ok(out)
}

/// The files that the program `text` calls: `o<name> call` runs `name.ngc`, `o123 call` runs
/// `123.ngc`, in small letters, unless the program holds the subprogram itself (LinuxCNC's
/// documentation, O codes, "Calling Files" and "Comments"). A name that is worked out while
/// the program runs, as in `o[#1] call`, cannot be told.
fn calls(text: &str) -> Vec<String> {
    let (mut called, mut own) = (Vec::new(), Vec::new());
    for line in text.lines() {
        let mut code = String::new();
        let mut inside = false;
        for c in line.chars() {
            match c {
                ')' => inside = false,
                '(' => inside = true,
                ';' if !inside => break,
                c if inside || c.is_whitespace() => {}
                c => code.push(c.to_ascii_lowercase()),
            }
        }
        // a block number or a block delete sign may stand in front
        let code = code.trim_start_matches('/');
        let code = code.strip_prefix('n').map_or(code, |c| {
            c.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
        });
        let Some(code) = code.strip_prefix('o') else {
            continue;
        };
        let (name, word) = match code.strip_prefix('<').and_then(|c| c.split_once('>')) {
            Some(both) => both,
            None => code.split_at(code.find(|c: char| !c.is_ascii_digit()).unwrap_or(0)),
        };
        let fits = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if name.is_empty() || !name.chars().all(fits) {
            continue;
        }
        if word.starts_with("call") {
            called.push(format!("{name}.ngc"));
        } else if word.starts_with("sub") {
            own.push(format!("{name}.ngc"));
        }
    }
    called.retain(|c| !own.contains(c));
    called.sort();
    called.dedup();
    called
}

/// A file's name and what is in it.
type Named = (String, Vec<u8>);

/// The files that the program `text` calls from beside it in the folder `from`, with those they
/// call in turn, and the names of those that are neither there nor in `top`.
fn called(text: &[u8], from: &Path, top: &Path) -> Result<(Vec<Named>, Vec<String>), String> {
    let beside = entries(from);
    let (mut found, mut missing) = (Vec::<Named>::new(), Vec::new());
    let mut to_do = calls(&String::from_utf8_lossy(text));
    while let Some(n) = to_do.pop() {
        if found.iter().any(|(f, _)| *f == n) || missing.contains(&n) {
            continue;
        }
        // sticks do not tell capitals from small letters, LinuxCNC does
        let bytes = match beside.iter().find(|p| name(p).eq_ignore_ascii_case(&n)) {
            Some(p) => read(p)?,
            None if top.join(&n).exists() => continue,
            None => {
                missing.push(n);
                continue;
            }
        };
        to_do.extend(calls(&String::from_utf8_lossy(&bytes)));
        found.push((n, bytes));
    }
    found.sort();
    missing.sort();
    Ok((found, missing))
}

fn copy(file: &Path, top: &Path, to: &Path, replace: bool) -> Result<Brought, String> {
    let from = file.parent().unwrap_or(Path::new(""));
    let mine = to.join(name(file));
    let main = read(file)?;
    // what is there under a name, if anything
    let there = |p: &Path| match p {
        p if p.symlink_metadata().is_err() => Ok(None),
        p => read(p).map(Some),
    };
    let same = there(&mine)?.as_ref() == Some(&main);
    let (subs, missing) = if is_program(file) {
        called(&main, from, top)?
    } else {
        Default::default()
    };
    let mut set: Vec<(PathBuf, Vec<u8>)> = vec![(mine.clone(), main)];
    // LinuxCNC looks for a called file in the program folder, not below it
    set.extend(subs.into_iter().map(|(n, b)| (top.join(n), b)));
    for n in job_of(file)? {
        // a job may name a program that was not put on the stick
        if from.join(&n).exists() {
            let bytes = read(&from.join(&n))?;
            set.push((to.join(n), bytes));
        }
    }
    // the choices for a part and the changes to a scan; those made here stay with a file that
    // is here already
    if !same && (part::is_part(file) || scan::is_scan(file)) {
        let p = if part::is_part(file) {
            part::saved_path(file)
        } else {
            scan::saved_path(file)
        };
        if p.exists() {
            set.push((to.join(name(&p)), read(&p)?));
        }
    }
    let mut taken = Vec::new();
    let mut new = Vec::new();
    for (p, bytes) in set {
        match there(&p)? {
            Some(old) if old == bytes => {}
            Some(_) => {
                taken.push(name(&p).to_string());
                new.push((p, bytes));
            }
            None => new.push((p, bytes)),
        }
    }
    if !taken.is_empty() && !replace {
        return Ok(Brought::Taken(taken));
    }
    put(&new).map(|()| Brought::Here(mine, missing))
}

/// Writes `files`: all of them are written whole before the first takes its name.
fn put(files: &[(PathBuf, Vec<u8>)]) -> Result<(), String> {
    let part = |n: &Path| n.with_file_name(format!("{}.{}.part", name(n), std::process::id()));
    let write = |n: &Path, bytes: &[u8]| {
        std::fs::write(part(n), bytes)?;
        std::fs::File::open(part(n))?.sync_all()
    };
    let result = files
        .iter()
        .try_for_each(|(n, b)| write(n, b).map_err(|e| format!("{}: {e}", name(n))))
        .and_then(|()| {
            files.iter().try_for_each(|(n, _)| {
                std::fs::rename(part(n), n).map_err(|e| format!("{}: {e}", name(n)))
            })
        });
    if result.is_err() {
        for (n, _) in files {
            let _ = std::fs::remove_file(part(n));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("intuigui-stick-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("{e}"));
        dir
    }

    fn write(p: &Path, text: &str) {
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).unwrap_or_else(|e| panic!("{e}"));
        }
        std::fs::write(p, text).unwrap_or_else(|e| panic!("{e}"));
    }

    // Reference: proc_pid_mountinfo(5): its own example line, and "octal escapes" for space,
    // tab, newline and backslash as in proc_pid_mounts(5) and fstab(5).
    #[test]
    fn mounts_are_read_as_the_kernel_writes_them() {
        let text = "36 35 98:0 /mnt1 /mnt2 rw,noatime master:1 - ext3 /dev/root rw,errors=continue\n\
                    40 35 8:17 / /media/a/MY\\040STICK\\134\\303\\244 ro shared:9 - vfat /dev/sdb1 ro\n";
        let m = mounts(text);
        assert_eq!(
            (m[0].number.as_str(), m[0].at.as_path()),
            ("98:0", Path::new("/mnt2"))
        );
        assert_eq!(m[1].at, Path::new("/media/a/MY STICK\\ä"));
    }

    /// Block devices as recorded in `tests/reference/usb`, laid out in a folder: lines of
    /// `path -> target` for a link and `path = content` for a file.
    #[cfg(unix)]
    fn recorded(name: &str) -> (String, PathBuf) {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/reference/usb");
        let read =
            |f: String| std::fs::read_to_string(at.join(&f)).unwrap_or_else(|e| panic!("{f}: {e}"));
        let sys = folder(name);
        for l in read(format!("{name}.sysfs")).lines() {
            if let Some((p, to)) = l.split_once(" -> ") {
                let p = sys.join(p);
                std::fs::create_dir_all(p.parent().unwrap_or(&sys))
                    .and_then(|()| std::os::unix::fs::symlink(to, &p))
                    .unwrap_or_else(|e| panic!("{l}: {e}"));
            } else if let Some((p, text)) = l.split_once(" = ") {
                write(&sys.join(p), text);
            }
        }
        (read(format!("{name}.mountinfo")), sys.join("class/block"))
    }

    // Reference: Linux 6.8 with udisks2 2.10 and three USB sticks, recorded by
    // `scripts/usb_stick_vm.sh`; what is on each stick is known from how the script made it.
    #[cfg(unix)]
    #[test]
    fn sticks_are_found_among_the_devices_of_a_real_kernel() {
        let (mountinfo, class) = recorded("sticks");
        let v = volumes(&mountinfo, &class);
        let mut at: Vec<Option<&Path>> = v.iter().map(|v| v.at.as_deref()).collect();
        // the kernel numbers them as they answer
        at.sort();
        assert_eq!(
            at,
            [
                None,
                Some(Path::new("/media/root/INTUI")),
                Some(Path::new("/media/root/MY STICK")),
            ],
            "{v:?}"
        );
        assert!(v.iter().all(|v| v.model == "QEMU HARDDISK"));
        // the same disk used by the system itself is no stick
        let own = mountinfo.replace("/media/root/INTUI", "/var");
        assert_eq!(volumes(&own, &class).len(), 2);
    }

    // Reference: this system's own udisks2 and kernel. Run by `scripts/usb_stick_vm.sh` in a
    // virtual machine with the sticks named there plugged in.
    #[test]
    #[ignore = "needs USB sticks: scripts/usb_stick_vm.sh"]
    fn sticks_of_this_machine() {
        let sticks = watch();
        for _ in 0..90 {
            std::thread::sleep(LOOK_EVERY);
            let now = now(&sticks);
            println!("sticks: {now:?}");
            if now.len() == 3 {
                break;
            }
        }
        let mut now = now(&sticks);
        now.sort_by(|a, b| a.name.cmp(&b.name));
        let names: Vec<&str> = now.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["INTUI", "MY STICK", "QEMU HARDDISK"]);
        assert_eq!(now[2].folder, None);
        let from = now[0].folder.clone().unwrap_or_default().join("shaft.ngc");
        let to = folder("vm");
        assert_eq!(
            copy(&from, &to, &to, false),
            Ok(Brought::Here(to.join("shaft.ngc"), vec![]))
        );
        assert_eq!(
            std::fs::read(from).ok(),
            std::fs::read(to.join("shaft.ngc")).ok()
        );
    }

    fn job(programs: &[&str]) -> String {
        use intuicam_job::{Clamping, ProgramFile, Setup};
        let mut m = Manifest::new("IntuiCAM", "shaft", "lathe", "C45");
        for (i, p) in programs.iter().enumerate() {
            m.setups.push(Setup {
                number: u8::try_from(i + 1).unwrap_or(1),
                step: intuicam_job::Step::Whole,
                work_offset: None,
                program: ProgramFile::new(*p, b"M30\n", "linuxcnc"),
                blank: String::new(),
                clamping: Clamping {
                    diameter_mm: 20.0,
                    bore_mm: 0.0,
                    length_mm: 50.0,
                    stick_out_mm: 30.0,
                    front_z_mm: 1.0,
                    jaw_face_z_mm: -29.0,
                    stop: None,
                    tailstock: None,
                },
                work_mm: Vec::new(),
                tools: Vec::new(),
                cycle_time_s: 1.0,
                released_unverified: false,
                findings: Vec::new(),
            });
        }
        m.to_json()
    }

    fn files(dir: &Path) -> Vec<String> {
        entries(dir).iter().map(|p| name(p).to_string()).collect()
    }

    // Reference: the file system, and `Manifest::setup_for` for what belongs to a job.
    #[test]
    fn a_program_brings_its_whole_job_and_nothing_else() {
        let dir = folder("job");
        let (from, to) = (dir.join("stick"), dir.join("a/programs"));
        std::fs::create_dir_all(&to).unwrap_or_else(|e| panic!("{e}"));
        for f in ["shaft-1.ngc", "shaft-2.ngc", "other.ngc"] {
            write(&from.join(f), "M30\n");
        }
        // one that is missing on the stick, and one that points out of it
        write(&dir.join("secret.ngc"), "M2\n");
        let names = ["shaft-1.ngc", "shaft-2.ngc", "shaft-3.ngc", "../secret.ngc"];
        write(&from.join("shaft.intuijob"), &job(&names));
        write(&from.join("other.intuijob"), &job(&["other.ngc"]));
        let end = copy(&from.join("shaft-2.ngc"), &to, &to, false);
        assert_eq!(end, Ok(Brought::Here(to.join("shaft-2.ngc"), vec![])));
        assert_eq!(files(&to), ["shaft-1.ngc", "shaft-2.ngc", "shaft.intuijob"]);
        assert_eq!(files(&dir.join("a")), ["programs"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Reference: LinuxCNC's documentation, O codes: "Calling Files", its two examples, the note
    // on small letters, "Subroutines", "Computed O- numbers"; that LinuxCNC finds the copies is
    // tried in `program_run_live.rs`.
    #[test]
    fn called_files_are_told_from_the_text() {
        for (text, files) in [
            ("o<myfile> call", vec!["myfile.ngc"]),
            ("o123 call", vec!["123.ngc"]),
            ("N10 O <MyFile> CALL [1] [#2]", vec!["myfile.ngc"]),
            ("o100 sub\nG1 X1\no100 endsub\no100 call\nM2", vec![]),
            ("(o1 call)\nG0 X1 ; o2 call\no[#1 + 100] call", vec![]),
            ("o101 if [#1 EQ 0]\no101 endif\nM98 P100", vec![]),
        ] {
            assert_eq!(calls(text), files, "{text}");
        }
    }

    // Reference: the same, "The file must be in the directory pointed to by 'PROGRAM_PREFIX'".
    #[test]
    fn a_program_brings_the_files_it_calls() {
        let dir = folder("calls");
        let (from, top) = (dir.join("stick"), dir.join("programs"));
        let to = top.join("Shafts");
        std::fs::create_dir_all(&to).unwrap_or_else(|e| panic!("{e}"));
        write(
            &from.join("main.ngc"),
            "o<groove> call\no<lost> call\no<here> call\nM2\n",
        );
        write(
            &from.join("GROOVE.NGC"),
            "o<groove> sub\no<deep> call\no<groove> endsub\nM2\n",
        );
        write(
            &from.join("deep.ngc"),
            "o<deep> sub\no<groove> call\no<deep> endsub\nM2\n",
        );
        write(&from.join("other.ngc"), "M2\n");
        write(&top.join("here.ngc"), "o<here> sub\no<here> endsub\nM2\n");
        let main = from.join("main.ngc");
        let end = Brought::Here(to.join("main.ngc"), vec!["lost.ngc".into()]);
        assert_eq!(copy(&main, &top, &to, false), Ok(end));
        assert_eq!(files(&to), ["main.ngc"]);
        assert_eq!(
            files(&top),
            ["Shafts", "deep.ngc", "groove.ngc", "here.ngc"]
        );
        // another file of that name is not replaced without being asked
        write(&top.join("deep.ngc"), "M2\n");
        let taken = Brought::Taken(vec!["deep.ngc".into()]);
        assert_eq!(copy(&main, &top, &to, false), Ok(taken));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Reference: the file system: bytes before and after.
    #[test]
    fn nothing_is_replaced_without_being_asked() {
        let dir = folder("replace");
        let (from, to) = (dir.join("stick"), dir.join("programs"));
        write(&from.join("shaft.step"), "new");
        write(&from.join("shaft.step.setup.json"), "from the stick");
        write(&to.join("shaft.step"), "old");
        write(&to.join("shaft.step.setup.json"), "made here");
        let bytes = |n: &str| std::fs::read_to_string(to.join(n)).unwrap_or_default();
        let step = from.join("shaft.step");
        let taken = ["shaft.step", "shaft.step.setup.json"].map(String::from);
        assert_eq!(
            copy(&step, &to, &to, false),
            Ok(Brought::Taken(taken.to_vec()))
        );
        assert_eq!(bytes("shaft.step"), "old");
        assert_eq!(
            copy(&step, &to, &to, true),
            Ok(Brought::Here(to.join("shaft.step"), vec![]))
        );
        assert_eq!(bytes("shaft.step"), "new");
        assert_eq!(bytes("shaft.step.setup.json"), "from the stick");
        // the part is here already: choices made here since then stay
        write(&to.join("shaft.step.setup.json"), "made here");
        assert_eq!(
            copy(&step, &to, &to, false),
            Ok(Brought::Here(to.join("shaft.step"), vec![]))
        );
        assert_eq!(bytes("shaft.step.setup.json"), "made here");
        assert_eq!(files(&to).len(), 2, "no half copies: {:?}", files(&to));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
