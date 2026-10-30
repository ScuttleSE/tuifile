//! The result window of the file search.
//!
//! The window covers the panels. It shows the results while the search
//! continues. The filter uses a fuzzy match. This module keeps the state.
//! The `ui` module draws it. The app starts the search and gives the
//! events to the window.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use tuifile_core::{
    Location,
    find::{FindEvent, FindHit, fuzzy_rank},
};

/// An action in the result window. The keymap gives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindAction {
    /// Select the previous result.
    Up,
    /// Select the next result.
    Down,
    /// Select the result one page up.
    PageUp,
    /// Select the result one page down.
    PageDown,
    /// Select the first result.
    Home,
    /// Select the last result.
    End,
    /// Add a character to the filter.
    Char(char),
    /// Remove the last character of the filter.
    Backspace,
    /// Close the window. Go to the selected result in the active panel.
    Confirm,
    /// Show the selected result in the terminal viewer.
    View,
    /// Stop the search and close the window.
    Close,
    /// Select the result in a row of the list. A click gives it.
    Row(usize),
    /// Move the selection by a number of rows. The wheel gives it.
    Scroll(isize),
}

/// The state of the search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchState {
    /// The search continues.
    Running,
    /// The search found all results.
    Done,
    /// The stop flag ended the search.
    Stopped,
}

/// The state of the result window.
#[derive(Debug)]
pub struct FindWindow {
    /// The number of the search. Events of an older search do not apply.
    pub generation: u64,
    /// The directory where the search started.
    pub start: PathBuf,
    /// The state of the search.
    pub state: SearchState,
    /// The number of errors that the search reported.
    pub errors: u64,
    /// The index of the selected row, in the list of the shown results.
    pub selected: usize,
    /// The index of the first row that shows.
    pub offset: usize,
    filter: String,
    stop: Arc<AtomicBool>,
    hits: Vec<FindHit>,
    /// The path of each hit relative to `start`. A directory has a `/` at the end.
    labels: Vec<String>,
    /// The indices of the shown hits. The best match is first.
    shown: Vec<usize>,
}

impl FindWindow {
    /// Make an empty window for a search that starts in `start`.
    pub fn new(generation: u64, start: PathBuf, stop: Arc<AtomicBool>) -> Self {
        Self {
            generation,
            start,
            state: SearchState::Running,
            errors: 0,
            selected: 0,
            offset: 0,
            filter: String::new(),
            stop,
            hits: Vec::new(),
            labels: Vec::new(),
            shown: Vec::new(),
        }
    }

    /// The text of the filter.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// The number of all results.
    pub fn total(&self) -> usize {
        self.hits.len()
    }

    /// The number of results that match the filter.
    pub fn shown_len(&self) -> usize {
        self.shown.len()
    }

    /// Set the stop flag. The search ends as soon as possible.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// The label of a shown row and the flag for a directory.
    pub fn row(&self, row: usize) -> Option<(&str, bool)> {
        let i = *self.shown.get(row)?;
        Some((&self.labels[i], self.hits[i].is_dir))
    }

    /// The selected result.
    pub fn selected_hit(&self) -> Option<&FindHit> {
        self.shown.get(self.selected).map(|&i| &self.hits[i])
    }

    fn label(&self, hit: &FindHit) -> String {
        let rel = hit.path.strip_prefix(&self.start).unwrap_or(&hit.path);
        let mut s = rel.to_string_lossy().into_owned();
        if hit.is_dir {
            s.push('/');
        }
        s
    }

    /// Change the state for an event of the search.
    pub fn apply(&mut self, event: FindEvent) {
        match event {
            FindEvent::Hits(hits) => self.add_hits(hits),
            FindEvent::Errors(n) => self.errors = n,
            FindEvent::Done {
                errors, stopped, ..
            } => {
                self.errors = errors;
                self.state = if stopped {
                    SearchState::Stopped
                } else {
                    SearchState::Done
                };
            }
        }
    }

