//! The permanent delete of entries.
//!
//! The delete works relative to open directory handles. It opens each
//! directory with `O_NOFOLLOW`. When another process replaces a
//! directory with a symbolic link during the delete, the open fails and
//! the delete removes only the link.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use rustix::fs::{self as rfs, AtFlags, CWD, Dir, FileType, Mode as FileMode, OFlags};
use rustix::io::Errno;

use super::run::{ErrorChoice, Handler, Progress, Report};
use super::{Control, OpError};

struct Deleter<'a> {
    ctl: &'a Control,
    h: &'a mut dyn Handler,
    skip_all: bool,
    progress: Progress,
    report: Report,
    /// The number of overwrite passes before each unlink of a regular
    /// file. 0 is a normal delete.
    passes: u32,
}

struct Stop;

const DIR_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::NOFOLLOW)
    .union(OFlags::CLOEXEC);

fn open_dir<Fd: AsFd>(parent: Fd, name: &OsStr) -> Result<OwnedFd, Errno> {
    rfs::openat(parent, name, DIR_FLAGS, FileMode::empty())
}

fn list(dir: &OwnedFd) -> Result<Vec<OsString>, Errno> {
    let mut names = Vec::new();
    let mut d = Dir::read_from(dir)?;
    while let Some(e) = d.read() {
        let e = e?;
        let n = e.file_name().to_bytes();
        if n != b"." && n != b".." {
            names.push(OsStr::from_bytes(n).to_os_string());
        }
    }
    Ok(names)
}

fn is_dir_at<Fd: AsFd>(parent: Fd, name: &OsStr) -> Result<bool, Errno> {
    let st = rfs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)?;
    Ok(FileType::from_raw_mode(st.st_mode) == FileType::Directory)
}

/// Count the entries and the bytes of the regular files for the
/// progress data. Errors count as 1 entry and 0 bytes.
fn count<Fd: AsFd>(parent: Fd, name: &OsStr, ctl: &Control) -> (usize, u64) {
    if ctl.is_stopped() {
        return (1, 0);
    }
    let Ok(st) = rfs::statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW) else {
        return (1, 0);
    };
    match FileType::from_raw_mode(st.st_mode) {
        FileType::Directory => {}
        FileType::RegularFile => return (1, u64::try_from(st.st_size).unwrap_or(0)),
        _ => return (1, 0),
    }
    let Ok(dir) = open_dir(&parent, name) else {
        return (1, 0);
    };
    list(&dir)
        .map(|names| {
            names
                .iter()
                .map(|n| count(&dir, n, ctl))
                .fold((1, 0), |a, b| (a.0 + b.0, a.1 + b.1))
        })
        .unwrap_or((1, 0))
}

impl Deleter<'_> {
    /// Run `op` until it succeeds, the user skips it or the user stops.
    fn attempt<T>(
        &mut self,
        mut op: impl FnMut() -> Result<T, OpError>,
    ) -> Result<Option<T>, Stop> {
        loop {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            let e = match op() {
                Ok(v) => return Ok(Some(v)),
                Err(e) => e,
            };
            let choice = if self.skip_all {
                ErrorChoice::Skip
            } else {
                self.h.error(&e)
            };
            match choice {
                ErrorChoice::Retry => {}
                ErrorChoice::Skip => {
                    self.report.skipped += 1;
                    return Ok(None);
                }
                ErrorChoice::SkipAll => {
                    self.skip_all = true;
                    self.report.skipped += 1;
                    return Ok(None);
                }
                ErrorChoice::Stop => return Err(Stop),
            }
        }
    }

    /// Delete the entry `name` in the directory `parent`. `path` is the
    /// full path for the messages. Return true when the entry is gone.
    fn delete(&mut self, parent: &OwnedFd, name: &OsStr, path: &Path) -> Result<bool, Stop> {
        self.progress.current = path.to_path_buf();
        self.h.progress(&self.progress);
        let Some(is_dir) =
            self.attempt(|| is_dir_at(parent, name).map_err(OpError::io("read", path)))?
        else {
            self.progress.files_done += 1;
            return Ok(false);
        };
        let mut is_dir = is_dir;
        if is_dir {
            // ELOOP or ENOTDIR: the entry is not a directory now. It is a
            // link or a file. Remove it as a file.
            let opened = self.attempt(|| match open_dir(parent, name) {
                Ok(fd) => Ok(Some(fd)),
                Err(Errno::LOOP | Errno::NOTDIR) => Ok(None),
                Err(e) => Err(OpError::io("read", path)(e)),
            })?;
            match opened {
                None => {
                    self.progress.files_done += 1;
                    return Ok(false);
                }
                Some(None) => is_dir = false,
                Some(Some(dir)) => {
                    let Some(names) =
                        self.attempt(|| list(&dir).map_err(OpError::io("read", path)))?
                    else {
                        self.progress.files_done += 1;
                        return Ok(false);
                    };
                    let mut all = true;
                    for n in &names {
                        all &= self.delete(&dir, n, &path.join(n))?;
                    }
                    if !all {
                        self.progress.files_done += 1;
                        return Ok(false);
                    }
                }
            }
        }
        if !is_dir && self.passes > 0 && !self.wipe(parent, name, path)? {
            self.progress.files_done += 1;
            return Ok(false);
        }
        let flags = if is_dir {
            AtFlags::REMOVEDIR
        } else {
            AtFlags::empty()
        };
        let ok = self
            .attempt(|| rfs::unlinkat(parent, name, flags).map_err(OpError::io("remove", path)))?
            .is_some();
        self.progress.files_done += 1;
        if ok {
            self.report.done += 1;
        }
        Ok(ok)
    }
}

