//! Helpers to make files and directories in places that other users can
//! write to, for example `/tmp`.
//!
//! The helpers never follow a link at the final path. They check the
//! owner and the mode of a directory that they did not make.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

/// The user ID of the process.
fn uid() -> u32 {
    rustix::process::getuid().as_raw()
}

fn no_follow() -> i32 {
    i32::try_from(rustix::fs::OFlags::NOFOLLOW.bits()).unwrap_or(0)
}

/// Make a directory with mode 0700, or check an existing directory.
///
/// The parents of `path` get the default mode. The function returns an
/// error when `path` is a link, when it belongs to another user or when
/// the group or the other users have access to it.
pub fn ensure_private_dir(path: &Path) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e),
    }
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() {
        return Err(io::Error::other(format!(
            "{} is not a directory",
            path.display()
        )));
    }
    if meta.uid() != uid() {
        return Err(io::Error::other(format!(
            "{} belongs to another user",
            path.display()
        )));
    }
    if meta.mode() & 0o077 != 0 {
        return Err(io::Error::other(format!(
            "{} is accessible to other users",
            path.display()
        )));
    }
    Ok(())
}

/// Open a file to append. Make it with mode 0600 when it does not exist.
/// Set mode 0600 on an old file that other users can read.
/// The function fails when `path` is a link.
pub fn open_append_private(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .custom_flags(no_follow())
        .open(path)?;
    let mode = file.metadata()?.mode();
    if mode & 0o077 != 0 {
        file.set_permissions(fs::Permissions::from_mode(mode & 0o700))?;
    }
    Ok(file)
}

/// Make the directory `path` and its parents. The new directory gets
/// mode 0700. An old directory of this user that other users can read
/// also gets mode 0700. Parent directories keep their mode.
pub fn make_private_dir(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() && meta.uid() == uid() && meta.mode() & 0o077 != 0 {
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Remove an old socket at `path`. A path that does not exist is not an
/// error. The function returns an error, and keeps the file, when the
/// file is not a socket or belongs to another user.
pub fn remove_stale_socket(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if !meta.file_type().is_socket() || meta.uid() != uid() {
        return Err(io::Error::other(format!(
            "{} is not a socket of this user",
            path.display()
        )));
    }
    fs::remove_file(path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::os::unix::fs::symlink;

    #[test]
    fn old_open_dir_and_log_become_private() {
        let base = tempfile::tempdir().unwrap();
        let d = base.path().join("state");
        fs::create_dir(&d).unwrap();
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        make_private_dir(&d).unwrap();
        assert_eq!(fs::metadata(&d).unwrap().mode() & 0o777, 0o700);
        let n = base.path().join("new/dir");
        make_private_dir(&n).unwrap();
        assert_eq!(fs::metadata(&n).unwrap().mode() & 0o777, 0o700);
        let log = d.join("tuifile.log");
        fs::write(&log, b"old").unwrap();
        fs::set_permissions(&log, fs::Permissions::from_mode(0o644)).unwrap();
        open_append_private(&log).unwrap();
        assert_eq!(fs::metadata(&log).unwrap().mode() & 0o777, 0o600);
        assert_eq!(fs::read(&log).unwrap(), b"old");
    }

    #[test]
    fn private_dir_is_made_and_checked() {
        let base = tempfile::tempdir().unwrap();
        let d = base.path().join("a/b");
        ensure_private_dir(&d).unwrap();
        assert_eq!(fs::metadata(&d).unwrap().mode() & 0o777, 0o700);
        ensure_private_dir(&d).unwrap();
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(ensure_private_dir(&d).is_err());
    }

    #[test]
    fn private_dir_rejects_link_and_file() {
        let base = tempfile::tempdir().unwrap();
        let real = base.path().join("real");
        fs::create_dir(&real).unwrap();
        let link = base.path().join("link");
        symlink(&real, &link).unwrap();
        assert!(ensure_private_dir(&link).is_err());
        let file = base.path().join("file");
        fs::write(&file, b"").unwrap();
        assert!(ensure_private_dir(&file).is_err());
    }

    #[test]
    fn append_has_mode_0600_and_rejects_link() {
        let base = tempfile::tempdir().unwrap();
        let p = base.path().join("log");
        let mut f = open_append_private(&p).unwrap();
        f.write_all(b"x").unwrap();
        assert_eq!(fs::metadata(&p).unwrap().mode() & 0o777, 0o600);
        let target = base.path().join("target");
        fs::write(&target, b"keep").unwrap();
        let link = base.path().join("planted");
        symlink(&target, &link).unwrap();
        assert!(open_append_private(&link).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"keep");
    }

    #[test]
    fn stale_socket_removal_is_careful() {
        let base = tempfile::tempdir().unwrap();
        let none = base.path().join("none");
        remove_stale_socket(&none).unwrap();
        let file = base.path().join("file");
        fs::write(&file, b"data").unwrap();
        assert!(remove_stale_socket(&file).is_err());
        assert!(file.exists());
        let link = base.path().join("link");
        symlink(&file, &link).unwrap();
        assert!(remove_stale_socket(&link).is_err());
        assert!(file.exists());
        let sock = base.path().join("s");
        let _l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        remove_stale_socket(&sock).unwrap();
        assert!(!sock.exists());
    }
}
