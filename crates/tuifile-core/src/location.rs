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

    /// Make a location for a child of this location.
    pub fn join(&self, name: impl AsRef<Path>) -> Location {
        Location {
            vfs: Arc::clone(&self.vfs),
            path: self.path.join(name),
        }
    }

    /// Make the location of the parent. The root has no parent.
    pub fn parent(&self) -> Option<Location> {
        self.path.parent().map(|p| Location {
            vfs: Arc::clone(&self.vfs),
            path: p.to_path_buf(),
        })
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
