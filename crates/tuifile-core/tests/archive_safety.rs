//! Tests with hostile and bad archives. Audit rows A5, A6 and A7.
//!
//! An extract must never write outside the target directory. A bad
//! archive must give an error and no panic.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::io::AsyncReadExt;
use tuifile_core::ops::{
    ConflictChoice, Control, ErrorChoice, Handler, OpError, Progress, run_extract,
};
use tuifile_core::{ArchiveVfs, Location, Vfs};

struct Quiet;

impl Handler for Quiet {
    fn progress(&mut self, _p: &Progress) {}
    fn error(&mut self, _e: &OpError) -> ErrorChoice {
        ErrorChoice::Skip
    }
    fn conflict(&mut self, _src: &Path, _dst: &Path) -> ConflictChoice {
        ConflictChoice::Skip
    }
}

/// A tar member with a raw name, as an attacker writes it.
fn raw_member(
    b: &mut tar::Builder<Vec<u8>>,
    name: &[u8],
    kind: tar::EntryType,
    link: &str,
    data: &[u8],
) {
    let mut h = tar::Header::new_gnu();
    h.as_old_mut().name[..name.len()].copy_from_slice(name);
    h.set_entry_type(kind);
    h.set_size(data.len() as u64);
    h.set_mode(0o644);
    if !link.is_empty() {
        h.set_link_name(link).unwrap();
    }
    h.set_cksum();
    b.append(&h, data).unwrap();
}

fn file(b: &mut tar::Builder<Vec<u8>>, name: &str, data: &[u8]) {
    raw_member(b, name.as_bytes(), tar::EntryType::Regular, "", data);
}

fn link(b: &mut tar::Builder<Vec<u8>>, name: &str, target: &str) {
    raw_member(b, name.as_bytes(), tar::EntryType::Symlink, target, b"");
}

fn dir(b: &mut tar::Builder<Vec<u8>>, name: &str) {
    raw_member(b, name.as_bytes(), tar::EntryType::Directory, "", b"");
}

struct Env {
    root: tempfile::TempDir,
    outside: PathBuf,
    dest: PathBuf,
}

fn env() -> Env {
    let root = tempfile::tempdir().unwrap();
    let outside = root.path().join("outside");
    let dest = root.path().join("dest");
    std::fs::create_dir(&outside).unwrap();
    std::fs::create_dir(&dest).unwrap();
    Env {
        root,
        outside,
        dest,
    }
}

/// All paths below `dir`, relative, without following links.
fn tree(dir: &Path) -> BTreeSet<String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeSet<String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            out.insert(p.strip_prefix(base).unwrap().display().to_string());
            if e.file_type().unwrap().is_dir() {
                walk(base, &p, out);
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(dir, dir, &mut out);
    out
}

/// Extract each top-level member of the archive into `dest`.
fn extract_all(archive: &Path, dest: &Path) {
    let vfs: Arc<dyn Vfs> = Arc::new(ArchiveVfs::new(Location::local(archive)));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let handle = rt.handle().clone();
    let dest = dest.to_path_buf();
    rt.block_on(async move {
        let mut rx = vfs.read_dir(Path::new("/"), 100);
        let mut srcs = Vec::new();
        while let Some(batch) = rx.recv().await {
            for e in batch.unwrap() {
                srcs.push(Location::new(vfs.clone(), Path::new("/").join(e.name())));
            }
        }
        tokio::task::spawn_blocking(move || {
            let ctl = Control::new();
            run_extract(&handle, &srcs, &dest, &ctl, &mut Quiet);
        })
        .await
        .unwrap();
    });
}

/// Nothing may be next to `dest`, except `outside` that stays empty.
fn assert_contained(e: &Env) {
    let top = tree(e.root.path());
    for p in &top {
        let first = p.split('/').next().unwrap();
        assert!(
            ["dest", "outside", "a.tar", "a.zip", "a.7z"].contains(&first),
            "unexpected path {p}"
        );
    }
    assert!(tree(&e.outside).is_empty(), "{:?}", tree(&e.outside));
    // The temporary staging directory must not stay.
    for p in tree(&e.dest) {
        assert!(!p.contains("tuifile-tmp"), "{p}");
    }
}

#[test]
fn tar_names_that_go_outside_stay_inside() {
    let e = env();
    let mut b = tar::Builder::new(Vec::new());
    file(&mut b, "ok.txt", b"ok");
    file(&mut b, "../evil", b"x");
    file(&mut b, "a/../../evil2", b"x");
    file(&mut b, "/abs/evil3", b"x");
    file(&mut b, "./dot/../../evil4", b"x");
    file(&mut b, "..", b"x");
    file(&mut b, "", b"x");
    let archive = e.root.path().join("a.tar");
    std::fs::write(&archive, b.into_inner().unwrap()).unwrap();
    extract_all(&archive, &e.dest);
    assert_contained(&e);
    let t = tree(&e.dest);
    assert!(t.contains("ok.txt"), "{t:?}");
    assert!(t.contains("abs/evil3"), "{t:?}");
    assert!(!t.iter().any(|p| p.contains("evil2") || p.contains("evil4")));
    assert!(!e.root.path().join("evil").exists());
    assert!(!e.root.path().join("evil2").exists());
}

