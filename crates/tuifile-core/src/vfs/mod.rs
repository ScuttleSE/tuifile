//! The VFS trait. A VFS gives access to a tree of files.

mod local;
mod search;

use std::fmt;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::mpsc::Receiver;

use crate::entry::Entry;
use crate::location::Location;

pub use local::LocalVfs;
pub(crate) use local::make_entry;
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
    /// The path exists already.
    Exists(PathBuf),
    /// The server reports an error for the path.
    Remote { path: PathBuf, message: String },
    /// The connection is lost or cannot open.
    Connection(String),
    /// The server refuses the login.
    Auth(String),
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
            VfsError::Exists(path) => write!(f, "{}: exists already", path.display()),
            VfsError::Remote { path, message } => {
                write!(f, "{}: {}", path.display(), message)
            }
            VfsError::Connection(message) => write!(f, "connection: {message}"),
            VfsError::Auth(message) => write!(f, "login: {message}"),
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

/// A writer for a new file. It sends the data to the VFS.
///
/// A writer that the caller drops without `finish` leaves a partial
/// file. The caller must delete that file.
#[async_trait]
pub trait VfsWriter: AsyncWrite + Send + Unpin {
    /// Flush the data, call `fsync` when the protocol can, and close
    /// the file.
    async fn finish(self: Box<Self>) -> VfsResult<()>;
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

    /// The server of a remote VFS in the form `host:port`. The host is
    /// in lower case. Two VFS with the same server can show the same
    /// files, for example with two user names.
    fn server(&self) -> Option<String> {
        None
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

    /// The URL of a remote VFS without the path, for example
    /// `sftp://deploy@example.org:2222`. The port is not in the URL
    /// when it is the default port.
    fn url(&self) -> Option<String> {
        None
    }

    /// Return true when the VFS can change files. A remote VFS can.
    fn is_writable(&self) -> bool {
        false
    }

    /// Make a directory.
    async fn create_dir(&self, _path: &Path) -> VfsResult<()> {
        Err(VfsError::Unsupported("create a directory"))
    }

    /// Remove a file or a link. The function does not follow links.
    async fn remove_file(&self, _path: &Path) -> VfsResult<()> {
        Err(VfsError::Unsupported("remove a file"))
    }

    /// Remove an empty directory.
    async fn remove_dir(&self, _path: &Path) -> VfsResult<()> {
        Err(VfsError::Unsupported("remove a directory"))
    }

    /// Rename a path. When `overwrite` is false and `to` exists, the
    /// function returns `VfsError::Exists`.
    async fn rename(&self, _from: &Path, _to: &Path, _overwrite: bool) -> VfsResult<()> {
        Err(VfsError::Unsupported("rename"))
    }

    /// Make a new file and open it for writing. When the file exists,
    /// the function returns `VfsError::Exists`.
    async fn create_new(&self, _path: &Path) -> VfsResult<Box<dyn VfsWriter>> {
        Err(VfsError::Unsupported("write a file"))
    }

    /// Set the modification time and the mode of a path. A `None` value
    /// keeps the old value.
    async fn set_metadata(
        &self,
        _path: &Path,
        _mtime: Option<std::time::SystemTime>,
        _mode: Option<u32>,
    ) -> VfsResult<()> {
        Err(VfsError::Unsupported("set metadata"))
    }

    /// Make a symbolic link `link` that points to `target`.
    async fn symlink(&self, _target: &Path, _link: &Path) -> VfsResult<()> {
        Err(VfsError::Unsupported("make a link"))
    }
}
