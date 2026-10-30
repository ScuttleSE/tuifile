#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsStr;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::io::AsyncReadExt;
use tuifile_core::archive::{Format, detect, format_from_name};
use tuifile_core::{ArchiveVfs, Entry, EntryKind, Location, Vfs, VfsError};

const BIG_LEN: usize = 300_000;

fn big() -> Vec<u8> {
    (0..BIG_LEN).map(|i| (i % 251) as u8).collect()
}

/// The files of the test tree: (name, content). Directory `dir` has no record.
fn files() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("top.txt", b"top".to_vec()),
        ("dir/sub/a.txt", b"hello a".to_vec()),
        ("dir/big.bin", big()),
    ]
}

fn tar_bytes(with_evil: bool) -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    for (name, data) in files() {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o640);
        h.set_mtime(1_700_000_000);
        h.set_cksum();
        b.append_data(&mut h, name, &data[..]).unwrap();
    }
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Symlink);
    h.set_size(0);
    h.set_mode(0o777);
    b.append_link(&mut h, "link", "top.txt").unwrap();
    if with_evil {
        let mut h = tar::Header::new_gnu();
        let name = b"../evil.txt";
        h.as_old_mut().name[..name.len()].copy_from_slice(name);
        h.set_size(4);
        h.set_mode(0o644);
        h.set_cksum();
        b.append(&h, &b"evil"[..]).unwrap();
    }
    b.into_inner().unwrap()
}

fn zip_bytes() -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o640);
    for (name, data) in files() {
        z.start_file(name, o).unwrap();
        z.write_all(&data).unwrap();
    }
    z.start_file("../evil.txt", o).unwrap();
    z.write_all(b"evil").unwrap();
    z.add_symlink("link", "top.txt", o).unwrap();
    z.finish().unwrap().into_inner()
}

fn sevenz_file(path: &Path) {
    let mut w = sevenz_rust2::ArchiveWriter::create(path).unwrap();
    for (name, data) in files() {
        w.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(&data[..]))
            .unwrap();
    }
    w.finish().unwrap();
}

fn gz(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn bz2(data: &[u8]) -> Vec<u8> {
    let mut e = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::default());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn xz(data: &[u8]) -> Vec<u8> {
    let mut e =
        lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn zst(data: &[u8]) -> Vec<u8> {
    ruzstd::encoding::compress_to_vec(data, ruzstd::encoding::CompressionLevel::Fastest)
}

fn write(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, data).unwrap();
    p
}

async fn list(v: &ArchiveVfs, p: &str) -> Result<Vec<Entry>, VfsError> {
    let mut rx = v.read_dir(Path::new(p), 2);
    let mut out = Vec::new();
    while let Some(b) = rx.recv().await {
        out.extend(b?);
    }
    out.sort_by(|a, b| a.name().cmp(b.name()));
    Ok(out)
}

fn names(e: &[Entry]) -> Vec<String> {
    e.iter()
        .map(|e| e.name().to_string_lossy().into_owned())
        .collect()
}

async fn read_all(v: &dyn Vfs, p: &str) -> std::io::Result<Vec<u8>> {
    let mut r = v.open_read(Path::new(p)).await.unwrap();
    let mut out = Vec::new();
    r.read_to_end(&mut out).await?;
    Ok(out)
}

async fn check_tree(path: &Path, expect_link: bool) {
    let v = ArchiveVfs::new(Location::local(path));
    let root = list(&v, "/").await.unwrap();
    let n = names(&root);
    assert!(n.contains(&"top.txt".to_string()), "{n:?}");
    assert!(n.contains(&"dir".to_string()));
    assert!(!n.iter().any(|x| x.contains("evil") || x == ".."));
    assert_eq!(n.contains(&"link".to_string()), expect_link);
    let dir = root.iter().find(|e| e.name() == "dir").unwrap();
    assert_eq!(dir.kind(), EntryKind::Dir);
    assert_eq!(names(&list(&v, "/dir").await.unwrap()), ["big.bin", "sub"]);
    assert_eq!(names(&list(&v, "/dir/sub").await.unwrap()), ["a.txt"]);
    let m = v.metadata(Path::new("/dir/big.bin")).await.unwrap();
    assert_eq!(m.kind(), EntryKind::File);
    assert_eq!(m.size(), BIG_LEN as u64);
    assert!(v.metadata(Path::new("/")).await.unwrap().is_dir_like());
    assert!(matches!(
        v.metadata(Path::new("/nope")).await,
        Err(VfsError::NotFound(_))
    ));
    assert!(matches!(
        list(&v, "/nope").await,
        Err(VfsError::NotFound(_))
    ));
    assert_eq!(read_all(&v, "/top.txt").await.unwrap(), b"top");
    assert_eq!(read_all(&v, "/dir/sub/a.txt").await.unwrap(), b"hello a");
    assert_eq!(read_all(&v, "/dir/big.bin").await.unwrap(), big());
    if expect_link {
        let l = v.metadata(Path::new("/link")).await.unwrap();
        assert_eq!(l.kind(), EntryKind::Symlink);
        assert_eq!(l.link_target(), Some(OsStr::new("top.txt")));
    }
    assert!(v.open_read(Path::new("/dir")).await.is_err());
}

#[tokio::test]
async fn zip_tree() {
    let d = tempfile::tempdir().unwrap();
    let p = write(d.path(), "x.zip", &zip_bytes());
    assert_eq!(detect(&p).unwrap(), Some(Format::Zip));
    check_tree(&p, true).await;
    let v = ArchiveVfs::new(Location::local(&p));
    let e = v.metadata(Path::new("/top.txt")).await.unwrap();
    assert_eq!(e.mode() & 0o7777, 0o640);
}

#[tokio::test]
async fn tar_variants() {
    let d = tempfile::tempdir().unwrap();
    let t = tar_bytes(true);
    let cases: Vec<(&str, Vec<u8>, Format)> = vec![
        ("a.tar", t.clone(), Format::Tar),
        ("a.tar.gz", gz(&t), Format::TarGz),
        ("a.tgz", gz(&t), Format::TarGz),
        ("a.tar.bz2", bz2(&t), Format::TarBz2),
        ("a.tar.xz", xz(&t), Format::TarXz),
        ("a.tar.zst", zst(&t), Format::TarZst),
        ("noext", gz(&t), Format::TarGz),
    ];
    for (name, data, fmt) in cases {
        let p = write(d.path(), name, &data);
        assert_eq!(detect(&p).unwrap(), Some(fmt), "{name}");
        check_tree(&p, true).await;
    }
}

#[tokio::test]
async fn sevenz_tree() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("x.7z");
    sevenz_file(&p);
    assert_eq!(detect(&p).unwrap(), Some(Format::SevenZ));
    check_tree(&p, false).await;
}

