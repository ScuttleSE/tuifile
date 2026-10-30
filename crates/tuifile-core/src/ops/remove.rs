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

/// Count the entries for the progress data. Errors count as 1.
fn count<Fd: AsFd>(parent: Fd, name: &OsStr, ctl: &Control) -> usize {
    if ctl.is_stopped() || !is_dir_at(&parent, name).unwrap_or(false) {
        return 1;
    }
    let Ok(dir) = open_dir(&parent, name) else {
        return 1;
    };
    1 + list(&dir)
        .map(|names| names.iter().map(|n| count(&dir, n, ctl)).sum())
        .unwrap_or(0)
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

/// Remove the one entry `base/rel`. A directory must be empty. The
/// function opens each directory of `rel` with `O_NOFOLLOW`, thus it
/// does not remove an entry through a symbolic link in `rel`.
///
/// When `id` has a device and an inode, the entry must have them. Else
/// the function gives an error and does not remove the entry.
pub(super) fn remove_rel(
    base: &Path,
    rel: &Path,
    dir: bool,
    id: Option<(u64, u64)>,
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
    if let Some(id) = id {
        let st = rfs::statat(&fd, name, AtFlags::SYMLINK_NOFOLLOW)
            .map_err(OpError::io("remove", &path))?;
        if (st.st_dev as u64, st.st_ino as u64) != id {
            return Err(OpError::io("remove", &path)(io::Error::other(
                "the source changed after the copy",
            )));
        }
    }
    let flags = if dir {
        AtFlags::REMOVEDIR
    } else {
        AtFlags::empty()
    };
    rfs::unlinkat(&fd, name, flags).map_err(OpError::io("remove", &path))
}

/// Delete `paths` permanently. The function does not follow symbolic links.
///
/// A directory stays when the job cannot delete an entry in it.
pub fn run_delete(paths: &[PathBuf], ctl: &Control, handler: &mut dyn Handler) -> Report {
    let mut d = Deleter {
        ctl,
        h: handler,
        skip_all: false,
        progress: Progress::default(),
        report: Report::default(),
    };
    let split = |p: &PathBuf| -> Option<(PathBuf, OsString)> {
        let name = p.file_name()?.to_os_string();
        let parent = match p.parent() {
            Some(x) if !x.as_os_str().is_empty() => x.to_path_buf(),
            _ => PathBuf::from("."),
        };
        Some((parent, name))
    };
    d.progress.files_total = paths
        .iter()
        .filter_map(split)
        .map(|(parent, name)| match open_dir(CWD, parent.as_os_str()) {
            Ok(fd) => count(&fd, &name, ctl),
            Err(_) => 1,
        })
        .sum();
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
