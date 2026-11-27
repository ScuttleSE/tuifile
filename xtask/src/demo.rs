//! The command `demo-dir`. It makes a directory with test data for UAT.

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, SystemTime};

use tuifile_core::ops::{
    ConflictChoice, Control, ErrorChoice, Handler, OpError, PackFormat, Progress, run_pack,
};

const MARKER: &str = ".tuifile-demo";
const DEFAULT_MANY: usize = 100_000;

const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0,
    0x1f, 0x00, 0x05, 0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// The default size of `ops/big.bin` in MiB.
const DEFAULT_BIG_MIB: usize = 1024;

/// Run the command with the arguments after `demo-dir`.
pub fn run(args: &[String]) -> ExitCode {
    let mut path = None;
    let mut force = false;
    let mut many = DEFAULT_MANY;
    let mut big_mib = DEFAULT_BIG_MIB;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--force" => force = true,
            "--many" => match it.next().and_then(|n| n.parse().ok()) {
                Some(n) => many = n,
                None => return fail("--many needs a number"),
            },
            "--big" => match it.next().and_then(|n| n.parse().ok()) {
                Some(n) => big_mib = n,
                None => return fail("--big needs a number of MiB"),
            },
            _ if path.is_none() => path = Some(PathBuf::from(a)),
            _ => return fail("too many arguments"),
        }
    }
    let Some(path) = path else {
        return fail("usage: cargo xtask demo-dir <path> [--force] [--many N] [--big MIB]");
    };
    match generate(&path, force, many, big_mib) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e.to_string()),
    }
}

fn fail(msg: &str) -> ExitCode {
    eprintln!("demo-dir: {msg}");
    ExitCode::FAILURE
}

fn is_empty(p: &Path) -> std::io::Result<bool> {
    Ok(fs::read_dir(p)?.next().is_none())
}

fn err(msg: String) -> std::io::Error {
    std::io::Error::other(msg)
}

