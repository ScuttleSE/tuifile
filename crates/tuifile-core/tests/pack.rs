//! Tests of the pack runner. Each test reads the archive back with `ArchiveVfs`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use tokio::io::AsyncReadExt;
use tuifile_core::ops::{
    ConflictChoice, Control, ErrorChoice, Handler, OpError, PackFormat, Progress, TEMP_PREFIX,
    run_pack,
};
use tuifile_core::{ArchiveVfs, EntryKind, Location, Vfs};

#[derive(Default)]
struct Script {
    errors: Vec<String>,
    on_error: Vec<ErrorChoice>,
    on_conflict: Vec<ConflictChoice>,
    conflicts: usize,
    stop_after: Option<(u64, Control)>,
}

impl Handler for Script {
    fn progress(&mut self, p: &Progress) {
        if let Some((n, ctl)) = &self.stop_after
            && p.bytes_done >= *n
        {
            ctl.stop();
        }
    }
    fn error(&mut self, e: &OpError) -> ErrorChoice {
        self.errors.push(e.to_string());
        if self.on_error.is_empty() {
            ErrorChoice::Stop
        } else {
            self.on_error.remove(0)
        }
    }
    fn conflict(&mut self, _src: &Path, _dst: &Path) -> ConflictChoice {
        self.conflicts += 1;
        if self.on_conflict.is_empty() {
            ConflictChoice::Stop
        } else {
            self.on_conflict.remove(0)
        }
    }
}

fn big() -> Vec<u8> {
    (0..700_000u32).map(|i| (i % 251) as u8).collect()
}

fn tree(root: &Path) -> PathBuf {
    let s = root.join("src/top");
    fs::create_dir_all(s.join("sub/empty")).unwrap();
    fs::write(s.join("a.txt"), b"alpha").unwrap();
    fs::write(s.join("sub/big.bin"), big()).unwrap();
    fs::write(s.join("run.sh"), b"#!/bin/sh\n").unwrap();
    fs::set_permissions(s.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::write(s.join("empty.txt"), b"").unwrap();
    symlink("a.txt", s.join("link")).unwrap();
    s
}

fn leftovers(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(TEMP_PREFIX))
        .collect()
}

fn have_zstd() -> bool {
    Command::new("zstd").arg("-V").output().is_ok()
}

async fn read(v: &ArchiveVfs, p: &str) -> Vec<u8> {
    let mut r = v.open_read(Path::new(p)).await.unwrap();
    let mut out = Vec::new();
    r.read_to_end(&mut out).await.unwrap();
    out
}

async fn verify(archive: &Path, format: PackFormat) {
    let v = ArchiveVfs::new(Location::local(archive));
    assert_eq!(read(&v, "/top/a.txt").await, b"alpha");
    assert_eq!(read(&v, "/top/sub/big.bin").await, big());
    assert_eq!(read(&v, "/top/empty.txt").await, b"");
    let d = v.metadata(Path::new("/top/sub/empty")).await.unwrap();
    assert_eq!(d.kind(), EntryKind::Dir);
    if format != PackFormat::SevenZ {
        let l = v.metadata(Path::new("/top/link")).await.unwrap();
        assert_eq!(l.kind(), EntryKind::Symlink);
        assert_eq!(l.link_target().unwrap(), "a.txt");
        let x = v.metadata(Path::new("/top/run.sh")).await.unwrap();
        assert_eq!(x.mode() & 0o777, 0o755, "{format:?}");
        let a = v.metadata(Path::new("/top/a.txt")).await.unwrap();
        assert_eq!(a.mode() & 0o777, 0o644, "{format:?}");
    }
}

async fn round_trip(format: PackFormat) {
    let dir = tempfile::tempdir().unwrap();
    let top = tree(dir.path());
    let out = dir.path().join(format!("out.{}", format.extension()));
    let mut h = Script::default();
    if format == PackFormat::SevenZ {
        h.on_error = vec![ErrorChoice::Skip];
    }
    let src = top.clone();
    let o = out.clone();
    let (report, h) = tokio::task::spawn_blocking(move || {
        let r = run_pack(&[src], &o, format, &Control::new(), &mut h);
        (r, h)
    })
    .await
    .unwrap();
    assert!(!report.stopped, "{format:?}: {:?}", h.errors);
    assert_eq!(report.skipped, usize::from(format == PackFormat::SevenZ));
    assert!(leftovers(dir.path()).is_empty());
    assert!(fs::symlink_metadata(top.join("link")).is_ok());
    assert_eq!(PackFormat::from_name(out.to_str().unwrap()), Some(format));
    verify(&out, format).await;
}

