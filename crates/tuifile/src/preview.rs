//! The state of the preview panel (Alt+Q).
//!
//! The preview panel replaces the inactive panel. It shows the cursor
//! entry of the active panel. A background task reads the entry with
//! [`load`]. This module keeps the state. The `ui` module draws it.

use std::{path::PathBuf, time::SystemTime};

use tokio::task::AbortHandle;
use tuifile_core::{DEFAULT_BATCH, Entry, EntryKind, Location};

use crate::viewer::{self, Viewer};

/// The largest part of a file that the preview reads.
pub const PREVIEW_BYTES: u64 = 1024 * 1024;
/// The time that a new cursor entry waits before the read starts. A
/// fast sequence of cursor moves then starts only one read.
pub const DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(40);
/// The largest number of names that the preview shows for a directory.
pub const MAX_NAMES: usize = 500;
/// The number of rows that one step of the wheel scrolls.
pub const WHEEL_ROWS: isize = 3;

/// What the body of the preview shows.
#[derive(Debug, Clone)]
pub enum Body {
    /// Nothing: the read is not complete, or the entry has no preview.
    Empty,
    /// The start of a file, as text or as hex. The viewer type keeps the content.
    File(Viewer),
    /// The first names of a directory.
    Dir(Vec<Entry>),
    /// The text of a read error.
    Error(String),
}

/// What identifies the entry that the preview shows. A change of the
/// size or of the modification time starts a new read.
type Key = (String, PathBuf, u64, SystemTime);

/// The state of the preview panel.
#[derive(Debug)]
pub struct Preview {
    /// True when the preview panel is on.
    pub on: bool,
    /// The entry that the header shows.
    pub entry: Option<Entry>,
    /// The body.
    pub body: Body,
    /// The first row of the body on the screen.
    pub top: usize,
    key: Option<Key>,
    generation: u64,
    task: Option<AbortHandle>,
}

impl Preview {
    /// Make the state. `on` is the saved state of the panel.
    pub fn new(on: bool) -> Self {
        Self {
            on,
            entry: None,
            body: Body::Empty,
            top: 0,
            key: None,
            generation: 0,
            task: None,
        }
    }

    /// Show or hide the preview panel. Hiding stops the read.
    pub fn toggle(&mut self) {
        self.on = !self.on;
        if !self.on {
            self.reset();
        }
    }

    fn reset(&mut self) {
        self.generation += 1;
        if let Some(t) = self.task.take() {
            t.abort();
        }
        self.key = None;
        self.entry = None;
        self.body = Body::Empty;
        self.top = 0;
    }

    /// Set the entry to show. `None` is the row `..` or an empty list.
    ///
    /// The function returns the number of a new read when the entry
    /// needs a read. The caller starts the read and calls
    /// [`Preview::set_task`]. The header changes at once and the body
    /// goes empty. The same entry gives `None` and changes nothing.
    pub fn retarget(&mut self, target: Option<(&Location, &Entry)>) -> Option<u64> {
        let Some((location, entry)) = target else {
            if self.key.is_some() {
                self.reset();
            }
            return None;
        };
        let key = (
            location.vfs.id().to_string(),
            location.path.clone(),
            entry.size(),
            entry.mtime(),
        );
        if self.key.as_ref() == Some(&key) {
            return None;
        }
        self.reset();
        self.key = Some(key);
        self.entry = Some(entry.clone());
        if can_read(entry) {
            Some(self.generation)
        } else {
            None
        }
    }

    /// The number of the current read.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Keep the handle of the task of the current read.
    pub fn set_task(&mut self, handle: AbortHandle) {
        self.task = Some(handle);
    }

    /// Put the result of a read in the preview. An old number is stale.
    /// The function returns false and drops a stale result.
    pub fn accept(&mut self, generation: u64, body: Body) -> bool {
        if !self.on || generation != self.generation {
            return false;
        }
        self.task = None;
        self.body = body;
        self.top = 0;
        true
    }

    /// Scroll the body by a number of rows. A negative number scrolls up.
    pub fn scroll(&mut self, delta: isize) {
        let last = match &self.body {
            Body::File(v) => match (&v.content, v.mode) {
                (Some(c), viewer::ViewMode::Text) => c.line_count() - 1,
                (Some(c), viewer::ViewMode::Hex) => c.hex_rows() - 1,
                (None, _) => 0,
            },
            Body::Dir(list) => list.len().saturating_sub(1),
            Body::Empty | Body::Error(_) => 0,
        };
        self.top = self.top.saturating_add_signed(delta).min(last);
        if let Body::File(v) = &mut self.body {
            v.top = self.top;
        }
    }
}

/// True when the preview can read the entry: a file, a directory or a
/// link. A fifo or a device can block the read.
fn can_read(e: &Entry) -> bool {
    matches!(
        e.kind(),
        EntryKind::File | EntryKind::Dir | EntryKind::Symlink
    ) && !e.is_broken_link()
}

/// Read the preview body of an entry. Call it in a background task.
///
/// `generation` is the number of the read. A directory gives the first
/// names, with the directories first. A file gives a maximum of
/// [`PREVIEW_BYTES`] bytes.
pub async fn load(location: &Location, dir_like: bool, generation: u64) -> Body {
    if dir_like {
        return read_names(location).await;
    }
    match viewer::load_limited(location, PREVIEW_BYTES).await {
        Ok(content) => {
            let mut v = Viewer::new(&location.path, generation);
            v.wrap = false;
            v.loaded(Ok(content));
            Body::File(v)
        }
        Err(e) => Body::Error(e),
    }
}

