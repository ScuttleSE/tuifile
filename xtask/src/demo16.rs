//! Test data for milestone 16 (job queue, part 2).

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

/// Make the directory `jobs` in `root`: three large files and three
/// empty target directories. Each file has `mib` MiB. Return one line
/// for the summary.
pub fn make(root: &Path, mib: usize) -> std::io::Result<Vec<String>> {
    let dir = root.join("jobs");
    fs::create_dir_all(&dir)?;
    for (n, name) in ["a.bin", "b.bin", "c.bin"].iter().enumerate() {
        let mut f = File::create(dir.join(name))?;
        // Each file has different content, thus no file system can share
        // the blocks of two files.
        let block: Vec<u8> = (0..1024 * 1024)
            .map(|i| ((i + n * 7) % 253) as u8)
            .collect();
        for _ in 0..mib {
            f.write_all(&block)?;
        }
        f.sync_all()?;
    }
    for t in ["t1", "t2", "t3"] {
        fs::create_dir_all(dir.join(t))?;
    }
    Ok(vec![format!(
        "jobs: a.bin, b.bin and c.bin ({mib} MiB each), targets t1/, t2/ and t3/"
    )])
}