#[tokio::test]
async fn single_file_formats() {
    let d = tempfile::tempdir().unwrap();
    let data = big();
    let cases: Vec<(&str, Vec<u8>, Format)> = vec![
        ("f.txt.gz", gz(&data), Format::Gz),
        ("f.txt.bz2", bz2(&data), Format::Bz2),
        ("f.txt.xz", xz(&data), Format::Xz),
        ("f.txt.zst", zst(&data), Format::Zst),
    ];
    for (name, bytes, fmt) in cases {
        let p = write(d.path(), name, &bytes);
        assert_eq!(detect(&p).unwrap(), Some(fmt), "{name}");
        let v = ArchiveVfs::new(Location::local(&p));
        let l = list(&v, "/").await.unwrap();
        assert_eq!(names(&l), ["f.txt"], "{name}");
        assert_eq!(read_all(&v, "/f.txt").await.unwrap(), data, "{name}");
        if fmt == Format::Gz {
            assert_eq!(l[0].size(), BIG_LEN as u64);
        }
    }
}

#[test]
fn format_names() {
    let f = |s: &str| format_from_name(OsStr::new(s));
    assert_eq!(f("A.ZIP"), Some(Format::Zip));
    assert_eq!(f("a.jar"), Some(Format::Zip));
    assert_eq!(f("a.apk"), Some(Format::Zip));
    assert_eq!(f("a.tar"), Some(Format::Tar));
    assert_eq!(f("a.tar.gz"), Some(Format::TarGz));
    assert_eq!(f("a.tgz"), Some(Format::TarGz));
    assert_eq!(f("a.tbz2"), Some(Format::TarBz2));
    assert_eq!(f("a.tbz"), Some(Format::TarBz2));
    assert_eq!(f("a.tar.xz"), Some(Format::TarXz));
    assert_eq!(f("a.txz"), Some(Format::TarXz));
    assert_eq!(f("a.tar.lzma"), Some(Format::TarLzma));
    assert_eq!(f("a.tar.zst"), Some(Format::TarZst));
    assert_eq!(f("a.tzst"), Some(Format::TarZst));
    assert_eq!(f("a.7z"), Some(Format::SevenZ));
    assert_eq!(f("a.gz"), Some(Format::Gz));
    assert_eq!(f("a.bz2"), Some(Format::Bz2));
    assert_eq!(f("a.xz"), Some(Format::Xz));
    assert_eq!(f("a.zst"), Some(Format::Zst));
    assert_eq!(f("a.txt"), None);
    assert_eq!(f(".gz"), None);
    assert_eq!(Format::TarGz.name(), "tar.gz");
}