async fn read_names(location: &Location) -> Body {
    let mut rx = location.vfs.read_dir(&location.path, DEFAULT_BATCH);
    let mut list = Vec::new();
    while let Some(result) = rx.recv().await {
        match result {
            Ok(batch) => list.extend(batch),
            Err(e) => return Body::Error(e.to_string()),
        }
        if list.len() >= MAX_NAMES {
            break;
        }
    }
    list.sort_by_cached_key(|e| (!e.is_dir_like(), e.name().to_string_lossy().to_lowercase()));
    list.truncate(MAX_NAMES);
    Body::Dir(list)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn file(name: &str, size: u64) -> Entry {
        Entry::new(
            Box::<std::ffi::OsStr>::from(std::ffi::OsStr::new(name)),
            EntryKind::File,
            size,
            0,
            0,
            0o644,
        )
    }

    fn at(name: &str) -> Location {
        Location::local(PathBuf::from("/x")).join(name)
    }

    #[test]
    fn toggle_and_state() {
        let mut p = Preview::new(false);
        assert!(!p.on);
        p.toggle();
        assert!(p.on);
        let e = file("a", 1);
        assert_eq!(p.retarget(Some((&at("a"), &e))), Some(1));
        p.toggle();
        assert!(!p.on);
        assert!(p.entry.is_none());
    }

    #[test]
    fn same_entry_does_not_read_again() {
        let mut p = Preview::new(true);
        let e = file("a", 1);
        let first = p.retarget(Some((&at("a"), &e)));
        assert!(first.is_some());
        assert_eq!(p.retarget(Some((&at("a"), &e))), None);
        // A new size means a changed file.
        let changed = file("a", 2);
        assert!(p.retarget(Some((&at("a"), &changed))) > first);
    }

    #[test]
    fn stale_results_are_dropped() {
        let mut p = Preview::new(true);
        let (a, b) = (file("a", 1), file("b", 1));
        let g1 = p.retarget(Some((&at("a"), &a))).unwrap();
        let g2 = p.retarget(Some((&at("b"), &b))).unwrap();
        assert_ne!(g1, g2);
        assert!(!p.accept(g1, Body::Error("old".into())));
        assert!(matches!(p.body, Body::Empty));
        assert!(p.accept(g2, Body::Error("new".into())));
        assert!(matches!(p.body, Body::Error(_)));
    }

    #[test]
    fn result_after_hide_or_parent_row_is_dropped() {
        let mut p = Preview::new(true);
        let a = file("a", 1);
        let g = p.retarget(Some((&at("a"), &a))).unwrap();
        assert_eq!(p.retarget(None), None);
        assert!(p.entry.is_none());
        assert!(!p.accept(g, Body::Error("x".into())));
        let g = p.retarget(Some((&at("a"), &a))).unwrap();
        p.toggle();
        assert!(!p.accept(g, Body::Error("x".into())));
    }

    #[test]
    fn a_fifo_has_no_read() {
        let mut p = Preview::new(true);
        let e = Entry::new(
            Box::<std::ffi::OsStr>::from(std::ffi::OsStr::new("f")),
            EntryKind::Fifo,
            0,
            0,
            0,
            0o644,
        );
        assert_eq!(p.retarget(Some((&at("f"), &e))), None);
        assert!(p.entry.is_some());
    }

    #[test]
    fn scroll_stays_in_the_body() {
        let mut p = Preview::new(true);
        let list: Vec<Entry> = (0..5).map(|i| file(&format!("f{i}"), 1)).collect();
        p.body = Body::Dir(list);
        p.scroll(3);
        assert_eq!(p.top, 3);
        p.scroll(99);
        assert_eq!(p.top, 4);
        p.scroll(-99);
        assert_eq!(p.top, 0);
    }

    #[tokio::test]
    async fn load_reads_text_and_directories() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"one\ntwo\n").unwrap();
        std::fs::write(dir.path().join("B.txt"), b"x").unwrap();
        std::fs::create_dir(dir.path().join("zdir")).unwrap();
        let loc = Location::local(dir.path().to_path_buf());
        match load(&loc.join("a.txt"), false, 7).await {
            Body::File(v) => {
                assert!(!v.wrap);
                assert_eq!(v.content.unwrap().line_count(), 2);
            }
            other => panic!("{other:?}"),
        }
        match load(&loc, true, 7).await {
            Body::Dir(list) => {
                let names: Vec<_> = list
                    .iter()
                    .map(|e| e.name().to_string_lossy().into_owned())
                    .collect();
                assert_eq!(names, ["zdir", "a.txt", "B.txt"]);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(
            load(&loc.join("no"), false, 7).await,
            Body::Error(_)
        ));
    }

    #[tokio::test]
    async fn load_reads_at_most_one_mebibyte() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big");
        std::fs::write(&path, vec![b'a'; 2 * PREVIEW_BYTES as usize]).unwrap();
        match load(&Location::local(path), false, 1).await {
            Body::File(v) => {
                let c = v.content.unwrap();
                assert_eq!(c.data().len() as u64, PREVIEW_BYTES);
                assert!(c.truncated());
            }
            other => panic!("{other:?}"),
        }
    }
}