/// Make the demo directory at `root`.
pub fn generate(root: &Path, force: bool, many: usize, big_mib: usize) -> std::io::Result<()> {
    if root.exists() && !is_empty(root)? {
        if !force {
            return Err(err(format!(
                "{} is not empty. Use --force to replace a demo directory.",
                root.display()
            )));
        }
        if !root.join(MARKER).is_file() {
            return Err(err(format!(
                "{} has no {MARKER} file. It is not a demo directory.",
                root.display()
            )));
        }
        reset_modes(root);
        fs::remove_dir_all(root)?;
    }
    fs::create_dir_all(root)?;
    fs::write(root.join(MARKER), "Made by cargo xtask demo-dir.\n")?;

    let mut n = 0usize;
    let mut put = |rel: &str, data: &[u8], year: u64| -> std::io::Result<PathBuf> {
        let p = root.join(rel);
        if let Some(d) = p.parent() {
            fs::create_dir_all(d)?;
        }
        let mut f = File::create(&p)?;
        f.write_all(data)?;
        n += 1;
        let age =
            Duration::from_secs(year * 365 * 86400 + (n as u64 % 300) * 86400 + n as u64 * 977);
        f.set_modified(SystemTime::now() - age)?;
        Ok(p)
    };

    let text = "The quick brown fox jumps over the lazy dog.\n".repeat(20);
    put("docs/notes.txt", text.as_bytes(), 0)?;
    put(
        "docs/readme.md",
        b"# Demo\n\nSome *text* with a [link](http://example.com).\n\n- one\n- two\n",
        1,
    )?;
    put(
        "src/main.rs",
        b"fn main() {\n    println!(\"hello\");\n}\n",
        2,
    )?;
    put(
        "src/tool.py",
        b"#!/usr/bin/env python3\nprint('hello')\n",
        3,
    )?;
    put(
        "data/config.json",
        b"{\"name\": \"demo\", \"items\": [1, 2, 3]}\n",
        4,
    )?;
    put(
        "data/config.toml",
        b"[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
        5,
    )?;
    put("data/config.yaml", b"name: demo\nitems:\n  - 1\n  - 2\n", 6)?;
    let sh = put("src/run.sh", b"#!/bin/sh\necho hello\n", 0)?;
    fs::set_permissions(&sh, fs::Permissions::from_mode(0o755))?;
    put("media/pixel.png", PNG, 1)?;
    put(
        "media/archive.zip",
        b"PK\x03\x04placeholder\x00\x01\x02\x03",
        2,
    )?;
    put("media/backup.tar.gz", b"\x1f\x8b\x08\x00placeholder", 3)?;
    put("misc/Makefile", b"all:\n\techo hi\n", 4)?;
    put("misc/LICENSE", b"MIT License\n", 5)?;
    put("misc/empty.txt", b"", 6)?;
    put("misc/size-1k.bin", &[0xa5; 1024], 7)?;
    put("misc/size-5m.bin", &vec![0x5a; 5 * 1024 * 1024], 8)?;

    // Test data for the terminal viewer.
    let log: String = (1..=100_000)
        .map(|i| format!("{i:06} INFO request {i} done in {} ms\n", i % 97))
        .collect();
    put("view/big.log", log.as_bytes(), 0)?;
    let long: String = (1..=40)
        .map(|i| format!("{i:02} {}END\n", "long line text ".repeat(i * 3)))
        .collect();
    put("view/long-lines.txt", long.as_bytes(), 0)?;
    put(
        "view/tabs-and-utf8.txt",
        "a\tb\tc\nåäö 日本語 🎉\nctrl:\x01\x02 end\r\n".as_bytes(),
        0,
    )?;
    let mut bad = b"latin1: caf".to_vec();
    bad.extend_from_slice(&[0xe9, b'\n']);
    put("view/latin1.txt", &bad, 0)?;
    let binary: Vec<u8> = (0..4096u32).map(|i| (i % 256) as u8).collect();
    put("view/binary.dat", &binary, 0)?;
    put("view/gradient.bmp", &gradient_bmp(320, 200), 0)?;
    put(
        "view/shapes.svg",
        b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"120\">\
          <rect x=\"10\" y=\"10\" width=\"80\" height=\"100\" fill=\"#3a7\"/>\
          <circle cx=\"150\" cy=\"60\" r=\"40\" fill=\"#e64\"/></svg>\n",
        0,
    )?;
    for (i, sz) in [10usize, 300, 7_000, 90_000, 1_200_000].iter().enumerate() {
        put(
            &format!("sizes/file-{sz}.dat"),
            &vec![b'x'; *sz],
            i as u64 + 1,
        )?;
    }

    put(".hidden-file", b"hidden\n", 1)?;
    put(".config-like/app/settings.toml", b"x = 1\n", 2)?;
    put(".config-like/.secret", b"secret\n", 3)?;

    for name in ["file1", "file2", "file10", "file100", "File3", "file02"] {
        put(&format!("natural/{name}.txt"), b"n\n", 1)?;
    }
    put(
        &format!("names/{}.txt", "long-name-".repeat(22)),
        b"long\n",
        2,
    )?;
    for name in [
        "with spaces here.txt",
        " leading space.txt",
        "åäö.txt",
        "日本語.txt",
        "emoji 🎉🚀.txt",
        "combining e\u{301}.txt",
        "quote'\"s.txt",
        "-dash.txt",
    ] {
        put(&format!("names/{name}"), b"name\n", 3)?;
    }
    put("deep/l1/l2/l3/l4/l5/bottom.txt", b"deep\n", 4)?;

    symlink("docs/notes.txt", root.join("link-to-file"))?;
    symlink("docs", root.join("link-to-dir"))?;
    symlink("does-not-exist", root.join("link-dangling"))?;
    symlink("loop-b", root.join("loop-a"))?;
    symlink("loop-a", root.join("loop-b"))?;

    let fifo = Command::new("mkfifo")
        .arg(root.join("fifo"))
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    let many_dir = root.join("many");
    fs::create_dir_all(&many_dir)?;
    for i in 0..many {
        File::create(many_dir.join(format!("f{i:07}")))?;
    }

    // Test data for the file operations of milestone 2.
    for i in 0..3000 {
        put(
            &format!("ops/tree/dir{:02}/file{i:04}.txt", i % 30),
            format!("file {i}\n").as_bytes(),
            1,
        )?;
    }
    for name in ["a.txt", "b.txt", "c.txt"] {
        put(&format!("ops/conflict/src/{name}"), b"new content\n", 0)?;
    }
    for name in ["a.txt", "b.txt"] {
        put(&format!("ops/conflict/dst/{name}"), b"old\n", 3)?;
    }
    for name in [
        "photo.JPG",
        "photo.png",
        "notes.txt",
        "notes.md",
        "data.csv",
        "run.sh",
    ] {
        put(&format!("ops/patterns/{name}"), b"p\n", 2)?;
    }
    put("ops/patterns/dir.txt/inner", b"d\n", 2)?;
    put("ops/errors/good1.txt", b"good\n", 1)?;
    put("ops/errors/good2.txt", b"good\n", 1)?;
    let bad = put("ops/errors/unreadable.txt", b"bad\n", 1)?;
    fs::set_permissions(&bad, fs::Permissions::from_mode(0o000))?;
    let big = root.join("ops/big.bin");
    let mut f = File::create(&big)?;
    let block: Vec<u8> = (0..1024 * 1024).map(|i| (i % 251) as u8).collect();
    for _ in 0..big_mib {
        f.write_all(&block)?;
    }

    let secret = put("noaccess/secret.txt", b"no\n", 1)?;
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000))?;
    put("noaccess-dir/inner.txt", b"no\n", 1)?;
    fs::set_permissions(root.join("noaccess-dir"), fs::Permissions::from_mode(0o000))?;

    let archives = make_archives(root, &mut put)?;
    let viewer2 = crate::demo8::make(root)?;
    let search = crate::demo9::make(root)?;
    let audit = crate::demo_audit::make(root)?;
    let jobs = crate::demo16::make(root, (big_mib / 4).max(1))?;
    let sync = crate::demo17::make(root)?;
    let search2 = crate::demo18::make(root)?;

    println!("Demo directory: {}", root.display());
    println!("Archives: {archives}");
    println!("Files in many/: {many}");
    println!("Fifo: {}", if fifo { "yes" } else { "skipped" });
    println!("No access: noaccess/secret.txt, noaccess-dir/, ops/errors/unreadable.txt");
    println!("Size of ops/big.bin: {big_mib} MiB");
    for line in viewer2
        .into_iter()
        .chain(search)
        .chain(audit)
        .chain(jobs)
        .chain(sync)
        .chain(search2)
    {
        println!("{line}");
    }
    Ok(())
}

