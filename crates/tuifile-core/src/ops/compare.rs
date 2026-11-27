//! The content compare of two directories. It is a read-only job.
//!
//! The runner reads each pair of files through the VFS. Thus it also
//! works in archives. It compares the bytes block by block and stops at
//! the first different block. A hash cannot stop early. Thus the runner
//! does not use a hash.

use std::ffi::OsString;
use std::io;

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::runtime::Handle;

use super::run::{Handler, Progress, Report};
use super::{Control, OpError};
use crate::location::Location;

/// The size of the read buffer of each file.
const BLOCK: usize = 256 * 1024;

/// Read until `buf` is full or the file ends. Return the number of bytes.
async fn fill(r: &mut (dyn AsyncRead + Send + Unpin), buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..]).await {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

enum Outcome {
    Equal,
    Different,
    Stopped,
}

fn compare_one(
    rt: &Handle,
    a: &Location,
    b: &Location,
    ctl: &Control,
    mut on_bytes: impl FnMut(u64),
) -> Result<Outcome, OpError> {
    let vfs_err = |p: &Location| {
        let path = p.path.clone();
        move |e: crate::vfs::VfsError| OpError::Io {
            op: "read",
            path,
            source: io::Error::other(e.to_string()),
        }
    };
    let mut ra = rt.block_on(a.vfs.open_read(&a.path)).map_err(vfs_err(a))?;
    let mut rb = rt.block_on(b.vfs.open_read(&b.path)).map_err(vfs_err(b))?;
    let mut ba = vec![0u8; BLOCK];
    let mut bb = vec![0u8; BLOCK];
    loop {
        if ctl.is_stopped() {
            return Ok(Outcome::Stopped);
        }
        let na = rt
            .block_on(fill(&mut *ra, &mut ba))
            .map_err(OpError::io("read", &a.path))?;
        let nb = rt
            .block_on(fill(&mut *rb, &mut bb))
            .map_err(OpError::io("read", &b.path))?;
        if na != nb || ba[..na] != bb[..nb] {
            return Ok(Outcome::Different);
        }
        on_bytes(na as u64);
        if na < BLOCK {
            return Ok(Outcome::Equal);
        }
    }
}

/// Compare the content of the files `names` in the directories `left`
/// and `right`. Each name has the size of the file for the progress.
///
/// The report has the indices of the names that are different in
/// `differ`. A file that the runner cannot read counts in `errors`, and
/// its index is in `errored` and in `differ`. A read error does not stop the job and does not
/// call `error` of the handler. The runner runs in a blocking task of
/// the runtime `rt`.
pub fn run_compare(
    rt: &Handle,
    left: &Location,
    right: &Location,
    names: &[(OsString, u64)],
    ctl: &Control,
    h: &mut dyn Handler,
) -> Report {
    let mut report = Report::default();
    let mut progress = Progress {
        files_total: names.len(),
        bytes_total: names.iter().map(|(_, s)| *s).sum(),
        ..Progress::default()
    };
    for (i, (name, _)) in names.iter().enumerate() {
        if ctl.is_stopped() {
            report.stopped = true;
            break;
        }
        let (a, b) = (left.join(name), right.join(name));
        progress.current = a.path.clone();
        h.progress(&progress);
        let before = progress.bytes_done;
        let outcome = compare_one(rt, &a, &b, ctl, |n| {
            progress.bytes_done += n;
            h.progress(&progress);
        });
        match outcome {
            Ok(Outcome::Equal) => {}
            Ok(Outcome::Different) => report.differ.push(i),
            Ok(Outcome::Stopped) => {
                report.stopped = true;
                break;
            }
            Err(_) => {
                report.errors += 1;
                report.errored.push(i);
                report.differ.push(i);
            }
        }
        // A file that ended early or failed does not add its full size.
        progress.bytes_done = before + names[i].1;
        progress.files_done += 1;
        report.done += 1;
    }
    h.progress(&progress);
    report
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::ops::{ConflictChoice, ErrorChoice};
    use std::fs;
    use std::path::Path;

    #[derive(Default)]
    struct H {
        last: Option<Progress>,
        asked: usize,
    }

    impl Handler for H {
        fn progress(&mut self, p: &Progress) {
            self.last = Some(p.clone());
        }
        fn error(&mut self, _: &OpError) -> ErrorChoice {
            self.asked += 1;
            ErrorChoice::Stop
        }
        fn conflict(&mut self, _: &Path, _: &Path) -> ConflictChoice {
            ConflictChoice::Stop
        }
    }

    fn run(l: &Path, r: &Path, names: &[(&str, u64)], ctl: &Control) -> (Report, H) {
        let names: Vec<(OsString, u64)> = names.iter().map(|(n, s)| ((*n).into(), *s)).collect();
        let (l, r) = (Location::local(l), Location::local(r));
        let mut h = H::default();
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let report = run_compare(rt.handle(), &l, &r, &names, ctl, &mut h);
        (report, h)
    }

    fn pair() -> (tempfile::TempDir, tempfile::TempDir) {
        (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap())
    }

    #[test]
    fn finds_different_files() {
        let (l, r) = pair();
        let big = vec![7u8; BLOCK * 2 + 10];
        let mut big2 = big.clone();
        *big2.last_mut().unwrap() = 8;
        fs::write(l.path().join("same"), &big).unwrap();
        fs::write(r.path().join("same"), &big).unwrap();
        fs::write(l.path().join("diff"), &big).unwrap();
        fs::write(r.path().join("diff"), &big2).unwrap();
        fs::write(l.path().join("small"), b"abc").unwrap();
        fs::write(r.path().join("small"), b"abd").unwrap();
        fs::write(l.path().join("empty"), b"").unwrap();
        fs::write(r.path().join("empty"), b"").unwrap();
        let n = big.len() as u64;
        let (rep, h) = run(
            l.path(),
            r.path(),
            &[("same", n), ("diff", n), ("small", 3), ("empty", 0)],
            &Control::new(),
        );
        assert_eq!(rep.differ, vec![1, 2]);
        assert_eq!((rep.done, rep.errors, rep.stopped), (4, 0, false));
        let p = h.last.unwrap();
        assert_eq!((p.files_done, p.files_total), (4, 4));
        assert_eq!(p.bytes_done, p.bytes_total);
    }

    #[test]
    fn exact_block_size_is_equal() {
        let (l, r) = pair();
        let data = vec![1u8; BLOCK];
        fs::write(l.path().join("a"), &data).unwrap();
        fs::write(r.path().join("a"), &data).unwrap();
        let (rep, _) = run(l.path(), r.path(), &[("a", BLOCK as u64)], &Control::new());
        assert!(rep.differ.is_empty());
    }

    #[test]
    fn size_that_changed_is_different() {
        let (l, r) = pair();
        fs::write(l.path().join("a"), b"abc").unwrap();
        fs::write(r.path().join("a"), b"abcd").unwrap();
        let (rep, _) = run(l.path(), r.path(), &[("a", 3)], &Control::new());
        assert_eq!(rep.differ, vec![0]);
    }

    #[test]
    fn read_error_marks_and_continues() {
        let (l, r) = pair();
        fs::write(l.path().join("gone"), b"x").unwrap();
        fs::write(l.path().join("b"), b"x").unwrap();
        fs::write(r.path().join("b"), b"y").unwrap();
        let (rep, h) = run(
            l.path(),
            r.path(),
            &[("gone", 1), ("b", 1)],
            &Control::new(),
        );
        assert_eq!(rep.differ, vec![0, 1]);
        assert_eq!(rep.errored, vec![0]);
        assert_eq!(rep.errors, 1);
        assert_eq!(rep.done, 2);
        assert_eq!(h.asked, 0);
        assert!(!rep.stopped);
    }

    #[test]
    fn stop_ends_the_job() {
        let (l, r) = pair();
        fs::write(l.path().join("a"), b"x").unwrap();
        fs::write(r.path().join("a"), b"y").unwrap();
        let ctl = Control::new();
        ctl.stop();
        let (rep, _) = run(l.path(), r.path(), &[("a", 1)], &ctl);
        assert!(rep.stopped);
        assert!(rep.differ.is_empty());
        assert_eq!(rep.done, 0);
    }

    #[test]
    fn works_in_an_archive() {
        use std::io::Write;
        let (l, r) = pair();
        fs::write(l.path().join("a"), b"hello").unwrap();
        let zip_path = r.path().join("x.zip");
        let mut z = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
        z.start_file("a", zip::write::SimpleFileOptions::default())
            .unwrap();
        z.write_all(b"hellO").unwrap();
        z.finish().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let vfs = crate::ArchiveVfs::new(Location::local(&zip_path));
        let right = Location::new(std::sync::Arc::new(vfs), "/");
        let mut h = H::default();
        let rep = run_compare(
            rt.handle(),
            &Location::local(l.path()),
            &right,
            &[("a".into(), 5)],
            &Control::new(),
            &mut h,
        );
        assert_eq!(rep.differ, vec![0]);
        assert_eq!(rep.errors, 0);
    }
}
