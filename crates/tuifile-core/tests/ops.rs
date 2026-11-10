//! Tests of the runners. Each test checks one rule of "Integrity of files".

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use tuifile_core::ops::{
    ConflictChoice, Control, ErrorChoice, Handler, Mode, OpError, Options, Progress, TEMP_PREFIX,
    run_delete, run_transfer, run_transfer_by_copy,
};

type OnProgress = Box<dyn FnMut(&Progress)>;

#[derive(Default)]
struct Script {
    errors: Vec<String>,
    conflicts: Vec<PathBuf>,
    on_error: Vec<ErrorChoice>,
    on_conflict: Vec<ConflictChoice>,
    last: Progress,
    on_progress: Option<OnProgress>,
}

impl Handler for Script {
    fn progress(&mut self, p: &Progress) {
        self.last = p.clone();
        if let Some(f) = &mut self.on_progress {
            f(p);
        }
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
    fs::create_dir(t.join("src")).unwrap();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        on_error: vec![ErrorChoice::Skip],
        ..Default::default()
    };
    let r = run_transfer_by_copy(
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

fn run(
    sources: &[PathBuf],
    dest: &Path,
    opts: Options,
    h: &mut Script,
) -> tuifile_core::ops::Report {
    run_transfer(sources, dest, opts, &Control::new(), h)
}

/// Run a move through the copy path. In one file system, a normal move
/// uses `rename` and does not copy.
fn run_by_copy(
    sources: &[PathBuf],
    dest: &Path,
    opts: Options,
    h: &mut Script,
) -> tuifile_core::ops::Report {
    run_transfer_by_copy(sources, dest, opts, &Control::new(), h)
}

// A8: the target directory is in the source through a link.
#[test]
fn copy_and_move_into_itself_through_a_link_are_refused() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let ln = d.path().join("ln");
    symlink(s.join("sub"), &ln).unwrap();
    for opts in [copy_opts(), move_opts()] {
        let mut h = Script::default();
        let r = run(std::slice::from_ref(&s), &ln, opts, &mut h);
        assert!(r.stopped);
        assert!(h.errors[0].contains("into itself"), "{:?}", h.errors);
        assert!(!s.join("sub/src").exists());
        assert_eq!(fs::read(s.join("a.txt")).unwrap(), b"alpha");
    }
}

// A8: a move of a directory into its own subdirectory.
#[test]
fn move_into_own_subdirectory_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let mut h = Script::default();
    let r = run(
        std::slice::from_ref(&s),
        &s.join("sub/deep"),
        move_opts(),
        &mut h,
    );
    assert!(r.stopped);
    assert!(h.errors[0].contains("into itself"), "{:?}", h.errors);
    assert_eq!(fs::read(s.join("sub/deep/c")).unwrap(), b"c");
    assert!(!s.join("sub/deep/src").exists());
}

// A9: the target is a hard link of the source.
#[test]
fn hard_link_target_is_the_same_file() {
    let d = tempfile::tempdir().unwrap();
    let src_dir = d.path().join("s");
    let t = d.path().join("t");
    fs::create_dir(&src_dir).unwrap();
    fs::create_dir(&t).unwrap();
    let f = src_dir.join("f");
    fs::write(&f, b"only copy").unwrap();
    fs::hard_link(&f, t.join("f")).unwrap();
    for opts in [copy_opts(), move_opts()] {
        let mut h = Script {
            on_conflict: vec![ConflictChoice::OverwriteAll],
            ..Default::default()
        };
        let r = run(std::slice::from_ref(&f), &t, opts, &mut h);
        assert!(r.stopped);
        assert!(h.errors[0].contains("the same"), "{:?}", h.errors);
        assert_eq!(fs::read(&f).unwrap(), b"only copy");
        assert_eq!(fs::read(t.join("f")).unwrap(), b"only copy");
    }
}

