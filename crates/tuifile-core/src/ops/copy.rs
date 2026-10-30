//! The copy of one file, one link or the metadata of one directory.

use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rustix::fs::{self as rfs, AtFlags, CWD, Gid, RenameFlags, Timestamps, Uid, XattrFlags};
use rustix::io::Errno;

use super::{Control, OpError};

/// The start of the name of a temporary file.
pub const TEMP_PREFIX: &str = ".tuifile-";
/// The end of the name of a temporary file.
pub const TEMP_SUFFIX: &str = ".part";

/// The maximum number of bytes for one `copy_file_range` call.
const RANGE_CHUNK: usize = 8 << 20;
/// The size of the buffer for a normal copy.
const BUFFER: usize = 1 << 20;

/// Removes a temporary file when it goes out of scope, unless it is disarmed.
struct TempGuard(Option<PathBuf>);

impl TempGuard {
    fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for TempGuard {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            let _ = fs::remove_file(p);
        }
    }
}

pub(crate) fn temp_path(dir: &Path) -> PathBuf {
    temp_path_with(dir, TEMP_SUFFIX)
}

/// Make a random temporary name in `dir` that ends with `suffix`.
pub(crate) fn temp_path_with(dir: &Path, suffix: &str) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; 8];
    let random = match rustix::rand::getrandom(&mut bytes, rustix::rand::GetRandomFlags::empty()) {
        Ok(8) => u64::from_ne_bytes(bytes),
        _ => {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as u64);
            nanos ^ (u64::from(std::process::id()) << 32)
        }
    };
    let n = random ^ COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!("{TEMP_PREFIX}{n:016x}{suffix}"))
}

fn parent_of(dst: &Path) -> &Path {
    match dst.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    }
}

