//! The extract runner: a copy from a VFS, for example an archive, to a
//! local directory.
//!
//! The runner writes the entries to a staging directory in the target
//! directory first. It calls `fsync` on each file. Then the transfer
//! runner moves the entries from the staging directory to the target
//! directory. The move uses `rename`, because the two directories are in
//! the same file system. Thus the conflict dialog and the integrity
//! rules of the transfer runner apply. At the end, the runner removes
//! the staging directory.
//!
//! Limits: a directory gets the permissions of the archive plus the
//! owner permissions. It does not get the modification time. When an
//! extracted directory goes into a directory that exists, the transfer
//! runner copies its content again. The runner writes the target of
//! a link without a check, but it never writes through a link.

use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use tokio::io::AsyncReadExt;
use tokio::runtime::Handle;

use super::copy::{sync_dir, temp_path};
use super::run::{ErrorChoice, Handler, Mode, Options, Progress, Report, free_space, run_transfer};
use super::{Control, OpError};
use crate::entry::{Entry, EntryKind};
use crate::location::Location;
use crate::vfs::{DEFAULT_BATCH, VfsError};

/// The size of the read buffer.
const BUFFER: usize = 256 * 1024;

/// One entry to extract.
struct Item {
    /// The source.
    location: Location,
    /// The path in the staging directory, relative.
    rel: PathBuf,
    /// The metadata of the source.
    entry: Entry,
}

pub(super) fn vfs_error(op: &'static str, path: &Path) -> impl FnOnce(VfsError) -> OpError {
    let path = path.to_path_buf();
    move |e| OpError::Io {
        op,
        path,
        source: std::io::Error::other(e.to_string()),
    }
}

/// A name from a VFS is safe when it is one normal path component.
///
/// The check is a second line of defence. It makes sure that
/// `stage.join(rel)` stays in the staging directory.
fn is_plain_name(name: &std::ffi::OsStr) -> bool {
    let mut parts = Path::new(name).components();
    matches!(
        (parts.next(), parts.next()),
        (Some(std::path::Component::Normal(n)), None) if n == name
    ) && !name.as_encoded_bytes().contains(&0)
}

/// Read the tree of each source. Directories come before their content.
fn plan(rt: &Handle, sources: &[Location], ctl: &Control) -> Result<Vec<Item>, OpError> {
    let mut items = Vec::new();
    for src in sources {
        let entry = rt
            .block_on(src.vfs.metadata(&src.path))
            .map_err(vfs_error("read", &src.path))?;
        let name = src
            .path
            .file_name()
            .filter(|n| is_plain_name(n))
            .map_or_else(|| PathBuf::from("archive"), PathBuf::from);
        let mut stack = vec![Item {
            location: src.clone(),
            rel: name,
            entry,
        }];
        while let Some(item) = stack.pop() {
            if ctl.is_stopped() {
                return Err(OpError::Stopped);
            }
            if item.entry.kind() == EntryKind::Dir {
                let mut rx = item
                    .location
                    .vfs
                    .read_dir(&item.location.path, DEFAULT_BATCH);
                let mut children = Vec::new();
                while let Some(batch) = rx.blocking_recv() {
                    children.extend(batch.map_err(vfs_error("read", &item.location.path))?);
                }
                for child in children.into_iter().rev() {
                    if !is_plain_name(child.name()) {
                        return Err(OpError::Special(item.location.path.join(child.name())));
                    }
                    stack.push(Item {
                        location: item.location.join(child.name()),
                        rel: item.rel.join(child.name()),
                        entry: child,
                    });
                }
            }
            items.push(item);
        }
    }
    Ok(items)
}

/// Write one item to the staging directory. Never follow a link: the
/// parent of each item is a directory that this runner made.
fn write_item(
    rt: &Handle,
    item: &Item,
    dst: &Path,
    ctl: &Control,
    progress: &mut Progress,
    h: &mut dyn Handler,
) -> Result<(), OpError> {
    match item.entry.kind() {
        EntryKind::Dir => DirBuilder::new()
            .mode(0o700)
            .create(dst)
            .map_err(OpError::io("make", dst)),
        EntryKind::Symlink => {
            let Some(target) = item.entry.link_target() else {
                return Err(OpError::Special(item.location.path.clone()));
            };
            symlink(target, dst).map_err(OpError::io("make the link", dst))
        }
        EntryKind::File => {
            let start = progress.bytes_done;
            let result = write_file(rt, item, dst, ctl, progress, h);
            if result.is_err() {
                progress.bytes_done = start;
                let _ = fs::remove_file(dst);
            }
            result
        }
        _ => Err(OpError::Special(item.location.path.clone())),
    }
}

fn write_file(
    rt: &Handle,
    item: &Item,
    dst: &Path,
    ctl: &Control,
    progress: &mut Progress,
    h: &mut dyn Handler,
) -> Result<(), OpError> {
    let src = &item.location.path;
    let mut reader = rt
        .block_on(item.location.vfs.open_read(src))
        .map_err(vfs_error("read", src))?;
    let mut file: File = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(dst)
        .map_err(OpError::io("write", dst))?;
    let mut buf = vec![0u8; BUFFER];
    loop {
        if ctl.is_stopped() {
            return Err(OpError::Stopped);
        }
        let n = rt
            .block_on(reader.read(&mut buf))
            .map_err(OpError::io("read", src))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(OpError::io("write", dst))?;
        progress.bytes_done += n as u64;
        h.progress(progress);
    }
    let mtime = item.entry.mtime();
    if mtime > UNIX_EPOCH + Duration::from_secs(1) {
        let _ = file.set_modified(mtime);
    }
    // The open descriptor can still write after this change.
    let mode = item.entry.mode() & 0o777;
    file.set_permissions(fs::Permissions::from_mode(mode))
        .map_err(OpError::io("write", dst))?;
    file.sync_all().map_err(OpError::io("write", dst))?;
    Ok(())
}

