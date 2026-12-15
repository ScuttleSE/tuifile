//! The copy of one file, one link or the metadata of one directory.

use std::ffi::OsStr;
use std::fs::{self, File, Metadata, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rustix::fs::{self as rfs, AtFlags, CWD, Gid, RenameFlags, Timestamps, Uid, XattrFlags};
use rustix::io::Errno;

use super::remove::Stamp;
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
pub(crate) struct TempGuard(pub(crate) Option<PathBuf>);

impl TempGuard {
    pub(crate) fn disarm(&mut self) {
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

/// Rename `from` to `to`. Never replace an entry at `to`.
///
/// The function uses `renameat2` with `RENAME_NOREPLACE`. An existing
/// `to` gives [`OpError::Exists`]. When the file system does not support
/// the flag, the function uses [`rename_fallback`].
///
/// A rename that changes only the case of the name works also on a file
/// system that ignores the case. On such a file system, `to` is the same
/// entry as `from`. The function then renames the entry to a temporary
/// name first and then to `to`.
pub fn rename_no_replace(from: &Path, to: &Path) -> Result<(), OpError> {
    match rename_once(from, to) {
        Err(OpError::Exists(p)) if is_case_change(from, to) => {
            case_rename(from, to).map_err(|e| match e {
                OpError::Exists(_) => OpError::Exists(p),
                e => e,
            })
        }
        r => r,
    }
}

#[cfg(test)]
thread_local! {
    /// Tests set it to make `renameat2` look unsupported.
    static NO_RENAMEAT2: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn renameat2_no_replace(from: &Path, to: &Path) -> Result<(), Errno> {
    #[cfg(test)]
    if NO_RENAMEAT2.with(std::cell::Cell::get) {
        return Err(Errno::INVAL);
    }
    rfs::renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE)
}

fn rename_once(from: &Path, to: &Path) -> Result<(), OpError> {
    match renameat2_no_replace(from, to) {
        Ok(()) => Ok(()),
        Err(Errno::EXIST) => Err(OpError::Exists(to.to_path_buf())),
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => rename_fallback(from, to),
        Err(e) => Err(OpError::io("rename", from)(e)),
    }
}

/// Rename without `RENAME_NOREPLACE`. Never replace an entry at `to`.
///
/// For a file, the function makes a hard link `to` and then removes
/// `from`. A hard link fails when `to` exists, thus it has no race. When
/// the file system has no hard links, or for a directory, the function
/// checks that `to` does not exist and then renames. Another program can
/// make `to` between the check and the rename. This race is accepted:
/// the file systems without the flag are rare, and the other program
/// must make the same name in the same moment.
pub(crate) fn rename_fallback(from: &Path, to: &Path) -> Result<(), OpError> {
    let meta = fs::symlink_metadata(from).map_err(OpError::io("rename", from))?;
    if !meta.is_dir() {
        match fs::hard_link(from, to) {
            Ok(()) => return remove_old_name(from, to, &meta),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
                return Err(OpError::Exists(to.to_path_buf()));
            }
            Err(_) => {}
        }
    }
    if fs::symlink_metadata(to).is_ok() {
        return Err(OpError::Exists(to.to_path_buf()));
    }
    fs::rename(from, to).map_err(OpError::io("rename", from))
}

/// Remove `from` after the hard link `to`. When this fails, remove `to`
/// again, so that the entry keeps only its old name.
fn remove_old_name(from: &Path, to: &Path, meta: &Metadata) -> Result<(), OpError> {
    let Err(e) = fs::remove_file(from) else {
        return Ok(());
    };
    let same =
        fs::symlink_metadata(to).is_ok_and(|m| (m.dev(), m.ino()) == (meta.dev(), meta.ino()));
    if same && let Err(e2) = fs::remove_file(to) {
        tracing::warn!("cannot remove the new name {}: {e2}", to.display());
    }
    Err(OpError::io("rename", from)(e))
}

/// True when `to` is `from` with a different case in the same directory,
/// and both names are the same entry.
fn is_case_change(from: &Path, to: &Path) -> bool {
    let (Some(a), Some(b)) = (from.file_name(), to.file_name()) else {
        return false;
    };
    if a == b || from.parent() != to.parent() {
        return false;
    }
    if a.to_string_lossy().to_lowercase() != b.to_string_lossy().to_lowercase() {
        return false;
    }
    match (fs::symlink_metadata(from), fs::symlink_metadata(to)) {
        (Ok(x), Ok(y)) => (x.dev(), x.ino()) == (y.dev(), y.ino()),
        _ => false,
    }
}

/// Rename `from` to a temporary name, then to `to`. When the second
/// rename fails, give the entry its old name again.
fn case_rename(from: &Path, to: &Path) -> Result<(), OpError> {
    let dir = parent_of(from);
    let mut last = None;
    for _ in 0..8 {
        let tmp = temp_path_with(dir, super::RENAME_SUFFIX);
        match rename_once(from, &tmp) {
            Ok(()) => {
                return match rename_once(&tmp, to) {
                    Ok(()) => Ok(()),
                    Err(e) => match rename_once(&tmp, from) {
                        Ok(()) => Err(e),
                        Err(_) => Err(OpError::io("rename", from)(io::Error::other(format!(
                            "{e}. The entry has the temporary name {}",
                            tmp.display()
                        )))),
                    },
                };
            }
            Err(OpError::Exists(p)) => last = Some(OpError::Exists(p)),
            Err(e) => return Err(e),
        }
    }
    Err(last.unwrap_or_else(|| OpError::Exists(to.to_path_buf())))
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
    keep_acl: bool,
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
        if !keep_acl && is_acl(name) {
            continue;
        }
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

/// The metadata that a copy keeps. The default keeps all metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Keep {
    /// Keep the owner and the group, when the user has the permission.
    pub owner: bool,
    /// Keep the permissions and the ACLs. When false, a new file gets
    /// the mode `0o666` without the bits of the umask.
    pub permissions: bool,
    /// Keep the access time and the modification time.
    pub times: bool,
}

impl Default for Keep {
    fn default() -> Self {
        Self {
            owner: true,
            permissions: true,
            times: true,
        }
    }
}

/// True for the extended attributes that hold an ACL.
fn is_acl(name: &OsStr) -> bool {
    use std::os::unix::ffi::OsStrExt;
    name.as_bytes().starts_with(b"system.posix_acl_")
}

/// The umask of the process. The function reads `/proc/self/status`,
/// because a call of `umask` changes the value for all threads.
fn umask() -> u32 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("Umask:"))
                .and_then(|v| u32::from_str_radix(v.trim(), 8).ok())
        })
        .unwrap_or(0o022)
}

