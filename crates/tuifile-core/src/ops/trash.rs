//! The trash of the freedesktop.org standard (Trash specification 1.0).
//!
//! The move to the trash uses only `rename`. It never copies a file and
//! never removes a file. When the trash is on a different file system,
//! the move fails with an error. Then the user can delete the entry.

use std::ffi::{OsStr, OsString};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use rustix::fs::{CWD, RenameFlags, renameat_with};
use rustix::io::Errno;

use super::OpError;
use super::copy::sync_dir;

/// The maximum number of names to try for one entry.
const MAX_NAMES: u32 = 10_000;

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

/// True when `p` is a directory of the user and not a link. On a shared
/// disk, another user can prepare a link to collect the trashed files.
fn owned_dir(p: &Path, uid: u32) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir() && m.uid() == uid)
}

/// Make the trash directory and its subdirectories. Check each one.
fn make_dirs(trash: &Path) -> Result<(), OpError> {
    let uid = rustix::process::getuid().as_raw();
    for p in [trash.to_path_buf(), trash.join("files"), trash.join("info")] {
        match fs::DirBuilder::new().mode(0o700).create(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(OpError::io("make", &p)(e)),
        }
        if !owned_dir(&p, uid) {
            return Err(OpError::io("use the trash", &p)(io::Error::other(
                "the directory is a link or belongs to a different user",
            )));
        }
    }
    Ok(())
}

/// Select and make the trash directory for an entry on the device `dev`.
/// The order is the order of the specification.
fn prepare_trash(entry_parent: &Path, dev: u64) -> Result<PathBuf, OpError> {
    if let Some(home) = home_trash()
        && let Some(base) = existing_ancestor(&home)
        && fs::metadata(base).is_ok_and(|m| m.dev() == dev)
    {
        if let Some(parent) = home.parent() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)
                .map_err(OpError::io("make", parent))?;
        }
        make_dirs(&home)?;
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
        let t = shared.join(uid.to_string());
        if make_dirs(&t).is_ok() {
            return Ok(t);
        }
    }
    let t = top.join(format!(".Trash-{uid}"));
    make_dirs(&t)?;
    Ok(t)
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

/// The maximum length of a name in bytes on most file systems.
const NAME_MAX: usize = 255;

/// The extension of an info file.
const INFO_EXT: &str = ".trashinfo";

