//! The entry type. An entry is one name in a directory.
//!
//! The entry is compact. It does not keep the full path.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The type of an entry.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Dir,
    Symlink,
    Fifo,
    Socket,
    CharDevice,
    BlockDevice,
    Unknown,
}

/// The entry is a symbolic link to a directory.
pub const LINK_TO_DIR: u8 = 1;
/// The name of the entry starts with a dot.
pub const HIDDEN: u8 = 2;
/// The entry is a symbolic link and its target cannot be read.
pub const LINK_BROKEN: u8 = 4;

/// The value of a user or group number that is not known.
const UNKNOWN_ID: u32 = u32::MAX;

/// One name in a directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    name: Box<OsStr>,
    link_target: Option<Box<OsStr>>,
    size: u64,
    mtime_secs: i64,
    mtime_nsec: u32,
    uid: u32,
    gid: u32,
    mode: u16,
    kind: EntryKind,
    flags: u8,
}

impl Entry {
    /// Make an entry from plain values.
    ///
    /// The `mode` has the permission bits and the type bits of `st_mode`.
    pub fn new(
        name: impl Into<Box<OsStr>>,
        kind: EntryKind,
        size: u64,
        mtime_secs: i64,
        mtime_nsec: u32,
        mode: u32,
    ) -> Self {
        let name = name.into();
        let flags = if name.as_bytes().first() == Some(&b'.') {
            HIDDEN
        } else {
            0
        };
        Entry {
            name,
            link_target: None,
            size,
            mtime_secs,
            mtime_nsec,
            uid: UNKNOWN_ID,
            gid: UNKNOWN_ID,
            // The type bits and permission bits of `st_mode` use 16 bits.
            mode: (mode & 0xffff) as u16,
            kind,
            flags,
        }
    }

    /// Set the numbers of the owner and of the group. `None` means that
    /// the number is not known. The value `u32::MAX` also means unknown.
    pub fn with_owner(mut self, uid: Option<u32>, gid: Option<u32>) -> Self {
        self.uid = uid.unwrap_or(UNKNOWN_ID);
        self.gid = gid.unwrap_or(UNKNOWN_ID);
        self
    }

    /// Set a different name. The hidden flag does not change.
    pub fn with_name(mut self, name: impl Into<Box<OsStr>>) -> Self {
        self.name = name.into();
        self
    }

    /// Set the target of a symbolic link.
    pub fn with_link(mut self, target: Option<Box<OsStr>>, link_to_dir: bool) -> Self {
        self.link_target = target;
        if link_to_dir {
            self.flags |= LINK_TO_DIR;
        } else {
            self.flags &= !LINK_TO_DIR;
        }
        self
    }

    /// Set or remove the hidden flag. A search result uses it, because
    /// its name is a path and the first byte does not tell the state.
    pub fn with_hidden(mut self, hidden: bool) -> Self {
        if hidden {
            self.flags |= HIDDEN;
        } else {
            self.flags &= !HIDDEN;
        }
        self
    }

    /// Mark the entry as a link with a missing target or a link loop.
    pub fn with_broken_link(mut self, broken: bool) -> Self {
        if broken {
            self.flags |= LINK_BROKEN;
        } else {
            self.flags &= !LINK_BROKEN;
        }
        self
    }

    /// Make an entry from file system metadata.
    ///
    /// The metadata must not follow symbolic links.
    pub fn from_metadata(
        name: impl Into<Box<OsStr>>,
        meta: &std::fs::Metadata,
        link_target: Option<Box<OsStr>>,
        link_to_dir: bool,
    ) -> Self {
        let mode = meta.mode();
        let kind = match mode & 0o170000 {
            0o100000 => EntryKind::File,
            0o040000 => EntryKind::Dir,
            0o120000 => EntryKind::Symlink,
            0o010000 => EntryKind::Fifo,
            0o140000 => EntryKind::Socket,
            0o020000 => EntryKind::CharDevice,
            0o060000 => EntryKind::BlockDevice,
            _ => EntryKind::Unknown,
        };
        let nsec = u32::try_from(meta.mtime_nsec()).unwrap_or(0);
        Self::new(name, kind, meta.size(), meta.mtime(), nsec, mode)
            .with_link(link_target, link_to_dir)
            .with_owner(Some(meta.uid()), Some(meta.gid()))
    }

