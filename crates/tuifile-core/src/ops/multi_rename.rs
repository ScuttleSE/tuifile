//! The runner of a multi-rename: many renames in one directory.
//!
//! Each rename uses `renameat2` with `RENAME_NOREPLACE`, so a rename
//! never replaces an entry. A new name can be the old name of another
//! pair. The runner renames that other pair first. A cycle of names
//! (for example a swap) uses a temporary name.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;

use super::copy::{sync_dir, temp_path_with};
use super::run::{ErrorChoice, Handler, Progress, Report};
use super::{Control, OpError};

/// The end of the name of a temporary name of a rename.
pub const RENAME_SUFFIX: &str = ".rename";

/// The maximum number of tries to find an unused temporary name.
const TEMP_TRIES: usize = 8;

struct Item {
    old: OsString,
    new: OsString,
    /// The name that the entry has now.
    cur: OsString,
    /// True when the entry has its new name.
    done: bool,
}

impl Item {
    fn has_temp(&self) -> bool {
        !self.done && self.cur != self.old
    }
}

struct Stop;

struct Runner<'a> {
    dir: &'a Path,
    ctl: &'a Control,
    h: &'a mut dyn Handler,
    skip_all: bool,
    report: Report,
    progress: Progress,
    changed: bool,
}

fn rename_no_replace(dir: &Path, from: &OsString, to: &OsString) -> Result<(), OpError> {
    super::copy::rename_no_replace(&dir.join(from), &dir.join(to))
}

impl Runner<'_> {
    /// Run `op` until it succeeds, the user skips it or the user stops.
    /// Return `Ok(false)` after a skip.
    fn attempt(&mut self, mut op: impl FnMut() -> Result<(), OpError>) -> Result<bool, Stop> {
        loop {
            if self.ctl.is_stopped() {
                return Err(Stop);
            }
            let e = match op() {
                Ok(()) => return Ok(true),
                Err(e) => e,
            };
            let choice = if self.skip_all {
                ErrorChoice::Skip
            } else {
                self.h.error(&e)
            };
            match choice {
                ErrorChoice::Retry => {}
                ErrorChoice::Skip => return Ok(false),
                ErrorChoice::SkipAll => {
                    self.skip_all = true;
                    return Ok(false);
                }
                ErrorChoice::Stop => return Err(Stop),
            }
        }
    }

    /// Rename the entry to a new unused temporary name. Return the name.
    fn make_temp(&mut self, from: &OsString) -> Result<Option<OsString>, Stop> {
        let mut result = None;
        let dir = self.dir;
        let ok = self.attempt(|| {
            let mut last = None;
            for _ in 0..TEMP_TRIES {
                let Some(name) = temp_path_with(dir, RENAME_SUFFIX)
                    .file_name()
                    .map(OsString::from)
                else {
                    break;
                };
                match rename_no_replace(dir, from, &name) {
                    Ok(()) => {
                        result = Some(name);
                        return Ok(());
                    }
                    Err(OpError::Exists(p)) => last = Some(OpError::Exists(p)),
                    Err(e) => return Err(e),
                }
            }
            Err(last.unwrap_or_else(|| OpError::Exists(dir.to_path_buf())))
        })?;
        Ok(if ok { result } else { None })
    }

    /// Give the entries that have a temporary name their old name. When
    /// a completed rename occupies the old name, undo that rename first.
    /// Show an error when this is not possible. The answer to that error
    /// does not matter.
    fn restore(&mut self, items: &mut [Item]) {
        for i in 0..items.len() {
            if items[i].has_temp() {
                self.restore_one(items, i);
            }
        }
    }

    /// Give item `i` its old name again. When this is not possible, show
    /// the error and add the temporary name to `report.left`.
    fn restore_one(&mut self, items: &mut [Item], i: usize) {
        if let Err(e) = self.undo(items, i, 0) {
            let _ = self.h.error(&e);
            self.report.left.push(self.dir.join(&items[i].cur));
        }
    }

    /// Move item `i` back to its old name.
    fn undo(&mut self, items: &mut [Item], i: usize, depth: usize) -> Result<(), OpError> {
        let (cur, old) = (items[i].cur.clone(), items[i].old.clone());
        match rename_no_replace(self.dir, &cur, &old) {
            Ok(()) => {}
            Err(OpError::Exists(_)) if depth < items.len() => {
                let Some(j) =
                    (0..items.len()).find(|&j| j != i && items[j].done && items[j].cur == old)
                else {
                    return Err(OpError::Exists(self.dir.join(&old)));
                };
                self.undo(items, j, depth + 1)?;
                return self.undo(items, i, depth + 1);
            }
            Err(e) => return Err(e),
        }
        if items[i].done {
            self.report.done = self.report.done.saturating_sub(1);
        }
        items[i].cur = old;
        items[i].done = false;
        self.changed = true;
        Ok(())
    }
}

