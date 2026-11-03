//! The total size of a directory tree.

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

/// Add the sizes of all files below `dir`. The walk does not follow
/// symbolic links. It counts a symbolic link with the size of the link.
/// The walk ignores entries that it cannot read. When `stop` is true,
/// the walk stops and gives `None`. This function blocks.
pub fn dir_size(dir: &Path, stop: &AtomicBool) -> io::Result<Option<u64>> {
    let mut total = 0u64;
    let mut pending = vec![dir.to_path_buf()];
    let mut first = true;
    while let Some(d) = pending.pop() {
        if stop.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let read = match std::fs::read_dir(&d) {
            Ok(r) => r,
            Err(e) if first => return Err(e),
            Err(_) => continue,
        };
        first = false;
        for entry in read.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                pending.push(entry.path());
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    Ok(Some(total))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn adds_the_files_of_all_levels() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        std::fs::write(d.join("a"), [0u8; 10]).expect("write");
        std::fs::create_dir_all(d.join("s/t")).expect("mkdir");
        std::fs::write(d.join("s/b"), [0u8; 20]).expect("write");
        std::fs::write(d.join("s/t/c"), [0u8; 30]).expect("write");
        let stop = AtomicBool::new(false);
        assert_eq!(dir_size(d, &stop).expect("size"), Some(60));
    }

    #[test]
    fn does_not_follow_links() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        std::fs::create_dir(d.join("in")).expect("mkdir");
        std::fs::write(d.join("big"), [0u8; 1000]).expect("write");
        std::os::unix::fs::symlink(d, d.join("in/loop")).expect("link");
        let stop = AtomicBool::new(false);
        let n = dir_size(&d.join("in"), &stop).expect("size").expect("done");
        assert!(n < 1000, "{n}");
    }

    #[test]
    fn stop_gives_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let stop = AtomicBool::new(true);
        assert_eq!(dir_size(dir.path(), &stop).expect("size"), None);
    }

    #[test]
    fn missing_directory_is_an_error() {
        let stop = AtomicBool::new(false);
        assert!(dir_size(Path::new("/nonexistent/x"), &stop).is_err());
    }
}