/// The size of the buffer of an overwrite pass.
const WIPE_CHUNK: usize = 1 << 20;

const WIPE_FLAGS: OFlags = OFlags::WRONLY
    .union(OFlags::NOFOLLOW)
    .union(OFlags::NONBLOCK)
    .union(OFlags::NOCTTY)
    .union(OFlags::CLOEXEC);

/// The name of a copy-on-write or log-structured file system with the
/// magic number `magic` from `statfs`. An overwrite on such a file
/// system writes new blocks and keeps the old blocks.
fn copy_on_write_fs(magic: u64) -> Option<&'static str> {
    match magic & 0xffff_ffff {
        0x9123_683e => Some("btrfs"),
        0x2fc1_2fc1 => Some("zfs"),
        0xca45_1a4e => Some("bcachefs"),
        0xf2f5_2010 => Some("f2fs"),
        0x3434 => Some("nilfs2"),
        _ => None,
    }
}

/// Fill `key` with random bytes from the kernel.
fn random_key(key: &mut [u8; 32]) -> Result<(), Errno> {
    let mut done = 0;
    while done < key.len() {
        done += rustix::rand::getrandom(&mut key[done..], rustix::rand::GetRandomFlags::empty())?;
    }
    Ok(())
}

impl Deleter<'_> {
    /// Write over the contents of the regular file `name` before the
    /// unlink. Return true when the unlink can start.
    fn wipe(&mut self, parent: &OwnedFd, name: &OsStr, path: &Path) -> Result<bool, Stop> {
        loop {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            let before = self.progress.bytes_done;
            let e = match self.wipe_once(parent, name, path) {
                Ok(true) => return Ok(true),
                Ok(false) => return Err(Stop),
                Err(e) => e,
            };
            self.progress.bytes_done = before;
            let choice = if self.skip_all {
                ErrorChoice::Skip
            } else {
                self.h.error(&e)
            };
            match choice {
                ErrorChoice::Retry => {}
                ErrorChoice::Skip => {
                    self.report.skipped += 1;
                    return Ok(false);
                }
                ErrorChoice::SkipAll => {
                    self.skip_all = true;
                    self.report.skipped += 1;
                    return Ok(false);
                }
                ErrorChoice::Stop => return Err(Stop),
            }
        }
    }

    /// Do all passes on one file. Return false when the user stopped.
    fn wipe_once(&mut self, parent: &OwnedFd, name: &OsStr, path: &Path) -> Result<bool, OpError> {
        let st = rfs::statat(parent, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(OpError::io("read", path))?;
        if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile {
            // A link, a device or a pipe has no contents to write over.
            return Ok(true);
        }
        let fd = rfs::openat(parent, name, WIPE_FLAGS, FileMode::empty())
            .map_err(OpError::io("open", path))?;
        let fst = rfs::fstat(&fd).map_err(OpError::io("read", path))?;
        if FileType::from_raw_mode(fst.st_mode) != FileType::RegularFile
            || (fst.st_dev, fst.st_ino) != (st.st_dev, st.st_ino)
        {
            return Err(OpError::SourceChanged(path.to_path_buf()));
        }
        if fst.st_nlink > 1 {
            return Err(OpError::HardLinks(path.to_path_buf()));
        }
        let sfs = rfs::fstatfs(&fd).map_err(OpError::io("read", path))?;
        #[allow(clippy::unnecessary_cast)] // The type of f_type changes with the target.
        if let Some(fs) = copy_on_write_fs(sfs.f_type as u64) {
            return Err(OpError::CopyOnWrite {
                path: path.to_path_buf(),
                fs,
            });
        }
        let size = u64::try_from(fst.st_size).unwrap_or(0);
        let mut buf = vec![0u8; WIPE_CHUNK];
        for pass in 1..=self.passes {
            let mut random = if pass < self.passes {
                let mut key = [0u8; 32];
                random_key(&mut key).map_err(OpError::io("read random data for", path))?;
                Some(blake3::Hasher::new_keyed(&key).finalize_xof())
            } else {
                buf.fill(0);
                None
            };
            let mut off = 0u64;
            while off < size {
                if self.ctl.is_stopped() {
                    return Ok(false);
                }
                let n = usize::try_from(size - off).map_or(WIPE_CHUNK, |r| r.min(WIPE_CHUNK));
                let chunk = &mut buf[..n];
                if let Some(x) = &mut random {
                    x.fill(chunk);
                }
                let mut done = 0;
                while done < n {
                    let w = rustix::io::pwrite(&fd, &chunk[done..], off + done as u64)
                        .map_err(OpError::io("write", path))?;
                    if w == 0 {
                        return Err(OpError::io("write", path)(Errno::NOSPC));
                    }
                    done += w;
                }
                off += n as u64;
                self.progress.bytes_done += n as u64;
                self.h.progress(&self.progress);
            }
            rfs::fsync(&fd).map_err(OpError::io("write", path))?;
        }
        Ok(true)
    }
}