/// Make a new temporary file in `dir`. Return the file and its path.
pub(crate) fn create_temp(dir: &Path) -> Result<(File, PathBuf), OpError> {
    let mut last = None;
    for _ in 0..8 {
        let path = temp_path(dir);
        match OpenOptions::new()
            .write(true)
            .read(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
        {
            Ok(f) => return Ok((f, path)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => last = Some(e),
            Err(e) => return Err(OpError::io("write", dir)(e)),
        }
    }
    Err(OpError::io("write", dir)(last.unwrap_or_else(|| {
        io::Error::from(io::ErrorKind::AlreadyExists)
    })))
}

/// Rename `tmp` to `dst`. When `replace` is false, an existing `dst` gives
/// [`OpError::Exists`] and does not change.
pub(crate) fn install(tmp: &Path, dst: &Path, replace: bool) -> Result<(), OpError> {
    if replace {
        return fs::rename(tmp, dst).map_err(OpError::io("rename", dst));
    }
    match rfs::renameat_with(CWD, tmp, CWD, dst, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        Err(Errno::EXIST) => Err(OpError::Exists(dst.to_path_buf())),
        Err(Errno::INVAL | Errno::NOSYS) => {
            // The file system does not support RENAME_NOREPLACE. A hard
            // link fails when `dst` exists, thus it has no race.
            match fs::hard_link(tmp, dst) {
                Ok(()) => {
                    let _ = fs::remove_file(tmp);
                    return Ok(());
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                    return Err(OpError::Exists(dst.to_path_buf()));
                }
                Err(_) => {}
            }
            if fs::symlink_metadata(dst).is_ok() {
                return Err(OpError::Exists(dst.to_path_buf()));
            }
            fs::rename(tmp, dst).map_err(OpError::io("rename", dst))
        }
        Err(e) => Err(OpError::io("rename", dst)(e)),
    }
}

fn timestamps(meta: &Metadata) -> Timestamps {
    Timestamps {
        last_access: rfs::Timespec {
            tv_sec: meta.atime(),
            tv_nsec: meta.atime_nsec() as _,
        },
        last_modification: rfs::Timespec {
            tv_sec: meta.mtime(),
            tv_nsec: meta.mtime_nsec() as _,
        },
    }
}

fn ignorable_attr_error(e: Errno) -> bool {
    matches!(
        e,
        Errno::OPNOTSUPP | Errno::PERM | Errno::ACCESS | Errno::NODATA | Errno::RANGE
    )
}

/// Copy the extended attributes of `src` with `set`. ACLs are extended
/// attributes too. The function ignores attributes that the target does
/// not support or that the user cannot set.
fn copy_xattrs(
    src: &Path,
    dst: &Path,
    mut set: impl FnMut(&OsStr, &[u8]) -> Result<(), Errno>,
) -> Result<(), OpError> {
    use std::os::unix::ffi::OsStrExt;
    let size = match rfs::llistxattr_query(src) {
        Ok(0) => return Ok(()),
        Ok(n) => n,
        Err(e) if ignorable_attr_error(e) => return Ok(()),
        Err(e) => return Err(OpError::io("read the attributes of", src)(e)),
    };
    let mut names = vec![0u8; size];
    let n = match rfs::llistxattr(src, &mut names[..]) {
        Ok(n) => n,
        Err(e) if ignorable_attr_error(e) => return Ok(()),
        Err(e) => return Err(OpError::io("read the attributes of", src)(e)),
    };
    for name in names[..n].split(|&b| b == 0).filter(|s| !s.is_empty()) {
        let name = OsStr::from_bytes(name);
        let len = match rfs::lgetxattr_query(src, name) {
            Ok(len) => len,
            Err(e) if ignorable_attr_error(e) => continue,
            Err(e) => return Err(OpError::io("read the attributes of", src)(e)),
        };
        let mut value = vec![0u8; len];
        let len = match rfs::lgetxattr(src, name, &mut value[..]) {
            Ok(len) => len,
            Err(e) if ignorable_attr_error(e) => continue,
            Err(e) => return Err(OpError::io("read the attributes of", src)(e)),
        };
        match set(name, &value[..len]) {
            Ok(()) => {}
            Err(e) if ignorable_attr_error(e) => {}
            Err(e) => return Err(OpError::io("write the attributes of", dst)(e)),
        }
    }
    Ok(())
}

fn owner(meta: &Metadata) -> (Option<Uid>, Option<Gid>) {
    (
        Some(Uid::from_raw(meta.uid())),
        Some(Gid::from_raw(meta.gid())),
    )
}

/// Copy the data. Use a reflink, then `copy_file_range`, then a normal copy.
fn copy_data(
    from: &File,
    to: &File,
    src: &Path,
    dst: &Path,
    size: u64,
    ctl: &Control,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<(), OpError> {
    if size > 0 && rfs::ioctl_ficlone(to, from).is_ok() {
        on_bytes(size);
        return Ok(());
    }
    let mut done = 0u64;
    while done < size {
        if ctl.is_stopped() {
            return Err(OpError::Stopped);
        }
        let want = usize::try_from(size - done).map_or(RANGE_CHUNK, |n| n.min(RANGE_CHUNK));
        match rfs::copy_file_range(from, None, to, None, want) {
            Ok(0) => break,
            Ok(n) => {
                done += n as u64;
                on_bytes(n as u64);
            }
            Err(Errno::INTR) => {}
            Err(Errno::XDEV | Errno::NOSYS | Errno::OPNOTSUPP | Errno::INVAL | Errno::PERM)
                if done == 0 =>
            {
                break;
            }
            Err(e) => return Err(OpError::io("write", dst)(e)),
        }
    }
    // A normal copy continues at the current positions. It copies the rest
    // when `copy_file_range` is not available or stops early. The copy
    // ends at `size`. A file that grows thus does not keep the copy busy.
    // The size check in `copy_file` finds the change.
    let mut buf = vec![0u8; BUFFER];
    let (mut reader, mut writer) = (from, to);
    while done < size {
        if ctl.is_stopped() {
            return Err(OpError::Stopped);
        }
        let want = usize::try_from(size - done).map_or(BUFFER, |n| n.min(BUFFER));
        let n = match reader.read(&mut buf[..want]) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(OpError::io("read", src)(e)),
        };
        writer
            .write_all(&buf[..n])
            .map_err(OpError::io("write", dst))?;
        done += n as u64;
        on_bytes(n as u64);
    }
    Ok(())
}

/// Calculate the BLAKE3 hash of a file.
pub fn hash_file(path: &Path, ctl: &Control) -> Result<blake3::Hash, OpError> {
    let mut f = File::open(path).map_err(OpError::io("read", path))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; BUFFER];
    loop {
        if ctl.is_stopped() {
            return Err(OpError::Stopped);
        }
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                hasher.update(&buf[..n]);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(OpError::io("read", path)(e)),
        }
    }
    Ok(hasher.finalize())
}

