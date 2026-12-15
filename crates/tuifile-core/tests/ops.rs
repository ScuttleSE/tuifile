//! Tests of the runners. Each test checks one rule of "Integrity of files".

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use tuifile_core::ops::{
    ConflictChoice, Control, CopyOptions, ErrorChoice, Handler, Keep, Mode, NameMask, OpError,
    Options, Progress, TEMP_PREFIX, run_delete, run_secure_delete, run_transfer,
    run_transfer_by_copy,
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
    Options::new(Mode::Copy)
}

fn move_opts() -> Options {
    Options {
        check_content: true,
        ..Options::new(Mode::Move)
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

// A10, issue 13: an edit to the same inode after its copy keeps the
// source. The test runs with and without the check of the content.
#[test]
fn source_edited_after_its_copy_is_not_removed() {
    use std::io::Write;
    for check_content in [true, false] {
        let d = tempfile::tempdir().unwrap();
        let s = tree(d.path());
        let t = d.path().join("dst");
        fs::create_dir_all(t.join("src")).unwrap();
        let a = s.join("a.txt");
        let ino = fs::metadata(&a).unwrap().ino();
        let b = s.join("sub/b.bin");
        let mut done = false;
        let mut h = Script {
            on_conflict: vec![ConflictChoice::Overwrite],
            on_error: vec![ErrorChoice::Skip],
            on_progress: Some(Box::new(move |p: &Progress| {
                if !done && p.current == b {
                    done = true;
                    let mut f = fs::OpenOptions::new().append(true).open(&a).unwrap();
                    f.write_all(b" edit").unwrap();
                }
            })),
            ..Default::default()
        };
        let opts = Options {
            check_content,
            ..Options::new(Mode::Move)
        };
        let r = run_by_copy(std::slice::from_ref(&s), &t, opts, &mut h);
        assert!(!r.stopped, "{:?}", h.errors);
        assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
        assert!(h.errors[0].contains("changed"), "{:?}", h.errors);
        assert_eq!(fs::metadata(s.join("a.txt")).unwrap().ino(), ino);
        assert_eq!(fs::read(s.join("a.txt")).unwrap(), b"alpha edit");
        assert_eq!(fs::read(t.join("src/a.txt")).unwrap(), b"alpha");
        assert!(!s.join("sub/b.bin").exists());
    }
}

// Issue 13: a file that the user selected directly. An edit after its
// copy keeps it. An unchanged file in the same job moves.
#[test]
fn selected_file_edited_after_its_copy_is_not_removed() {
    use std::io::Write;
    for check_content in [true, false] {
        let d = tempfile::tempdir().unwrap();
        let s = tree(d.path());
        let t = d.path().join("dst");
        fs::create_dir(&t).unwrap();
        let a = s.join("a.txt");
        let c = s.join("sub/deep/c");
        let a2 = a.clone();
        let mut done = false;
        let mut h = Script {
            on_error: vec![ErrorChoice::Skip],
            on_progress: Some(Box::new(move |p: &Progress| {
                if !done && p.current == c {
                    done = true;
                    let mut f = fs::OpenOptions::new().append(true).open(&a2).unwrap();
                    f.write_all(b"!").unwrap();
                }
            })),
            ..Default::default()
        };
        let opts = Options {
            check_content,
            ..Options::new(Mode::Move)
        };
        let r = run_by_copy(&[a.clone(), s.join("sub/deep/c")], &t, opts, &mut h);
        assert!(!r.stopped, "{:?}", h.errors);
        assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
        assert_eq!(fs::read(&a).unwrap(), b"alpha!");
        assert_eq!(fs::read(t.join("a.txt")).unwrap(), b"alpha");
        assert!(!s.join("sub/deep/c").exists());
        assert_eq!(fs::read(t.join("c")).unwrap(), b"c");
    }
}

/// Make the hard links `a` and `b` in `dir` with the same content.
fn hard_links(dir: &Path) -> (PathBuf, PathBuf) {
    fs::create_dir_all(dir).unwrap();
    let (a, b) = (dir.join("a"), dir.join("b"));
    fs::write(&a, b"same").unwrap();
    fs::hard_link(&a, &b).unwrap();
    (a, b)
}

// Issue 28: a move of two hard links to the same file. The removal of
// the first name changes the change time. The second name must move.
#[test]
fn move_of_hard_links_removes_all_names() {
    for in_dir in [false, true] {
        for check_content in [true, false] {
            let d = tempfile::tempdir().unwrap();
            let s = d.path().join("src");
            let (a, b) = hard_links(&s);
            let t = d.path().join("dst");
            fs::create_dir(&t).unwrap();
            let mut h = Script::default();
            let opts = Options {
                check_content,
                ..Options::new(Mode::Move)
            };
            let sources = if in_dir { vec![s.clone()] } else { vec![a, b] };
            let r = run_by_copy(&sources, &t, opts, &mut h);
            let case = format!("in_dir: {in_dir}, check: {check_content}");
            assert!(!r.stopped, "{case}: {:?}", h.errors);
            assert!(h.errors.is_empty(), "{case}: {:?}", h.errors);
            let out = if in_dir { t.join("src") } else { t.clone() };
            assert_eq!(fs::read(out.join("a")).unwrap(), b"same", "{case}");
            assert_eq!(fs::read(out.join("b")).unwrap(), b"same", "{case}");
            if in_dir {
                assert!(!s.exists(), "{case}");
            } else {
                assert!(fs::read_dir(&s).unwrap().next().is_none(), "{case}");
            }
        }
    }
}

// Issue 28: an edit through one hard link after the copy keeps both
// names. The fix of issue 28 must not remove an edited file.
#[test]
fn move_of_hard_links_keeps_an_edit_through_a_link() {
    use std::io::Write;
    for in_dir in [false, true] {
        for check_content in [true, false] {
            let d = tempfile::tempdir().unwrap();
            let s = d.path().join("src");
            let (a, b) = hard_links(&s);
            fs::write(s.join("c"), b"c").unwrap();
            let t = d.path().join("dst");
            fs::create_dir(&t).unwrap();
            let (c, b2) = (s.join("c"), b.clone());
            let mut done = false;
            let mut h = Script {
                on_error: vec![ErrorChoice::Skip, ErrorChoice::Skip],
                on_progress: Some(Box::new(move |p: &Progress| {
                    if !done && p.current == c {
                        done = true;
                        let mut f = fs::OpenOptions::new().append(true).open(&b2).unwrap();
                        f.write_all(b" edit").unwrap();
                    }
                })),
                ..Default::default()
            };
            let opts = Options {
                check_content,
                ..Options::new(Mode::Move)
            };
            let sources = if in_dir {
                vec![s.clone()]
            } else {
                vec![a.clone(), b.clone(), s.join("c")]
            };
            let r = run_by_copy(&sources, &t, opts, &mut h);
            let case = format!("in_dir: {in_dir}, check: {check_content}");
            assert!(!r.stopped, "{case}: {:?}", h.errors);
            assert_eq!(h.errors.len(), 2, "{case}: {:?}", h.errors);
            assert_eq!(fs::read(&a).unwrap(), b"same edit", "{case}");
            assert_eq!(fs::read(&b).unwrap(), b"same edit", "{case}");
            assert!(!s.join("c").exists(), "{case}");
        }
    }
}

// Issue 30: an edit through a hard link in a directory after the copy
// of the selected file. The edit keeps the modification time. The job
// must keep `a`: its copy has the old content.
#[test]
fn edit_before_a_later_link_copy_keeps_the_older_source() {
    use std::io::Write;
    for check_content in [true, false] {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("src");
        let dir = s.join("dir");
        fs::create_dir_all(&dir).unwrap();
        let (a, b) = (s.join("a"), dir.join("b"));
        fs::write(&a, b"old!").unwrap();
        fs::hard_link(&a, &b).unwrap();
        let t = d.path().join("dst");
        fs::create_dir(&t).unwrap();
        let (b2, ta) = (b.clone(), t.join("a"));
        let mut done = false;
        let mut h = Script {
            on_error: vec![ErrorChoice::Skip],
            on_progress: Some(Box::new(move |p: &Progress| {
                if !done && p.current == b2 {
                    done = true;
                    assert_eq!(fs::read(&ta).unwrap(), b"old!");
                    let m = fs::metadata(&b2).unwrap();
                    let mut f = fs::OpenOptions::new().write(true).open(&b2).unwrap();
                    f.write_all(b"new!").unwrap();
                    // Each call sets the change time. Repeat until the
                    // coarse clock gives a new change time.
                    for _ in 0..1_000_000 {
                        f.set_modified(m.modified().unwrap()).unwrap();
                        let n = fs::metadata(&b2).unwrap();
                        if (n.ctime(), n.ctime_nsec()) != (m.ctime(), m.ctime_nsec()) {
                            break;
                        }
                    }
                    let n = fs::metadata(&b2).unwrap();
                    assert_ne!((n.ctime(), n.ctime_nsec()), (m.ctime(), m.ctime_nsec()));
                    assert_eq!(n.modified().unwrap(), m.modified().unwrap());
                }
            })),
            ..Default::default()
        };
        let opts = Options {
            check_content,
            ..Options::new(Mode::Move)
        };
        let r = run_by_copy(&[a.clone(), dir.clone()], &t, opts, &mut h);
        let case = format!("check: {check_content}");
        assert!(!r.stopped, "{case}: {:?}", h.errors);
        assert_eq!(h.errors.len(), 1, "{case}: {:?}", h.errors);
        assert!(h.errors[0].contains("changed"), "{case}: {:?}", h.errors);
        assert_eq!(fs::read(&a).unwrap(), b"new!", "{case}");
        assert_eq!(fs::read(t.join("a")).unwrap(), b"old!", "{case}");
        assert_eq!(fs::read(t.join("dir/b")).unwrap(), b"new!", "{case}");
        assert!(!b.exists(), "{case}");
    }
}

// Issue 30: unchanged hard links in several directories and a link that
// the user did not select. All selected names move.
#[test]
fn unchanged_links_in_several_directories_all_move() {
    for check_content in [true, false] {
        let d = tempfile::tempdir().unwrap();
        let s = d.path().join("src");
        let (x, y) = (s.join("x"), s.join("y"));
        fs::create_dir_all(x.join("deep")).unwrap();
        fs::create_dir_all(&y).unwrap();
        let a = s.join("a");
        fs::write(&a, b"data").unwrap();
        let links = [x.join("b"), x.join("deep/c"), y.join("d")];
        for l in &links {
            fs::hard_link(&a, l).unwrap();
        }
        let keep = d.path().join("outside");
        fs::hard_link(&a, &keep).unwrap();
        let t = d.path().join("dst");
        fs::create_dir(&t).unwrap();
        let mut h = Script::default();
        let opts = Options {
            check_content,
            ..Options::new(Mode::Move)
        };
        let r = run_by_copy(&[a.clone(), x, y], &t, opts, &mut h);
        let case = format!("check: {check_content}");
        assert!(!r.stopped, "{case}: {:?}", h.errors);
        assert!(h.errors.is_empty(), "{case}: {:?}", h.errors);
        assert!(fs::read_dir(&s).unwrap().next().is_none(), "{case}");
        for n in ["a", "x/b", "x/deep/c", "y/d"] {
            assert_eq!(fs::read(t.join(n)).unwrap(), b"data", "{case}: {n}");
        }
        assert_eq!(fs::read(&keep).unwrap(), b"data", "{case}");
    }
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

fn with_copy(mut opts: Options, copy: CopyOptions) -> Options {
    opts.copy = copy;
    opts
}

fn masked(mask: &str) -> CopyOptions {
    CopyOptions {
        mask: Some(NameMask::parse(mask).unwrap()),
        ..CopyOptions::default()
    }
}

#[test]
fn mask_copies_into_the_same_directory() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let f = s.join("a.txt");
    let mut h = Script::default();
    let opts = with_copy(copy_opts(), masked("*.bak"));
    let r = run_transfer(
        &[f.clone(), s.join("sub")],
        &s,
        opts,
        &Control::new(),
        &mut h,
    );
    assert!(!r.stopped, "{:?}", h.errors);
    assert_eq!(fs::read(s.join("a.bak")).unwrap(), b"alpha");
    assert_eq!(fs::read(&f).unwrap(), b"alpha");
    // Only the selected entry gets the new name. Its entries keep their names.
    assert_eq!(fs::read(s.join("sub.bak/deep/c")).unwrap(), b"c");
    assert!(s.join("sub/deep/c").exists());
    no_temp_files(d.path());
}

#[test]
fn mask_move_renames_and_removes_the_source() {
    for by_copy in [false, true] {
        let d = tempfile::tempdir().unwrap();
        let s = tree(d.path());
        let t = d.path().join("dst");
        fs::create_dir(&t).unwrap();
        let mut h = Script::default();
        let opts = with_copy(move_opts(), masked("new_*.*"));
        let srcs = [s.join("a.txt"), s.join("sub")];
        let r = if by_copy {
            run_transfer_by_copy(&srcs, &t, opts, &Control::new(), &mut h)
        } else {
            run_transfer(&srcs, &t, opts, &Control::new(), &mut h)
        };
        assert!(!r.stopped, "{:?}", h.errors);
        assert_eq!(fs::read(t.join("new_a.txt")).unwrap(), b"alpha");
        assert_eq!(fs::read(t.join("new_sub/deep/c")).unwrap(), b"c");
        assert!(!s.join("a.txt").exists() && !s.join("sub").exists());
        no_temp_files(d.path());
    }
}

#[test]
fn conflict_with_a_renamed_target_asks_and_keeps_the_old_file() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    fs::write(s.join("a.bak"), b"old").unwrap();
    let mut h = Script {
        on_conflict: vec![ConflictChoice::Skip],
        ..Default::default()
    };
    let opts = with_copy(move_opts(), masked("*.bak"));
    let r = run_transfer_by_copy(
        &[s.join("a.txt")],
        &s,
        opts.clone(),
        &Control::new(),
        &mut h,
    );
    assert!(!r.stopped);
    assert_eq!(h.conflicts, [s.join("a.bak")]);
    assert_eq!(fs::read(s.join("a.bak")).unwrap(), b"old");
    // A skip keeps the source of a move.
    assert_eq!(fs::read(s.join("a.txt")).unwrap(), b"alpha");

    let mut h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        ..Default::default()
    };
    let r = run_transfer_by_copy(&[s.join("a.txt")], &s, opts, &Control::new(), &mut h);
    assert!(!r.stopped, "{:?}", h.errors);
    assert_eq!(fs::read(s.join("a.bak")).unwrap(), b"alpha");
    assert!(!s.join("a.txt").exists());
    no_temp_files(d.path());
}