/// The function that writes a test file.
type PutFn<'a> = dyn FnMut(&str, &[u8], u64) -> std::io::Result<PathBuf> + 'a;

/// A handler for the pack runner. It skips each error.
struct Quiet;

impl Handler for Quiet {
    fn progress(&mut self, _: &Progress) {}
    fn error(&mut self, e: &OpError) -> ErrorChoice {
        eprintln!("pack: skip: {e}");
        ErrorChoice::Skip
    }
    fn conflict(&mut self, _: &Path, _: &Path) -> ConflictChoice {
        ConflictChoice::Overwrite
    }
}

/// Make test data for the archives of milestone 6. Return a summary.
fn make_archives(root: &Path, put: &mut PutFn<'_>) -> std::io::Result<String> {
    let dir = root.join("archives");
    put("archives/content/readme.txt", b"Text in an archive.\n", 1)?;
    put("archives/content/sub/deep.txt", b"deep\n", 2)?;
    put(
        "archives/content/sub/size-1m.bin",
        &vec![b'z'; 1024 * 1024],
        3,
    )?;
    let tool = put("archives/content/tool.sh", b"#!/bin/sh\necho hi\n", 4)?;
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o755))?;
    symlink("readme.txt", dir.join("content/link-to-readme"))?;
    let content = [dir.join("content")];
    let ctl = Control::new();
    let mut made = Vec::new();
    for format in PackFormat::ALL {
        let path = dir.join(format!("demo.{}", format.extension()));
        let report = run_pack(&content, &path, format, &ctl, &mut Quiet);
        if !report.stopped && path.is_file() {
            made.push(format.extension().to_string());
        }
    }
    // An archive in an archive.
    let inner = [dir.join("demo.tar.gz")];
    let nested = dir.join("nested.zip");
    if !run_pack(&inner, &nested, PackFormat::Zip, &ctl, &mut Quiet).stopped {
        made.push("nested.zip".into());
    }
    put(
        "archives/broken.zip",
        b"PK\x03\x04 this is not a zip file",
        1,
    )?;
    put("archives/single.txt.gz", &gzip(b"one file in gzip\n"), 1)?;
    for (name, format) in [("demo.cpio", "cpio"), ("demo.iso", "iso9660")] {
        let ok = Command::new("bsdtar")
            .arg(format!("--format={format}"))
            .arg("-cf")
            .arg(dir.join(name))
            .arg("-C")
            .arg(&dir)
            .arg("content")
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            made.push(name.into());
        }
    }
    Ok(made.join(", "))
}

