//! The plan of a transfer: the list of entries to copy or move.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use std::collections::HashSet;
use std::ffi::OsString;

use super::mask::{NameMask, valid_target_name};
use super::{Control, OpError};

/// The type of one item of a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    /// A regular file.
    File,
    /// A symbolic link. The copy does not follow it.
    Symlink,
    /// The start of a directory. The entries of the directory follow.
    Dir,
    /// The end of a directory. All its entries are before this item.
    DirEnd,
    /// A special file, for example a device or a FIFO.
    Special,
    /// A directory that the scan cannot read.
    Unreadable,
    /// A link to a directory that contains the link. Only a scan that
    /// follows links makes this item. The copy shows an error for it.
    Loop,
}

/// The options of a scan.
#[derive(Debug, Clone, Copy, Default)]
pub struct ScanOptions<'a> {
    /// Copy the entry that a link points to, not the link. A link that
    /// points to no entry stays a link.
    pub follow_links: bool,
    /// The mask for the names of the entries that the user selected.
    pub mask: Option<&'a NameMask>,
}

/// The name of the target of `src`. The mask applies to it.
pub fn target_name(src: &Path, mask: Option<&NameMask>) -> Result<OsString, OpError> {
    let Some(name) = src.file_name() else {
        return Err(OpError::SameFile(src.to_path_buf()));
    };
    let name = match mask {
        Some(m) => m.apply(name),
        None => name.to_os_string(),
    };
    if !valid_target_name(&name) {
        return Err(OpError::BadName(src.to_path_buf()));
    }
    Ok(name)
}

/// Check the targets of all sources before a transfer.
///
/// Give [`OpError::TargetClash`] when a target is a different source,
/// and for a move when two sources have the same target. Such a transfer
/// can replace a source before its copy. A copy with two equal targets
/// asks about the conflict. Give [`OpError::BadName`] when the mask makes
/// an incorrect name.
pub fn check_targets(
    sources: &[PathBuf],
    dest_dir: &Path,
    mask: Option<&NameMask>,
    is_move: bool,
) -> Result<(), OpError> {
    let id = |p: &Path| fs::symlink_metadata(p).ok().map(|m| (m.dev(), m.ino()));
    let ids: Vec<_> = sources.iter().map(|s| id(s)).collect();
    let mut seen = HashSet::new();
    for (i, src) in sources.iter().enumerate() {
        let dst = dest_dir.join(target_name(src, mask)?);
        if !seen.insert(dst.clone()) && is_move {
            return Err(OpError::TargetClash(dst));
        }
        let Some(t) = id(&dst) else {
            continue;
        };
        let other = sources
            .iter()
            .zip(&ids)
            .enumerate()
            .any(|(j, (s, sid))| j != i && (s == &dst || *sid == Some(t)));
        if other && ids[i] != Some(t) {
            return Err(OpError::TargetClash(dst));
        }
    }
    Ok(())
}

/// The metadata of `path`. With `follow`, the metadata of the entry that
/// a link points to. A link that points to no entry gives the metadata of
/// the link.
fn stat(path: &Path, follow: bool) -> io::Result<fs::Metadata> {
    if follow && let Ok(m) = fs::metadata(path) {
        return Ok(m);
    }
    fs::symlink_metadata(path)
}

/// The state of a walk through the directories.
struct Walk<'c> {
    ctl: &'c Control,
    follow: bool,
    /// The device and the inode of each open directory.
    open: Vec<(u64, u64)>,
}

/// One step of a transfer.
#[derive(Debug)]
pub struct Item {
    /// The source path.
    pub src: PathBuf,
    /// The target path.
    pub dst: PathBuf,
    /// The type of the item.
    pub kind: ItemKind,
    /// The size in bytes of a file. Other items have the size 0.
    pub size: u64,
    /// True for an entry that the user selected. False for an entry in a directory.
    pub top: bool,
    /// The error of an [`ItemKind::Unreadable`] item.
    pub error: Option<io::Error>,
    /// The device and the inode of the source at the time of the scan.
    /// A move removes the source only when they did not change.
    pub id: Option<(u64, u64)>,
}