#[test]
fn tar_link_then_write_through_the_link() {
    let e = env();
    let out = e.outside.to_str().unwrap().to_string();
    let mut b = tar::Builder::new(Vec::new());
    link(&mut b, "link", &out);
    file(&mut b, "link/passwd", b"pwned");
    link(&mut b, "rel", "../outside");
    file(&mut b, "rel/passwd", b"pwned");
    link(&mut b, "dot", "..");
    file(&mut b, "dot/escape", b"pwned");
    // The member first, the link after it.
    file(&mut b, "late/x", b"pwned");
    link(&mut b, "late", &out);
    // A link to a directory, then a directory with the same name.
    link(&mut b, "both", &out);
    dir(&mut b, "both");
    file(&mut b, "both/y", b"pwned");
    // A chain and a loop of links.
    link(&mut b, "l1", "l2");
    link(&mut b, "l2", "l1");
    file(&mut b, "l1/z", b"pwned");
    let archive = e.root.path().join("a.tar");
    std::fs::write(&archive, b.into_inner().unwrap()).unwrap();
    extract_all(&archive, &e.dest);
    assert_contained(&e);
    assert!(!e.root.path().join("escape").exists());
    let meta = |p: &str| std::fs::symlink_metadata(e.dest.join(p));
    assert!(meta("link").unwrap().file_type().is_symlink());
    assert!(meta("rel").unwrap().file_type().is_symlink());
    assert!(meta("late").unwrap().file_type().is_symlink());
}

#[tokio::test]
async fn members_below_a_link_are_not_in_the_index() {
    let e = env();
    let mut b = tar::Builder::new(Vec::new());
    link(&mut b, "link", "/etc");
    file(&mut b, "link/passwd", b"x");
    file(&mut b, "late/x", b"x");
    link(&mut b, "late", "/etc");
    let archive = e.root.path().join("a.tar");
    std::fs::write(&archive, b.into_inner().unwrap()).unwrap();
    let v = ArchiveVfs::new(Location::local(&archive));
    assert!(v.metadata(Path::new("/link/passwd")).await.is_err());
    assert!(v.metadata(Path::new("/late/x")).await.is_err());
    assert!(v.metadata(Path::new("/link")).await.is_ok());
    let mut rx = v.read_dir(Path::new("/link"), 10);
    assert!(rx.recv().await.is_none_or(|r| r.is_err()));
}

#[test]
fn zip_names_and_links_stay_inside() {
    let e = env();
    let o = zip::write::SimpleFileOptions::default().unix_permissions(0o644);
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let mut add = |name: &str, data: &[u8]| {
        z.start_file(name, o).unwrap();
        z.write_all(data).unwrap();
    };
    add("ok.txt", b"ok");
    add(r"..\..\evil1", b"x");
    add(r"..\evil2", b"x");
    add(r"sub\..\..\evil3", b"x");
    add("../evil4", b"x");
    add("/abs/evil5", b"x");
    add(r"C:\evil6", b"x");
    z.add_symlink("link", e.outside.to_str().unwrap(), o)
        .unwrap();
    z.start_file("link/passwd", o).unwrap();
    z.write_all(b"pwned").unwrap();
    let archive = e.root.path().join("a.zip");
    std::fs::write(&archive, z.finish().unwrap().into_inner()).unwrap();
    extract_all(&archive, &e.dest);
    assert_contained(&e);
    let t = tree(&e.dest);
    assert!(t.contains("ok.txt"), "{t:?}");
    assert!(
        !t.iter()
            .any(|p| p.contains("evil1") || p.contains("evil2") || p.contains("evil3")),
        "{t:?}"
    );
    assert!(!e.root.path().join("evil1").exists());
    assert!(!e.root.path().join("evil2").exists());
}

#[test]
fn sevenz_names_stay_inside() {
    let e = env();
    let archive = e.root.path().join("a.7z");
    let mut w = sevenz_rust2::ArchiveWriter::create(&archive).unwrap();
    for name in ["ok.txt", "../evil", "/abs/evil2", "a/../../evil3"] {
        let r = w.push_archive_entry(sevenz_rust2::ArchiveEntry::new_file(name), Some(&b"x"[..]));
        let _ = r;
    }
    w.finish().unwrap();
    extract_all(&archive, &e.dest);
    assert_contained(&e);
    assert!(!e.root.path().join("evil").exists());
    assert!(!e.root.path().join("evil3").exists());
}