    fn add_hits(&mut self, hits: Vec<FindHit>) {
        let first = self.hits.len();
        for hit in hits {
            let label = self.label(&hit);
            self.labels.push(label);
            self.hits.push(hit);
        }
        if self.filter.is_empty() {
            // Without a filter, the new results go to the end. The
            // selection does not move.
            self.shown.extend(first..self.hits.len());
        } else {
            let keep = self.shown.get(self.selected).copied();
            self.rerank();
            if let Some(k) = keep.and_then(|k| self.shown.iter().position(|&i| i == k)) {
                self.selected = k;
            }
            self.selected = self.selected.min(self.shown.len().saturating_sub(1));
        }
    }

    fn rerank(&mut self) {
        self.shown = fuzzy_rank(&self.filter, &self.labels);
    }

    fn filter_changed(&mut self) {
        self.rerank();
        self.selected = 0;
        self.offset = 0;
    }

    /// Add a character to the filter. The best match becomes the selection.
    pub fn push_filter(&mut self, c: char) {
        self.filter.push(c);
        self.filter_changed();
    }

    /// Remove the last character of the filter.
    pub fn pop_filter(&mut self) {
        if self.filter.pop().is_some() {
            self.filter_changed();
        }
    }

    /// Select a row. A row after the end selects the last row.
    pub fn select(&mut self, row: usize) {
        self.selected = row.min(self.shown.len().saturating_sub(1));
    }

    /// Move the selection by `delta` rows. The selection stays in the list.
    pub fn move_selection(&mut self, delta: isize) {
        self.select(self.selected.saturating_add_signed(delta));
    }

    /// Change the offset so that the selected row shows in `rows` rows.
    pub fn fix_scroll(&mut self, rows: usize) {
        let rows = rows.max(1);
        if self.selected < self.offset {
            self.offset = self.selected;
        } else if self.selected >= self.offset + rows {
            self.offset = self.selected + 1 - rows;
        }
        self.offset = self.offset.min(self.shown.len().saturating_sub(rows));
    }

    /// Do a movement or a filter action. The app does the other actions.
    pub fn handle(&mut self, action: FindAction, page: isize) {
        match action {
            FindAction::Up => self.move_selection(-1),
            FindAction::Down => self.move_selection(1),
            FindAction::PageUp => self.move_selection(-page),
            FindAction::PageDown => self.move_selection(page),
            FindAction::Home => self.select(0),
            FindAction::End => self.select(usize::MAX),
            FindAction::Char(c) => self.push_filter(c),
            FindAction::Backspace => self.pop_filter(),
            FindAction::Row(i) => self.select(i),
            FindAction::Scroll(d) => self.move_selection(d),
            FindAction::Confirm | FindAction::View | FindAction::Close => {}
        }
    }

    /// The target of Enter: the parent directory of the selected result
    /// and the name of the result. The panel shows the directory and puts
    /// the cursor on the name.
    pub fn go_target(&self) -> Option<(Location, OsString)> {
        let hit = self.selected_hit()?;
        let parent = hit.path.parent()?;
        let name = hit.path.file_name()?;
        Some((Location::local(parent), name.to_os_string()))
    }

