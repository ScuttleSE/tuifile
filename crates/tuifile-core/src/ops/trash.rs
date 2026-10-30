//! The trash of the freedesktop.org standard (Trash specification 1.0).
//!
//! The move to the trash uses only `rename`. It never copies a file and
//! never removes a file. When the trash is on a different file system,
//! the move fails with an error. Then the user can delete the entry.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use rustix::fs::{CWD, RenameFlags, renameat_with};
use rustix::io::Errno;

use super::OpError;
use super::copy::sync_dir;

/// The home trash: `$XDG_DATA_HOME/Trash` or `~/.local/share/Trash`.
fn home_trash() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(data.join("Trash"))
}

/// The nearest existing directory at or above `p`.
fn existing_ancestor(p: &Path) -> Option<&Path> {
    p.ancestors().find(|a| a.is_dir())
}

/// The top directory of the mount that has `path`.
fn mount_top(path: &Path, dev: u64) -> PathBuf {
    let mut top = path;
    while let Some(parent) = top.parent() {
        match fs::metadata(parent) {
            Ok(m) if m.dev() == dev => top = parent,
            _ => break,
        }
    }
    top.to_path_buf()
}

/// Select the trash directory for an entry on the device `dev`.
fn trash_dir_for(entry_parent: &Path, dev: u64) -> Result<PathBuf, OpError> {
    if let Some(home) = home_trash()
        && let Some(base) = existing_ancestor(&home)
        && fs::metadata(base).is_ok_and(|m| m.dev() == dev)
    {
        return Ok(home);
    }
    let uid = rustix::process::getuid().as_raw();
    let top = mount_top(entry_parent, dev);
    // `$topdir/.Trash/$uid` is valid only when `.Trash` is a directory
    // with the sticky bit and is not a link.
    let shared = top.join(".Trash");
    if let Ok(m) = fs::symlink_metadata(&shared)
        && m.is_dir()
        && m.mode() & 0o1000 != 0
    {
        return Ok(shared.join(uid.to_string()));
    }
    Ok(top.join(format!(".Trash-{uid}")))
}

fn make_dirs(trash: &Path) -> Result<(), OpError> {
    for sub in ["files", "info"] {
        let p = trash.join(sub);
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&p)
            .map_err(OpError::io("make", &p))?;
    }
    Ok(())
}

/// Encode a path for the `Path=` key. Keep the characters that RFC 2396
/// allows in a path. Encode the other bytes as `%XX`.
fn encode_path(p: &Path) -> String {
    let mut out = String::new();
    for &b in p.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Move `path` to the trash. Return the path in the trash.
///
/// The function writes the info file first. The file reserves the name.
/// Then it renames the entry into the trash. When the rename fails, it
/// removes the info file. The entry does not change.
pub fn move_to_trash(path: &Path) -> Result<PathBuf, OpError> {
    move_to_trash_in(path, None)
}

/// Move `path` to the trash `trash`, or to the standard trash when `trash` is `None`.
fn move_to_trash_in(path: &Path, trash: Option<&Path>) -> Result<PathBuf, OpError> {
    let path = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(OpError::io("read", path))?
            .join(path)
    };
    let meta = fs::symlink_metadata(&path).map_err(OpError::io("read", &path))?;
    let parent = path.parent().unwrap_or(Path::new("/"));
    let name = path
        .file_name()
        .ok_or_else(|| OpError::SameFile(path.clone()))?;
    let trash = match trash {
        Some(t) => t.to_path_buf(),
        None => trash_dir_for(parent, meta.dev())?,
    };
    make_dirs(&trash)?;
    let info_dir = trash.join("info");
    let files_dir = trash.join("files");

    let date = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
    let body = format!(
        "[Trash Info]\nPath={}\nDeletionDate={date}\n",
        encode_path(&path)
    );
    for n in 1u32.. {
        let mut stored = name.to_os_string();
        if n > 1 {
            stored.push(format!(".{n}"));
        }
        let mut info_name = stored.clone();
        info_name.push(".trashinfo");
        let info = info_dir.join(&info_name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&info);
        let mut file = match file {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(OpError::io("write", &info)(e)),
        };
        let written = file
            .write_all(body.as_bytes())
            .and_then(|()| file.sync_all());
        if let Err(e) = written {
            let _ = fs::remove_file(&info);
            return Err(OpError::io("write", &info)(e));
        }
        let target = files_dir.join(&stored);
        match renameat_with(CWD, &path, CWD, &target, RenameFlags::NOREPLACE) {
            Ok(()) => {
                let _ = sync_dir(&files_dir);
                let _ = sync_dir(parent);
                return Ok(target);
            }
            Err(Errno::EXIST) => {
                // An entry without an info file has this name. Try the next name.
                let _ = fs::remove_file(&info);
                continue;
            }
            Err(e) => {
                let _ = fs::remove_file(&info);
                let e: io::Error = e.into();
                let e = if e.raw_os_error() == Some(Errno::XDEV.raw_os_error()) {
                    io::Error::other("the trash is on a different file system")
                } else {
                    e
                };
                return Err(OpError::io("move to the trash", &path)(e));
            }
        }
    }
    Err(OpError::Exists(path))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn encode() {
        assert_eq!(encode_path(Path::new("/a b/ä%")), "/a%20b/%C3%A4%25");
    }

    #[test]
    fn trash_on_same_device_uses_rename_and_info() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("doc.txt");
        fs::write(&f, b"x").unwrap();
        // The test uses its own trash. It does not change the trash of the user.
        let trash = d.path().join("T");
        let target = move_to_trash_in(&f, Some(&trash)).unwrap();
        assert_eq!(target, trash.join("files/doc.txt"));
        assert!(!f.exists());
        assert_eq!(fs::read(&target).unwrap(), b"x");
        let info = trash.join("info/doc.txt.trashinfo");
        let text = fs::read_to_string(info).unwrap();
        assert!(
            text.contains(&format!("Path={}", encode_path(&f))),
            "{text}"
        );
        // A second entry with the same name gets a new name.
        fs::write(&f, b"y").unwrap();
        let second = move_to_trash_in(&f, Some(&trash)).unwrap();
        assert_eq!(second, trash.join("files/doc.txt.2"));
    }
}
