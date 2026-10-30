#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsStr;
use std::os::unix::fs::symlink;

use tokio::io::AsyncReadExt;
use tuifile_core::{Entry, EntryKind, LocalVfs, Vfs, VfsError};

async fn read_all(v: &LocalVfs, p: &std::path::Path, n: usize) -> Vec<Vec<Entry>> {
    let mut rx = v.read_dir(p, n);
    let mut out = Vec::new();
    while let Some(b) = rx.recv().await {
        out.push(b.unwrap());
    }
    out
}

fn setup() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    std::fs::write(p.join("f1"), b"hello").unwrap();
    std::fs::write(p.join(".f2"), b"").unwrap();
    std::fs::create_dir(p.join("dir")).unwrap();
    symlink("dir", p.join("ld")).unwrap();
    symlink("missing", p.join("dangling")).unwrap();
    d
}

fn find<'a>(all: &'a [Vec<Entry>], name: &str) -> &'a Entry {
    all.iter()
        .flatten()
        .find(|e| e.name() == OsStr::new(name))
        .unwrap()
}

#[tokio::test]
async fn kinds_and_links() {
    let d = setup();
    let all = read_all(&LocalVfs, d.path(), 100).await;
    assert_eq!(all.iter().map(Vec::len).sum::<usize>(), 5);
    assert_eq!(find(&all, "f1").kind(), EntryKind::File);
    assert_eq!(find(&all, "f1").size(), 5);
    assert!(find(&all, ".f2").is_hidden());
    assert_eq!(find(&all, "dir").kind(), EntryKind::Dir);
    let ld = find(&all, "ld");
    assert_eq!(ld.kind(), EntryKind::Symlink);
    assert_eq!(ld.link_target(), Some(OsStr::new("dir")));
    assert!(ld.is_dir_like());
    let dg = find(&all, "dangling");
    assert_eq!(dg.kind(), EntryKind::Symlink);
    assert!(!dg.is_dir_like());
    assert!(dg.is_broken_link());
    assert!(!ld.is_broken_link());
    assert!(!find(&all, "f1").is_broken_link());
}

#[tokio::test]
async fn broken_and_looping_links() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path();
    symlink("missing", p.join("dangling")).unwrap();
    symlink("loop_b", p.join("loop_a")).unwrap();
    symlink("loop_a", p.join("loop_b")).unwrap();
    symlink("loop_self", p.join("loop_self")).unwrap();
    let all = read_all(&LocalVfs, p, 100).await;
    for name in ["dangling", "loop_a", "loop_b", "loop_self"] {
        let e = find(&all, name);
        assert!(e.is_broken_link(), "{name}");
        assert!(!e.is_dir_like(), "{name}");
    }
    let e = LocalVfs.metadata(&p.join("loop_a")).await.unwrap();
    assert!(e.is_broken_link());
}

#[tokio::test]
async fn metadata_does_not_follow() {
    let d = setup();
    let e = LocalVfs.metadata(&d.path().join("ld")).await.unwrap();
    assert_eq!(e.kind(), EntryKind::Symlink);
    assert!(e.is_dir_like());
    let e = LocalVfs.metadata(&d.path().join("dangling")).await.unwrap();
    assert_eq!(e.kind(), EntryKind::Symlink);
    let r = LocalVfs.metadata(&d.path().join("nope")).await;
    assert!(matches!(r, Err(VfsError::NotFound(_))));
}

#[tokio::test]
async fn batches() {
    let d = setup();
    let all = read_all(&LocalVfs, d.path(), 2).await;
    assert_eq!(all.iter().map(Vec::len).sum::<usize>(), 5);
    assert!(all.iter().all(|b| !b.is_empty() && b.len() <= 2));
    assert!(all.len() >= 3);
}

#[tokio::test]
async fn drop_receiver_early() {
    let d = tempfile::tempdir().unwrap();
    for i in 0..50 {
        std::fs::write(d.path().join(format!("f{i}")), b"").unwrap();
    }
    let mut rx = LocalVfs.read_dir(d.path(), 1);
    assert!(rx.recv().await.is_some());
    drop(rx);
}

#[tokio::test]
async fn missing_dir() {
    let d = tempfile::tempdir().unwrap();
    let mut rx = LocalVfs.read_dir(&d.path().join("nope"), 10);
    assert!(matches!(rx.recv().await, Some(Err(VfsError::NotFound(_)))));
    assert!(rx.recv().await.is_none());
}

#[tokio::test]
async fn open_read_content() {
    let d = setup();
    let mut r = LocalVfs.open_read(&d.path().join("f1")).await.unwrap();
    let mut s = String::new();
    r.read_to_string(&mut s).await.unwrap();
    assert_eq!(s, "hello");
    assert!(LocalVfs.open_read(&d.path().join("nope")).await.is_err());
}