// A9: the target directory is the source directory through a link.
#[test]
fn same_file_through_a_linked_directory_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("f");
    fs::write(&f, b"only copy").unwrap();
    let ln = d.path().join("ln");
    symlink(d.path(), &ln).unwrap();
    for opts in [copy_opts(), move_opts()] {
        let mut h = Script {
            on_conflict: vec![ConflictChoice::OverwriteAll],
            ..Default::default()
        };
        let r = run(std::slice::from_ref(&f), &ln, opts, &mut h);
        assert!(r.stopped);
        assert!(h.errors[0].contains("the same"), "{:?}", h.errors);
        assert_eq!(fs::read(&f).unwrap(), b"only copy");
    }
    no_temp_files(d.path());
}

// A9: an overwrite of a link to the source replaces the link only.
#[test]
fn overwrite_of_a_link_to_the_source_keeps_the_source() {
    let d = tempfile::tempdir().unwrap();
    let s = d.path().join("s");
    let t = d.path().join("t");
    fs::create_dir(&s).unwrap();
    fs::create_dir(&t).unwrap();
    let f = s.join("f");
    fs::write(&f, b"only copy").unwrap();
    symlink(&f, t.join("f")).unwrap();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        ..Default::default()
    };
    let r = run(std::slice::from_ref(&f), &t, copy_opts(), &mut h);
    assert!(!r.stopped, "{:?}", h.errors);
    assert_eq!(fs::read(&f).unwrap(), b"only copy");
    assert!(fs::symlink_metadata(t.join("f")).unwrap().is_file());
    assert_eq!(fs::read(t.join("f")).unwrap(), b"only copy");
}

// A9: in a merged directory, the target file is a hard link of the source.
#[test]
fn move_onto_a_hard_link_in_a_merged_directory_keeps_the_data() {
    let d = tempfile::tempdir().unwrap();
    let s = d.path().join("dir");
    let t = d.path().join("t");
    fs::create_dir(&s).unwrap();
    fs::create_dir_all(t.join("dir")).unwrap();
    fs::write(s.join("f"), b"only copy").unwrap();
    fs::hard_link(s.join("f"), t.join("dir/f")).unwrap();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::OverwriteAll],
        ..Default::default()
    };
    let r = run(std::slice::from_ref(&s), &t, move_opts(), &mut h);
    assert!(!r.stopped, "{:?}", h.errors);
    assert!(h.errors.is_empty(), "{:?}", h.errors);
    assert_eq!(fs::read(t.join("dir/f")).unwrap(), b"only copy");
    assert!(!s.exists());
    no_temp_files(d.path());
}

// A10: a write error in the target keeps the source.
#[test]
fn write_error_in_a_move_keeps_the_source() {
    if rustix::process::geteuid().is_root() {
        return;
    }
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let t = d.path().join("dst");
    fs::create_dir_all(t.join("src/sub")).unwrap();
    fs::set_permissions(t.join("src/sub"), fs::Permissions::from_mode(0o500)).unwrap();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        on_error: vec![ErrorChoice::SkipAll],
        ..Default::default()
    };
    let r = run_by_copy(std::slice::from_ref(&s), &t, move_opts(), &mut h);
    fs::set_permissions(t.join("src/sub"), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!r.stopped, "{:?}", h.errors);
    assert!(!h.errors.is_empty());
    assert_eq!(fs::read(s.join("sub/b.bin")).unwrap().len(), 100_000);
    assert_eq!(fs::read(s.join("sub/deep/c")).unwrap(), b"c");
    assert!(s.join("sub/link").exists() || fs::symlink_metadata(s.join("sub/link")).is_ok());
    assert!(!s.join("a.txt").exists());
    assert_eq!(fs::read(t.join("src/a.txt")).unwrap(), b"alpha");
    no_temp_files(d.path());
}