#[test]
fn existing_link_in_the_target_is_not_followed_for_a_new_directory() {
    // The user extracted a link earlier. A second archive has a directory
    // with the same name. The extract must not write into the link target.
    let e = env();
    std::os::unix::fs::symlink(&e.outside, e.dest.join("d")).unwrap();
    let mut b = tar::Builder::new(Vec::new());
    dir(&mut b, "d");
    file(&mut b, "d/x", b"data");
    let archive = e.root.path().join("a.tar");
    std::fs::write(&archive, b.into_inner().unwrap()).unwrap();
    extract_all(&archive, &e.dest);
    assert!(tree(&e.outside).is_empty(), "{:?}", tree(&e.outside));
}

#[tokio::test]
async fn members_with_the_same_base_name_stay_apart() {
    let e = env();
    let mut b = tar::Builder::new(Vec::new());
    file(&mut b, "a/x", b"A");
    file(&mut b, "b/x", b"B");
    file(&mut b, "x", b"TOP");
    let archive = e.root.path().join("a.tar");
    std::fs::write(&archive, b.into_inner().unwrap()).unwrap();
    let v: Arc<dyn Vfs> = Arc::new(ArchiveVfs::new(Location::local(&archive)));
    for (p, want) in [("/a/x", "A"), ("/b/x", "B"), ("/x", "TOP")] {
        let mut r = v.open_read(Path::new(p)).await.unwrap();
        let mut s = String::new();
        r.read_to_string(&mut s).await.unwrap();
        assert_eq!(s, want, "{p}");
        assert_eq!(
            v.metadata(Path::new(p)).await.unwrap().size(),
            want.len() as u64
        );
    }
    assert!(v.metadata(Path::new("/c/x")).await.is_err());
    assert!(v.metadata(Path::new("/a/b/x")).await.is_err());

    let (vfs, dest) = (v.clone(), e.dest.clone());
    tokio::task::spawn_blocking(move || {
        let rt = tokio::runtime::Handle::current();
        let one = |path: &str| vec![Location::new(vfs.clone(), PathBuf::from(path))];
        run_extract(&rt, &one("/a/x"), &dest, &Control::new(), &mut Quiet);
        assert_eq!(std::fs::read(dest.join("x")).unwrap(), b"A");
        run_extract(&rt, &one("/b"), &dest, &Control::new(), &mut Quiet);
        assert_eq!(std::fs::read(dest.join("b/x")).unwrap(), b"B");
        assert_eq!(std::fs::read(dest.join("x")).unwrap(), b"A");
    })
    .await
    .unwrap();
    assert!(!e.dest.join("a").exists());
}

fn gz(data: &[u8]) -> Vec<u8> {
    let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    e.write_all(data).unwrap();
    e.finish().unwrap()
}

fn sample_tar() -> Vec<u8> {
    let mut b = tar::Builder::new(Vec::new());
    file(&mut b, "a/x", &vec![1u8; 20_000]);
    link(&mut b, "l", "a/x");
    file(&mut b, "top.txt", b"top");
    b.into_inner().unwrap()
}

fn sample_zip() -> Vec<u8> {
    let o = zip::write::SimpleFileOptions::default();
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    z.start_file("a/x", o).unwrap();
    z.write_all(&vec![1u8; 20_000]).unwrap();
    z.start_file("top.txt", o).unwrap();
    z.write_all(b"top").unwrap();
    z.finish().unwrap().into_inner()
}

fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// List the archive and read each file. An error is allowed. A panic is not.
async fn probe(path: &Path) {
    let v = ArchiveVfs::new(Location::local(path));
    let mut rx = v.read_dir(Path::new("/"), 100);
    let mut stack = vec![PathBuf::from("/")];
    let mut seen = 0;
    while let Some(dir) = stack.pop() {
        seen += 1;
        if seen > 1000 {
            break;
        }
        let mut rx2 = if dir == Path::new("/") {
            std::mem::replace(&mut rx, v.read_dir(Path::new("/nonexistent"), 1))
        } else {
            v.read_dir(&dir, 100)
        };
        while let Some(batch) = rx2.recv().await {
            let batch = match batch {
                Ok(b) => b,
                Err(e) => {
                    assert!(!e.to_string().contains("panicked"), "{path:?}: {e}");
                    break;
                }
            };
            for entry in batch {
                let p = dir.join(entry.name());
                if entry.is_dir_like() {
                    stack.push(p);
                } else if let Ok(mut r) = v.open_read(&p).await {
                    let mut buf = Vec::new();
                    if let Err(e) = r.read_to_end(&mut buf).await {
                        assert!(!e.to_string().contains("panicked"), "{path:?}: {e}");
                    }
                }
            }
        }
    }
}