#[test]
fn mask_that_gives_one_name_for_two_sources_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    fs::write(s.join("b.txt"), b"beta").unwrap();
    let t = d.path().join("dst");
    fs::create_dir(&t).unwrap();
    let mut h = Script::default();
    let opts = with_copy(move_opts(), masked("x.*"));
    let srcs = [s.join("a.txt"), s.join("b.txt")];
    let r = run_transfer(&srcs, &t, opts, &Control::new(), &mut h);
    assert!(r.stopped);
    assert!(h.errors[0].contains("same target"), "{:?}", h.errors);
    assert_eq!(fs::read(s.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(s.join("b.txt")).unwrap(), b"beta");
    assert!(fs::read_dir(&t).unwrap().next().is_none());
}

#[test]
fn mask_that_targets_a_different_source_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    fs::write(s.join("a.bak"), b"backup").unwrap();
    // The move of `a.txt` to `a.bak` can replace the source `a.bak`
    // before its own move.
    let mut h = Script {
        on_conflict: vec![ConflictChoice::OverwriteAll],
        ..Default::default()
    };
    let opts = with_copy(move_opts(), masked("*.bak"));
    let srcs = [s.join("a.txt"), s.join("a.bak")];
    let r = run_transfer(&srcs, &s, opts, &Control::new(), &mut h);
    assert!(r.stopped);
    assert_eq!(fs::read(s.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(fs::read(s.join("a.bak")).unwrap(), b"backup");
}

#[test]
fn mask_that_makes_an_empty_name_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let mut h = Script::default();
    let opts = with_copy(copy_opts(), masked("."));
    let r = run_transfer(&[s.join("a.txt")], &s, opts, &Control::new(), &mut h);
    assert!(r.stopped);
    assert!(h.errors[0].contains("incorrect name"), "{:?}", h.errors);
    no_temp_files(d.path());
}