/// Set the final mode of the directories after their content is written.
fn finish_dirs(items: &[Item], stage: &Path) {
    for item in items.iter().rev() {
        if item.entry.kind() == EntryKind::Dir {
            let path = stage.join(&item.rel);
            let mode = (item.entry.mode() & 0o777) | 0o700;
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(mode));
            let _ = sync_dir(&path);
        }
    }
}

/// Copy `sources` from their VFS into the local directory `dest_dir`.
///
/// The function blocks. Call it in a blocking task of the runtime `rt`.
/// The function removes the staging directory in every case.
pub fn run_extract(
    rt: &Handle,
    sources: &[Location],
    dest_dir: &Path,
    ctl: &Control,
    h: &mut dyn Handler,
) -> Report {
    let mut report = Report::default();
    let items = loop {
        match plan(rt, sources, ctl) {
            Ok(items) => break items,
            Err(OpError::Stopped) => {
                report.stopped = true;
                return report;
            }
            Err(e) => match h.error(&e) {
                ErrorChoice::Retry => {}
                _ => {
                    report.stopped = true;
                    return report;
                }
            },
        }
    };
    let needed: u64 = items
        .iter()
        .filter(|i| i.entry.kind() == EntryKind::File)
        .map(|i| i.entry.size())
        .sum();
    let stage = loop {
        let result = match free_space(dest_dir) {
            Ok(free) if free < needed => Err(OpError::NoSpace { needed, free }),
            Ok(_) => {
                let stage = temp_path(dest_dir);
                match DirBuilder::new().mode(0o700).create(&stage) {
                    Ok(()) => Ok(stage),
                    Err(e) => Err(OpError::io("make", &stage)(e)),
                }
            }
            Err(e) => Err(OpError::io("read", dest_dir)(e)),
        };
        match result {
            Ok(stage) => break stage,
            Err(e) => {
                if h.error(&e) != ErrorChoice::Retry {
                    report.stopped = true;
                    return report;
                }
            }
        }
    };
    let result = stage_and_move(rt, &items, &stage, dest_dir, ctl, h);
    // `remove_dir_all` does not follow links. When it fails, the
    // staging directory stays. Its name has the temporary prefix.
    let _ = fs::remove_dir_all(&stage);
    result
}

fn stage_and_move(
    rt: &Handle,
    items: &[Item],
    stage: &Path,
    dest_dir: &Path,
    ctl: &Control,
    h: &mut dyn Handler,
) -> Report {
    let mut report = Report::default();
    let mut progress = Progress {
        bytes_total: items
            .iter()
            .filter(|i| i.entry.kind() == EntryKind::File)
            .map(|i| i.entry.size())
            .sum(),
        files_total: items
            .iter()
            .filter(|i| i.entry.kind() == EntryKind::File)
            .count(),
        ..Progress::default()
    };
    let mut skip_all = false;
    let mut skipped_dirs: Vec<&Path> = Vec::new();
    let mut tops = Vec::new();
    for item in items {
        if ctl.is_stopped() {
            report.stopped = true;
            return report;
        }
        if skipped_dirs.iter().any(|d| item.rel.starts_with(d)) {
            continue;
        }
        progress.current = item.location.path.clone();
        h.progress(&progress);
        let dst = stage.join(&item.rel);
        loop {
            let e = match write_item(rt, item, &dst, ctl, &mut progress, h) {
                Ok(()) => break,
                Err(OpError::Stopped) => {
                    report.stopped = true;
                    return report;
                }
                Err(e) => e,
            };
            let choice = if skip_all {
                ErrorChoice::Skip
            } else {
                h.error(&e)
            };
            match choice {
                ErrorChoice::Retry => continue,
                ErrorChoice::SkipAll => skip_all = true,
                ErrorChoice::Skip => {}
                ErrorChoice::Stop => {
                    report.stopped = true;
                    return report;
                }
            }
            report.skipped += 1;
            if item.entry.kind() == EntryKind::File {
                progress.bytes_done += item.entry.size();
            }
            if item.entry.kind() == EntryKind::Dir {
                skipped_dirs.push(&item.rel);
            }
            break;
        }
        if dst.symlink_metadata().is_ok() && item.rel.components().count() == 1 {
            tops.push(dst);
        }
        if item.entry.kind() == EntryKind::File {
            progress.files_done += 1;
            report.done += 1;
        }
    }
    finish_dirs(items, stage);
    let opts = Options {
        mode: Mode::Move,
        check_content: false,
    };
    let moved = run_transfer(&tops, dest_dir, opts, ctl, h);
    Report {
        done: report.done,
        skipped: report.skipped + moved.skipped,
        stopped: moved.stopped,
        ..Report::default()
    }
}
