//! The location type. A location is a VFS and a path.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::vfs::{LocalVfs, Vfs};

/// A path in a VFS.
#[derive(Clone, Debug)]
pub struct Location {
    pub vfs: Arc<dyn Vfs>,
    pub path: PathBuf,
}

impl Location {
    /// Make a location from a VFS and a path.
    pub fn new(vfs: Arc<dyn Vfs>, path: impl Into<PathBuf>) -> Self {
        Location {
            vfs,
            path: path.into(),
        }
    }

    /// Make a location in the local file system.
    pub fn local(path: impl Into<PathBuf>) -> Self {
        Self::new(Arc::new(LocalVfs), path)
    }

    /// Make a location for a child of this location. A child of a
    /// result location is the real location of the result in the VFS of
    /// the search. A child of the stash is the real location of the
    /// entry.
    pub fn join(&self, name: impl AsRef<Path>) -> Location {
        if let Some(s) = self.vfs.search() {
            return s.child(name.as_ref());
        }
        Location {
            vfs: Arc::clone(&self.vfs),
            path: self.path.join(name),
        }
    }

    /// Make the location of the parent. The root has no parent. The
    /// parent of a result location is its start directory in the VFS of
    /// the search. The stash has no parent.
    pub fn parent(&self) -> Option<Location> {
        if let Some(s) = self.vfs.search() {
            if s.is_stash() {
                return None;
            }
            return Some(s.base().clone());
        }
        self.path.parent().map(|p| Location {
            vfs: Arc::clone(&self.vfs),
            path: p.to_path_buf(),
        })
    }

    /// Return true when the location is in the local file system.
    pub fn is_local(&self) -> bool {
        self.vfs.is_local()
    }

    /// Return true when the location is on a remote server.
    pub fn is_remote(&self) -> bool {
        self.vfs.url().is_some()
    }

    /// Make the location of the local file that holds this location.
    ///
    /// A local location gives a copy of itself. A location in an archive
    /// gives the location of the archive file, or of the outer archive
    /// file when archives are nested.
    pub fn local_anchor(&self) -> Location {
        let mut cur = self.clone();
        while !cur.is_local() {
            match cur.vfs.source() {
                Some(s) => cur = s.clone(),
                None => break,
            }
        }
        cur
    }

    /// Make the URL of a remote location. The path has percent codes,
    /// thus `RemoteUrl::parse` gives the same path again. A location that
    /// is not remote gives `None`.
    pub fn url(&self) -> Option<String> {
        let prefix = self.vfs.url()?;
        Some(format!(
            "{prefix}{}",
            crate::remote::url::encode_path(&self.path)
        ))
    }

    /// Make the text that shows the location to the user.
    ///
    /// A location in an archive shows the path of the archive file, then
    /// the path in the archive.
    pub fn display(&self) -> String {
        if let Some(u) = self.vfs.url() {
            return format!("{u}{}", self.path.display());
        }
        match self.vfs.source() {
            None => self.path.display().to_string(),
            Some(source) => {
                let base = source.display();
                let inner = self.path.to_string_lossy();
                let inner = inner.trim_start_matches('/');
                if inner.is_empty() {
                    base
                } else {
                    format!("{}/{}", base.trim_end_matches('/'), inner)
                }
            }
        }
    }
}

impl PartialEq for Location {
    fn eq(&self, other: &Self) -> bool {
        self.vfs.id() == other.vfs.id() && self.path == other.path
    }
}

impl Eq for Location {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::Entry;
    use crate::vfs::{VfsError, VfsResult};
    use tokio::io::AsyncRead;
    use tokio::sync::mpsc::Receiver;

    #[derive(Debug)]
    struct Fake;

    #[async_trait::async_trait]
    impl Vfs for Fake {
        fn id(&self) -> &str {
            "fake"
        }
        fn url(&self) -> Option<String> {
            Some("sftp://u@h:2222".into())
        }
        fn read_dir(&self, _: &Path, _: usize) -> Receiver<VfsResult<Vec<Entry>>> {
            tokio::sync::mpsc::channel(1).1
        }
        async fn metadata(&self, p: &Path) -> VfsResult<Entry> {
            Err(VfsError::NotFound(p.to_path_buf()))
        }
        async fn open_read(&self, p: &Path) -> VfsResult<Box<dyn AsyncRead + Send + Unpin>> {
            Err(VfsError::NotFound(p.to_path_buf()))
        }
    }

    #[test]
    fn remote_display() {
        let l = Location::new(Arc::new(Fake), "/srv/a");
        assert!(l.is_remote());
        assert_eq!(l.display(), "sftp://u@h:2222/srv/a");
        assert_eq!(l.join("b").display(), "sftp://u@h:2222/srv/a/b");
        assert_eq!(
            Location::new(Arc::new(Fake), "/").display(),
            "sftp://u@h:2222/"
        );
        assert!(!Location::local("/a").is_remote());
        assert_eq!(Location::local("/a").display(), "/a");
        assert_eq!(Location::local("/a").url(), None);
        let l = Location::new(Arc::new(Fake), "/srv/100%/a b");
        assert_eq!(l.url().as_deref(), Some("sftp://u@h:2222/srv/100%25/a%20b"));
    }

    #[test]
    fn join_parent_eq() {
        let a = Location::local("/a");
        let b = a.join("b");
        assert_eq!(b.path, PathBuf::from("/a/b"));
        assert_eq!(b.parent(), Some(a.clone()));
        assert_eq!(Location::local("/").parent(), None);
        assert_ne!(a, b);
        assert_eq!(a, Location::local("/a"));
    }
}