/// The list of items of a transfer, in the order of the copy.
#[derive(Debug, Default)]
pub struct Plan {
    /// The items. A directory is a `Dir` item, its entries, then a `DirEnd` item.
    pub items: Vec<Item>,
    /// The sum of the sizes of the files.
    pub bytes: u64,
    /// The number of files, links and special files.
    pub files: usize,
}

/// True when the directory `dst` is the directory `src` or is in it.
///
/// The function compares the resolved paths. Then it compares the device
/// and the inode of each parent of `dst` with `src`. Thus it also finds a
/// bind mount or a different path to the same directory.
pub(super) fn is_inside(dst: &Path, src: &Path) -> bool {
    let (d, s) = match (fs::canonicalize(dst), fs::canonicalize(src)) {
        (Ok(d), Ok(s)) => (d, s),
        _ => return dst.starts_with(src),
    };
    if d.starts_with(&s) {
        return true;
    }
    let Ok(sm) = fs::metadata(&s) else {
        return false;
    };
    let id = (sm.dev(), sm.ino());
    d.ancestors()
        .filter_map(|a| fs::metadata(a).ok())
        .any(|m| (m.dev(), m.ino()) == id)
}

/// Make the plan to copy `sources` into the directory `dest_dir`.
///
/// The function does not follow symbolic links. It gives
/// [`OpError::IntoItself`] when `dest_dir` is in a source directory and
/// [`OpError::SameFile`] when a target is equal to its source.
pub fn scan(sources: &[PathBuf], dest_dir: &Path, ctl: &Control) -> Result<Plan, OpError> {
    scan_with(sources, dest_dir, ScanOptions::default(), ctl)
}

/// Do the same work as [`scan`] with options. The mask changes only the
/// names of the entries that the user selected. The entries in a
/// directory keep their names.
pub fn scan_with(
    sources: &[PathBuf],
    dest_dir: &Path,
    opts: ScanOptions<'_>,
    ctl: &Control,
) -> Result<Plan, OpError> {
    let mut plan = Plan::default();
    for src in sources {
        let dst = dest_dir.join(target_name(src, opts.mask)?);
        let meta = stat(src, opts.follow_links).map_err(OpError::io("read", src))?;
        if meta.is_dir() && is_inside(dest_dir, src) {
            return Err(OpError::IntoItself {
                src: src.clone(),
                dst: dest_dir.to_path_buf(),
            });
        }
        if let Ok(target) = fs::symlink_metadata(&dst)
            && (target.dev(), target.ino()) == (meta.dev(), meta.ino())
        {
            return Err(OpError::SameFile(src.clone()));
        }
        let start = plan.items.len();
        let mut walk = Walk {
            ctl,
            follow: opts.follow_links,
            open: Vec::new(),
        };
        add(&mut plan, &mut walk, src.clone(), dst, &meta)?;
        plan.items[start].top = true;
        if meta.is_dir()
            && let Some(end) = plan.items.last_mut()
        {
            end.top = true;
        }
    }
    Ok(plan)
}

/// Add one entry and, for a directory, all entries in it.
fn add(
    plan: &mut Plan,
    walk: &mut Walk<'_>,
    src: PathBuf,
    dst: PathBuf,
    meta: &fs::Metadata,
) -> Result<(), OpError> {
    if walk.ctl.is_stopped() {
        return Err(OpError::Stopped);
    }
    let ft = meta.file_type();
    let id = Some((meta.dev(), meta.ino()));
    let item = |kind, size, src, dst| Item {
        src,
        dst,
        kind,
        size,
        top: false,
        error: None,
        id,
    };
    if ft.is_dir() {
        let key = (meta.dev(), meta.ino());
        if walk.open.contains(&key) {
            plan.files += 1;
            plan.items.push(item(ItemKind::Loop, 0, src, dst));
            return Ok(());
        }
        plan.items
            .push(item(ItemKind::Dir, 0, src.clone(), dst.clone()));
        walk.open.push(key);
        let r = scan_dir_walk(plan, walk, &src, &dst);
        walk.open.pop();
        r?;
        plan.items.push(item(ItemKind::DirEnd, 0, src, dst));
        return Ok(());
    }
    let (kind, size) = if ft.is_file() {
        (ItemKind::File, meta.len())
    } else if ft.is_symlink() {
        (ItemKind::Symlink, 0)
    } else {
        (ItemKind::Special, 0)
    };
    // The copy of a file opens the path without following a link. Thus a
    // followed link gets the resolved path.
    let src = if walk.follow
        && ft.is_file()
        && fs::symlink_metadata(&src).is_ok_and(|m| m.is_symlink())
    {
        fs::canonicalize(&src).unwrap_or(src)
    } else {
        src
    };
    plan.files += 1;
    plan.bytes += size;
    plan.items.push(item(kind, size, src, dst));
    Ok(())
}

