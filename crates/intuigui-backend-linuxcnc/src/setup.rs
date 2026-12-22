//! Prepares a machine's LinuxCNC INI file for IntuiGUI (`intuigui --setup FILE`, issue
//! #78): LinuxCNC then starts `linuxcncrsh` with passwords of this machine's own and opens
//! IntuiGUI with them.
//!
//! The lines go into a marked block at the top of the file and nothing else is changed:
//! LinuxCNC takes the first of several `DISPLAY` lines (observed,
//! `docs/bridge/linuxcnc-observed.md`), so the machine's own line stays below, and deleting
//! the block brings the old screen back. `[APPLICATIONS] APP` and the search for programs
//! are described in LinuxCNC's manual, "INI Configuration".

use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

const BEGIN: &str = "# >>> IntuiGUI";
const END: &str = "# <<< IntuiGUI";
/// LinuxCNC 2.9 refuses longer ones (observed, `docs/bridge/linuxcnc-observed.md`). Letters
/// and digits only, so that nothing needs quoting; 62^15 is about 2^89.
const PASSWORD_LENGTH: usize = 15;

/// `ini` with IntuiGUI's block at the top, in place of one an earlier setup wrote.
/// `file_name` is the INI file's own name: LinuxCNC starts applications in its folder.
///
/// # Errors
/// What is wrong with the file, for the person who ran the setup.
pub fn with_block(
    ini: &str,
    file_name: &str,
    connect_password: &str,
    enable_password: &str,
) -> Result<String, String> {
    if file_name.contains(['"', '\'', '\\', '$', '`', '\n']) {
        return Err("the file name has quotes or special characters; rename the file".into());
    }
    let rest = without_block(ini)?;
    if !rest
        .lines()
        .map(str::trim)
        .any(|l| l.starts_with("[EMC]") || l.starts_with("[DISPLAY]") || l.starts_with("#INCLUDE"))
    {
        return Err("this is not a LinuxCNC INI file".into());
    }
    Ok(format!(
        "{BEGIN}: written by `intuigui --setup`; delete up to `{END}` to undo\n\
         [DISPLAY]\n\
         DISPLAY = linuxcncrsh --connectpw {connect_password} --enablepw {enable_password}\n\
         [APPLICATIONS]\n\
         APP = intuigui --linuxcnc --ini \"{file_name}\"\n\
         {END}\n{rest}"
    ))
}

fn without_block(ini: &str) -> Result<String, String> {
    let mut out = String::with_capacity(ini.len());
    let mut inside = false;
    for line in ini.split_inclusive('\n') {
        if line.starts_with(BEGIN) {
            inside = true;
        } else if inside && line.starts_with(END) {
            inside = false;
        } else if !inside {
            out.push_str(line);
        }
    }
    if inside {
        return Err(format!("the line `{END}` is missing; restore it first"));
    }
    Ok(out)
}

fn password() -> std::io::Result<String> {
    const ALPHABET: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut random = std::fs::File::open("/dev/urandom")?;
    let mut out = String::new();
    let mut byte = [0u8; 1];
    while out.len() < PASSWORD_LENGTH {
        random.read_exact(&mut byte)?;
        // 248 = 4 × 62: larger values would make some letters likelier than others.
        if byte[0] < 248 {
            out.push(char::from(ALPHABET[usize::from(byte[0]) % 62]));
        }
    }
    Ok(out)
}

/// Give the INI file at `path` new passwords and make LinuxCNC open IntuiGUI. Afterwards
/// only the file's owner can read it. The file is replaced in one step, so a power cut
/// leaves either the old or the new one.
///
/// # Errors
/// What went wrong; the file is then unchanged.
pub fn prepare(path: &Path) -> Result<(), String> {
    let io = |e: std::io::Error| format!("{}: {e}", path.display());
    // Through a symbolic link, the file itself is changed.
    let path = &path.canonicalize().map_err(io)?;
    let name = path.file_name().and_then(|n| n.to_str());
    let (Some(name), Some(folder)) = (name, path.parent()) else {
        return Err(format!("{}: not a file with a plain name", path.display()));
    };
    let old = std::fs::read_to_string(path).map_err(io)?;
    let new = with_block(
        &old,
        name,
        &password().map_err(io)?,
        &password().map_err(io)?,
    )
    .map_err(|e| format!("{}: {e}", path.display()))?;
    let owner = std::fs::metadata(path).map_err(io)?;
    let part = folder.join(format!(".{name}.intuigui-{}", std::process::id()));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&part)?;
        // Run with sudo, the file still belongs to the machine's user.
        std::os::unix::fs::fchown(&file, Some(owner.uid()), Some(owner.gid()))?;
        file.write_all(new.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&part, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written.map_err(io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rsh::RshConfig;

    const OLD: &str = "#INCLUDE base.inc\n[DISPLAY]\nDISPLAY = axis\n[EMC]\nMACHINE = x\n";

    // No outside reference for the block's wording: regression test. That LinuxCNC starts
    // from such a file with these passwords is checked in `tests/setup.rs`.
    #[test]
    fn the_rest_of_the_file_stays_and_a_second_setup_replaces_the_first() {
        let once = with_block(OLD, "my lathe.ini", "one", "two").unwrap_or_default();
        assert!(once.ends_with(OLD));
        let config = RshConfig::from_ini(&once).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(config.connect_password, "one");
        assert_eq!(config.enable_password.as_deref(), Some("two"));
        let twice = with_block(&once, "my lathe.ini", "three", "four").unwrap_or_default();
        assert!(!twice.contains("one") && twice.ends_with(OLD));
        assert_eq!(twice.matches(BEGIN).count(), 1);
        assert_eq!(without_block(&twice).as_deref(), Ok(OLD));
    }

    // No outside reference: regression test.
    #[test]
    fn a_damaged_block_or_another_file_is_refused() {
        let once = with_block(OLD, "m.ini", "one", "two").unwrap_or_default();
        let damaged = once.replace(END, "#");
        assert!(with_block(&damaged, "m.ini", "a", "b").is_err());
        assert!(with_block("a letter to the bank\n", "m.ini", "a", "b").is_err());
        assert!(with_block(OLD, "$(x).ini", "a", "b").is_err());
    }
}