/// Rename entries in the directory `dir`. Each pair is `(old, new)` and
/// the names are names in `dir`.
///
/// A pair with equal names does nothing. A pair whose new name is the
/// old name of a pair that is not complete waits for that pair. When
/// only waiting pairs are left, the runner gives one entry of a cycle a
/// temporary name `.tuifile-<random>.rename`. The runner never replaces
/// an entry. An error goes to `h`. A skipped pair keeps its old name.
/// A pair that waits for a skipped pair fails with `Exists`.
///
/// After a stop or a fatal error, each entry that has a temporary name
/// gets its old name again. When a completed rename of the same cycle
/// occupies that name, the runner undoes that rename first. The runner
/// shows an error to `h` when this is not possible. The same restore
/// occurs when the user skips the last rename of a cycle. Each entry
/// that keeps a temporary name is in `left` of the report. The runner
/// calls `fsync` on `dir` one time, at the end.
///
/// The function returns `Err` only when the final `fsync` fails. A stop
/// gives `Ok` with `stopped` set.
pub fn run_multi_rename(
    dir: &Path,
    pairs: &[(OsString, OsString)],
    h: &mut dyn Handler,
    ctl: &Control,
) -> Result<Report, OpError> {
    let mut items: Vec<Item> = pairs
        .iter()
        .filter(|(o, n)| o != n)
        .map(|(o, n)| Item {
            old: o.clone(),
            new: n.clone(),
            cur: o.clone(),
            done: false,
        })
        .collect();
    let mut r = Runner {
        dir,
        ctl,
        h,
        skip_all: false,
        report: Report::default(),
        progress: Progress {
            files_total: items.len(),
            ..Progress::default()
        },
        changed: false,
    };
    if run(&mut r, &mut items).is_err() {
        r.report.stopped = true;
        r.restore(&mut items);
    }
    if r.changed {
        sync_dir(dir)?;
    }
    Ok(r.report)
}

fn run(r: &mut Runner<'_>, items: &mut [Item]) -> Result<(), Stop> {
    // The index of the pending item that has the name now.
    let mut holder: HashMap<OsString, usize> = items
        .iter()
        .enumerate()
        .map(|(i, it)| (it.cur.clone(), i))
        .collect();
    // The items that wait for the item with the index.
    let mut waiting: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut ready: Vec<usize> = (0..items.len()).rev().collect();
    let mut pending = items.len();
    while pending > 0 {
        let Some(i) = ready.pop() else {
            // Only waiting items are left. They have a cycle.
            let i = cycle_member(items, &holder);
            let from = items[i].cur.clone();
            let temp = r.make_temp(&from)?;
            r.changed |= temp.is_some();
            holder.remove(&from);
            if let Some(t) = temp {
                items[i].cur = t.clone();
                holder.insert(t, i);
            } else {
                // The user skipped. The item cannot move.
                pending -= 1;
                r.report.skipped += 1;
                r.progress.files_done += 1;
            }
            release(&mut waiting, &mut ready, i);
            continue;
        };
        if let Some(&b) = holder.get(&items[i].new) {
            waiting.entry(b).or_default().push(i);
            continue;
        }
        r.progress.current = r.dir.join(&items[i].old);
        r.h.progress(&r.progress);
        let (from, to) = (items[i].cur.clone(), items[i].new.clone());
        let dir = r.dir;
        let done = r.attempt(|| rename_no_replace(dir, &from, &to))?;
        holder.remove(&from);
        if done {
            items[i].cur = to;
            items[i].done = true;
            r.report.done += 1;
            r.changed = true;
        } else {
            r.report.skipped += 1;
            if items[i].has_temp() {
                r.restore_one(items, i);
            }
        }
        pending -= 1;
        r.progress.files_done += 1;
        release(&mut waiting, &mut ready, i);
    }
    Ok(())
}