#[test]
fn copy_without_keep_gives_new_times_and_mode() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    fs::set_permissions(s.join("a.txt"), fs::Permissions::from_mode(0o700)).unwrap();
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    fs::File::options()
        .write(true)
        .open(s.join("a.txt"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    let t = d.path().join("dst");
    fs::create_dir(&t).unwrap();
    let copy = CopyOptions {
        keep: Keep {
            owner: false,
            permissions: false,
            times: false,
        },
        ..CopyOptions::default()
    };
    let mut h = Script::default();
    let r = run_transfer(
        std::slice::from_ref(&s),
        &t,
        with_copy(copy_opts(), copy),
        &Control::new(),
        &mut h,
    );
    assert!(!r.stopped, "{:?}", h.errors);
    let m = fs::metadata(t.join("src/a.txt")).unwrap();
    assert_ne!(m.modified().unwrap(), old);
    assert_eq!(m.permissions().mode() & 0o111, 0);
    // The links stay links.
    assert!(
        fs::symlink_metadata(t.join("src/sub/link"))
            .unwrap()
            .is_symlink()
    );
    no_temp_files(d.path());
}

#[test]
fn follow_links_copies_the_target_of_each_link() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    symlink("sub", s.join("dirlink")).unwrap();
    symlink("missing", s.join("broken")).unwrap();
    symlink("..", s.join("sub/deep/up")).unwrap();
    let t = d.path().join("dst");
    fs::create_dir(&t).unwrap();
    let copy = CopyOptions {
        follow_links: true,
        ..CopyOptions::default()
    };
    let mut h = Script {
        on_error: vec![ErrorChoice::SkipAll],
        ..Default::default()
    };
    let r = run_transfer(
        &[s.join("sub/link"), s.join("dirlink"), s.join("broken")],
        &t,
        with_copy(copy_opts(), copy),
        &Control::new(),
        &mut h,
    );
    assert!(!r.stopped, "{:?}", h.errors);
    let link = t.join("link");
    assert!(fs::symlink_metadata(&link).unwrap().is_file());
    assert_eq!(fs::read(&link).unwrap(), b"alpha");
    let dir = t.join("dirlink");
    assert!(fs::symlink_metadata(&dir).unwrap().is_dir());
    assert_eq!(fs::read(dir.join("deep/c")).unwrap(), b"c");
    assert!(fs::symlink_metadata(dir.join("link")).unwrap().is_file());
    // A link that points to no entry stays a link.
    assert!(fs::symlink_metadata(t.join("broken")).unwrap().is_symlink());
    // The loop `deep/up` -> `sub` gives one error and no copy.
    assert_eq!(h.errors.len(), 1, "{:?}", h.errors);
    assert!(h.errors[0].contains("contains it"), "{:?}", h.errors);
    assert!(!dir.join("deep/up").exists());
    // The sources do not change.
    assert!(
        fs::symlink_metadata(s.join("dirlink"))
            .unwrap()
            .is_symlink()
    );
    no_temp_files(d.path());
}