    /// The path of the selected result when it is a file. A directory gives `None`.
    pub fn view_target(&self) -> Option<&Path> {
        self.selected_hit()
            .filter(|h| !h.is_dir)
            .map(|h| h.path.as_path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(path: &str, is_dir: bool) -> FindHit {
        FindHit {
            path: PathBuf::from(path),
            is_dir,
        }
    }

    fn window() -> FindWindow {
        let mut w = FindWindow::new(1, PathBuf::from("/s"), Arc::new(AtomicBool::new(false)));
        w.apply(FindEvent::Hits(vec![
            hit("/s/alpha.txt", false),
            hit("/s/sub", true),
            hit("/s/sub/beta.rs", false),
            hit("/s/gamma.txt", false),
        ]));
        w
    }

    fn labels(w: &FindWindow) -> Vec<&str> {
        (0..w.shown_len())
            .filter_map(|i| w.row(i))
            .map(|r| r.0)
            .collect()
    }

    #[test]
    fn labels_are_relative_and_directories_end_with_a_slash() {
        let w = window();
        assert_eq!(
            labels(&w),
            ["alpha.txt", "sub/", "sub/beta.rs", "gamma.txt"]
        );
        assert_eq!((w.total(), w.shown_len()), (4, 4));
    }

    #[test]
    fn filter_ranks_and_empty_filter_restores() {
        let mut w = window();
        for c in "beta".chars() {
            w.push_filter(c);
        }
        assert_eq!(labels(&w), ["sub/beta.rs"]);
        assert_eq!(w.total(), 4);
        for _ in 0..4 {
            w.pop_filter();
        }
        assert_eq!(w.shown_len(), 4);
        assert_eq!(w.filter(), "");
    }

    #[test]
    fn new_hits_apply_the_filter_and_keep_the_selection() {
        let mut w = window();
        w.push_filter('t');
        w.push_filter('x');
        w.push_filter('t');
        assert_eq!(labels(&w), ["alpha.txt", "gamma.txt"]);
        w.select(1);
        w.apply(FindEvent::Hits(vec![
            hit("/s/zzz.rs", false),
            hit("/s/text.md", false),
        ]));
        assert!(!labels(&w).contains(&"zzz.rs"));
        assert_eq!(w.total(), 6);
        assert_eq!(
            w.selected_hit().map(|h| h.path.as_path()),
            Some(Path::new("/s/gamma.txt"))
        );
    }

    #[test]
    fn new_hits_without_filter_append() {
        let mut w = window();
        w.select(2);
        w.apply(FindEvent::Hits(vec![hit("/s/new", false)]));
        assert_eq!(w.shown_len(), 5);
        assert_eq!(w.selected, 2);
        assert_eq!(w.row(4), Some(("new", false)));
    }

    #[test]
    fn selection_is_clamped_and_scrolls() {
        let mut w = window();
        w.move_selection(-5);
        assert_eq!(w.selected, 0);
        w.handle(FindAction::PageDown, 100);
        assert_eq!(w.selected, 3);
        w.fix_scroll(2);
        assert_eq!(w.offset, 2);
        w.handle(FindAction::Home, 1);
        w.fix_scroll(2);
        assert_eq!(w.offset, 0);
        w.handle(FindAction::End, 1);
        assert_eq!(w.selected, 3);
        w.handle(FindAction::Row(99), 1);
        assert_eq!(w.selected, 3);
        let mut empty = FindWindow::new(1, "/s".into(), Arc::new(AtomicBool::new(false)));
        empty.handle(FindAction::Down, 1);
        empty.fix_scroll(3);
        assert_eq!((empty.selected, empty.offset), (0, 0));
        assert!(empty.selected_hit().is_none());
    }

    #[test]
    fn filter_change_selects_the_first_row() {
        let mut w = window();
        w.select(3);
        w.push_filter('a');
        assert_eq!(w.selected, 0);
    }

    #[test]
    fn go_target_is_the_parent_and_the_name() {
        let mut w = window();
        w.select(2);
        assert_eq!(
            w.go_target(),
            Some((Location::local("/s/sub"), OsString::from("beta.rs")))
        );
        assert_eq!(w.view_target(), Some(Path::new("/s/sub/beta.rs")));
        w.select(1);
        assert_eq!(w.view_target(), None);
        assert!(w.go_target().is_some());
    }

    #[test]
    fn done_event_sets_the_state_and_errors() {
        let mut w = window();
        w.apply(FindEvent::Errors(2));
        assert_eq!((w.errors, w.state.clone()), (2, SearchState::Running));
        w.apply(FindEvent::Done {
            found: 4,
            errors: 3,
            stopped: false,
        });
        assert_eq!((w.errors, w.state.clone()), (3, SearchState::Done));
    }

    #[test]
    fn stop_sets_the_flag() {
        let flag = Arc::new(AtomicBool::new(false));
        let w = FindWindow::new(1, "/s".into(), flag.clone());
        w.stop();
        assert!(flag.load(Ordering::Relaxed));
    }
}