/// The state of a regular file at the time of its copy.
///
/// An edit to the same inode changes the size, the modification time or
/// the change time. Thus a move does not remove a source that differs
/// from its copy. The file system can store the times with a coarse
/// clock. Thus an overwrite with the same size in the same clock tick
/// can keep the stamp. An append always changes the size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    dev: u64,
    ino: u64,
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl Stamp {
    /// The stamp of the file with the metadata `m`.
    pub fn of(m: &std::fs::Metadata) -> Self {
        use std::os::unix::fs::MetadataExt;
        Self {
            dev: m.dev(),
            ino: m.ino(),
            size: m.size(),
            mtime: (m.mtime(), m.mtime_nsec()),
            ctime: (m.ctime(), m.ctime_nsec()),
        }
    }

    /// True when `now` is this stamp, or when only the unlinks of the
    /// job changed the file from this stamp to `now`.
    pub(super) fn accepts(&self, now: &Stamp, unlinked: Option<&Unlinked>) -> bool {
        self == now
            || unlinked
                .and_then(|u| u.get(&(self.dev, self.ino)))
                .is_some_and(|chain| chain.last() == Some(now) && chain.contains(self))
    }

    #[allow(clippy::unnecessary_cast)]
    fn of_stat(st: &rfs::Stat) -> Self {
        Self {
            dev: st.st_dev as u64,
            ino: st.st_ino as u64,
            size: st.st_size as u64,
            mtime: (st.st_mtime as i64, st.st_mtime_nsec as i64),
            ctime: (st.st_ctime as i64, st.st_ctime_nsec as i64),
        }
    }
}

/// The stamps of the files that a job unlinked and that keep other hard
/// links. The key is the device and the inode.
///
/// The value is a chain of stamps. Each unlink of the job changes the
/// stamp from one item to the next. The last item is the current stamp.
/// A change by another program starts a new chain. Thus all copies with
/// a stamp in the chain have the current content.
pub(super) type Unlinked = std::collections::HashMap<(u64, u64), Vec<Stamp>>;