#[test]
fn move_never_follows_links() {
    let d = tempfile::tempdir().unwrap();
    let s = tree(d.path());
    let t = d.path().join("dst");
    fs::create_dir(&t).unwrap();
    let copy = CopyOptions {
        follow_links: true,
        ..CopyOptions::default()
    };
    let mut h = Script::default();
    let r = run_transfer_by_copy(
        &[s.join("sub/link")],
        &t,
        with_copy(move_opts(), copy),
        &Control::new(),
        &mut h,
    );
    assert!(!r.stopped, "{:?}", h.errors);
    assert!(fs::symlink_metadata(t.join("link")).unwrap().is_symlink());
    assert_eq!(fs::read(s.join("a.txt")).unwrap(), b"alpha");
}

/// True when `dir` is on a copy-on-write file system. A secure delete
/// gives an error there, thus the tests do nothing.
#[allow(clippy::unnecessary_cast)]
fn on_cow(dir: &Path) -> bool {
    let t = rustix::fs::statfs(dir).unwrap().f_type as u64 & 0xffff_ffff;
    [0x9123_683e, 0x2fc1_2fc1, 0xca45_1a4e, 0xf2f5_2010, 0x3434].contains(&t)
}

/// Open `path` for read. The open file keeps the inode after the unlink.
fn hold(path: &Path) -> fs::File {
    fs::File::open(path).unwrap()
}

