//! Tests of the extract runner. Each test checks one rule of
//! "Integrity of files".

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tuifile_core::ops::{
    ConflictChoice, Control, ErrorChoice, Handler, OpError, Progress, Report, TEMP_PREFIX,
    run_extract,
};
use tuifile_core::{ArchiveVfs, Location, Vfs};

#[derive(Default)]
struct Script {
    errors: Vec<String>,
    on_conflict: Vec<ConflictChoice>,
    stop_after_bytes: Option<(u64, Control)>,
}

impl Handler for Script {
    fn progress(&mut self, p: &Progress) {
        if let Some((n, ctl)) = &self.stop_after_bytes
            && p.bytes_done >= *n
        {
            ctl.stop();
        }
    }
    fn error(&mut self, e: &OpError) -> ErrorChoice {
        self.errors.push(e.to_string());
        ErrorChoice::Stop
    }
    fn conflict(&mut self, _src: &Path, _dst: &Path) -> ConflictChoice {
        if self.on_conflict.is_empty() {
            ConflictChoice::Stop
        } else {
            self.on_conflict.remove(0)
        }
    }
}

fn tar_file(dir: &Path, outside: &Path) -> PathBuf {
    let mut b = tar::Builder::new(Vec::new());
    let mut add = |name: &str, data: &[u8]| {
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_mtime(1_600_000_000);
        h.set_cksum();
        b.append_data(&mut h, name, data).unwrap();
    };
    add("d/f.txt", b"inner");
    add("top.txt", b"top");
    add("big.bin", &vec![7u8; 3 * 1024 * 1024]);
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Symlink);
    h.set_size(0);
    h.set_mode(0o777);
    b.append_link(&mut h, "l", outside).unwrap();
    // A member under the link must not go through the link.
    let mut h = tar::Header::new_gnu();
    h.set_size(4);
    h.set_mode(0o644);
    h.set_cksum();
    b.append_data(&mut h, "l/evil", &b"evil"[..]).unwrap();
    let path = dir.join("a.tar");
    fs::write(&path, b.into_inner().unwrap()).unwrap();
    path
}

fn setup() -> (tempfile::TempDir, PathBuf, PathBuf, Arc<dyn Vfs>) {
    let root = tempfile::tempdir().unwrap();
    let outside = root.path().join("outside");
    let dest = root.path().join("dest");
    fs::create_dir(&outside).unwrap();
    fs::create_dir(&dest).unwrap();
    let file = tar_file(root.path(), &outside);
    let vfs: Arc<dyn Vfs> = Arc::new(ArchiveVfs::new(Location::local(file)));
    (root, outside, dest, vfs)
}

fn sources(vfs: &Arc<dyn Vfs>, names: &[&str]) -> Vec<Location> {
    names
        .iter()
        .map(|n| Location::new(vfs.clone(), Path::new("/").join(n)))
        .collect()
}

fn run(srcs: Vec<Location>, dest: PathBuf, ctl: Control, mut h: Script) -> (Report, Script) {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .build()
        .unwrap();
    let handle = rt.handle().clone();
    let (report, h) = rt.block_on(async move {
        tokio::task::spawn_blocking(move || {
            let r = run_extract(&handle, &srcs, &dest, &ctl, &mut h);
            (r, h)
        })
        .await
        .unwrap()
    });
    (report, h)
}

fn no_temp(dir: &Path) {
    for e in fs::read_dir(dir).unwrap() {
        let name = e.unwrap().file_name();
        assert!(!name.to_string_lossy().starts_with(TEMP_PREFIX), "{name:?}");
    }
}

#[test]
fn extract_tree() {
    let (_root, outside, dest, vfs) = setup();
    let srcs = sources(&vfs, &["d", "top.txt", "l"]);
    let (report, h) = run(srcs, dest.clone(), Control::new(), Script::default());
    assert!(!report.stopped, "{:?}", h.errors);
    assert_eq!(fs::read(dest.join("d/f.txt")).unwrap(), b"inner");
    assert_eq!(fs::read(dest.join("top.txt")).unwrap(), b"top");
    // A link stays a link. The runner does not write through it.
    assert_eq!(fs::read_link(dest.join("l")).unwrap(), outside);
    assert_eq!(fs::read_dir(&outside).unwrap().count(), 0);
    no_temp(&dest);
}

#[test]
fn conflict_keeps_the_target() {
    let (_root, _outside, dest, vfs) = setup();
    fs::write(dest.join("top.txt"), b"mine").unwrap();
    let h = Script {
        on_conflict: vec![ConflictChoice::Skip],
        ..Script::default()
    };
    let (report, _) = run(sources(&vfs, &["top.txt"]), dest.clone(), Control::new(), h);
    assert_eq!(report.skipped, 1);
    assert_eq!(fs::read(dest.join("top.txt")).unwrap(), b"mine");
    no_temp(&dest);
}

