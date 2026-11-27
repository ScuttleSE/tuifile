//! Tests with bad files. A bad file must give an error or a fallback.
//! It must not give a panic, a hang or a large use of memory.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::Duration;

use tuifile_core::location::Location;

use super::{Content, LoadError, Loaded, Options, guard_load, load};

fn run(path: &Path) -> Result<Loaded, LoadError> {
    let options = Options {
        dark: true,
        previewers: Vec::new(),
        encoding: None,
    };
    let cancel = AtomicBool::new(false);
    guard_load(|| {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(load(&Location::local(path), options, &cancel))
    })
}

/// Run a load in a thread. Fail when it takes too long.
fn run_timeout(path: &Path, seconds: u64) -> Result<Loaded, LoadError> {
    let (tx, rx) = mpsc::channel();
    let path = path.to_path_buf();
    std::thread::spawn(move || {
        let _ = tx.send(run(&path));
    });
    rx.recv_timeout(Duration::from_secs(seconds))
        .expect("the load takes too long")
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

const MAGIC: &[&[u8]] = &[
    b"",
    b"\x89PNG\r\n\x1a\n",
    b"\xff\xd8\xff\xe0",
    b"GIF89a",
    b"RIFF\x10\x00\x00\x00WEBPVP8 ",
    b"BM",
    b"II*\x00",
    b"%PDF-1.7\n1 0 obj\n",
    b"ID3\x04\x00\x00",
    b"OggS\x00\x02",
    b"fLaC\x00\x00\x00\x22",
    b"RIFF\x10\x00\x00\x00WAVEfmt ",
    b"\x00\x01\x00\x00\x00\x10",
    b"OTTO\x00\x10",
    b"ttcf\x00\x01\x00\x00",
    b"<svg xmlns=",
    b"PK\x03\x04",
    b"7z\xbc\xaf\x27\x1c",
    b"\x1f\x8b\x08",
    b"\x00\x00\x00\x18ftypmp42",
];

const EXTENSIONS: &[&str] = &[
    "png", "jpg", "gif", "webp", "bmp", "ico", "tiff", "svg", "pdf", "mp3", "flac", "ogg", "wav",
    "m4a", "ttf", "otf", "ttc", "md", "json", "toml", "yaml", "txt", "rs", "bin", "zip", "tar",
    "gz", "7z", "xz", "zst", "bz2", "mp4", "mkv",
];

#[test]
fn garbage_with_each_extension_does_not_panic() {
    let dir = tempfile::tempdir().unwrap();
    for ext in EXTENSIONS {
        for (n, magic) in MAGIC.iter().enumerate() {
            for (m, body) in [noise(3000, 7 + n as u64), vec![0; 500], vec![0xff; 700]]
                .into_iter()
                .enumerate()
            {
                let p = dir.path().join(format!("garbage{n}_{m}.{ext}"));
                let mut data = magic.to_vec();
                data.extend(body);
                std::fs::write(&p, &data).unwrap();
                // A parser can panic. The viewer must catch it and show the
                // hex fallback. Archives and videos can give an error.
                let result = run_timeout(&p, 120);
                let may_fail = n >= 16
                    || matches!(
                        *ext,
                        "zip" | "tar" | "gz" | "7z" | "xz" | "zst" | "bz2" | "mp4" | "mkv"
                    );
                match result {
                    Ok(_) => {}
                    Err(LoadError::Failed(e)) => {
                        assert!(may_fail, "{}: {e}", p.display());
                        assert!(!e.contains("stopped the viewer"), "{}", p.display());
                    }
                    Err(e) => panic!("{}: {e:?}", p.display()),
                }
            }
        }
    }
}

#[test]
fn deep_nesting_gives_an_error_not_a_stack_overflow() {
    let dir = tempfile::tempdir().unwrap();
    let depth = 100_000;
    let cases = [
        (
            "deep.json",
            format!("{}{}", "[".repeat(depth), "]".repeat(depth)),
        ),
        ("open.json", "[".repeat(depth)),
        ("obj.json", "{\"a\":".repeat(depth)),
        (
            "deep.yaml",
            format!("{}{}", "[".repeat(depth), "]".repeat(depth)),
        ),
        ("deep2.yaml", "- ".repeat(depth)),
        (
            "deep.toml",
            format!("a = {}{}", "[".repeat(depth), "]".repeat(depth)),
        ),
        (
            "inline.toml",
            format!("a = {}1{}", "{a=".repeat(depth), "}".repeat(depth)),
        ),
    ];
    for (name, text) in cases {
        let p = dir.path().join(name);
        std::fs::write(&p, text).unwrap();
        let l = run_timeout(&p, 60).unwrap();
        // The viewer shows the text and tells why it did not format it.
        assert!(matches!(l.content, Content::Text(_)), "{name}");
        assert!(l.note.is_some() || l.kind.contains("formatted"), "{name}");
    }
}

#[test]
fn yaml_alias_bomb_does_not_hang() {
    let mut text = String::from("a0: &a0 [x, x, x, x, x, x, x, x, x]\n");
    for i in 1..12 {
        text.push_str(&format!(
            "a{i}: &a{i} [*a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}, *a{p}]\n",
            p = i - 1
        ));
    }
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("bomb.yaml");
    std::fs::write(&p, text).unwrap();
    let l = run_timeout(&p, 20).unwrap();
    assert!(matches!(l.content, Content::Text(_)));
}

#[test]
fn huge_single_line_loads() {
    let dir = tempfile::tempdir().unwrap();
    for ext in ["txt", "rs", "json", "md"] {
        let p = dir.path().join(format!("line.{ext}"));
        std::fs::write(&p, "a".repeat(6 * 1024 * 1024)).unwrap();
        let l = run_timeout(&p, 120).unwrap();
        assert!(
            matches!(l.content, Content::Text(_) | Content::Markdown(_)),
            "{ext}"
        );
    }
}

#[test]
fn image_header_with_huge_size_is_refused() {
    // A PNG header that says 2^31 x 2^31 pixels, with no data.
    let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR".to_vec();
    png.extend(0x7fff_ffffu32.to_be_bytes());
    png.extend(0x7fff_ffffu32.to_be_bytes());
    png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("huge.png");
    std::fs::write(&p, png).unwrap();
    let l = run_timeout(&p, 20).unwrap();
    assert!(!matches!(l.content, Content::Image(_)));
}

#[test]
fn a_panic_in_a_load_gives_an_error() {
    let r = guard_load(|| panic!("test"));
    assert!(matches!(r, Err(LoadError::Failed(_))));
    let r = super::guarded::<()>(|| panic!("test"));
    assert!(r.is_err());
}