/// Remove the one entry `base/rel`. A directory must be empty. The
/// function opens each directory of `rel` with `O_NOFOLLOW`, thus it
/// does not remove an entry through a symbolic link in `rel`.
///
/// When `id` has a device and an inode, the entry must have them. Else
/// the function gives an error and does not remove the entry. When
/// `stamp` has a value, the entry must also have the same [`Stamp`].
///
/// `unlinked` records the stamps of each file that keeps other hard
/// links after the unlink. The unlink changes the change time of these
/// links. A later removal of such a link accepts the current stamp when
/// it is the end of a chain in [`Unlinked`] that contains `stamp`.
pub(super) fn remove_rel(
    base: &Path,
    rel: &Path,
    dir: bool,
    id: Option<(u64, u64)>,
    stamp: Option<Stamp>,
    unlinked: Option<&mut Unlinked>,
) -> Result<(), OpError> {
    let path = base.join(rel);
    let Some(name) = rel.file_name() else {
        return Err(OpError::io("remove", &path)(Errno::INVAL));
    };
    let mut fd = rfs::openat(CWD, base, DIR_FLAGS & !OFlags::NOFOLLOW, FileMode::empty())
        .map_err(OpError::io("remove", &path))?;
    for part in rel.parent().into_iter().flat_map(Path::iter) {
        fd = open_dir(&fd, part).map_err(OpError::io("remove", &path))?;
    }
    // A write between this check and the unlink is possible. No system
    // call removes a file only when it did not change. The time between
    // the check and the unlink is short.
    let mut handle = None;
    if id.is_some() || stamp.is_some() {
        // The handle is for the file that the check accepts. After the
        // unlink, it gives the stamp of the other hard links.
        let h = rfs::openat(
            &fd,
            name,
            OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            FileMode::empty(),
        )
        .map_err(OpError::io("remove", &path))?;
        let now = Stamp::of_stat(&rfs::fstat(&h).map_err(OpError::io("remove", &path))?);
        if id.is_some_and(|id| (now.dev, now.ino) != id)
            || stamp.is_some_and(|s| !s.accepts(&now, unlinked.as_deref()))
        {
            return Err(OpError::io("remove", &path)(io::Error::other(
                "the source changed after the copy",
            )));
        }
        handle = Some((h, now));
    }
    let flags = if dir {
        AtFlags::REMOVEDIR
    } else {
        AtFlags::empty()
    };
    rfs::unlinkat(&fd, name, flags).map_err(OpError::io("remove", &path))?;
    if let (Some((h, before)), Some(u), false) = (handle, unlinked, dir)
        && let Ok(st) = rfs::fstat(&h)
        && st.st_nlink > 0
    {
        let after = Stamp::of_stat(&st);
        let chain = u.entry((after.dev, after.ino)).or_default();
        if (after.size, after.mtime) != (before.size, before.mtime) {
            // Another program changed the file after the check. No copy
            // has this content.
            *chain = vec![after];
        } else {
            if chain.last() != Some(&before) {
                *chain = vec![before];
            }
            chain.push(after);
        }
    }
    Ok(())
}

/// Delete `paths` permanently. The function does not follow symbolic links.
///
/// A directory stays when the job cannot delete an entry in it.
pub fn run_delete(paths: &[PathBuf], ctl: &Control, handler: &mut dyn Handler) -> Report {
    delete_all(paths, 0, ctl, handler)
}

/// Delete `paths` permanently with a secure delete. The job writes
/// over the contents of each regular file `passes` times before it
/// removes the file. The last pass writes zeros. The other passes write
/// random data. The job calls `fsync` after each pass.
///
/// The job does not follow symbolic links. It removes a link, but it
/// does not write to the target of the link. It removes other special
/// files without a write. A file with more than one hard link or a file
/// on a copy-on-write file system gives an error. A value of 0 for
/// `passes` is a normal delete.
pub fn run_secure_delete(
    paths: &[PathBuf],
    passes: u32,
    ctl: &Control,
    handler: &mut dyn Handler,
) -> Report {
    delete_all(paths, passes, ctl, handler)
}

