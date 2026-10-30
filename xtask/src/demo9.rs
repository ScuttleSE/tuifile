//! Test data for milestone 9 (search, multi-rename, compare).

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The base time of the compare data: 14 November 2023.
const BASE: u64 = 1_700_000_000;
const HOUR: u64 = 3600;

/// Make the directories `compare`, `rename` and `find` in `root`.
/// Return one line for each group.
pub fn make(root: &Path) -> std::io::Result<Vec<String>> {
    let mut notes = Vec::new();
    compare(&root.join("compare"))?;
    notes.push(
        "compare: left/ and right/ (time, size, content, directory and type differences)"
            .to_string(),
    );
    rename(&root.join("rename"))?;
    notes.push("rename: 7 IMG files, IMG_README, 1.txt, 2.txt, 3.txt, existing.txt".to_string());
    let n = find(&root.join("find"))?;
    notes.push(format!(
        "find: tree with {n} files, 'needle' in 5 files (1 MiB file, NEEDLE, hidden dir)"
    ));
    Ok(notes)
}

fn at(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

fn put(dir: &Path, rel: &str, data: &[u8], mtime: u64) -> std::io::Result<()> {
    let p = dir.join(rel);
    if let Some(d) = p.parent() {
        fs::create_dir_all(d)?;
    }
    let mut f = File::create(&p)?;
    f.write_all(data)?;
    f.set_modified(at(mtime))
}

fn compare(dir: &Path) -> std::io::Result<()> {
    let (l, r) = (dir.join("left"), dir.join("right"));
    fs::create_dir_all(&l)?;
    fs::create_dir_all(&r)?;
    put(&l, "only-left.txt", b"only left\n", BASE)?;
    put(&r, "only-right.txt", b"only right\n", BASE)?;
    put(&l, "same.txt", b"same content\n", BASE)?;
    put(&r, "same.txt", b"same content\n", BASE)?;
    put(&l, "newer-left.txt", b"same content\n", BASE + HOUR)?;
    put(&r, "newer-left.txt", b"same content\n", BASE)?;
    put(&l, "newer-right.txt", b"same content\n", BASE)?;
    put(&r, "newer-right.txt", b"same content\n", BASE + HOUR)?;
    put(&l, "different-size.txt", b"short\n", BASE)?;
    put(&r, "different-size.txt", b"a longer content\n", BASE)?;
    put(&l, "same-size-other-content.txt", b"AAAAAAAAAA\n", BASE)?;
    put(&r, "same-size-other-content.txt", b"BBBBBBBBBB\n", BASE)?;
    put(&l, "dir-only-left/inner.txt", b"x\n", BASE)?;
    put(&r, "dir-only-right/inner.txt", b"x\n", BASE)?;
    put(&l, "dir-both/inner.txt", b"left\n", BASE)?;
    put(&r, "dir-both/inner.txt", b"right side\n", BASE)?;
    put(&l, "mixed", b"a file on the left\n", BASE)?;
    put(&r, "mixed/inner.txt", b"x\n", BASE)?;
    Ok(())
}

fn rename(dir: &Path) -> std::io::Result<()> {
    let names = [
        "IMG_0001.JPG",
        "IMG_0002.jpg",
        "IMG_0003.Jpeg",
        "IMG_0004.PNG",
        "IMG_0005.png",
        "IMG_0006.JPG",
        "IMG_0007.gif",
        "IMG_README",
    ];
    for n in names {
        put(dir, n, format!("{n}\n").as_bytes(), BASE)?;
    }
    for (n, t) in [("1.txt", "one"), ("2.txt", "two"), ("3.txt", "three")] {
        put(dir, n, format!("{t}\n").as_bytes(), BASE)?;
    }
    put(dir, "existing.txt", b"existing\n", BASE)
}

/// Make the tree for the search. Return the number of files.
fn find(dir: &Path) -> std::io::Result<usize> {
    let mut n = 0;
    let mut f = |rel: &str, data: &[u8]| -> std::io::Result<()> {
        n += 1;
        put(dir, rel, data, BASE)
    };
    f("README.txt", b"The root of the search tree.\n")?;
    f("docs/notes.txt", b"First line.\nA needle in the text.\n")?;
    f("docs/other.txt", b"Nothing here.\n")?;
    f("src/a/b/c/deep.txt", b"Deep file.\nthe needle is deep\n")?;
    f("src/a/b/c/clean.txt", b"No match.\n")?;
    f("upper/shout.txt", b"THE NEEDLE IN UPPER CASE\n")?;
    f(
        "needle-name.md",
        b"The name has the word, the text does not.\n",
    )?;
    f(".hidden/secret.txt", b"hidden needle\n")?;
    let mut big = b"filler line for a large file\n".repeat(40_000);
    big.extend_from_slice(b"the needle is at the end\n");
    f("big/large.log", &big)?;
    for d in 0..20 {
        for i in 0..100 {
            let rel = format!("bulk/dir-{d:02}/report-{d:02}{i:02}.txt");
            f(&rel, format!("report {d} {i}\n").as_bytes())?;
        }
    }
    Ok(n)
}