#[test]
fn conflict_overwrite_replaces_the_target() {
    let (_root, _outside, dest, vfs) = setup();
    fs::write(dest.join("top.txt"), b"mine").unwrap();
    let h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        ..Script::default()
    };
    let (report, _) = run(sources(&vfs, &["top.txt"]), dest.clone(), Control::new(), h);
    assert!(!report.stopped);
    assert_eq!(fs::read(dest.join("top.txt")).unwrap(), b"top");
    no_temp(&dest);
}

#[test]
fn stop_removes_the_staging_directory() {
    let (_root, _outside, dest, vfs) = setup();
    let ctl = Control::new();
    let h = Script {
        stop_after_bytes: Some((1024 * 1024, ctl.clone())),
        ..Script::default()
    };
    let (report, _) = run(sources(&vfs, &["big.bin", "top.txt"]), dest.clone(), ctl, h);
    assert!(report.stopped);
    assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
}

#[test]
fn missing_target_directory_is_an_error() {
    let (root, _outside, _dest, vfs) = setup();
    let dest = root.path().join("none");
    let (report, h) = run(
        sources(&vfs, &["top.txt"]),
        dest.clone(),
        Control::new(),
        Script::default(),
    );
    assert!(report.stopped);
    assert!(!h.errors.is_empty());
    assert!(!dest.exists());
}

fn archive_vfs(path: PathBuf) -> Arc<dyn Vfs> {
    Arc::new(ArchiveVfs::new(Location::local(path)))
}

fn hard_link_tar(dir: &Path, target: &str) -> PathBuf {
    let mut b = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_size(8);
    h.set_mode(0o644);
    h.set_cksum();
    b.append_data(&mut h, "original.txt", &b"original"[..])
        .unwrap();
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Link);
    h.set_size(0);
    h.set_mode(0o644);
    b.append_link(&mut h, "alias.txt", target).unwrap();
    let path = dir.join("links.tar");
    fs::write(&path, b.into_inner().unwrap()).unwrap();
    path
}

#[test]
fn hard_link_alias_extracts_the_content_of_its_target() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    let vfs = archive_vfs(hard_link_tar(root.path(), "original.txt"));
    let (report, h) = run(
        sources(&vfs, &["alias.txt"]),
        dest.clone(),
        Control::new(),
        Script::default(),
    );
    assert!(!report.stopped, "{:?}", h.errors);
    assert_eq!(fs::read(dest.join("alias.txt")).unwrap(), b"original");
    assert!(!dest.join("original.txt").exists());
    no_temp(&dest);
}

#[test]
fn unresolved_hard_link_is_an_error() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    let vfs = archive_vfs(hard_link_tar(root.path(), "missing.txt"));
    let (report, h) = run(
        sources(&vfs, &["alias.txt"]),
        dest.clone(),
        Control::new(),
        Script::default(),
    );
    assert!(report.stopped);
    assert!(!h.errors.is_empty());
    assert!(!dest.join("alias.txt").exists());
    no_temp(&dest);
}

fn replaced_target_tar(dir: &Path, symlink: bool) -> PathBuf {
    let mut b = tar::Builder::new(Vec::new());
    let mut h = tar::Header::new_gnu();
    h.set_size(3);
    h.set_mode(0o644);
    h.set_cksum();
    b.append_data(&mut h, "x", &b"old"[..]).unwrap();
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(if symlink {
        tar::EntryType::Symlink
    } else {
        tar::EntryType::Link
    });
    h.set_size(0);
    h.set_mode(0o644);
    b.append_link(&mut h, "x", "missing").unwrap();
    let mut h = tar::Header::new_gnu();
    h.set_entry_type(tar::EntryType::Link);
    h.set_size(0);
    h.set_mode(0o644);
    b.append_link(&mut h, "alias.txt", "x").unwrap();
    let path = dir.join("replaced.tar");
    fs::write(&path, b.into_inner().unwrap()).unwrap();
    path
}

fn replaced_target_is_an_error(symlink: bool) {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("alias.txt"), b"mine").unwrap();
    let vfs = archive_vfs(replaced_target_tar(root.path(), symlink));
    let h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        ..Script::default()
    };
    let (report, h) = run(
        sources(&vfs, &["alias.txt"]),
        dest.clone(),
        Control::new(),
        h,
    );
    assert!(report.stopped);
    assert!(!h.errors.is_empty());
    assert_eq!(fs::read(dest.join("alias.txt")).unwrap(), b"mine");
    no_temp(&dest);
}

#[test]
fn hard_link_to_a_path_replaced_by_a_symlink_is_an_error() {
    replaced_target_is_an_error(true);
}