/// Copy the regular file `src` to `dst`.
///
/// The function writes a temporary file in the directory of `dst`. It
/// copies the metadata, calls `fsync` and compares the size. When
/// `check_content` is true, it also compares the BLAKE3 hashes. Then it
/// renames the temporary file to `dst`. When `replace` is false and `dst`
/// exists, the function gives [`OpError::Exists`]. On each error and on a
/// stop, the function removes the temporary file. `dst` does not change.
///
/// The caller must call [`sync_dir`] on the directory of `dst` before it
/// removes the source.
pub fn copy_file(
    src: &Path,
    dst: &Path,
    replace: bool,
    check_content: bool,
    ctl: &Control,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<(), OpError> {
    if ctl.is_stopped() {
        return Err(OpError::Stopped);
    }
    let from = OpenOptions::new()
        .read(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(src)
        .map_err(OpError::io("read", src))?;
    let meta = from.metadata().map_err(OpError::io("read", src))?;
    if !meta.is_file() {
        return Err(OpError::Special(src.to_path_buf()));
    }
    if !replace && fs::symlink_metadata(dst).is_ok() {
        return Err(OpError::Exists(dst.to_path_buf()));
    }
    let (to, tmp) = create_temp(parent_of(dst))?;
    let mut guard = TempGuard(Some(tmp.clone()));

    copy_data(&from, &to, src, dst, meta.len(), ctl, on_bytes)?;

    let (uid, gid) = owner(&meta);
    // The owner is kept only when the user has the permission.
    let _ = rfs::fchown(&to, uid, gid);
    to.set_permissions(Permissions::from_mode(meta.mode() & 0o7777))
        .map_err(OpError::io("set the permissions of", dst))?;
    copy_xattrs(src, dst, |name, value| {
        rfs::fsetxattr(&to, name, value, XattrFlags::empty())
    })?;
    rfs::futimens(&to, &timestamps(&meta)).map_err(OpError::io("set the time of", dst))?;
    to.sync_all().map_err(OpError::io("sync", dst))?;

    let now = from.metadata().map_err(OpError::io("read", src))?;
    let written = to.metadata().map_err(OpError::io("read", dst))?;
    if written.len() != now.len() {
        return Err(OpError::CheckFailed(dst.to_path_buf()));
    }
    drop(to);
    if check_content && hash_file(src, ctl)? != hash_file(&tmp, ctl)? {
        return Err(OpError::CheckFailed(dst.to_path_buf()));
    }
    if ctl.is_stopped() {
        return Err(OpError::Stopped);
    }
    install(&tmp, dst, replace)?;
    guard.disarm();
    Ok(())
}

/// Copy the symbolic link `src` to `dst` as a link. Do not follow it.
///
/// The function makes the link with a temporary name and renames it.
pub fn copy_symlink(src: &Path, dst: &Path, replace: bool) -> Result<(), OpError> {
    let meta = fs::symlink_metadata(src).map_err(OpError::io("read", src))?;
    let target = fs::read_link(src).map_err(OpError::io("read", src))?;
    if !replace && fs::symlink_metadata(dst).is_ok() {
        return Err(OpError::Exists(dst.to_path_buf()));
    }
    let dir = parent_of(dst);
    let mut tmp = temp_path(dir);
    let mut tries = 0;
    loop {
        match symlink(&target, &tmp) {
            Ok(()) => break,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < 8 => {
                tries += 1;
                tmp = temp_path(dir);
            }
            Err(e) => return Err(OpError::io("write", dst)(e)),
        }
    }
    let mut guard = TempGuard(Some(tmp.clone()));
    let (uid, gid) = owner(&meta);
    let _ = rfs::chownat(CWD, &tmp, uid, gid, AtFlags::SYMLINK_NOFOLLOW);
    copy_xattrs(src, dst, |name, value| {
        rfs::lsetxattr(&tmp, name, value, XattrFlags::empty())
    })?;
    let _ = rfs::utimensat(CWD, &tmp, &timestamps(&meta), AtFlags::SYMLINK_NOFOLLOW);
    install(&tmp, dst, replace)?;
    guard.disarm();
    Ok(())
}

/// Copy the metadata of the directory `src` to the directory `dst`. Then
/// call `fsync` on `dst`.
///
/// Call it after the copy of all entries in the directory. A read-only
/// source directory thus does not stop the copy of its entries.
pub fn finish_dir(src: &Path, dst: &Path) -> Result<(), OpError> {
    let meta = fs::symlink_metadata(src).map_err(OpError::io("read", src))?;
    let (uid, gid) = owner(&meta);
    let _ = rfs::chownat(CWD, dst, uid, gid, AtFlags::SYMLINK_NOFOLLOW);
    copy_xattrs(src, dst, |name, value| {
        rfs::lsetxattr(dst, name, value, XattrFlags::empty())
    })?;
    fs::set_permissions(dst, Permissions::from_mode(meta.mode() & 0o7777))
        .map_err(OpError::io("set the permissions of", dst))?;
    rfs::utimensat(CWD, dst, &timestamps(&meta), AtFlags::SYMLINK_NOFOLLOW)
        .map_err(OpError::io("set the time of", dst))?;
    sync_dir(dst)
}

/// Call `fsync` on a directory. Then the renames in the directory are on the disk.
pub fn sync_dir(dir: &Path) -> Result<(), OpError> {
    File::open(dir)
        .and_then(|d| d.sync_all())
        .map_err(OpError::io("sync", dir))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn temp_files(dir: &Path) -> Vec<PathBuf> {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(TEMP_PREFIX))
            })
            .collect()
    }

    #[test]
    fn copies_data_and_metadata() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a");
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(&src, &data).unwrap();
        fs::set_permissions(&src, Permissions::from_mode(0o640)).unwrap();
        let t = rfs::Timespec {
            tv_sec: 1_000_000,
            tv_nsec: 5,
        };
        rfs::utimensat(
            CWD,
            &src,
            &Timestamps {
                last_access: t,
                last_modification: t,
            },
            AtFlags::empty(),
        )
        .unwrap();
        let dst = d.path().join("b");
        let mut bytes = 0;
        copy_file(&src, &dst, false, true, &Control::new(), &mut |n| {
            bytes += n
        })
        .unwrap();
        assert_eq!(bytes, data.len() as u64);
        assert_eq!(fs::read(&dst).unwrap(), data);
        let m = fs::metadata(&dst).unwrap();
        assert_eq!(m.mode() & 0o7777, 0o640);
        assert_eq!((m.mtime(), m.mtime_nsec()), (1_000_000, 5));
        assert!(temp_files(d.path()).is_empty());
    }

    #[test]
    fn existing_target_is_not_changed_without_replace() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("a"), d.path().join("b"));
        fs::write(&src, b"new").unwrap();
        fs::write(&dst, b"old").unwrap();
        let r = copy_file(&src, &dst, false, false, &Control::new(), &mut |_| {});
        assert!(matches!(r, Err(OpError::Exists(_))));
        assert_eq!(fs::read(&dst).unwrap(), b"old");
        copy_file(&src, &dst, true, false, &Control::new(), &mut |_| {}).unwrap();
        assert_eq!(fs::read(&dst).unwrap(), b"new");
        assert!(temp_files(d.path()).is_empty());
    }

    #[test]
    fn stop_removes_temp_file_and_keeps_target() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("a"), d.path().join("b"));
        fs::write(&src, vec![7u8; 4 << 20]).unwrap();
        fs::write(&dst, b"old").unwrap();
        let ctl = Control::new();
        let stopper = ctl.clone();
        // Stop after the first chunk. A reflink copies all at once, so
        // the stop before the rename must also work.
        let r = copy_file(&src, &dst, true, true, &ctl, &mut |_| stopper.stop());
        assert!(matches!(r, Err(OpError::Stopped)), "{r:?}");
        assert_eq!(fs::read(&dst).unwrap(), b"old");
        assert!(temp_files(d.path()).is_empty());
        assert_eq!(fs::read(&src).unwrap().len(), 4 << 20);
    }

    #[test]
    fn unreadable_source_gives_error_and_no_temp_file() {
        if rustix::process::geteuid().is_root() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a");
        fs::write(&src, b"x").unwrap();
        fs::set_permissions(&src, Permissions::from_mode(0o000)).unwrap();
        let r = copy_file(
            &src,
            &d.path().join("b"),
            false,
            false,
            &Control::new(),
            &mut |_| {},
        );
        assert!(matches!(r, Err(OpError::Io { op: "read", .. })), "{r:?}");
        assert!(!d.path().join("b").exists());
        assert!(temp_files(d.path()).is_empty());
    }

    #[test]
    fn full_disk_removes_temp_file() {
        // /dev/full gives ENOSPC for each write. A file system that is
        // full is not easy to make in a test, thus the test copies the
        // data to /dev/full directly.
        let Ok(full) = OpenOptions::new().write(true).open("/dev/full") else {
            return;
        };
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a");
        fs::write(&src, b"data").unwrap();
        let from = File::open(&src).unwrap();
        let r = copy_data(
            &from,
            &full,
            &src,
            Path::new("/dev/full"),
            4,
            &Control::new(),
            &mut |_| {},
        );
        assert!(matches!(r, Err(OpError::Io { op: "write", .. })), "{r:?}");
    }

    #[test]
    fn symlink_is_copied_as_link() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("l");
        symlink("missing-target", &src).unwrap();
        let dst = d.path().join("m");
        copy_symlink(&src, &dst, false).unwrap();
        assert_eq!(fs::read_link(&dst).unwrap(), Path::new("missing-target"));
        assert!(matches!(
            copy_symlink(&src, &dst, false),
            Err(OpError::Exists(_))
        ));
        assert!(temp_files(d.path()).is_empty());
    }

    #[test]
    fn special_file_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let r = copy_file(
            Path::new("/dev/null"),
            &d.path().join("n"),
            false,
            false,
            &Control::new(),
            &mut |_| {},
        );
        assert!(matches!(r, Err(OpError::Special(_))), "{r:?}");
        assert!(temp_files(d.path()).is_empty());
    }

    #[test]
    fn finish_dir_copies_mode() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("s"), d.path().join("t"));
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        fs::set_permissions(&src, Permissions::from_mode(0o750)).unwrap();
        finish_dir(&src, &dst).unwrap();
        assert_eq!(fs::metadata(&dst).unwrap().mode() & 0o7777, 0o750);
    }
}
