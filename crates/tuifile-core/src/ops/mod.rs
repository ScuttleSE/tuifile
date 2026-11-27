//! File operations: copy, move, delete, extract, pack, split, combine
//! and the transfer to a writable VFS.
//!
//! The functions in this module block. Run them in a blocking task. They
//! obey the rules in "Integrity of files" in `docs/PLAN.md`.

mod compare;
mod copy;
mod extract;
mod mask;
mod multi_rename;
mod pack;
mod plan;
mod remove;
mod run;
mod split;
mod trash;
mod upload;

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub use compare::run_compare;
pub use copy::{
    Keep, TEMP_PREFIX, TEMP_SUFFIX, copy_file, copy_symlink, finish_dir, hash_file,
    rename_no_replace, sync_dir,
};
pub use extract::run_extract;
pub use mask::{KEEP_NAME, MaskError, NameMask, valid_target_name};
pub use multi_rename::{RENAME_SUFFIX, run_multi_rename};
pub use pack::{PackFormat, run_pack};
pub use plan::{Item, ItemKind, Plan, ScanOptions, check_targets, scan, scan_with, target_name};
pub use remove::{run_delete, run_secure_delete};
pub use run::{
    ConflictChoice, CopyOptions, ErrorChoice, Handler, Mode, Options, Progress, Report, free_space,
    run_transfer, run_transfer_by_copy,
};
pub use split::{
    CHECKSUM_EXT, Checksums, MAX_PARTS, checksum_for, checksum_name, parse_size, part_count,
    part_name, run_combine, run_split,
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
    /// The name mask makes an incorrect name for the entry, for example
    /// an empty name.
    BadName(PathBuf),
    /// Two entries have the same target, or a target is a different
    /// source. The transfer does not start.
    TargetClash(PathBuf),
    /// A link points to a directory that contains the link.
    LinkLoop(PathBuf),
    /// A split makes more than [`MAX_PARTS`] parts.
    TooManyParts(u64),
    /// The checksum file of a combine is not correct. `reason` tells
    /// the problem.
    ChecksumFile { path: PathBuf, reason: &'static str },
    /// A part in the checksum file does not exist.
    MissingPart(PathBuf),
    /// The BLAKE3 hash of a part or of a combined file is not equal to
    /// the hash in the checksum file.
    ChecksumMismatch(PathBuf),
    /// The source file changed during the job.
    SourceChanged(PathBuf),
    /// A secure delete cannot write over a file with more than one hard
    /// link. The other names keep the data.
    HardLinks(PathBuf),
    /// A secure delete cannot write over a file on a copy-on-write file
    /// system. `fs` is the name of the file system.
    CopyOnWrite { path: PathBuf, fs: &'static str },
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
            OpError::BadName(p) => write!(
                f,
                "The target pattern makes an incorrect name for {}",
                p.display()
            ),
            OpError::TargetClash(p) => write!(
                f,
                "Two entries have the same target, or the target is a different source: {}",
                p.display()
            ),
            OpError::LinkLoop(p) => write!(
                f,
                "The link points to a directory that contains it: {}",
                p.display()
            ),
            OpError::TooManyParts(n) => write!(
                f,
                "The split makes {n} parts. The maximum is {MAX_PARTS}. Use a larger part size"
            ),
            OpError::ChecksumFile { path, reason } => write!(
                f,
                "The checksum file {} is not correct: {reason}",
                path.display()
            ),
            OpError::MissingPart(p) => write!(f, "The part {} does not exist", p.display()),
            OpError::ChecksumMismatch(p) => write!(
                f,
                "The checksum of {} is not correct. The job did not make the target",
                p.display()
            ),
            OpError::SourceChanged(p) => {
                write!(f, "The file {} changed during the job", p.display())
            }
            OpError::HardLinks(p) => write!(
                f,
                "The file {} has more than one hard link. Secure delete cannot remove its data. \
                 Use Delete",
                p.display()
            ),
            OpError::CopyOnWrite { path, fs } => write!(
                f,
                "The file {} is on {fs}, a copy-on-write file system. An overwrite does not \
                 reach the old data. Use Delete",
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