/// Add the entries of the directory `src`. When the directory cannot be
/// read, add one [`ItemKind::Unreadable`] item. With `follow`, the scan
/// follows links.
pub(super) fn scan_dir_into(
    plan: &mut Plan,
    src: &Path,
    dst: &Path,
    follow: bool,
    ctl: &Control,
) -> Result<(), OpError> {
    let mut walk = Walk {
        ctl,
        follow,
        open: fs::metadata(src)
            .map(|m| vec![(m.dev(), m.ino())])
            .unwrap_or_default(),
    };
    scan_dir_walk(plan, &mut walk, src, dst)
}

fn scan_dir_walk(
    plan: &mut Plan,
    walk: &mut Walk<'_>,
    src: &Path,
    dst: &Path,
) -> Result<(), OpError> {
    let read = fs::read_dir(src).and_then(|it| {
        let mut names = Vec::new();
        for e in it {
            names.push(e?.file_name());
        }
        Ok(names)
    });
    let mut names = match read {
        Ok(n) => n,
        Err(e) => {
            plan.items.push(Item {
                src: src.to_path_buf(),
                dst: dst.to_path_buf(),
                kind: ItemKind::Unreadable,
                size: 0,
                top: false,
                error: Some(e),
                id: None,
            });
            return Ok(());
        }
    };
    names.sort();
    for name in names {
        let s = src.join(&name);
        let meta = match stat(&s, walk.follow) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(OpError::io("read", &s)(e)),
        };
        add(plan, walk, s, dst.join(&name), &meta)?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn plan_order_and_totals() {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("s");
        fs::create_dir_all(s.join("sub")).unwrap();
        fs::write(s.join("a"), b"12345").unwrap();
        fs::write(s.join("sub/b"), b"12").unwrap();
        std::os::unix::fs::symlink("/", s.join("link")).unwrap();
        let t = d.path().join("t");
        fs::create_dir(&t).unwrap();
        let plan = scan(std::slice::from_ref(&s), &t, &Control::new()).unwrap();
        let kinds: Vec<_> = plan.items.iter().map(|i| i.kind).collect();
        use ItemKind::*;
        assert_eq!(kinds, [Dir, File, Symlink, Dir, File, DirEnd, DirEnd]);
        assert_eq!(plan.bytes, 7);
        assert_eq!(plan.files, 3);
        assert_eq!(plan.items[1].dst, t.join("s/a"));
        assert!(plan.items[0].top && plan.items[6].top && !plan.items[5].top);
    }

    #[test]
    fn into_itself_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("s");
        fs::create_dir_all(s.join("inner")).unwrap();
        let r = scan(std::slice::from_ref(&s), &s.join("inner"), &Control::new());
        assert!(matches!(r, Err(OpError::IntoItself { .. })), "{r:?}");
        let r = scan(std::slice::from_ref(&s), &s, &Control::new());
        assert!(matches!(r, Err(OpError::IntoItself { .. })), "{r:?}");
    }

    #[test]
    fn same_file_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("f");
        fs::write(&f, b"x").unwrap();
        let r = scan(std::slice::from_ref(&f), d.path(), &Control::new());
        assert!(matches!(r, Err(OpError::SameFile(_))), "{r:?}");
    }
}
