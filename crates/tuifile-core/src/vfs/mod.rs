//! The VFS trait. A VFS gives access to a tree of files.

mod local;
mod search;

use std::fmt;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use tokio::io::AsyncRead;
use tokio::sync::mpsc::Receiver;

use crate::entry::Entry;
use crate::location::Location;

pub use local::LocalVfs;
pub use search::{SearchState, SearchVfs, hit_entry, relative_name};

/// The default number of entries in a batch.
pub const DEFAULT_BATCH: usize = 1024;

/// The result of a VFS operation.
pub type VfsResult<T> = Result<T, VfsError>;

/// An error of a VFS operation.
#[derive(Debug)]
pub enum VfsError {
    /// An I/O operation failed.
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The path does not exist.
    NotFound(PathBuf),
    /// The VFS does not support the operation.
    Unsupported(&'static str),
    /// The archive has an error, for example a damaged file.
    Archive { path: PathBuf, message: String },
}

impl VfsError {
    /// Make an error from an I/O error. Map "not found" to `NotFound`.
    pub fn from_io(path: &Path, source: std::io::Error) -> Self {
        if source.kind() == std::io::ErrorKind::NotFound {
            VfsError::NotFound(path.to_path_buf())
        } else {
            VfsError::Io {
                path: path.to_path_buf(),
                source,
            }
        }
    }
}

impl fmt::Display for VfsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VfsError::Io { path, source } => write!(f, "{}: {}", path.display(), source),
            VfsError::NotFound(path) => write!(f, "{}: not found", path.display()),
            VfsError::Unsupported(what) => write!(f, "not supported: {what}"),
            VfsError::Archive { path, message } => write!(f, "{}: {}", path.display(), message),
        }
    }
}

impl std::error::Error for VfsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            VfsError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// A tree of files.
#[async_trait]
pub trait Vfs: Send + Sync + fmt::Debug {
    /// The identity of the VFS, for example `local`.
    fn id(&self) -> &str;

    /// The location of the archive file, when the VFS shows an archive.
    fn source(&self) -> Option<&Location> {
        None
    }

    /// The search results, when the VFS shows the results of a search.
    fn search(&self) -> Option<&SearchVfs> {
        None
    }

    /// Return true when the VFS is the local file system.
    fn is_local(&self) -> bool {
        false
    }

    /// Read a directory in a background task.
    ///
    /// The function returns at once. The task sends batches of up to
    /// `batch_size` entries. It sends a batch when the batch is full and
    /// at the end. It stops when the receiver is dropped. When the
    /// directory cannot be opened, the task sends one error.
    fn read_dir(&self, path: &Path, batch_size: usize) -> Receiver<VfsResult<Vec<Entry>>>;

    /// Read the metadata of a path. The function does not follow links.
    async fn metadata(&self, path: &Path) -> VfsResult<Entry>;

    /// Open a file for reading.
    async fn open_read(&self, path: &Path) -> VfsResult<Box<dyn AsyncRead + Send + Unpin>>;
}