// A10: a source that another program replaced after its copy stays.
#[test]
fn source_replaced_after_its_copy_is_not_removed() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let t = d.path().join("dst");
    fs::create_dir_all(t.join("src")).unwrap();
    let a = s.join("a.txt");
    let b = s.join("sub/b.bin");
    let mut done = false;
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        on_error: vec![ErrorChoice::Skip],
        on_progress: Some(Box::new(move |p: &Progress| {
            if !done && p.current == b {
                done = true;
                fs::remove_file(&a).unwrap();
                fs::write(&a, b"new data").unwrap();
            }
        })),
        ..Default::default()
    };
    let r = run_by_copy(std::slice::from_ref(&s), &t, move_opts(), &mut h);
    assert!(!r.stopped, "{:?}", h.errors);
    assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
    assert!(h.errors[0].contains("changed"), "{:?}", h.errors);
    assert_eq!(fs::read(s.join("a.txt")).unwrap(), b"new data");
    assert_eq!(fs::read(t.join("src/a.txt")).unwrap(), b"alpha");
}

// A10, A11: a source directory that another program replaced with a
// link. The removal does not go through the link.
#[test]
fn move_does_not_remove_through_a_replaced_directory() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let out = d.path().join("out");
    fs::create_dir(&out).unwrap();
    fs::write(out.join("b.bin"), b"precious").unwrap();
    let t = d.path().join("dst");
    fs::create_dir_all(t.join("src")).unwrap();
    let (sub, real, link) = (s.join("sub"), d.path().join("real"), s.join("sub/link"));
    let out2 = out.clone();
    let mut done = false;
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        on_error: vec![ErrorChoice::SkipAll],
        on_progress: Some(Box::new(move |p: &Progress| {
            if !done && p.current == link {
                done = true;
                fs::rename(&sub, &real).unwrap();
                symlink(&out2, &sub).unwrap();
            }
        })),
        ..Default::default()
    };
    let r = run_by_copy(std::slice::from_ref(&s), &t, move_opts(), &mut h);
    assert!(!r.stopped, "{:?}", h.errors);
    assert!(!h.errors.is_empty());
    assert_eq!(fs::read(out.join("b.bin")).unwrap(), b"precious");
}

// A11: a copy copies a link to a directory as a link.
#[test]
fn copy_keeps_a_link_to_a_directory_as_a_link() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let keep = d.path().join("keep");
    fs::create_dir(&keep).unwrap();
    fs::write(keep.join("k"), b"k").unwrap();
    symlink(&keep, s.join("dirlink")).unwrap();
    let t = d.path().join("dst");
    fs::create_dir(&t).unwrap();
    let mut h = Script::default();
    let r = run(std::slice::from_ref(&s), &t, copy_opts(), &mut h);
    assert!(!r.stopped, "{:?}", h.errors);
    let m = fs::symlink_metadata(t.join("src/dirlink")).unwrap();
    assert!(m.file_type().is_symlink());
    assert_eq!(fs::read_link(t.join("src/dirlink")).unwrap(), keep);
}

// A12: "all" choices apply to each file in a merged directory.
#[test]
fn conflict_choice_for_all_applies_in_merged_directories() {
    for (choice, expect) in [
        (ConflictChoice::SkipAll, &b"old"[..]),
        (ConflictChoice::OverwriteAll, &b"alpha"[..]),
    ] {
        let d = tempfile::tempdir().unwrap();
        let s = tree(d.path());
        let t = d.path().join("dst");
        fs::create_dir_all(t.join("src/sub/deep")).unwrap();
        fs::write(t.join("src/a.txt"), b"old").unwrap();
        fs::write(t.join("src/sub/deep/c"), b"old").unwrap();
        let mut h = Script {
            on_conflict: vec![choice],
            ..Default::default()
        };
        let r = run(std::slice::from_ref(&s), &t, copy_opts(), &mut h);
        assert!(!r.stopped, "{:?}", h.errors);
        assert_eq!(h.conflicts.len(), 1, "{:?}", h.conflicts);
        assert_eq!(fs::read(t.join("src/a.txt")).unwrap(), expect);
        let c = if choice == ConflictChoice::SkipAll {
            &b"old"[..]
        } else {
            &b"c"[..]
        };
        assert_eq!(fs::read(t.join("src/sub/deep/c")).unwrap(), c);
        assert_eq!(fs::read(t.join("src/sub/b.bin")).unwrap().len(), 100_000);
    }
}

