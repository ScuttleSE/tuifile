//! Test data for milestone 18 (search, part 2).

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// Write a file with a content, a mode and a time that is `days` days
/// old.
fn put(root: &Path, rel: &str, data: &[u8], mode: u32, days: u64) -> std::io::Result<()> {
    let p = root.join(rel);
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    let mut f = File::create(&p)?;
    f.write_all(data)?;
    f.set_modified(SystemTime::now() - Duration::from_secs(days * 86400 + 3600))?;
    fs::set_permissions(&p, fs::Permissions::from_mode(mode))?;
    Ok(())
}

/// Make the directory `search2` in `root`. Return the lines for the
/// summary.
pub fn make(root: &Path) -> std::io::Result<Vec<String>> {
    let s = root.join("search2");
    fs::create_dir_all(&s)?;
    put(&s, "old.log", b"an old log line\n", 0o644, 800)?;
    put(&s, "recent.log", b"a new log line\n", 0o644, 0)?;
    put(&s, "big.bin", &vec![0u8; 3 * 1024 * 1024], 0o644, 2)?;
    put(&s, "run.sh", b"#!/bin/sh\necho run\n", 0o755, 3)?;
    put(&s, "todo.rs", b"fn main() {} // TODO: finish\n", 0o644, 1)?;
    put(&s, "done.rs", b"fn main() {}\n", 0o644, 1)?;
    put(
        &s,
        "fake.elf",
        b"\x7fELF\x02\x01\x01 not a real program",
        0o644,
        4,
    )?;
    put(&s, "a/b/c/deep.txt", b"deep needle\n", 0o644, 5)?;
    put(&s, "a/shallow.txt", b"shallow needle\n", 0o644, 5)?;

    let file = File::create(s.join("inside.tar.gz"))?;
    let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    let mut tar = tar::Builder::new(gz);
    for (name, data) in [
        ("docs/needle.txt", &b"a needle in the archive\n"[..]),
        ("docs/other.txt", &b"no match here\n"[..]),
        ("src/main.rs", &b"fn main() {} // TODO\n"[..]),
    ] {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(1_700_000_000);
        header.set_cksum();
        tar.append_data(&mut header, name, data)?;
    }
    tar.into_inner()?.finish()?.sync_all()?;
    Ok(vec![
        "search2/: old and recent logs, big.bin (3 MiB), run.sh (mode 755), TODO in \
         todo.rs, ELF bytes in fake.elf, files at depth 2 and 4, inside.tar.gz"
            .to_string(),
    ])
}
