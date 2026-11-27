//! Test data for milestone 17 (synchronization).

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, SystemTime};

/// Write a file with a content and a time that is `days` days old.
fn put(root: &Path, rel: &str, data: &[u8], days: u64) -> std::io::Result<()> {
    let p = root.join(rel);
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    let mut f = File::create(&p)?;
    f.write_all(data)?;
    f.set_modified(SystemTime::now() - Duration::from_secs(days * 86400 + 3600))?;
    Ok(())
}

/// Make the directories `sync-left` and `sync-right` in `root`. Return
/// the lines for the summary.
pub fn make(root: &Path) -> std::io::Result<Vec<String>> {
    let (l, r) = (root.join("sync-left"), root.join("sync-right"));
    fs::create_dir_all(&l)?;
    fs::create_dir_all(&r)?;
    // The two files have the same size and time, and different content.
    put(&l, "same.txt", b"same\n", 10)?;
    put(&r, "same.txt", b"same\n", 10)?;
    put(&l, "content-differs.txt", b"abcd\n", 10)?;
    put(&r, "content-differs.txt", b"abce\n", 10)?;
    put(&l, "left-only.txt", b"only on the left\n", 5)?;
    put(&r, "right-only.txt", b"only on the right\n", 5)?;
    put(&l, "newer-left.txt", b"new text on the left\n", 1)?;
    put(&r, "newer-left.txt", b"old text\n", 20)?;
    put(&l, "newer-right.txt", b"old text\n", 20)?;
    put(&r, "newer-right.txt", b"new text on the right\n", 1)?;
    put(&l, "size-differs.txt", b"short\n", 7)?;
    put(&r, "size-differs.txt", b"a much longer text\n", 7)?;
    put(&l, "sub/inner-left.txt", b"inner left\n", 3)?;
    put(&r, "sub/inner-right.txt", b"inner right\n", 3)?;
    put(&l, "sub/shared.txt", b"shared\n", 4)?;
    put(&r, "sub/shared.txt", b"shared\n", 4)?;
    put(&l, "left-dir/a.txt", b"a\n", 2)?;
    put(&l, "left-dir/b.txt", b"b\n", 2)?;
    // A file on the left and a directory on the right: a conflict.
    put(&l, "clash", b"a file\n", 6)?;
    put(&r, "clash/inner.txt", b"in a directory\n", 6)?;
    put(&l, ".hidden-left", b"hidden\n", 8)?;
    put(&r, ".hidden-right", b"hidden\n", 8)?;
    // A filter like `*.txt` or `!*.tmp` removes these files.
    put(&l, "skip.tmp", b"temporary\n", 9)?;
    put(&r, "other.tmp", b"temporary\n", 9)?;
    Ok(vec![
        "sync-left/ and sync-right/: left-only, right-only, newer on each side, equal, \
         different size, same size with different content, subdirectory, \
         file against directory (clash), hidden files, *.tmp files"
            .to_string(),
    ])
}