#[tokio::test]
async fn bad_archives_give_errors_not_panics() {
    let d = tempfile::tempdir().unwrap();
    let mut seven = d.path().join("seed.7z");
    {
        let mut w = sevenz_rust2::ArchiveWriter::create(&seven).unwrap();
        w.push_archive_entry(
            sevenz_rust2::ArchiveEntry::new_file("a/x"),
            Some(&vec![1u8; 20_000][..]),
        )
        .unwrap();
        w.finish().unwrap();
    }
    let seven_bytes = std::fs::read(&seven).unwrap();
    seven.pop();
    let xz = {
        let mut e =
            lzma_rust2::XzWriter::new(Vec::new(), lzma_rust2::XzOptions::with_preset(1)).unwrap();
        e.write_all(&sample_tar()).unwrap();
        e.finish().unwrap()
    };
    let bz = {
        let mut e = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        e.write_all(&sample_tar()).unwrap();
        e.finish().unwrap()
    };
    let zst = ruzstd::encoding::compress_to_vec(
        &sample_tar()[..],
        ruzstd::encoding::CompressionLevel::Fastest,
    );
    let seeds: Vec<(&str, Vec<u8>)> = vec![
        ("zip", sample_zip()),
        ("tar", sample_tar()),
        ("tar.gz", gz(&sample_tar())),
        ("7z", seven_bytes),
        ("tar.xz", xz.clone()),
        ("tar.bz2", bz.clone()),
        ("tar.zst", zst.clone()),
        ("gz", gz(&[3u8; 5000])),
        ("xz", xz),
        ("bz2", bz),
        ("zst", zst),
    ];
    let mut n = 0u64;
    for (ext, bytes) in seeds {
        let mut variants: Vec<Vec<u8>> = vec![Vec::new(), bytes[..1].to_vec(), noise(4096, 1)];
        for k in 1..8 {
            variants.push(bytes[..bytes.len() * k / 8].to_vec());
        }
        for k in 0..16 {
            let mut v = bytes.clone();
            let at = (noise(8, k)[0] as usize * 257 + k as usize * 31) % v.len();
            v[at] ^= 0xff;
            let at = (noise(8, k + 99)[3] as usize * 131) % v.len();
            v[at] = v[at].wrapping_add(1);
            variants.push(v);
        }
        // The magic bytes stay. The rest is noise.
        let mut v = bytes[..bytes.len().min(8)].to_vec();
        v.extend(noise(3000, 5));
        variants.push(v);
        for v in variants {
            n += 1;
            let p = d.path().join(format!("bad{n}.{ext}"));
            std::fs::write(&p, v).unwrap();
            tokio::time::timeout(std::time::Duration::from_secs(60), probe(&p))
                .await
                .expect("a bad archive takes too long");
        }
    }
}

#[tokio::test]
async fn bad_archives_of_external_formats_give_errors() {
    let d = tempfile::tempdir().unwrap();
    for (i, ext) in [
        "rar", "iso", "cab", "deb", "rpm", "cpio", "wim", "lzh", "arj", "msi",
    ]
    .iter()
    .enumerate()
    {
        let p = d.path().join(format!("bad.{ext}"));
        std::fs::write(&p, noise(5000, i as u64 + 3)).unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(60), probe(&p))
            .await
            .expect("a bad archive takes too long");
    }
}

#[tokio::test]
async fn a_decompression_bomb_is_read_in_small_parts() {
    // 64 MiB of zeros in a small file. The reader stops after 1 MiB.
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("bomb.bin.gz");
    std::fs::write(&p, gz(&vec![0u8; 64 * 1024 * 1024])).unwrap();
    let v = ArchiveVfs::new(Location::local(&p));
    let mut r = v.open_read(Path::new("/bomb.bin")).await.unwrap();
    let mut buf = vec![0u8; 1024 * 1024];
    r.read_exact(&mut buf).await.unwrap();
    drop(r);
}

#[tokio::test]
async fn deep_and_long_names_do_not_break_the_index() {
    let d = tempfile::tempdir().unwrap();
    let mut b = tar::Builder::new(Vec::new());
    let deep = "d/".repeat(1900) + "f";
    let mut h = tar::Header::new_gnu();
    h.set_size(1);
    h.set_mode(0o644);
    h.set_cksum();
    b.append_data(&mut h, &deep, &b"x"[..]).unwrap();
    let long = "n".repeat(90);
    file(&mut b, &long, b"y");
    let p = d.path().join("deep.tar");
    std::fs::write(&p, b.into_inner().unwrap()).unwrap();
    probe(&p).await;
}