/// The name of try `n` in the trash for the entry `name`.
///
/// The name of the info file must not be longer than [`NAME_MAX`]. Thus
/// the function shortens a long name. The info file keeps the original
/// path. A name in UTF-8 keeps whole characters.
fn stored_name(name: &OsStr, n: u32) -> OsString {
    let suffix = if n > 1 {
        format!(".{n}")
    } else {
        String::new()
    };
    let max = NAME_MAX - INFO_EXT.len() - suffix.len();
    let bytes = name.as_bytes();
    let mut len = bytes.len().min(max);
    if let Ok(text) = std::str::from_utf8(bytes) {
        while !text.is_char_boundary(len) {
            len -= 1;
        }
    }
    let mut stored = OsStr::from_bytes(&bytes[..len]).to_os_string();
    stored.push(suffix);
    stored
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
        Some(t) => {
            make_dirs(t)?;
            t.to_path_buf()
        }
        None => prepare_trash(parent, meta.dev())?,
    };
    let info_dir = trash.join("info");
    let files_dir = trash.join("files");

    let date = chrono::Local::now().format("%Y-%m-%dT%H:%M:%S");
    let body = format!(
        "[Trash Info]\nPath={}\nDeletionDate={date}\n",
        encode_path(&path)
    );
    for n in 1u32..=MAX_NAMES {
        let stored = stored_name(name, n);
        let mut info_name = stored.clone();
        info_name.push(INFO_EXT);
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
        // The info file must be on the disk before the entry moves.
        // Without it, a restore is not possible.
        let written = written.and_then(|()| fs::File::open(&info_dir).and_then(|d| d.sync_all()));
        if let Err(e) = written {
            let _ = fs::remove_file(&info);
            return Err(OpError::io("write", &info)(e));
        }
        let target = files_dir.join(&stored);
        match renameat_with(CWD, &path, CWD, &target, RenameFlags::NOREPLACE) {
            Ok(()) => {
                sync_dir(&files_dir)?;
                sync_dir(parent)?;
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

    // Issue 15: long names fit the limit of 255 bytes with the suffix
    // and the extension. Each info file has the original path and a
    // data file with the same name.
    #[test]
    fn long_names_go_to_the_trash() {
        let d = tempfile::tempdir().unwrap();
        let trash = d.path().join("T");
        let mut stored = Vec::new();
        for len in [245, 246, 255] {
            let name = "a".repeat(len);
            for content in [b"1", b"2", b"3"] {
                let f = d.path().join(&name);
                fs::write(&f, content).unwrap();
                let target = move_to_trash_in(&f, Some(&trash)).unwrap();
                assert!(!f.exists());
                assert_eq!(fs::read(&target).unwrap(), content);
                let n = target.file_name().unwrap().to_os_string();
                assert!(n.len() + ".trashinfo".len() <= 255, "{len}");
                let mut info_name = n.clone();
                info_name.push(INFO_EXT);
                let text = fs::read_to_string(trash.join("info").join(info_name)).unwrap();
                assert!(
                    text.contains(&format!("Path={}\n", encode_path(&f))),
                    "{text}"
                );
                stored.push(n);
            }
        }
        let count = stored.len();
        stored.sort();
        stored.dedup();
        assert_eq!(stored.len(), count);
        assert_eq!(fs::read_dir(trash.join("files")).unwrap().count(), count);
        assert_eq!(fs::read_dir(trash.join("info")).unwrap().count(), count);
    }

    #[test]
    fn stored_names_keep_whole_characters() {
        let name = OsString::from("ä".repeat(123));
        let stored = stored_name(&name, 1);
        assert!(std::str::from_utf8(stored.as_bytes()).is_ok());
        assert!(stored.len() <= 245);
        assert_eq!(stored_name(OsStr::new("doc.txt"), 1), "doc.txt");
        assert_eq!(stored_name(OsStr::new("doc.txt"), 2), "doc.txt.2");
    }

    #[test]
    fn failed_trash_keeps_the_entry() {
        // The trash is a link, for example from another user. The move
        // fails. Nothing deletes the entry: the job asks the user.
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("doc.txt");
        fs::write(&f, b"x").unwrap();
        let real = d.path().join("other");
        fs::create_dir(&real).unwrap();
        let trash = d.path().join("T");
        std::os::unix::fs::symlink(&real, &trash).unwrap();
        let r = move_to_trash_in(&f, Some(&trash));
        assert!(r.is_err(), "{r:?}");
        assert_eq!(fs::read(&f).unwrap(), b"x");
        assert!(fs::read_dir(&real).unwrap().next().is_none());
    }

    #[test]
    fn rename_error_keeps_the_entry_and_removes_the_info_file() {
        // A rename error, for example EXDEV or EACCES, gives an error.
        // The entry stays at its place. The function never copies or
        // deletes.
        if rustix::process::geteuid().is_root() {
            return;
        }
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("doc.txt");
        fs::write(&f, b"x").unwrap();
        let trash = d.path().join("T");
        make_dirs(&trash).unwrap();
        fs::set_permissions(trash.join("files"), fs::Permissions::from_mode(0o500)).unwrap();
        let r = move_to_trash_in(&f, Some(&trash));
        fs::set_permissions(trash.join("files"), fs::Permissions::from_mode(0o700)).unwrap();
        assert!(r.is_err(), "{r:?}");
        assert_eq!(fs::read(&f).unwrap(), b"x");
        assert!(fs::read_dir(trash.join("info")).unwrap().next().is_none());
    }
}