fn delete_all(paths: &[PathBuf], passes: u32, ctl: &Control, handler: &mut dyn Handler) -> Report {
    let mut d = Deleter {
        ctl,
        h: handler,
        skip_all: false,
        progress: Progress::default(),
        report: Report::default(),
        passes,
    };
    let split = |p: &PathBuf| -> Option<(PathBuf, OsString)> {
        let name = p.file_name()?.to_os_string();
        let parent = match p.parent() {
            Some(x) if !x.as_os_str().is_empty() => x.to_path_buf(),
            _ => PathBuf::from("."),
        };
        Some((parent, name))
    };
    for (parent, name) in paths.iter().filter_map(split) {
        let (files, bytes) = match open_dir(CWD, parent.as_os_str()) {
            Ok(fd) => count(&fd, &name, ctl),
            Err(_) => (1, 0),
        };
        d.progress.files_total += files;
        d.progress.bytes_total += bytes.saturating_mul(u64::from(passes));
    }
    let mut parents = std::collections::BTreeSet::new();
    for p in paths {
        let Some((parent, name)) = split(p) else {
            continue;
        };
        let fd = match d
            .attempt(|| open_dir(CWD, parent.as_os_str()).map_err(OpError::io("read", &parent)))
        {
            Ok(Some(fd)) => fd,
            Ok(None) => continue,
            Err(Stop) => {
                d.report.stopped = true;
                break;
            }
        };
        if d.delete(&fd, &name, p).is_err() {
            d.report.stopped = true;
            break;
        }
        parents.insert(parent);
    }
    for parent in parents {
        let _ = super::copy::sync_dir(&parent);
    }
    d.h.progress(&d.progress);
    d.report
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{Stamp, Unlinked, copy_on_write_fs, remove_rel};
    use std::fs;
    use std::io::Write;
    use std::path::Path;

    /// Remove `a` of two hard links. Then run `edit` on `b` and remove
    /// `b`. Return the result of the second removal.
    fn remove_after_edit(edit: impl FnOnce(&Path)) -> (bool, tempfile::TempDir) {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        fs::write(&a, b"same").unwrap();
        fs::hard_link(&a, &b).unwrap();
        let stamp = Stamp::of(&fs::metadata(&a).unwrap());
        let mut unlinked = Unlinked::new();
        let ok = |n: &str, u: &mut Unlinked| {
            remove_rel(d.path(), Path::new(n), false, None, Some(stamp), Some(u)).is_ok()
        };
        assert!(ok("a", &mut unlinked));
        edit(&b);
        let r = ok("b", &mut unlinked);
        (r, d)
    }

    // Issue 28: the second hard link moves when nothing changed.
    #[test]
    fn second_link_is_removed_without_an_edit() {
        let (ok, d) = remove_after_edit(|_| {});
        assert!(ok);
        assert!(fs::read_dir(d.path()).unwrap().next().is_none());
    }

    // Issue 30: an external change starts a new chain. A copy from
    // before the change does not join the chain of later unlinks.
    #[test]
    fn copy_from_before_an_external_change_keeps_its_source() {
        use std::os::unix::fs::MetadataExt;
        let d = tempfile::tempdir().unwrap();
        let p = |n: &str| d.path().join(n);
        fs::write(p("a"), b"old!").unwrap();
        fs::hard_link(p("a"), p("b")).unwrap();
        fs::hard_link(p("a"), p("c")).unwrap();
        let old = Stamp::of(&fs::metadata(p("a")).unwrap());
        let mut u = Unlinked::new();
        let rm = |n: &str, s: Stamp, u: &mut Unlinked| {
            remove_rel(d.path(), Path::new(n), false, None, Some(s), Some(u)).is_ok()
        };
        assert!(rm("a", old, &mut u));
        let before = fs::metadata(p("c")).unwrap();
        let mut f = fs::OpenOptions::new().write(true).open(p("c")).unwrap();
        f.write_all(b"new!").unwrap();
        // Repeat until the coarse clock gives a new change time.
        for _ in 0..1_000_000 {
            f.set_modified(before.modified().unwrap()).unwrap();
            let m = fs::metadata(p("c")).unwrap();
            if (m.ctime(), m.ctime_nsec()) != (before.ctime(), before.ctime_nsec()) {
                break;
            }
        }
        let new = Stamp::of(&fs::metadata(p("c")).unwrap());
        assert_ne!(
            new.ctime,
            (before.ctime(), before.ctime_nsec()),
            "the clock"
        );
        assert!(rm("c", new, &mut u));
        assert!(!rm("b", old, &mut u));
        assert_eq!(fs::read(p("b")).unwrap(), b"new!");
    }

    // Issue 28: an edit after the first unlink keeps the second link.
    #[test]
    fn edit_after_the_first_unlink_keeps_the_second_link() {
        let (ok, d) = remove_after_edit(|b| {
            let mut f = fs::OpenOptions::new().append(true).open(b).unwrap();
            f.write_all(b" edit").unwrap();
        });
        assert!(!ok);
        assert_eq!(fs::read(d.path().join("b")).unwrap(), b"same edit");
    }

    #[test]
    fn copy_on_write_magic_numbers() {
        assert_eq!(copy_on_write_fs(0x9123_683e), Some("btrfs"));
        assert_eq!(copy_on_write_fs(0x2fc1_2fc1), Some("zfs"));
        assert_eq!(copy_on_write_fs(0xffff_ffff_9123_683e), Some("btrfs"));
        assert_eq!(copy_on_write_fs(0xef53), None);
        assert_eq!(copy_on_write_fs(0x0102_1994), None);
    }
}