#[tokio::test]
async fn detect_plain_file() {
    let d = tempfile::tempdir().unwrap();
    let p = write(d.path(), "a.txt", b"just text");
    assert_eq!(detect(&p).unwrap(), None);
    let p = write(d.path(), "b.zip", b"not really a zip");
    assert_eq!(detect(&p).unwrap(), Some(Format::Zip));
}

#[tokio::test]
async fn nested_archive_and_display() {
    let d = tempfile::tempdir().unwrap();
    let mut b = tar::Builder::new(Vec::new());
    let inner = zip_bytes();
    let mut h = tar::Header::new_gnu();
    h.set_size(inner.len() as u64);
    h.set_mode(0o644);
    h.set_cksum();
    b.append_data(&mut h, "pkg/in.zip", &inner[..]).unwrap();
    let p = write(d.path(), "outer.tar.gz", &gz(&b.into_inner().unwrap()));

    let outer = ArchiveVfs::new(Location::local(&p));
    let loc = Location::new(Arc::new(outer), "/pkg/in.zip");
    assert_eq!(loc.display(), format!("{}/pkg/in.zip", p.display()));
    assert!(!loc.is_local());
    assert_eq!(loc.local_anchor(), Location::local(&p));
    let inner_vfs = ArchiveVfs::new(loc.clone());
    assert_eq!(inner_vfs.source(), Some(&loc));
    let inner_loc = Location::new(Arc::new(inner_vfs.clone()), "/");
    assert_eq!(inner_loc.display(), loc.display());
    assert_eq!(inner_loc.local_anchor(), Location::local(&p));
    let at = Location::new(Arc::new(inner_vfs.clone()), "/dir/sub/a.txt");
    assert_eq!(at.display(), format!("{}/dir/sub/a.txt", loc.display()));

    assert_eq!(
        names(&list(&inner_vfs, "/dir").await.unwrap()),
        ["big.bin", "sub"]
    );
    assert_eq!(read_all(&inner_vfs, "/dir/big.bin").await.unwrap(), big());
    assert_eq!(read_all(&inner_vfs, "/top.txt").await.unwrap(), b"top");
}

#[tokio::test]
async fn dotdot_queries_stay_inside() {
    let d = tempfile::tempdir().unwrap();
    let p = write(d.path(), "x.zip", &zip_bytes());
    let v = ArchiveVfs::new(Location::local(&p));
    assert_eq!(read_all(&v, "/dir/../../top.txt").await.unwrap(), b"top");
    assert!(v.metadata(Path::new("/evil.txt")).await.is_err());
}

#[tokio::test]
async fn corrupt_files_give_errors() {
    let d = tempfile::tempdir().unwrap();
    let v = ArchiveVfs::new(Location::local(write(d.path(), "bad.zip", b"garbage")));
    assert!(matches!(list(&v, "/").await, Err(VfsError::Archive { .. })));
    assert!(v.metadata(Path::new("/x")).await.is_err());

    let v = ArchiveVfs::new(Location::local(d.path().join("missing.zip")));
    assert!(list(&v, "/").await.is_err());

    let mut z = zip_bytes();
    let n = z.len();
    z.truncate(n / 2);
    let v = ArchiveVfs::new(Location::local(write(d.path(), "cut.zip", &z)));
    assert!(list(&v, "/").await.is_err());

    let mut t = gz(&tar_bytes(false));
    t.truncate(t.len() / 2);
    let v = ArchiveVfs::new(Location::local(write(d.path(), "cut.tar.gz", &t)));
    let res = list(&v, "/").await;
    if res.is_ok() {
        assert!(read_all(&v, "/dir/big.bin").await.is_err());
    }

    let mut g = gz(&big());
    let n = g.len();
    g.truncate(n / 2);
    let v = ArchiveVfs::new(Location::local(write(d.path(), "cut.bin.gz", &g)));
    assert!(read_all(&v, "/cut.bin").await.is_err());
}
