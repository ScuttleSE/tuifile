//! Tests of the runners. Each test checks one rule of "Integrity of files".

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use tuifile_core::ops::{
    ConflictChoice, Control, ErrorChoice, Handler, Mode, OpError, Options, Progress, TEMP_PREFIX,
    run_delete, run_transfer,
};

#[derive(Default)]
struct Script {
    errors: Vec<String>,
    conflicts: Vec<PathBuf>,
    on_error: Vec<ErrorChoice>,
    on_conflict: Vec<ConflictChoice>,
    last: Progress,
}

impl Handler for Script {
    fn progress(&mut self, p: &Progress) {
        self.last = p.clone();
    }
    fn error(&mut self, e: &OpError) -> ErrorChoice {
        self.errors.push(e.to_string());
        if self.on_error.is_empty() {
            ErrorChoice::Stop
        } else {
            self.on_error.remove(0)
        }
    }
    fn conflict(&mut self, _src: &Path, dst: &Path) -> ConflictChoice {
        self.conflicts.push(dst.to_path_buf());
        if self.on_conflict.is_empty() {
            ConflictChoice::Stop
        } else {
            self.on_conflict.remove(0)
        }
    }
}

fn copy_opts() -> Options {
    Options {
        mode: Mode::Copy,
        check_content: false,
    }
}

fn move_opts() -> Options {
    Options {
        mode: Mode::Move,
        check_content: true,
    }
}

fn tree(root: &Path) -> PathBuf {
    let s = root.join("src");
    fs::create_dir_all(s.join("sub/deep")).unwrap();
    fs::write(s.join("a.txt"), b"alpha").unwrap();
    fs::write(s.join("sub/b.bin"), vec![3u8; 100_000]).unwrap();
    fs::write(s.join("sub/deep/c"), b"c").unwrap();
    symlink("../a.txt", s.join("sub/link")).unwrap();
    s
}

fn no_temp_files(dir: &Path) {
    for e in walk(dir) {
        let name = e.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            !name.starts_with(TEMP_PREFIX),
            "temporary file stays: {e:?}"
        );
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if fs::symlink_metadata(&p).unwrap().is_dir() {
            out.extend(walk(&p));
        }
        out.push(p);
    }
    out
}

#[test]
fn copy_tree_keeps_content_and_links() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let t = d.path().join("dst");
    fs::create_dir(&t).unwrap();
    let mut h = Script::default();
    let r = run_transfer(
        std::slice::from_ref(&s),
        &t,
        copy_opts(),
        &Control::new(),
        &mut h,
    );
    assert!(!r.stopped, "{:?}", h.errors);
    assert_eq!(fs::read(t.join("src/a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(t.join("src/sub/b.bin")).unwrap().len(), 100_000);
    assert_eq!(
        fs::read_link(t.join("src/sub/link")).unwrap(),
        Path::new("../a.txt")
    );
    assert!(s.join("a.txt").exists());
    assert_eq!(h.last.bytes_done, h.last.bytes_total);
    assert_eq!(h.last.files_done, 4);
    no_temp_files(d.path());
}

#[test]
fn conflict_skip_keeps_target_and_overwrite_replaces() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let t = d.path().join("dst");
    fs::create_dir_all(t.join("src/sub")).unwrap();
    fs::write(t.join("src/a.txt"), b"old").unwrap();
    fs::write(t.join("src/sub/b.bin"), b"old").unwrap();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Skip, ConflictChoice::Overwrite],
        ..Default::default()
    };
    let r = run_transfer(&[s], &t, copy_opts(), &Control::new(), &mut h);
    assert!(!r.stopped);
    assert_eq!(h.conflicts.len(), 2);
    assert_eq!(fs::read(t.join("src/a.txt")).unwrap(), b"old");
    assert_eq!(fs::read(t.join("src/sub/b.bin")).unwrap().len(), 100_000);
    assert_eq!(r.skipped, 1);
}

#[test]
fn copy_into_itself_is_an_error() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let mut h = Script::default();
    let r = run_transfer(
        std::slice::from_ref(&s),
        &s.join("sub"),
        copy_opts(),
        &Control::new(),
        &mut h,
    );
    assert!(r.stopped);
    assert!(h.errors[0].contains("into itself"), "{:?}", h.errors);
    assert!(!s.join("sub/src").exists());
}

#[test]
fn stopped_move_keeps_source_and_removes_temp_files() {
    let d = tempfile::tempdir().unwrap();
    let s = d.path().join("big");
    fs::write(&s, vec![1u8; 32 << 20]).unwrap();
    let t = d.path().join("dst");
    fs::create_dir(&t).unwrap();
    // `copy::tests::stop_removes_temp_file_and_keeps_target` stops in the
    // middle of a file. This test stops the runner before the first item.
    let ctl = Control::new();
    ctl.stop();
    let mut h = Script::default();
    let r = run_transfer(std::slice::from_ref(&s), &t, move_opts(), &ctl, &mut h);
    assert!(r.stopped);
    assert_eq!(fs::metadata(&s).unwrap().len(), 32 << 20);
    assert!(!t.join("big").exists());
    no_temp_files(d.path());
}