#[tokio::test]
async fn zip() {
    round_trip(PackFormat::Zip).await;
}
#[tokio::test]
async fn tar() {
    round_trip(PackFormat::Tar).await;
}
#[tokio::test]
async fn tar_gz() {
    round_trip(PackFormat::TarGz).await;
}
#[tokio::test]
async fn tar_bz2() {
    round_trip(PackFormat::TarBz2).await;
}
#[tokio::test]
async fn tar_xz() {
    round_trip(PackFormat::TarXz).await;
}
#[tokio::test]
async fn tar_zst() {
    if have_zstd() {
        round_trip(PackFormat::TarZst).await;
    }
}
#[tokio::test]
async fn seven_z() {
    round_trip(PackFormat::SevenZ).await;
}

#[test]
fn format_names() {
    assert_eq!(PackFormat::from_name("A.TGZ"), Some(PackFormat::TarGz));
    assert_eq!(PackFormat::from_name("a.tbz2"), Some(PackFormat::TarBz2));
    assert_eq!(PackFormat::from_name("a.txz"), Some(PackFormat::TarXz));
    assert_eq!(PackFormat::from_name("a.tzst"), Some(PackFormat::TarZst));
    assert_eq!(PackFormat::from_name("a.txt"), None);
    for f in PackFormat::ALL {
        let n = format!("x.{}", f.extension());
        assert_eq!(PackFormat::from_name(&n), Some(f));
    }
}

#[test]
fn existing_target_skip_and_overwrite() {
    let dir = tempfile::tempdir().unwrap();
    let top = tree(dir.path());
    let out = dir.path().join("out.zip");
    fs::write(&out, b"old").unwrap();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Skip],
        ..Script::default()
    };
    let r = run_pack(
        std::slice::from_ref(&top),
        &out,
        PackFormat::Zip,
        &Control::new(),
        &mut h,
    );
    assert!(!r.stopped);
    assert_eq!(r.skipped, 1);
    assert_eq!(h.conflicts, 1);
    assert_eq!(fs::read(&out).unwrap(), b"old");
    assert!(leftovers(dir.path()).is_empty());

    h.on_conflict = vec![ConflictChoice::Overwrite];
    let r = run_pack(&[top], &out, PackFormat::Zip, &Control::new(), &mut h);
    assert!(!r.stopped);
    assert_ne!(fs::read(&out).unwrap(), b"old");
    assert!(leftovers(dir.path()).is_empty());
}

#[test]
fn conflict_stop_keeps_old_file() {
    let dir = tempfile::tempdir().unwrap();
    let top = tree(dir.path());
    let out = dir.path().join("out.tar");
    fs::write(&out, b"old").unwrap();
    let mut h = Script::default();
    let r = run_pack(&[top], &out, PackFormat::Tar, &Control::new(), &mut h);
    assert!(r.stopped);
    assert_eq!(fs::read(&out).unwrap(), b"old");
    assert!(leftovers(dir.path()).is_empty());
}

#[test]
fn stop_in_the_middle() {
    for format in [PackFormat::Tar, PackFormat::Zip, PackFormat::SevenZ] {
        let dir = tempfile::tempdir().unwrap();
        let top = tree(dir.path());
        let out = dir.path().join("out");
        let ctl = Control::new();
        let mut h = Script {
            stop_after: Some((300_000, ctl.clone())),
            on_error: vec![ErrorChoice::Skip],
            ..Script::default()
        };
        let r = run_pack(&[top], &out, format, &ctl, &mut h);
        assert!(r.stopped, "{format:?}");
        assert!(!out.exists());
        assert!(leftovers(dir.path()).is_empty());
    }
}

#[test]
fn directory_into_itself() {
    let dir = tempfile::tempdir().unwrap();
    let top = tree(dir.path());
    let out = top.join("sub/out.zip");
    let mut h = Script::default();
    let r = run_pack(
        std::slice::from_ref(&top),
        &out,
        PackFormat::Zip,
        &Control::new(),
        &mut h,
    );
    assert!(r.stopped);
    assert_eq!(h.errors.len(), 1);
    assert!(h.errors[0].contains("into itself"), "{:?}", h.errors);
    assert!(!out.exists());
    assert!(leftovers(&top.join("sub")).is_empty());
}

#[test]
fn missing_source() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out.zip");
    let mut h = Script::default();
    let r = run_pack(
        &[dir.path().join("none")],
        &out,
        PackFormat::Zip,
        &Control::new(),
        &mut h,
    );
    assert!(r.stopped);
    assert_eq!(h.errors.len(), 1);
    assert!(!out.exists());
    assert!(leftovers(dir.path()).is_empty());
}

#[test]
fn fifo_can_be_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let top = tree(dir.path());
    let ok = Command::new("mkfifo")
        .arg(top.join("pipe"))
        .status()
        .unwrap();
    assert!(ok.success());
    let out = dir.path().join("out.tar");
    let mut h = Script {
        on_error: vec![ErrorChoice::Skip],
        ..Script::default()
    };
    let r = run_pack(&[top], &out, PackFormat::Tar, &Control::new(), &mut h);
    assert!(!r.stopped);
    assert_eq!(r.skipped, 1);
    assert!(out.exists());
}