fn contents(f: &mut fs::File) -> Vec<u8> {
    use std::io::{Read, Seek};
    f.rewind().unwrap();
    let mut v = Vec::new();
    f.read_to_end(&mut v).unwrap();
    v
}

#[test]
fn secure_delete_writes_zeros_before_unlink() {
    let d = tempfile::tempdir().unwrap();
    if on_cow(d.path()) {
        return;
    }
    let f = d.path().join("secret");
    fs::write(&f, vec![0xaau8; 3_000_000]).unwrap();
    let mut held = hold(&f);
    let mut h = Script::default();
    let r = run_secure_delete(std::slice::from_ref(&f), 3, &Control::new(), &mut h);
    assert!(!r.stopped);
    assert_eq!(r.done, 1);
    assert!(!f.exists());
    let v = contents(&mut held);
    assert_eq!(v.len(), 3_000_000);
    assert!(v.iter().all(|&b| b == 0));
    assert_eq!(h.last.bytes_total, 9_000_000);
    assert_eq!(h.last.bytes_done, 9_000_000);
}

#[test]
fn secure_delete_writes_random_data_before_the_last_pass() {
    let d = tempfile::tempdir().unwrap();
    if on_cow(d.path()) {
        return;
    }
    let f = d.path().join("secret");
    fs::write(&f, vec![0u8; 2_500_000]).unwrap();
    let held = std::rc::Rc::new(std::cell::RefCell::new(hold(&f)));
    let seen = std::rc::Rc::new(std::cell::RefCell::new(None));
    let (held2, seen2) = (held.clone(), seen.clone());
    let mut h = Script {
        // At the end of pass 1 of 2, the file has random data.
        on_progress: Some(Box::new(move |p: &Progress| {
            if p.bytes_done == 2_500_000 && seen2.borrow().is_none() {
                *seen2.borrow_mut() = Some(contents(&mut held2.borrow_mut()));
            }
        })),
        ..Default::default()
    };
    let r = run_secure_delete(std::slice::from_ref(&f), 2, &Control::new(), &mut h);
    assert!(!r.stopped);
    let first = seen.borrow_mut().take().unwrap();
    let zeros = first.iter().filter(|&&b| b == 0).count();
    assert!(zeros < first.len() / 100, "pass 1 is not random");
    assert!(contents(&mut held.borrow_mut()).iter().all(|&b| b == 0));
}