// A13: a move that merges directories in one file system uses `rename`.
#[test]
fn move_merge_in_one_file_system_does_not_copy() {
    use std::os::unix::fs::MetadataExt;
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let t = d.path().join("dst");
    fs::create_dir_all(t.join("src/sub")).unwrap();
    fs::write(t.join("src/a.txt"), b"old").unwrap();
    fs::write(t.join("src/keep"), b"keep").unwrap();
    let ino_a = fs::metadata(s.join("a.txt")).unwrap().ino();
    let ino_deep = fs::metadata(s.join("sub/deep")).unwrap().ino();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Overwrite, ConflictChoice::Overwrite],
        ..Default::default()
    };
    let r = run(std::slice::from_ref(&s), &t, move_opts(), &mut h);
    assert!(!r.stopped, "{:?}", h.errors);
    assert!(h.errors.is_empty(), "{:?}", h.errors);
    assert_eq!(h.conflicts.len(), 2, "{:?}", h.conflicts);
    assert!(!s.exists());
    assert_eq!(fs::read(t.join("src/a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(t.join("src/keep")).unwrap(), b"keep");
    assert_eq!(fs::metadata(t.join("src/a.txt")).unwrap().ino(), ino_a);
    assert_eq!(
        fs::metadata(t.join("src/sub/deep")).unwrap().ino(),
        ino_deep
    );
    assert_eq!(fs::read(t.join("src/sub/b.bin")).unwrap().len(), 100_000);
    no_temp_files(d.path());
}

// A14: a skipped file in a merge keeps the file and its source directory.
#[test]
fn move_merge_skip_keeps_the_source() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let t = d.path().join("dst");
    fs::create_dir_all(t.join("src")).unwrap();
    fs::write(t.join("src/a.txt"), b"old").unwrap();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Overwrite, ConflictChoice::Skip],
        ..Default::default()
    };
    let r = run(std::slice::from_ref(&s), &t, move_opts(), &mut h);
    assert!(!r.stopped, "{:?}", h.errors);
    assert_eq!(fs::read(s.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(t.join("src/a.txt")).unwrap(), b"old");
    assert!(t.join("src/sub/deep/c").exists());
    assert!(!s.join("sub").exists());
}

// A15: a file and a directory with the same name in a merge is an error.
#[test]
fn move_merge_file_onto_directory_is_an_error() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let t = d.path().join("dst");
    fs::create_dir_all(t.join("src/a.txt")).unwrap();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::OverwriteAll],
        on_error: vec![ErrorChoice::Skip],
        ..Default::default()
    };
    let r = run(std::slice::from_ref(&s), &t, move_opts(), &mut h);
    assert!(!r.stopped, "{:?}", h.errors);
    assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
    assert_eq!(fs::read(s.join("a.txt")).unwrap(), b"alpha");
    assert!(t.join("src/a.txt").is_dir());
    assert!(t.join("src/sub/b.bin").exists());
}

// A16: a stop in a merge keeps each entry in the source or in the target.
#[test]
fn stopped_move_merge_keeps_all_data() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let t = d.path().join("dst");
    fs::create_dir_all(t.join("src/sub")).unwrap();
    let ctl = Control::new();
    let ctl2 = ctl.clone();
    let b = s.join("sub");
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        on_progress: Some(Box::new(move |p: &Progress| {
            if p.current == b {
                ctl2.stop();
            }
        })),
        ..Default::default()
    };
    let r = run_transfer(std::slice::from_ref(&s), &t, move_opts(), &ctl, &mut h);
    assert!(r.stopped);
    assert!(!s.join("a.txt").exists());
    assert_eq!(fs::read(t.join("src/a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(s.join("sub/b.bin")).unwrap().len(), 100_000);
    assert_eq!(fs::read(s.join("sub/deep/c")).unwrap(), b"c");
}