    /// The name of the entry.
    pub fn name(&self) -> &OsStr {
        &self.name
    }

    /// The type of the entry.
    pub fn kind(&self) -> EntryKind {
        self.kind
    }

    /// The size in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// The time of the last change of the content.
    pub fn mtime(&self) -> SystemTime {
        match u64::try_from(self.mtime_secs) {
            Ok(s) => UNIX_EPOCH + Duration::new(s, self.mtime_nsec),
            Err(_) => UNIX_EPOCH - Duration::from_secs(self.mtime_secs.unsigned_abs()),
        }
    }

    /// The permission bits and type bits.
    pub fn mode(&self) -> u32 {
        u32::from(self.mode)
    }

    /// The number of the owner. `None` when it is not known, for
    /// example for FTP and for archives.
    pub fn uid(&self) -> Option<u32> {
        (self.uid != UNKNOWN_ID).then_some(self.uid)
    }

    /// The number of the group. `None` when it is not known.
    pub fn gid(&self) -> Option<u32> {
        (self.gid != UNKNOWN_ID).then_some(self.gid)
    }

    /// The target of a symbolic link. Other entries return `None`.
    pub fn link_target(&self) -> Option<&OsStr> {
        self.link_target.as_deref()
    }

    /// Return true for a directory or for a link to a directory.
    pub fn is_dir_like(&self) -> bool {
        self.kind == EntryKind::Dir || (self.flags & LINK_TO_DIR != 0)
    }

    /// Return true for a link with a missing target or a link loop.
    pub fn is_broken_link(&self) -> bool {
        self.flags & LINK_BROKEN != 0
    }

    /// Return true when the name starts with a dot.
    pub fn is_hidden(&self) -> bool {
        self.flags & HIDDEN != 0
    }

    /// The extension of the name. A dot at position 0 does not start one.
    pub fn extension(&self) -> Option<&OsStr> {
        extension_of(&self.name)
    }
}

/// Return the part of `name` after the last dot.
///
/// A dot at position 0 does not start an extension. When the name is a
/// relative path, only the last component counts.
pub(crate) fn extension_of(name: &OsStr) -> Option<&OsStr> {
    let b = name.as_bytes();
    let b = b.rsplit(|&c| c == b'/').next().unwrap_or(b);
    let pos = b.iter().rposition(|&c| c == b'.')?;
    if pos == 0 {
        None
    } else {
        Some(OsStr::from_bytes(&b[pos + 1..]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(name: &str) -> Entry {
        Entry::new(
            Box::<OsStr>::from(OsStr::new(name)),
            EntryKind::File,
            0,
            0,
            0,
            0o644,
        )
    }

    #[test]
    fn size_is_small() {
        assert!(std::mem::size_of::<Entry>() <= 64);
    }

    #[test]
    fn owner_is_unknown_by_default() {
        let x = e("a");
        assert_eq!((x.uid(), x.gid()), (None, None));
        let x = x.with_owner(Some(0), Some(100));
        assert_eq!((x.uid(), x.gid()), (Some(0), Some(100)));
        assert_eq!(x.mode(), 0o644);
    }

    #[test]
    fn extension_cases() {
        assert_eq!(e(".bashrc").extension(), None);
        assert_eq!(e("a.tar.gz").extension(), Some(OsStr::new("gz")));
        assert_eq!(e("noext").extension(), None);
        assert_eq!(e("a.").extension(), Some(OsStr::new("")));
        assert!(e(".x").is_hidden());
        assert!(!e("x").is_hidden());
        assert_eq!(e("a.d/noext").extension(), None);
        assert_eq!(e("a.d/b.rs").extension(), Some(OsStr::new("rs")));
        assert_eq!(e("src/.env").extension(), None);
        assert!(!e(".x").with_hidden(false).is_hidden());
    }

    #[test]
    fn link_flag() {
        let l = e("l").with_link(Some(Box::<OsStr>::from(OsStr::new("d"))), true);
        assert!(l.is_dir_like());
        assert_eq!(l.link_target(), Some(OsStr::new("d")));
        assert!(!l.is_broken_link());
        let b = l.with_broken_link(true);
        assert!(b.is_broken_link());
        assert!(b.is_dir_like());
    }
}