#[test]
fn secure_delete_does_not_follow_links() {
    let d = tempfile::tempdir().unwrap();
    if on_cow(d.path()) {
        return;
    }
    let keep = d.path().join("keep");
    fs::write(&keep, b"precious").unwrap();
    let s = d.path().join("tree");
    fs::create_dir(&s).unwrap();
    fs::create_dir(d.path().join("keepdir")).unwrap();
    fs::write(d.path().join("keepdir/x"), b"x").unwrap();
    symlink(&keep, s.join("link")).unwrap();
    symlink(d.path().join("keepdir"), s.join("dirlink")).unwrap();
    let top = d.path().join("toplink");
    symlink(&keep, &top).unwrap();
    let mut h = Script::default();
    let r = run_secure_delete(&[s.clone(), top.clone()], 1, &Control::new(), &mut h);
    assert!(!r.stopped);
    assert!(!s.exists());
    assert!(fs::symlink_metadata(&top).is_err());
    assert_eq!(fs::read(&keep).unwrap(), b"precious");
    assert_eq!(fs::read(d.path().join("keepdir/x")).unwrap(), b"x");
}

#[test]
fn secure_delete_recurses_into_directories() {
    let d = tempfile::tempdir().unwrap();
    if on_cow(d.path()) {
        return;
    }
    let s = tree(d.path());
    fs::remove_file(s.join("sub/link")).unwrap();
    let mut held = [
        hold(&s.join("a.txt")),
        hold(&s.join("sub/b.bin")),
        hold(&s.join("sub/deep/c")),
    ];
    let mut h = Script::default();
    let r = run_secure_delete(std::slice::from_ref(&s), 1, &Control::new(), &mut h);
    assert!(!r.stopped);
    assert!(!s.exists());
    for f in &mut held {
        let v = contents(f);
        assert!(!v.is_empty());
        assert!(v.iter().all(|&b| b == 0));
    }
    assert_eq!(h.last.files_done, h.last.files_total);
    assert_eq!(h.last.bytes_done, 5 + 100_000 + 1);
}

