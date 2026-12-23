//! Replacing a file in one step, so that a power cut leaves either the old or the new one.

use std::io::Write;
use std::path::Path;

/// Write `text` in place of the file at `path`, which stays the same user's. `mode` is its
/// new access rights (Unix); `None` keeps the old ones.
///
/// # Errors
/// What went wrong; the file is then unchanged.
pub(crate) fn replace(path: &Path, text: &str, mode: Option<u32>) -> std::io::Result<()> {
    // Through a symbolic link, the file itself is changed.
    let path = &path.canonicalize()?;
    let (Some(name), Some(folder)) = (path.file_name(), path.parent()) else {
        return Err(std::io::ErrorKind::InvalidInput.into());
    };
    let old = std::fs::metadata(path)?;
    let part = folder.join(format!(
        ".{}.intuigui-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    let written = (|| {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&part)?;
        file.write_all(text.as_bytes())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt, PermissionsExt};
            let mode = mode.unwrap_or(old.mode());
            // Run with sudo, the file still belongs to the machine's user.
            std::os::unix::fs::fchown(&file, Some(old.uid()), Some(old.gid()))?;
            file.set_permissions(std::fs::Permissions::from_mode(mode))?;
        }
        #[cfg(not(unix))]
        let _ = (mode, old);
        file.sync_all()?;
        std::fs::rename(&part, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}
