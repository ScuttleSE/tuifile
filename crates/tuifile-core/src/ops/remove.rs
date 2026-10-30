//! The permanent delete of entries.

use std::fs;
use std::path::{Path, PathBuf};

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

fn count(path: &Path, ctl: &Control) -> usize {
    if ctl.is_stopped() {
        return 0;
    }
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => {
            1 + fs::read_dir(path)
                .map(|it| it.flatten().map(|e| count(&e.path(), ctl)).sum())
                .unwrap_or(0)
        }
        Ok(_) => 1,
        Err(_) => 0,
    }
}

impl Deleter<'_> {
    /// Run `op` until it succeeds, the user skips it or the user stops.
    fn attempt(&mut self, mut op: impl FnMut() -> Result<(), OpError>) -> Result<bool, Stop> {
        loop {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            let e = match op() {
                Ok(()) => return Ok(true),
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

    /// Delete `path`. Return true when it is gone.
    fn delete(&mut self, path: &Path) -> Result<bool, Stop> {
        self.progress.current = path.to_path_buf();
        self.h.progress(&self.progress);
        let mut meta = None;
        if !self.attempt(|| {
            meta = Some(fs::symlink_metadata(path).map_err(OpError::io("read", path))?);
            Ok(())
        })? {
            return Ok(false);
        }
        // `symlink_metadata` does not follow links. A link to a directory
        // is not a directory here. Thus the delete never enters a link.
        let is_dir = meta.is_some_and(|m| m.is_dir());
        if is_dir {
            let mut names: Vec<PathBuf> = Vec::new();
            if !self.attempt(|| {
                names = fs::read_dir(path)
                    .and_then(|it| it.map(|e| e.map(|e| e.path())).collect())
                    .map_err(OpError::io("read", path))?;
                Ok(())
            })? {
                return Ok(false);
            }
            let mut all = true;
            for child in &names {
                all &= self.delete(child)?;
            }
            if !all {
                return Ok(false);
            }
        }
        let ok = self.attempt(|| {
            if is_dir {
                fs::remove_dir(path)
            } else {
                fs::remove_file(path)
            }
            .map_err(OpError::io("remove", path))
        })?;
        self.progress.files_done += 1;
        if ok {
            self.report.done += 1;
        }
        Ok(ok)
    }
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
    d.progress.files_total = paths.iter().map(|p| count(p, ctl)).sum();
    for p in paths {
        if d.delete(p).is_err() {
            d.report.stopped = true;
            break;
        }
    }
    let parents: std::collections::BTreeSet<&Path> =
        paths.iter().filter_map(|p| p.parent()).collect();
    for parent in parents {
        let _ = super::copy::sync_dir(parent);
    }
    d.h.progress(&d.progress);
    d.report
}