#[test]
fn secure_delete_stop_keeps_the_file() {
    let d = tempfile::tempdir().unwrap();
    if on_cow(d.path()) {
        return;
    }
    let f = d.path().join("big");
    let g = d.path().join("next");
    fs::write(&f, vec![7u8; 4_000_000]).unwrap();
    fs::write(&g, b"next").unwrap();
    let ctl = Control::new();
    let stop = ctl.clone();
    let mut h = Script {
        on_progress: Some(Box::new(move |p: &Progress| {
            if p.bytes_done > 0 {
                stop.stop();
            }
        })),
        ..Default::default()
    };
    let r = run_secure_delete(&[f.clone(), g.clone()], 1, &ctl, &mut h);
    assert!(r.stopped);
    assert!(f.exists());
    assert_eq!(fs::read(&g).unwrap(), b"next");
    assert!(h.last.bytes_done < 4_000_000);
}

#[test]
fn secure_delete_refuses_hard_links() {
    let d = tempfile::tempdir().unwrap();
    if on_cow(d.path()) {
        return;
    }
    let f = d.path().join("f");
    let other = d.path().join("other");
    fs::write(&f, b"shared").unwrap();
    fs::hard_link(&f, &other).unwrap();
    let mut h = Script {
        on_error: vec![ErrorChoice::Skip],
        ..Default::default()
    };
    let r = run_secure_delete(std::slice::from_ref(&f), 1, &Control::new(), &mut h);
    assert!(!r.stopped);
    assert_eq!(r.skipped, 1);
    assert!(h.errors[0].contains("hard link"), "{:?}", h.errors);
    assert_eq!(fs::read(&f).unwrap(), b"shared");
    assert_eq!(fs::read(&other).unwrap(), b"shared");
}

#[test]
fn secure_delete_pass_count_sets_the_bytes() {
    let d = tempfile::tempdir().unwrap();
    if on_cow(d.path()) {
        return;
    }
    let f = d.path().join("f");
    fs::write(&f, vec![1u8; 1000]).unwrap();
    let mut h = Script::default();
    let r = run_secure_delete(std::slice::from_ref(&f), 7, &Control::new(), &mut h);
    assert_eq!(r.done, 1);
    assert_eq!(h.last.bytes_total, 7000);
    assert_eq!(h.last.bytes_done, 7000);
}
