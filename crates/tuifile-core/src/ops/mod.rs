//! File operations: copy, move, delete, extract, pack and the transfer
//! to a writable VFS.
//!
//! The functions in this module block. Run them in a blocking task. They
//! obey the rules in "Integrity of files" in `docs/PLAN.md`.

mod compare;
mod copy;
mod extract;
mod multi_rename;
mod pack;
mod plan;
mod remove;
mod run;
mod trash;
mod upload;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub use compare::run_compare;
pub use copy::{
    TEMP_PREFIX, TEMP_SUFFIX, copy_file, copy_symlink, finish_dir, hash_file, rename_no_replace,
    sync_dir,
};
pub use extract::run_extract;
pub use multi_rename::{RENAME_SUFFIX, run_multi_rename};
pub use pack::{PackFormat, run_pack};
pub use plan::{Item, ItemKind, Plan, scan};
pub use remove::run_delete;
pub use run::{
    ConflictChoice, ErrorChoice, Handler, Mode, Options, Progress, Report, free_space,
    run_transfer, run_transfer_by_copy,
};
pub use trash::move_to_trash;
pub use upload::{run_download, run_upload, run_vfs_delete};

/// A stop signal for a job. Clones share the same signal.
#[derive(Debug, Clone, Default)]
pub struct Control {
    stop: Arc<AtomicBool>,
}

impl Control {
    /// Make a new signal. It is not set.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the signal. The job stops at the next check.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// True when the signal is set.
    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// An error of a file operation.
#[derive(Debug)]
pub enum OpError {
    /// A system call failed. `op` is a verb, for example "read".
    Io {
        op: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    /// The user stopped the job.
    Stopped,
    /// The target directory is in the source directory.
    IntoItself { src: PathBuf, dst: PathBuf },
    /// The source and the target are the same entry.
    SameFile(PathBuf),
    /// The target file system does not have sufficient free space.
    NoSpace { needed: u64, free: u64 },
    /// The target is not equal to the source after the copy.
    CheckFailed(PathBuf),
    /// The entry is a special file, for example a device. A copy is not possible.
    Special(PathBuf),
    /// The target exists.
    Exists(PathBuf),
    /// In a merge, the source and the target have the same name but a
    /// different type, for example a file and a directory.
    TypeConflict(PathBuf),
    /// The archive format cannot store the entry, for example a link in a 7z archive.
    Unsupported { what: &'static str, path: PathBuf },
}

impl OpError {
    /// Make a closure that converts an I/O error to an `OpError`.
    pub fn io<E: Into<io::Error>>(op: &'static str, path: &Path) -> impl FnOnce(E) -> OpError {
        let path = path.to_path_buf();
        move |e| OpError::Io {
            op,
            path,
            source: e.into(),
        }
    }
}

impl fmt::Display for OpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            OpError::Io { op, path, source } => {
                write!(f, "Cannot {op} {}: {source}", path.display())
            }
            OpError::Stopped => write!(f, "The job is stopped"),
            OpError::IntoItself { src, dst } => write!(
                f,
                "Cannot copy {} into itself: {}",
                src.display(),
                dst.display()
            ),
            OpError::SameFile(p) => {
                write!(f, "The source and the target are the same: {}", p.display())
            }
            OpError::NoSpace { needed, free } => write!(
                f,
                "Not sufficient free space: {needed} bytes are necessary, {free} bytes are free"
            ),
            OpError::CheckFailed(p) => {
                write!(f, "The target is not equal to the source: {}", p.display())
            }
            OpError::Special(p) => write!(f, "Cannot copy a special file: {}", p.display()),
            OpError::Exists(p) => write!(f, "The target exists: {}", p.display()),
            OpError::TypeConflict(p) => write!(
                f,
                "Cannot merge a file and a directory with the same name: {}",
                p.display()
            ),
            OpError::Unsupported { what, path } => write!(
                f,
                "Cannot store {what} in this archive format: {}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for OpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            OpError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}