/// Compress data with the `gzip` tool. Return the data without
/// compression when the tool is not available.
/// Make a 24-bit BMP image with a color gradient.
pub(crate) fn gradient_bmp(width: u32, height: u32) -> Vec<u8> {
    let row = (width * 3).div_ceil(4) * 4;
    let size = 54 + row * height;
    let mut out = Vec::with_capacity(size as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for y in 0..height {
        for x in 0..width {
            let r = (x * 255 / width) as u8;
            let g = (y * 255 / height) as u8;
            out.extend_from_slice(&[128, g, r]);
        }
        out.resize(out.len() + (row - width * 3) as usize, 0);
    }
    out
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let child = Command::new("gzip")
        .arg("-c")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn();
    let Ok(mut child) = child else {
        return data.to_vec();
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(data);
    }
    child
        .wait_with_output()
        .map_or_else(|_| data.to_vec(), |o| o.stdout)
}

fn reset_modes(p: &Path) {
    let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o755));
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                reset_modes(&e.path());
            } else if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                let _ = fs::set_permissions(e.path(), fs::Permissions::from_mode(0o644));
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn makes_entries() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("demo");
        generate(&root, false, 10, 1).unwrap();
        assert_eq!(
            fs::metadata(root.join("ops/big.bin")).unwrap().len(),
            1 << 20
        );
        assert!(root.join(MARKER).is_file());
        assert!(root.join("viewer2/sample.pdf").is_file());
        assert!(root.join("compare/left/same.txt").is_file());
        assert!(root.join("compare/right/mixed").is_dir());
        assert!(root.join("rename/IMG_0001.JPG").is_file());
        assert!(root.join("sync-left/left-only.txt").is_file());
        assert!(root.join("sync-right/clash").is_dir());
        assert!(root.join("search2/inside.tar.gz").is_file());
        assert!(root.join("search2/a/b/c/deep.txt").is_file());
        assert!(root.join("find/.hidden/secret.txt").is_file());
        assert!(fs::metadata(root.join("find/big/large.log")).unwrap().len() > 1 << 20);
        assert!(
            fs::metadata(root.join("viewer2/large-40mb.txt"))
                .unwrap()
                .len()
                > 16 << 20
        );
        assert_eq!(fs::read_dir(root.join("many")).unwrap().count(), 10);
        assert_eq!(
            fs::metadata(root.join("misc/size-1k.bin")).unwrap().len(),
            1024
        );
        assert!(
            fs::symlink_metadata(root.join("link-dangling"))
                .unwrap()
                .is_symlink()
        );
        assert!(fs::metadata(root.join("loop-a")).is_err());
        let m = fs::metadata(root.join("src/run.sh")).unwrap();
        assert_eq!(m.permissions().mode() & 0o777, 0o755);
        assert!(generate(&root, false, 10, 1).is_err());
        generate(&root, true, 5, 1).unwrap();
        assert_eq!(fs::read_dir(root.join("many")).unwrap().count(), 5);
        let other = t.path().join("other");
        fs::create_dir(&other).unwrap();
        fs::write(other.join("x"), "x").unwrap();
        assert!(generate(&other, true, 1, 1).is_err());
        reset_modes(&root);
    }
}