#[test]
fn hard_link_to_a_path_replaced_by_an_unresolved_link_is_an_error() {
    replaced_target_is_an_error(false);
}

fn zst_frames(frames: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for f in frames {
        out.extend(ruzstd::encoding::compress_to_vec(
            *f,
            ruzstd::encoding::CompressionLevel::Fastest,
        ));
    }
    out
}

#[test]
fn zstd_extracts_all_frames() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    let file = root.path().join("f.txt.zst");
    // A skippable frame between the two frames has no content.
    let mut data = zst_frames(&[b"first"]);
    data.extend_from_slice(b"\x50\x2a\x4d\x18\x03\x00\x00\x00xyz");
    data.extend(zst_frames(&[b"second"]));
    fs::write(&file, data).unwrap();
    let vfs = archive_vfs(file);
    let (report, h) = run(
        sources(&vfs, &["f.txt"]),
        dest.clone(),
        Control::new(),
        Script::default(),
    );
    assert!(!report.stopped, "{:?}", h.errors);
    assert_eq!(fs::read(dest.join("f.txt")).unwrap(), b"firstsecond");
    no_temp(&dest);
}

#[test]
fn incomplete_zstd_frame_keeps_the_target() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("f.txt"), b"mine").unwrap();
    let mut data = zst_frames(&[b"first", b"second"]);
    data.truncate(data.len() - 3);
    let file = root.path().join("f.txt.zst");
    fs::write(&file, data).unwrap();
    let h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        ..Script::default()
    };
    let (report, h) = run(
        sources(&archive_vfs(file), &["f.txt"]),
        dest.clone(),
        Control::new(),
        h,
    );
    assert!(report.stopped);
    assert!(!h.errors.is_empty());
    assert_eq!(fs::read(dest.join("f.txt")).unwrap(), b"mine");
    no_temp(&dest);
}

/// Frame of `first` from `zstd -c`: a raw block and a content checksum.
const ZST_FIRST: &[u8] = b"\x28\xb5\x2f\xfd\x04\x58\x29\x00\x00first\x5a\x8f\xbe\xe4";
/// Frame of `Second` from `zstd -c`: a raw block and a content checksum.
const ZST_SECOND: &[u8] = b"\x28\xb5\x2f\xfd\x04\x58\x31\x00\x00Second\x4a\xf7\xef\x42";

fn bad_zstd_keeps_the_target(second: &[u8]) {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    fs::write(dest.join("f.txt"), b"mine").unwrap();
    let mut data = ZST_FIRST.to_vec();
    data.extend_from_slice(second);
    let file = root.path().join("f.txt.zst");
    fs::write(&file, data).unwrap();
    let h = Script {
        on_conflict: vec![ConflictChoice::Overwrite],
        ..Script::default()
    };
    let (report, h) = run(
        sources(&archive_vfs(file), &["f.txt"]),
        dest.clone(),
        Control::new(),
        h,
    );
    assert!(report.stopped);
    assert!(!h.errors.is_empty());
    assert_eq!(fs::read(dest.join("f.txt")).unwrap(), b"mine");
    no_temp(&dest);
}

#[test]
fn zstd_rejects_changed_content() {
    let mut second = ZST_SECOND.to_vec();
    second[9] = b's';
    bad_zstd_keeps_the_target(&second);
}

#[test]
fn zstd_rejects_changed_checksum() {
    let mut second = ZST_SECOND.to_vec();
    let n = second.len();
    second[n - 1] ^= 1;
    bad_zstd_keeps_the_target(&second);
}

#[test]
fn zstd_accepts_good_checksums() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    let file = root.path().join("f.txt.zst");
    let mut data = ZST_FIRST.to_vec();
    data.extend_from_slice(ZST_SECOND);
    fs::write(&file, data).unwrap();
    let (report, h) = run(
        sources(&archive_vfs(file), &["f.txt"]),
        dest.clone(),
        Control::new(),
        Script::default(),
    );
    assert!(!report.stopped, "{:?}", h.errors);
    assert_eq!(fs::read(dest.join("f.txt")).unwrap(), b"firstSecond");
}

#[test]
fn zstd_of_skippable_frames_is_empty() {
    let root = tempfile::tempdir().unwrap();
    let dest = root.path().join("dest");
    fs::create_dir(&dest).unwrap();
    let file = root.path().join("f.txt.zst");
    fs::write(&file, b"\x50\x2a\x4d\x18\x03\x00\x00\x00xyz").unwrap();
    let (report, h) = run(
        sources(&archive_vfs(file), &["f.txt"]),
        dest.clone(),
        Control::new(),
        Script::default(),
    );
    assert!(!report.stopped, "{:?}", h.errors);
    assert_eq!(fs::read(dest.join("f.txt")).unwrap(), b"");
    no_temp(&dest);
}