/// The mode of a new file when the copy does not keep the permissions.
pub(crate) fn default_file_mode() -> u32 {
    0o666 & !umask()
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
/// The function gives the [`Stamp`] of the source that it copied. When
/// the source changes during the copy, the function gives
/// [`OpError::CheckFailed`].
///
/// The caller must call [`sync_dir`] on the directory of `dst` before it
/// removes the source.
pub fn copy_file(
    src: &Path,
    dst: &Path,
    replace: bool,
    check_content: bool,
    keep: Keep,
    ctl: &Control,
    on_bytes: &mut dyn FnMut(u64),
) -> Result<Stamp, OpError> {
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

    if keep.owner {
        let (uid, gid) = owner(&meta);
        // The owner is kept only when the user has the permission.
        let _ = rfs::fchown(&to, uid, gid);
    }
    let mode = if keep.permissions {
        meta.mode() & 0o7777
    } else {
        default_file_mode()
    };
    to.set_permissions(Permissions::from_mode(mode))
        .map_err(OpError::io("set the permissions of", dst))?;
    copy_xattrs(src, dst, keep.permissions, |name, value| {
        rfs::fsetxattr(&to, name, value, XattrFlags::empty())
    })?;
    if keep.times {
        rfs::futimens(&to, &timestamps(&meta)).map_err(OpError::io("set the time of", dst))?;
    }
    to.sync_all().map_err(OpError::io("sync", dst))?;

    let now = from.metadata().map_err(OpError::io("read", src))?;
    let written = to.metadata().map_err(OpError::io("read", dst))?;
    let stamp = Stamp::of(&meta);
    if written.len() != now.len() || Stamp::of(&now) != stamp {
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
    Ok(stamp)
}

/// Copy the symbolic link `src` to `dst` as a link. Do not follow it.
///
/// The function makes the link with a temporary name and renames it.
/// `keep` selects the owner and the times. A link has no permissions.
pub fn copy_symlink(src: &Path, dst: &Path, replace: bool, keep: Keep) -> Result<(), OpError> {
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
    if keep.owner {
        let (uid, gid) = owner(&meta);
        let _ = rfs::chownat(CWD, &tmp, uid, gid, AtFlags::SYMLINK_NOFOLLOW);
    }
    copy_xattrs(src, dst, keep.permissions, |name, value| {
        rfs::lsetxattr(&tmp, name, value, XattrFlags::empty())
    })?;
    if keep.times {
        let _ = rfs::utimensat(CWD, &tmp, &timestamps(&meta), AtFlags::SYMLINK_NOFOLLOW);
    }
    install(&tmp, dst, replace)?;
    guard.disarm();
    Ok(())
}

/// Copy the metadata of the directory `src` to the directory `dst`. Then
/// call `fsync` on `dst`.
///
/// Call it after the copy of all entries in the directory. A read-only
/// source directory thus does not stop the copy of its entries. `keep`
/// selects the metadata. Without the permissions, `dst` keeps the mode
/// that it got when it was made.
pub fn finish_dir(src: &Path, dst: &Path, keep: Keep) -> Result<(), OpError> {
    // `src` can be a link to a directory when the copy follows links.
    let meta = fs::metadata(src).map_err(OpError::io("read", src))?;
    if keep.owner {
        let (uid, gid) = owner(&meta);
        let _ = rfs::chownat(CWD, dst, uid, gid, AtFlags::SYMLINK_NOFOLLOW);
    }
    copy_xattrs(src, dst, keep.permissions, |name, value| {
        rfs::lsetxattr(dst, name, value, XattrFlags::empty())
    })?;
    if keep.permissions {
        fs::set_permissions(dst, Permissions::from_mode(meta.mode() & 0o7777))
            .map_err(OpError::io("set the permissions of", dst))?;
    }
    if keep.times {
        rfs::utimensat(CWD, dst, &timestamps(&meta), AtFlags::SYMLINK_NOFOLLOW)
            .map_err(OpError::io("set the time of", dst))?;
    }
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

    // Issue 13: a change of the source during the copy gives an error.
    // The function makes no target. The change keeps the size.
    #[test]
    fn source_change_during_the_copy_is_an_error() {
        use std::io::{Seek, SeekFrom};
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a");
        fs::write(&src, vec![1u8; 300_000]).unwrap();
        // An old modification time. The write in the callback sets the
        // current time. Thus the stamp changes also with a coarse clock.
        let old = rfs::Timespec {
            tv_sec: 1_000_000,
            tv_nsec: 0,
        };
        rfs::utimensat(
            CWD,
            &src,
            &Timestamps {
                last_access: old,
                last_modification: old,
            },
            AtFlags::empty(),
        )
        .unwrap();
        let dst = d.path().join("b");
        let mut done = false;
        let r = copy_file(
            &src,
            &dst,
            false,
            false,
            Keep::default(),
            &Control::new(),
            &mut |_| {
                if !done {
                    done = true;
                    let mut f = OpenOptions::new().write(true).open(&src).unwrap();
                    f.seek(SeekFrom::Start(0)).unwrap();
                    f.write_all(b"2").unwrap();
                }
            },
        );
        assert!(matches!(r, Err(OpError::CheckFailed(_))), "{r:?}");
        assert!(!dst.exists());
        let m = fs::metadata(&src).unwrap();
        assert_eq!(m.len(), 300_000);
        assert_ne!(m.mtime(), 1_000_000);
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
        copy_file(
            &src,
            &dst,
            false,
            true,
            Keep::default(),
            &Control::new(),
            &mut |n| bytes += n,
        )
        .unwrap();
        assert_eq!(bytes, data.len() as u64);
        assert_eq!(fs::read(&dst).unwrap(), data);
        let m = fs::metadata(&dst).unwrap();
        assert_eq!(m.mode() & 0o7777, 0o640);
        assert_eq!((m.mtime(), m.mtime_nsec()), (1_000_000, 5));
        assert!(temp_files(d.path()).is_empty());
    }

    #[test]
    fn copy_without_keep_uses_new_metadata() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("a");
        fs::write(&src, b"data").unwrap();
        fs::set_permissions(&src, Permissions::from_mode(0o700)).unwrap();
        let old = rfs::Timespec {
            tv_sec: 1_000_000,
            tv_nsec: 0,
        };
        let ts = Timestamps {
            last_access: old,
            last_modification: old,
        };
        rfs::utimensat(CWD, &src, &ts, AtFlags::empty()).unwrap();
        let keep = Keep {
            owner: false,
            permissions: false,
            times: false,
        };
        let dst = d.path().join("b");
        copy_file(&src, &dst, false, true, keep, &Control::new(), &mut |_| {}).unwrap();
        let m = fs::metadata(&dst).unwrap();
        assert_eq!(m.mode() & 0o7777, default_file_mode());
        assert!(m.mtime() > 1_000_000);
        assert_eq!(m.uid(), rustix::process::geteuid().as_raw());
        assert_eq!(fs::read(&dst).unwrap(), b"data");
        assert!(temp_files(d.path()).is_empty());

        // Only the times: the permissions stay.
        let keep = Keep {
            times: false,
            ..Keep::default()
        };
        let dst = d.path().join("c");
        copy_file(&src, &dst, false, false, keep, &Control::new(), &mut |_| {}).unwrap();
        let m = fs::metadata(&dst).unwrap();
        assert_eq!(m.mode() & 0o7777, 0o700);
        assert!(m.mtime() > 1_000_000);

        let (s, t) = (d.path().join("sd"), d.path().join("td"));
        fs::create_dir(&s).unwrap();
        fs::create_dir(&t).unwrap();
        fs::set_permissions(&s, Permissions::from_mode(0o750)).unwrap();
        rfs::utimensat(CWD, &s, &ts, AtFlags::empty()).unwrap();
        let before = fs::metadata(&t).unwrap().mode() & 0o7777;
        let keep = Keep {
            owner: false,
            permissions: false,
            times: false,
        };
        finish_dir(&s, &t, keep).unwrap();
        let m = fs::metadata(&t).unwrap();
        assert_eq!(m.mode() & 0o7777, before);
        assert!(m.mtime() > 1_000_000);
    }

    #[test]
    fn umask_is_read() {
        assert_eq!(umask() & !0o777, 0);
    }

    #[test]
    fn existing_target_is_not_changed_without_replace() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("a"), d.path().join("b"));
        fs::write(&src, b"new").unwrap();
        fs::write(&dst, b"old").unwrap();
        let r = copy_file(
            &src,
            &dst,
            false,
            false,
            Keep::default(),
            &Control::new(),
            &mut |_| {},
        );
        assert!(matches!(r, Err(OpError::Exists(_))));
        assert_eq!(fs::read(&dst).unwrap(), b"old");
        copy_file(
            &src,
            &dst,
            true,
            false,
            Keep::default(),
            &Control::new(),
            &mut |_| {},
        )
        .unwrap();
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
        let r = copy_file(&src, &dst, true, true, Keep::default(), &ctl, &mut |_| {
            stopper.stop()
        });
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
            Keep::default(),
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
        copy_symlink(&src, &dst, false, Keep::default()).unwrap();
        assert_eq!(fs::read_link(&dst).unwrap(), Path::new("missing-target"));
        assert!(matches!(
            copy_symlink(&src, &dst, false, Keep::default()),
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
            Keep::default(),
            &Control::new(),
            &mut |_| {},
        );
        assert!(matches!(r, Err(OpError::Special(_))), "{r:?}");
        assert!(temp_files(d.path()).is_empty());
    }

    /// The test file system is case-sensitive. Thus the test checks the
    /// normal path only. `rename_onto_a_hard_link_with_other_case_keeps_both_names`
    /// checks the path of a file system that ignores the case.
    #[test]
    fn rename_changes_only_the_case() {
        let d = tempfile::tempdir().unwrap();
        let (a, big) = (d.path().join("a"), d.path().join("A"));
        fs::write(&a, b"data").unwrap();
        rename_no_replace(&a, &big).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(&big).unwrap(), b"data");
        assert!(temp_files(d.path()).is_empty());
    }

    #[test]
    fn rename_onto_a_hard_link_with_other_case_keeps_both_names() {
        // On a file system that ignores the case, `A` is the same entry
        // as `a`. Here `A` is a hard link, which looks the same to the
        // function. Thus the two-step rename runs. Its second step fails
        // and it must keep both names.
        let d = tempfile::tempdir().unwrap();
        let (a, big) = (d.path().join("a"), d.path().join("A"));
        fs::write(&a, b"data").unwrap();
        fs::hard_link(&a, &big).unwrap();
        assert!(is_case_change(&a, &big));
        let r = rename_no_replace(&a, &big);
        assert!(matches!(r, Err(OpError::Exists(_))), "{r:?}");
        assert_eq!(fs::read(&a).unwrap(), b"data");
        assert_eq!(fs::read(&big).unwrap(), b"data");
        assert!(temp_files(d.path()).is_empty());
    }

    #[test]
    fn rename_never_replaces_a_different_entry() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, big) = (d.path().join("a"), d.path().join("b"), d.path().join("A"));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        fs::write(&big, b"A").unwrap();
        assert!(matches!(rename_no_replace(&a, &b), Err(OpError::Exists(_))));
        assert!(matches!(
            rename_no_replace(&a, &big),
            Err(OpError::Exists(_))
        ));
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert_eq!(fs::read(&b).unwrap(), b"b");
        assert_eq!(fs::read(&big).unwrap(), b"A");
    }

    #[test]
    fn case_rename_goes_through_a_temporary_name() {
        let d = tempfile::tempdir().unwrap();
        let (a, big) = (d.path().join("a"), d.path().join("A"));
        fs::write(&a, b"data").unwrap();
        case_rename(&a, &big).unwrap();
        assert_eq!(fs::read(&big).unwrap(), b"data");
        assert!(!a.exists());
        assert!(temp_files(d.path()).is_empty());
    }

    #[test]
    fn fallback_rename_never_replaces() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (d.path().join("a"), d.path().join("b"), d.path().join("c"));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let r = rename_fallback(&a, &b);
        assert!(matches!(r, Err(OpError::Exists(_))), "{r:?}");
        assert_eq!(fs::read(&a).unwrap(), b"a");
        assert_eq!(fs::read(&b).unwrap(), b"b");
        rename_fallback(&a, &c).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(&c).unwrap(), b"a");
        let (x, y) = (d.path().join("x"), d.path().join("y"));
        fs::create_dir(&x).unwrap();
        fs::create_dir(&y).unwrap();
        assert!(matches!(rename_fallback(&x, &y), Err(OpError::Exists(_))));
        assert!(matches!(rename_fallback(&x, &b), Err(OpError::Exists(_))));
        rename_fallback(&x, &d.path().join("z")).unwrap();
        assert!(d.path().join("z").is_dir() && !x.exists());
    }

    #[test]
    fn rename_without_renameat2_uses_the_fallback() {
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                NO_RENAMEAT2.with(|c| c.set(false));
            }
        }
        NO_RENAMEAT2.with(|c| c.set(true));
        let _reset = Reset;
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (d.path().join("a"), d.path().join("b"), d.path().join("c"));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        assert!(matches!(rename_no_replace(&a, &b), Err(OpError::Exists(_))));
        assert_eq!(fs::read(&b).unwrap(), b"b");
        rename_no_replace(&a, &c).unwrap();
        assert!(!a.exists());
        assert_eq!(fs::read(&c).unwrap(), b"a");
        rename_no_replace(&c, &d.path().join("C")).unwrap();
        assert_eq!(fs::read(d.path().join("C")).unwrap(), b"a");
        assert!(temp_files(d.path()).is_empty());
    }

    #[test]
    fn failed_removal_of_the_old_name_removes_the_new_name() {
        if rustix::process::geteuid().is_root() {
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let (src_dir, dst_dir) = (d.path().join("s"), d.path().join("t"));
        fs::create_dir(&src_dir).unwrap();
        fs::create_dir(&dst_dir).unwrap();
        let (from, to) = (src_dir.join("f"), dst_dir.join("f"));
        fs::write(&from, b"data").unwrap();
        let meta = fs::symlink_metadata(&from).unwrap();
        fs::hard_link(&from, &to).unwrap();
        fs::set_permissions(&src_dir, Permissions::from_mode(0o500)).unwrap();
        let r = remove_old_name(&from, &to, &meta);
        fs::set_permissions(&src_dir, Permissions::from_mode(0o700)).unwrap();
        assert!(matches!(r, Err(OpError::Io { .. })), "{r:?}");
        assert_eq!(fs::read(&from).unwrap(), b"data");
        assert!(fs::symlink_metadata(&to).is_err());
    }

    #[test]
    fn finish_dir_copies_mode() {
        let d = tempfile::tempdir().unwrap();
        let (src, dst) = (d.path().join("s"), d.path().join("t"));
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dst).unwrap();
        fs::set_permissions(&src, Permissions::from_mode(0o750)).unwrap();
        finish_dir(&src, &dst, Keep::default()).unwrap();
        assert_eq!(fs::metadata(&dst).unwrap().mode() & 0o7777, 0o750);
    }
}
