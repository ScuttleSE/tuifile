#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use tokio::io::AsyncReadExt;
use tuifile_core::archive::{Format, detect, format_from_name};
use tuifile_core::{ArchiveVfs, EntryKind, Location, Vfs, VfsError};

fn have_bsdtar() -> bool {
    Command::new("bsdtar").arg("--version").output().is_ok()
}

/// Make a source tree and pack it with bsdtar in `format`.
fn make(dir: &Path, format: &str, file: &str) -> PathBuf {
    let src = dir.join("src");
    std::fs::create_dir_all(src.join("top/sub dir")).unwrap();
    std::fs::write(src.join("top/a b.txt"), b"hello a").unwrap();
    std::fs::write(src.join("top/sub dir/c.txt"), b"hello c").unwrap();
    std::fs::write(src.join("top/\u{e4}\u{f6}.txt"), b"umlaut").unwrap();
    std::fs::write(src.join("top/star*.txt"), b"star").unwrap();
    std::fs::write(
        src.join("top/big.bin"),
        (0..300_000).map(|i| (i % 251) as u8).collect::<Vec<u8>>(),
    )
    .unwrap();
    std::os::unix::fs::symlink("a b.txt", src.join("top/link")).unwrap();
    let out = dir.join(file);
    let ok = Command::new("bsdtar")
        .arg(format!("--format={format}"))
        .arg("-cf")
        .arg(&out)
        .arg("-C")
        .arg(&src)
        .arg("top")
        .status()
        .unwrap()
        .success();
    assert!(ok);
    out
}

fn vfs(path: &Path) -> ArchiveVfs {
    ArchiveVfs::new(Location::local(path))
}

async fn read(v: &ArchiveVfs, p: &str) -> Vec<u8> {
    let mut r = v.open_read(Path::new(p)).await.unwrap();
    let mut out = Vec::new();
    r.read_to_end(&mut out).await.unwrap();
    out
}

async fn names(v: &ArchiveVfs, p: &str) -> Vec<String> {
    let mut rx = v.read_dir(Path::new(p), 100);
    let mut out = Vec::new();
    while let Some(batch) = rx.recv().await {
        for e in batch.unwrap() {
            out.push(e.name().to_string_lossy().into_owned());
        }
    }
    out.sort();
    out
}

async fn check(file: &str, format: &str, expect: Format) {
    let dir = tempfile::tempdir().unwrap();
    let path = make(dir.path(), format, file);
    assert_eq!(detect(&path).unwrap(), Some(expect));
    let v = vfs(&path);
    let top = names(&v, "/top").await;
    assert!(top.contains(&"a b.txt".to_string()), "{top:?}");
    assert!(top.contains(&"sub dir".to_string()));
    assert!(top.contains(&"\u{e4}\u{f6}.txt".to_string()));
    // ISO 9660 changes the characters of this name.
    let star = format != "iso9660";
    assert!(!star || top.contains(&"star*.txt".to_string()));
    let e = v.metadata(Path::new("/top/a b.txt")).await.unwrap();
    assert_eq!(e.kind(), EntryKind::File);
    assert_eq!(e.size(), 7);
    let d = v.metadata(Path::new("/top/sub dir")).await.unwrap();
    assert_eq!(d.kind(), EntryKind::Dir);
    assert_eq!(read(&v, "/top/a b.txt").await, b"hello a");
    assert_eq!(read(&v, "/top/sub dir/c.txt").await, b"hello c");
    assert_eq!(read(&v, "/top/\u{e4}\u{f6}.txt").await, b"umlaut");
    if star {
        assert_eq!(read(&v, "/top/star*.txt").await, b"star");
    }
    let big = read(&v, "/top/big.bin").await;
    assert_eq!(big.len(), 300_000);
    assert_eq!(big[251], 0);
    assert_eq!(big[252], 1);
    assert!(matches!(
        v.metadata(Path::new("/top/none")).await,
        Err(VfsError::NotFound(_))
    ));
    assert!(matches!(
        v.open_read(Path::new("/top")).await,
        Err(VfsError::Archive { .. })
    ));
}

#[tokio::test]
async fn cpio_archive() {
    if !have_bsdtar() {
        eprintln!("skipped: bsdtar is not installed");
        return;
    }
    check("t.cpio", "cpio", Format::Cpio).await;
}

#[tokio::test]
async fn iso_archive() {
    if !have_bsdtar() {
        eprintln!("skipped: bsdtar is not installed");
        return;
    }
    check("t.iso", "iso9660", Format::Iso).await;
}

#[tokio::test]
async fn symlink_in_cpio() {
    if !have_bsdtar() {
        eprintln!("skipped: bsdtar is not installed");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = make(dir.path(), "cpio", "t.cpio");
    let e = vfs(&path).metadata(Path::new("/top/link")).await.unwrap();
    assert_eq!(e.kind(), EntryKind::Symlink);
}

#[tokio::test]
async fn format_names() {
    assert_eq!(format_from_name("a.rar".as_ref()), Some(Format::Rar));
    assert_eq!(format_from_name("a.LHA".as_ref()), Some(Format::Lzh));
    assert_eq!(format_from_name("a.deb".as_ref()), Some(Format::Deb));
    assert_eq!(Format::Wim.name(), "wim");
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("x.txt");
    std::fs::write(&p, b"plain text").unwrap();
    assert_eq!(detect(&p).unwrap(), None);
}

#[tokio::test]
async fn broken_archive_gives_error() {
    if !have_bsdtar() {
        eprintln!("skipped: bsdtar is not installed");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("bad.cpio");
    std::fs::write(&p, b"this is not a cpio archive at all").unwrap();
    let mut rx = vfs(&p).read_dir(Path::new("/"), 10);
    let first = rx.recv().await.unwrap();
    assert!(first.is_err());
}

#[tokio::test]
async fn nested_cpio_in_tar() {
    if !have_bsdtar() {
        eprintln!("skipped: bsdtar is not installed");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let cpio = make(dir.path(), "cpio", "t.cpio");
    let data = std::fs::read(&cpio).unwrap();
    let mut b = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_size(data.len() as u64);
    h.set_mode(0o644);
    h.set_cksum();
    b.append_data(&mut h, "in.cpio", &data[..]).unwrap();
    let tar_path = dir.path().join("outer.tar");
    std::fs::write(&tar_path, b.into_inner().unwrap()).unwrap();
    let outer = vfs(&tar_path);
    let loc = Location::new(std::sync::Arc::new(outer), "/in.cpio");
    let inner = ArchiveVfs::new(loc);
    assert_eq!(read(&inner, "/top/sub dir/c.txt").await, b"hello c");
    assert_eq!(read(&inner, "/top/a b.txt").await, b"hello a");
}

#[tokio::test]
async fn nasty_member_names_run_no_command() {
    if !have_bsdtar() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    let names = ["-rf.txt", "$(touch pwned).txt", "`touch pwned`", "a;b'c\"d"];
    for n in names {
        std::fs::write(src.join(n), n.as_bytes()).unwrap();
    }
    let out = dir.path().join("n.cpio");
    let ok = Command::new("bsdtar")
        .args(["--format=cpio", "-cf"])
        .arg(&out)
        .arg("-C")
        .arg(&src)
        .arg("--")
        .args(names)
        .current_dir(dir.path())
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let v = vfs(&out);
    for n in names {
        assert_eq!(read(&v, &format!("/{n}")).await, n.as_bytes(), "{n}");
    }
    assert!(!dir.path().join("pwned").exists());
}