/// Make the items that wait for item `i` ready.
fn release(waiting: &mut HashMap<usize, Vec<usize>>, ready: &mut Vec<usize>, i: usize) {
    if let Some(mut w) = waiting.remove(&i) {
        w.reverse();
        ready.extend(w);
    }
}

/// Find an item in a cycle. All pending items wait for another pending
/// item. Each item waits for one item only, so a walk finds a cycle.
fn cycle_member(items: &[Item], holder: &HashMap<OsString, usize>) -> usize {
    let Some(&start) = holder.values().min() else {
        return 0;
    };
    let mut seen = vec![false; items.len()];
    let mut i = start;
    loop {
        if seen[i] {
            return i;
        }
        seen[i] = true;
        match holder.get(&items[i].new) {
            Some(&n) => i = n,
            None => return i,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::ops::TEMP_PREFIX;
    use std::fs;
    use std::path::PathBuf;

    #[derive(Default)]
    struct H {
        progress: usize,
        errors: Vec<String>,
        answer: Option<ErrorChoice>,
        stop_at_progress: Option<usize>,
        ctl: Option<Control>,
    }

    impl Handler for H {
        fn progress(&mut self, _: &Progress) {
            self.progress += 1;
            if Some(self.progress) == self.stop_at_progress
                && let Some(c) = &self.ctl
            {
                c.stop();
            }
        }
        fn error(&mut self, e: &OpError) -> ErrorChoice {
            self.errors.push(e.to_string());
            self.answer.unwrap_or(ErrorChoice::Skip)
        }
        fn conflict(&mut self, _: &Path, _: &Path) -> super::super::ConflictChoice {
            super::super::ConflictChoice::Skip
        }
    }

    fn pair(a: &str, b: &str) -> (OsString, OsString) {
        (a.into(), b.into())
    }

    fn setup(names: &[&str]) -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        for n in names {
            fs::write(d.path().join(n), n.as_bytes()).unwrap();
        }
        d
    }

    fn read(d: &Path, n: &str) -> String {
        fs::read_to_string(d.join(n)).unwrap()
    }

    fn names(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        v.sort();
        v
    }

    fn no_temp(d: &Path) {
        let left: Vec<_> = names(d)
            .into_iter()
            .filter(|n| n.starts_with(TEMP_PREFIX) && n.ends_with(RENAME_SUFFIX))
            .collect();
        assert!(left.is_empty(), "temporary names left: {left:?}");
    }

    fn run_with(d: &Path, pairs: &[(OsString, OsString)], h: &mut H) -> Report {
        let ctl = h.ctl.clone().unwrap_or_default();
        run_multi_rename(d, pairs, h, &ctl).unwrap()
    }

    #[test]
    fn simple_renames() {
        let d = setup(&["a", "b", "c"]);
        let mut h = H::default();
        let r = run_with(
            d.path(),
            &[pair("a", "x"), pair("b", "y"), pair("c", "c")],
            &mut h,
        );
        assert_eq!(r.done, 2);
        assert_eq!(r.skipped, 0);
        assert!(!r.stopped);
        assert_eq!(names(d.path()), ["c", "x", "y"]);
        assert_eq!(read(d.path(), "x"), "a");
        assert_eq!(h.progress, 2);
        no_temp(d.path());
    }

    #[test]
    fn swap_uses_a_temporary_name() {
        let d = setup(&["a", "b"]);
        let mut h = H::default();
        let r = run_with(d.path(), &[pair("a", "b"), pair("b", "a")], &mut h);
        assert_eq!(r.done, 2);
        assert_eq!(read(d.path(), "a"), "b");
        assert_eq!(read(d.path(), "b"), "a");
        assert!(h.errors.is_empty());
        no_temp(d.path());
    }

    /// The test file system is case-sensitive. The test checks that a
    /// change of the case only is a normal rename in the runner. The
    /// tests in `copy.rs` check the path of a file system that ignores
    /// the case.
    #[test]
    fn case_only_renames_and_a_case_swap() {
        let d = setup(&["a", "B", "x"]);
        let mut h = H::default();
        let r = run_with(
            d.path(),
            &[pair("a", "A"), pair("B", "b"), pair("x", "X")],
            &mut h,
        );
        assert_eq!(r.done, 3, "{:?}", h.errors);
        assert_eq!(names(d.path()), ["A", "X", "b"]);
        assert_eq!(read(d.path(), "A"), "a");
        assert_eq!(read(d.path(), "b"), "B");
        no_temp(d.path());
    }

    #[test]
    fn three_cycle_and_a_chain_into_it() {
        let d = setup(&["a", "b", "c", "x"]);
        let mut h = H::default();
        // a->b, b->c, c->a is a cycle. x->d is free.
        let p = [
            pair("a", "b"),
            pair("b", "c"),
            pair("c", "a"),
            pair("x", "d"),
        ];
        let r = run_with(d.path(), &p, &mut h);
        assert_eq!(r.done, 4);
        assert_eq!(read(d.path(), "b"), "a");
        assert_eq!(read(d.path(), "c"), "b");
        assert_eq!(read(d.path(), "a"), "c");
        assert_eq!(read(d.path(), "d"), "x");
        no_temp(d.path());
    }

    #[test]
    fn two_cycles() {
        let d = setup(&["a", "b", "c", "d"]);
        let mut h = H::default();
        let p = [
            pair("a", "b"),
            pair("b", "a"),
            pair("c", "d"),
            pair("d", "c"),
        ];
        let r = run_with(d.path(), &p, &mut h);
        assert_eq!(r.done, 4);
        assert_eq!(read(d.path(), "a"), "b");
        assert_eq!(read(d.path(), "c"), "d");
        no_temp(d.path());
    }

    #[test]
    fn chain_in_any_order() {
        let d = setup(&["a", "b"]);
        let mut h = H::default();
        let r = run_with(d.path(), &[pair("a", "b"), pair("b", "c")], &mut h);
        assert_eq!(r.done, 2);
        assert_eq!(names(d.path()), ["b", "c"]);
        assert_eq!(read(d.path(), "b"), "a");
        assert_eq!(read(d.path(), "c"), "b");
        assert!(h.errors.is_empty());
        no_temp(d.path());
    }

    #[test]
    fn existing_target_is_never_replaced() {
        let d = setup(&["a", "z"]);
        let mut h = H::default();
        let r = run_with(d.path(), &[pair("a", "z")], &mut h);
        assert_eq!(r.done, 0);
        assert_eq!(r.skipped, 1);
        assert_eq!(h.errors.len(), 1);
        assert_eq!(read(d.path(), "z"), "z");
        assert_eq!(read(d.path(), "a"), "a");
        no_temp(d.path());
    }

    #[test]
    fn duplicate_target_keeps_the_first_entry() {
        let d = setup(&["a", "b"]);
        let mut h = H::default();
        let r = run_with(d.path(), &[pair("a", "z"), pair("b", "z")], &mut h);
        assert_eq!((r.done, r.skipped), (1, 1));
        assert_eq!(read(d.path(), "z"), "a");
        assert_eq!(read(d.path(), "b"), "b");
    }

    #[test]
    fn dependent_of_a_skipped_pair_fails_with_exists() {
        let d = setup(&["a", "b", "q"]);
        let mut h = H::default();
        // a->q fails (q exists). b->a must not replace a.
        let r = run_with(d.path(), &[pair("a", "q"), pair("b", "a")], &mut h);
        assert_eq!((r.done, r.skipped), (0, 2));
        assert_eq!(read(d.path(), "a"), "a");
        assert_eq!(read(d.path(), "b"), "b");
        assert_eq!(read(d.path(), "q"), "q");
        assert_eq!(h.errors.len(), 2);
    }

    #[test]
    fn stop_in_a_cycle_restores_the_names() {
        let d = setup(&["a", "b", "c"]);
        let ctl = Control::new();
        let mut h = H {
            ctl: Some(ctl.clone()),
            stop_at_progress: Some(1),
            ..H::default()
        };
        // Cycle a->b->c->a. The first progress call comes after a temporary name.
        let p = [pair("a", "b"), pair("b", "c"), pair("c", "a")];
        let r = run_multi_rename(d.path(), &p, &mut h, &ctl).unwrap();
        assert!(r.stopped);
        assert_eq!(names(d.path()), ["a", "b", "c"]);
        assert_eq!(read(d.path(), "a"), "a");
        assert_eq!(read(d.path(), "b"), "b");
        assert_eq!(read(d.path(), "c"), "c");
        no_temp(d.path());
    }

    #[test]
    fn stop_after_a_partial_cycle_keeps_every_file() {
        let d = setup(&["a", "b", "c"]);
        let ctl = Control::new();
        let mut h = H {
            ctl: Some(ctl.clone()),
            stop_at_progress: Some(2),
            ..H::default()
        };
        let p = [pair("a", "b"), pair("b", "c"), pair("c", "a")];
        let r = run_multi_rename(d.path(), &p, &mut h, &ctl).unwrap();
        assert!(r.stopped);
        no_temp(d.path());
        assert_eq!(names(d.path()), ["a", "b", "c"]);
        for n in ["a", "b", "c"] {
            assert_eq!(read(d.path(), n), n);
        }
        assert_eq!(r.done, 0);
    }

    #[test]
    fn stop_choice_after_an_error_restores_the_names() {
        let d = setup(&["a", "b"]);
        let mut h = H {
            answer: Some(ErrorChoice::Stop),
            ..H::default()
        };
        // The swap of a and b: the first step makes a temporary name. Then
        // a missing source fails and the user stops.
        let p = [pair("a", "b"), pair("b", "a"), pair("gone", "n")];
        let r = run_with(d.path(), &p, &mut h);
        assert!(r.stopped);
        no_temp(d.path());
        let mut contents: Vec<String> = names(d.path()).iter().map(|n| read(d.path(), n)).collect();
        contents.sort();
        assert_eq!(contents, ["a", "b"]);
        assert!(!h.errors.is_empty());
    }

    /// Make `b` at the second progress call: the last rename of the swap
    /// then fails. When `free` is true, the error answer removes `b`
    /// before the skip.
    struct Intruder {
        dir: PathBuf,
        progress: usize,
        free: bool,
        errors: usize,
    }

    impl Handler for Intruder {
        fn progress(&mut self, _: &Progress) {
            self.progress += 1;
            if self.progress == 2 {
                fs::write(self.dir.join("b"), "intruder").unwrap();
            }
        }
        fn error(&mut self, _: &OpError) -> ErrorChoice {
            self.errors += 1;
            if self.free && self.errors == 1 {
                fs::remove_file(self.dir.join("b")).unwrap();
            }
            ErrorChoice::Skip
        }
        fn conflict(&mut self, _: &Path, _: &Path) -> super::super::ConflictChoice {
            super::super::ConflictChoice::Skip
        }
    }

    #[test]
    fn skip_of_the_last_cycle_rename_restores_the_cycle() {
        let d = setup(&["a", "b"]);
        let mut h = Intruder {
            dir: d.path().to_path_buf(),
            progress: 0,
            free: true,
            errors: 0,
        };
        let p = [pair("a", "b"), pair("b", "a")];
        let r = run_multi_rename(d.path(), &p, &mut h, &Control::new()).unwrap();
        assert!(r.left.is_empty());
        assert_eq!(r.done, 0);
        assert_eq!(names(d.path()), ["a", "b"]);
        assert_eq!(read(d.path(), "a"), "a");
        assert_eq!(read(d.path(), "b"), "b");
    }

    #[test]
    fn failed_restore_is_in_the_report() {
        let d = setup(&["a", "b"]);
        let mut h = Intruder {
            dir: d.path().to_path_buf(),
            progress: 0,
            free: false,
            errors: 0,
        };
        let p = [pair("a", "b"), pair("b", "a")];
        let r = run_multi_rename(d.path(), &p, &mut h, &Control::new()).unwrap();
        assert_eq!(r.left.len(), 1);
        assert_eq!(h.errors, 2);
        assert_eq!(fs::read_to_string(&r.left[0]).unwrap(), "a");
        assert_eq!(read(d.path(), "a"), "b");
        assert_eq!(read(d.path(), "b"), "intruder");
        assert_eq!(names(d.path()).len(), 3);
    }

    #[test]
    fn stop_before_start_changes_nothing() {
        let d = setup(&["a"]);
        let ctl = Control::new();
        ctl.stop();
        let mut h = H::default();
        let r = run_multi_rename(d.path(), &[pair("a", "b")], &mut h, &ctl).unwrap();
        assert!(r.stopped);
        assert_eq!(names(d.path()), ["a"]);
    }

    #[test]
    fn retry_then_succeed() {
        struct R {
            dir: PathBuf,
            tries: usize,
        }
        impl Handler for R {
            fn progress(&mut self, _: &Progress) {}
            fn error(&mut self, _: &OpError) -> ErrorChoice {
                self.tries += 1;
                fs::remove_file(self.dir.join("b")).unwrap();
                ErrorChoice::Retry
            }
            fn conflict(&mut self, _: &Path, _: &Path) -> super::super::ConflictChoice {
                super::super::ConflictChoice::Skip
            }
        }
        let d = setup(&["a", "b"]);
        let mut h = R {
            dir: d.path().to_path_buf(),
            tries: 0,
        };
        let r = run_multi_rename(d.path(), &[pair("a", "b")], &mut h, &Control::new()).unwrap();
        assert_eq!((r.done, h.tries), (1, 1));
        assert_eq!(read(d.path(), "b"), "a");
    }

    #[test]
    fn skip_all_skips_later_errors() {
        let d = setup(&["a", "b", "z"]);
        let mut h = H {
            answer: Some(ErrorChoice::SkipAll),
            ..H::default()
        };
        let r = run_with(d.path(), &[pair("a", "z"), pair("b", "z")], &mut h);
        assert_eq!((r.done, r.skipped), (0, 2));
        assert_eq!(h.errors.len(), 1);
    }

    #[test]
    fn directories_and_links_rename_without_following() {
        let d = setup(&[]);
        fs::create_dir(d.path().join("dir")).unwrap();
        fs::write(d.path().join("dir/f"), "f").unwrap();
        std::os::unix::fs::symlink("dir", d.path().join("ln")).unwrap();
        let mut h = H::default();
        let r = run_with(d.path(), &[pair("dir", "ln"), pair("ln", "dir")], &mut h);
        assert_eq!(r.done, 2);
        assert!(d.path().join("ln").is_dir());
        assert!(
            fs::symlink_metadata(d.path().join("dir"))
                .unwrap()
                .is_symlink()
        );
        no_temp(d.path());
    }

    #[test]
    fn every_permutation_of_five_names() {
        let n = ["a", "b", "c", "d", "e"];
        let mut perm = [0usize, 1, 2, 3, 4];
        // Heap's algorithm would do. A simple recursion is enough.
        fn each(k: usize, p: &mut [usize; 5], f: &mut dyn FnMut(&[usize; 5])) {
            if k == p.len() {
                f(p);
                return;
            }
            for i in k..p.len() {
                p.swap(k, i);
                each(k + 1, p, f);
                p.swap(k, i);
            }
        }
        each(0, &mut perm, &mut |p| {
            let d = setup(&n);
            let pairs: Vec<_> = (0..5).map(|i| pair(n[i], n[p[i]])).collect();
            let mut h = H::default();
            let r = run_with(d.path(), &pairs, &mut h);
            assert!(h.errors.is_empty(), "{p:?}");
            assert_eq!(r.done, (0..5).filter(|&i| p[i] != i).count());
            for i in 0..5 {
                assert_eq!(read(d.path(), n[p[i]]), n[i], "{p:?}");
            }
            no_temp(d.path());
        });
    }
}