#[test]
fn unreadable_file_skip_keeps_source_directory_on_move() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    fs::set_permissions(s.join("sub/b.bin"), fs::Permissions::from_mode(0o0)).unwrap();
    let t = d.path().join("dst");
    fs::create_dir(&t).unwrap();
    // The move goes through the copy because the target directory exists.
    fs::create_dir(t.join("src")).unwrap();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        on_error: vec![ErrorChoice::Skip],
        ..Default::default()
    };
    let r = run_transfer(
        std::slice::from_ref(&s),
        &t,
        move_opts(),
        &Control::new(),
        &mut h,
    );
    assert!(!r.stopped, "{:?}", h.errors);
    assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
    // The file with the error stays. Its directories stay.
    assert!(s.join("sub/b.bin").exists());
    assert!(!s.join("a.txt").exists());
    assert!(!s.join("sub/deep").exists());
    assert_eq!(fs::read(t.join("src/sub/deep/c")).unwrap(), b"c");
    assert!(!t.join("src/sub/b.bin").exists());
    no_temp_files(d.path());
}

#[test]
fn move_in_one_file_system_renames() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let t = d.path().join("dst");
    fs::create_dir(&t).unwrap();
    let mut h = Script::default();
    let r = run_transfer(
        std::slice::from_ref(&s),
        &t,
        move_opts(),
        &Control::new(),
        &mut h,
    );
    assert!(!r.stopped);
    assert!(!s.exists());
    assert_eq!(fs::read(t.join("src/a.txt")).unwrap(), b"alpha");
}

#[test]
fn move_conflict_skip_keeps_both() {
    let d = tempfile::tempdir().unwrap();
    let s = d.path().join("f");
    fs::write(&s, b"new").unwrap();
    let t = d.path().join("dst");
    fs::create_dir(&t).unwrap();
    fs::write(t.join("f"), b"old").unwrap();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Skip],
        ..Default::default()
    };
    run_transfer(
        std::slice::from_ref(&s),
        &t,
        move_opts(),
        &Control::new(),
        &mut h,
    );
    assert_eq!(fs::read(&s).unwrap(), b"new");
    assert_eq!(fs::read(t.join("f")).unwrap(), b"old");
}

#[test]
fn no_space_error_can_stop() {
    let d = tempfile::tempdir().unwrap();
    let s = d.path().join("f");
    fs::write(&s, b"x").unwrap();
    // /dev/shm or the temp dir have space. A sparse file with a large
    // size makes the check fail without the use of disk space.
    let f = fs::File::create(&s).unwrap();
    f.set_len(1 << 60).unwrap();
    let t = d.path().join("dst");
    fs::create_dir(&t).unwrap();
    let mut h = Script::default();
    let r = run_transfer(&[s], &t, copy_opts(), &Control::new(), &mut h);
    assert!(r.stopped);
    assert!(h.errors[0].contains("free space"), "{:?}", h.errors);
    assert!(fs::read_dir(&t).unwrap().next().is_none());
}

#[test]
fn delete_does_not_follow_links() {
    let d = tempfile::tempdir().unwrap();
    let keep = d.path().join("keep");
    fs::create_dir(&keep).unwrap();
    fs::write(keep.join("precious"), b"p").unwrap();
    let s = d.path().join("gone");
    fs::create_dir_all(s.join("x")).unwrap();
    fs::write(s.join("x/f"), b"f").unwrap();
    symlink(&keep, s.join("link-to-keep")).unwrap();
    let mut h = Script::default();
    let r = run_delete(std::slice::from_ref(&s), &Control::new(), &mut h);
    assert!(!r.stopped);
    assert!(!s.exists());
    assert_eq!(fs::read(keep.join("precious")).unwrap(), b"p");
    assert_eq!(h.last.files_done, h.last.files_total);
}

#[test]
fn delete_error_skip_keeps_parent() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let s = d.path().join("gone");
    fs::create_dir_all(s.join("locked")).unwrap();
    fs::write(s.join("locked/f"), b"f").unwrap();
    fs::write(s.join("other"), b"o").unwrap();
    fs::set_permissions(s.join("locked"), fs::Permissions::from_mode(0o500)).unwrap();
    let mut h = Script {
        on_error: vec![ErrorChoice::SkipAll],
        ..Default::default()
    };
    let r = run_delete(std::slice::from_ref(&s), &Control::new(), &mut h);
    fs::set_permissions(s.join("locked"), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!r.stopped);
    assert_eq!(h.errors.len(), 1);
    assert!(s.join("locked/f").exists());
    assert!(!s.join("other").exists());
}

#[test]
fn missing_target_directory_is_an_error() {
    let d = tempfile::tempdir().unwrap();
    let s = d.path().join("f");
    fs::write(&s, b"x").unwrap();
    let mut h = Script::default();
    let r = run_transfer(
        std::slice::from_ref(&s),
        &d.path().join("nothing"),
        move_opts(),
        &Control::new(),
        &mut h,
    );
    assert!(r.stopped);
    assert!(h.errors[0].contains("nothing"), "{:?}", h.errors);
    assert!(s.exists());
}
