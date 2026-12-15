//! The synchronization: the sync dialog, the run of the tree walk and
//! the preview.
//!
//! The sync dialog gives the [`SyncSettings`]. A background task reads
//! the two trees. [`tuifile_core::sync::plan`] makes the rows. The
//! [`SyncPreview`] shows the rows and keeps the changes of the user. At
//! the end, it makes the [`SyncJob`] for the job queue.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tuifile_core::compare::Method;
use tuifile_core::ops::{Control, SyncJob};
use tuifile_core::sync::{
    Direction, Filter, SyncAction, SyncOptions, SyncPlan, SyncRow, SyncState, WalkOptions,
    delete_undoes_copy,
};
use tuifile_core::{EntryKind, Location};

use crate::dialog::{Dialog, Field, Purpose, SYNC_BUTTONS};

/// The indices of the fields of the sync dialog.
pub mod field {
    pub const METHOD: usize = 0;
    pub const DIRECTION: usize = 1;
    pub const DELETE: usize = 2;
    pub const SUBDIRS: usize = 3;
    pub const FILTER: usize = 4;
    pub const HIDDEN: usize = 5;
    pub const VERIFY: usize = 6;
}

const METHODS: [&str; 3] = ["Time", "Size", "Content"];
const BOTH: &str = "Both";
const LEFT_TO_RIGHT: &str = "Left to right";
const RIGHT_TO_LEFT: &str = "Right to left";

/// The number of filters of the rows: equal, copy right, copy left,
/// delete and conflict.
pub const FILTERS: usize = 5;

/// The options of a synchronization.
#[derive(Debug, Clone)]
pub struct SyncSettings {
    pub opts: SyncOptions,
    pub walk: WalkOptions,
    pub verify: bool,
}

/// The side of a panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// Make the sync dialog. `writable` tells for each panel if the
/// synchronization can write in it. A panel that is not writable can
/// only be the source.
pub fn dialog(writable: [bool; 2]) -> Dialog {
    let directions: &[&str] = match writable {
        [true, true] => &[BOTH, LEFT_TO_RIGHT, RIGHT_TO_LEFT],
        [false, true] => &[LEFT_TO_RIGHT],
        _ => &[RIGHT_TO_LEFT],
    };
    let fields = vec![
        Field::choice("Compare by", &METHODS, 0),
        Field::choice("Direction", directions, 0),
        Field::checkbox("Delete the entries that are not in the source", false),
        Field::checkbox("Include subdirectories", true),
        Field::new("Filter (patterns with ;, ! removes files)", "*"),
        Field::checkbox("Hidden entries", true),
        Field::checkbox("Verify after the copy", false),
    ];
    Dialog::form(
        "Synchronize directories",
        vec![
            "Make the directory of the right panel equal to the left, or the left to the right."
                .into(),
        ],
        fields,
        &SYNC_BUTTONS,
        Purpose::Sync,
    )
}

/// Read the settings from the fields of the sync dialog. A bad filter
/// gives the text of the error.
pub fn settings(d: &Dialog) -> Result<SyncSettings, String> {
    let on = |i: usize| d.fields.get(i).is_some_and(Field::is_on);
    let method = match d.fields.get(field::METHOD).and_then(Field::option_text) {
        Some("Size") => Method::Size,
        Some("Content") => Method::Content,
        _ => Method::Time,
    };
    let direction = match d.fields.get(field::DIRECTION).and_then(Field::option_text) {
        Some(LEFT_TO_RIGHT) => Direction::LeftToRight,
        Some(RIGHT_TO_LEFT) => Direction::RightToLeft,
        _ => Direction::Both,
    };
    let text = d.field_text(field::FILTER).trim();
    let filter = Filter::new(if text.is_empty() { "*" } else { text })?;
    Ok(SyncSettings {
        opts: SyncOptions {
            method,
            direction,
            delete: on(field::DELETE) && direction != Direction::Both,
        },
        walk: WalkOptions {
            subdirs: on(field::SUBDIRS),
            hidden: on(field::HIDDEN),
            filter,
        },
        verify: on(field::VERIFY),
    })
}

/// A tree walk or a content compare that runs.
#[derive(Debug)]
pub struct SyncRun {
    /// The number of the run. A result with another number is stale.
    pub serial: u64,
    pub settings: SyncSettings,
    pub left: Location,
    pub right: Location,
    pub writable: [bool; 2],
    /// The stop signal of the tree walk.
    pub ctl: Control,
    /// The plan and the checked rows, while the content job runs.
    pub content: Option<(SyncPlan, Vec<usize>)>,
}

/// An action in the preview.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncViewAction {
    /// Move the cursor one row up.
    Up,
    /// Move the cursor one row down.
    Down,
    /// Move the cursor one page up.
    PageUp,
    /// Move the cursor one page down.
    PageDown,
    /// Move the cursor to the first row.
    Home,
    /// Move the cursor to the last row.
    End,
    /// Move the cursor by a number of rows. The wheel gives it.
    Scroll(isize),
    /// Select the row at this place in the list. A mouse click gives it.
    Select(usize),
    /// Set the sync action Copy right.
    CopyRight,
    /// Set the sync action Copy left.
    CopyLeft,
    /// Set the sync action None.
    Skip,
    /// Set the delete of the target side.
    Delete,
    /// Set or remove the mark of the cursor row.
    Mark,
    /// Show or hide a group of rows. The number is from 0 to 4.
    Filter(usize),
    /// Start the sync job.
    Run,
    /// Close the preview.
    Close,
}

impl SyncViewAction {
    /// A short description of the action for the help screen.
    pub fn description(&self) -> &'static str {
        match self {
            Self::Up => "Move the cursor one row up.",
            Self::Down => "Move the cursor one row down.",
            Self::PageUp => "Move the cursor one page up.",
            Self::PageDown => "Move the cursor one page down.",
            Self::Home => "Move the cursor to the first row.",
            Self::End => "Move the cursor to the last row.",
            Self::Scroll(_) => "Move the cursor by some rows.",
            Self::Select(_) => "Select a row.",
            Self::CopyRight => "Copy the left entry to the right side. Applies to the marked rows.",
            Self::CopyLeft => "Copy the right entry to the left side. Applies to the marked rows.",
            Self::Skip => "Do nothing with the entry. Applies to the marked rows.",
            Self::Delete => "Delete the entry in the target. Applies to the marked rows.",
            Self::Mark => "Set or remove the mark of the row.",
            Self::Filter(0) => "Show or hide the equal rows.",
            Self::Filter(1) => "Show or hide the rows with a copy to the right.",
            Self::Filter(2) => "Show or hide the rows with a copy to the left.",
            Self::Filter(3) => "Show or hide the rows with a delete.",
            Self::Filter(_) => "Show or hide the conflicts and the rows without action.",
            Self::Run => "Start the synchronization.",
            Self::Close => "Close the preview. No file changes.",
        }
    }
}

/// The numbers of the actions that the sync job does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncCounts {
    pub copies: usize,
    pub deletes: usize,
    /// The size of the files that the job copies.
    pub bytes: u64,
}

/// The filter group of a row: 0 equal, 1 copy right, 2 copy left, 3
/// delete and 4 conflict, error or no action. The action comes first.
/// Thus an equal row with a delete is in group 3.
pub fn category(row: &SyncRow) -> usize {
    match row.action {
        SyncAction::CopyRight => 1,
        SyncAction::CopyLeft => 2,
        SyncAction::DeleteRight | SyncAction::DeleteLeft => 3,
        SyncAction::None if row.state == SyncState::Equal => 0,
        SyncAction::None | SyncAction::Error => 4,
    }
}

/// The symbol of the sync action of a row.
pub fn symbol(row: &SyncRow) -> &'static str {
    match row.action {
        SyncAction::CopyRight => "→",
        SyncAction::CopyLeft => "←",
        SyncAction::DeleteRight => "×→",
        SyncAction::DeleteLeft => "←×",
        SyncAction::Error => "?",
        SyncAction::None => match row.state {
            SyncState::Equal => "=",
            SyncState::Conflict | SyncState::Different | SyncState::Check => "!",
            _ => "-",
        },
    }
}

/// The kind of the symbol of a row. The drawing uses it for the color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncSymbol {
    Right,
    Left,
    Delete,
    Conflict,
    Equal,
    None,
}

/// The kind of the symbol of a row.
pub fn symbol_kind(row: &SyncRow) -> SyncSymbol {
    match symbol(row) {
        "→" => SyncSymbol::Right,
        "←" => SyncSymbol::Left,
        "×→" | "←×" | "?" => SyncSymbol::Delete,
        "!" => SyncSymbol::Conflict,
        "=" => SyncSymbol::Equal,
        _ => SyncSymbol::None,
    }
}

/// The preview of a synchronization.
#[derive(Debug)]
pub struct SyncPreview {
    pub settings: SyncSettings,
    pub left: Location,
    pub right: Location,
    /// True for each side that the job can write.
    pub writable: [bool; 2],
    pub plan: SyncPlan,
    /// For each group of rows, true when the preview shows it.
    pub filters: [bool; FILTERS],
    /// True while the sync job runs.
    pub running: bool,
    visible: Vec<usize>,
    cursor: usize,
    top: usize,
    page: usize,
    marks: BTreeSet<usize>,
    /// The number of actions that the last action of the user cleared,
    /// because they conflict with it.
    cleared: usize,
}

impl SyncPreview {
    /// Make a preview. The equal rows are hidden.
    pub fn new(
        settings: SyncSettings,
        left: Location,
        right: Location,
        writable: [bool; 2],
        plan: SyncPlan,
    ) -> Self {
        let mut p = Self {
            settings,
            left,
            right,
            writable,
            plan,
            filters: [false, true, true, true, true],
            running: false,
            visible: Vec::new(),
            cursor: 0,
            top: 0,
            page: 10,
            marks: BTreeSet::new(),
            cleared: 0,
        };
        p.refresh(None);
        p
    }

    /// Set the number of rows that the list shows.
    pub fn set_page(&mut self, rows: usize) {
        self.page = rows.max(1);
        self.scroll_to_cursor();
    }

    /// The indices in the plan of the rows that show.
    pub fn visible(&self) -> &[usize] {
        &self.visible
    }

    /// The place of the cursor in the list of visible rows.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The place of the first row that shows.
    pub fn top(&self) -> usize {
        self.top
    }

    /// The index in the plan of the cursor row.
    pub fn cursor_row(&self) -> Option<usize> {
        self.visible.get(self.cursor).copied()
    }

    /// True when the row with this index in the plan has a mark.
    pub fn is_marked(&self, row: usize) -> bool {
        self.marks.contains(&row)
    }

    /// The number of actions that the last action of the user cleared,
    /// because they conflict with it. An example is a copy into a
    /// directory that the user deletes.
    pub fn cleared(&self) -> usize {
        self.cleared
    }

    /// The number of marked rows.
    pub fn mark_count(&self) -> usize {
        self.marks.len()
    }

    /// Make the list of visible rows again. The cursor stays on the
    /// row `keep`, when this row shows.
    fn refresh(&mut self, keep: Option<usize>) {
        self.visible = self
            .plan
            .rows
            .iter()
            .enumerate()
            .filter(|(_, r)| self.filters[category(r)])
            .map(|(i, _)| i)
            .collect();
        if let Some(pos) = keep.and_then(|k| self.visible.iter().position(|&i| i == k)) {
            self.cursor = pos;
        }
        self.cursor = self.cursor.min(self.visible.len().saturating_sub(1));
        self.scroll_to_cursor();
    }

    fn scroll_to_cursor(&mut self) {
        if self.cursor < self.top {
            self.top = self.cursor;
        } else if self.cursor >= self.top + self.page {
            self.top = self.cursor + 1 - self.page;
        }
        self.top = self.top.min(self.visible.len().saturating_sub(self.page));
    }

    /// Move the cursor by `delta` rows.
    pub fn move_cursor(&mut self, delta: isize) {
        let last = self.visible.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(delta).min(last);
        self.scroll_to_cursor();
    }

    /// Put the cursor on the visible row with this place in the list
    /// of the screen. `place` counts from the first row that shows.
    pub fn select(&mut self, place: usize) {
        let i = self.top + place;
        if i < self.visible.len() {
            self.cursor = i;
        }
    }

    /// Move the cursor to the first or to the last row.
    pub fn home_end(&mut self, end: bool) {
        self.cursor = if end {
            self.visible.len().saturating_sub(1)
        } else {
            0
        };
        self.scroll_to_cursor();
    }

    /// Show or hide a group of rows.
    pub fn toggle_filter(&mut self, group: usize) {
        if group < FILTERS {
            let keep = self.cursor_row();
            self.filters[group] = !self.filters[group];
            self.refresh(keep);
        }
    }

    /// Set or remove the mark of the cursor row. The cursor moves one
    /// row down.
    pub fn toggle_mark(&mut self) {
        if let Some(row) = self.cursor_row()
            && !self.marks.remove(&row)
        {
            self.marks.insert(row);
        }
        self.move_cursor(1);
    }

    /// The rows that an action changes: the marked rows, or else the
    /// cursor row.
    pub fn targets(&self) -> Vec<usize> {
        if self.marks.is_empty() {
            self.cursor_row().into_iter().collect()
        } else {
            self.marks.iter().copied().collect()
        }
    }

    /// True when the row can get the sync action.
    pub fn can_set(&self, row: usize, action: SyncAction) -> bool {
        let Some(r) = self.plan.rows.get(row) else {
            return false;
        };
        if r.state == SyncState::Error || r.state == SyncState::Check {
            return false;
        }
        match action {
            SyncAction::None => true,
            SyncAction::CopyRight => {
                self.writable[1] && r.left.is_some() && r.state != SyncState::Equal
            }
            SyncAction::CopyLeft => {
                self.writable[0] && r.right.is_some() && r.state != SyncState::Equal
            }
            SyncAction::DeleteRight => self.writable[1] && r.right.is_some(),
            SyncAction::DeleteLeft => self.writable[0] && r.left.is_some(),
            SyncAction::Error => false,
        }
    }

    /// Set the sync action of the target rows. The result is the number
    /// of rows that changed.
    pub fn set_action(&mut self, action: SyncAction) -> usize {
        let keep = self.cursor_row();
        let mut changed = 0;
        let mut set = Vec::new();
        for row in self.targets() {
            if self.can_set(row, action) && self.plan.rows[row].action != action {
                self.plan.rows[row].action = action;
                set.push(row);
            }
        }
        self.cleared = self.resolve(&set);
        changed += set.len() + self.cleared;
        self.refresh(keep);
        changed
    }

    /// Remove the actions that conflict with the new actions of the rows
    /// `set`. A delete of a directory and a copy into it conflict. The
    /// new action stays. The result is the number of rows that changed.
    ///
    /// The rows are in the order of the paths. Thus the rows below a
    /// directory follow its row, and a binary search finds a parent.
    fn resolve(&mut self, set: &[usize]) -> usize {
        debug_assert!(
            self.plan.rows.is_sorted_by(|a, b| a.path <= b.path),
            "the rows must be in the order of the paths"
        );
        let mut cleared = 0;
        for &new in set {
            let n = &self.plan.rows[new];
            match n.action {
                SyncAction::DeleteLeft | SyncAction::DeleteRight => {
                    let mut j = new + 1;
                    while let Some(o) = self.plan.rows.get(j) {
                        if !o.path.starts_with(&self.plan.rows[new].path) {
                            break;
                        }
                        if delete_undoes_copy(&self.plan.rows[new], o) {
                            self.plan.rows[j].action = SyncAction::None;
                            cleared += 1;
                        }
                        j += 1;
                    }
                }
                SyncAction::CopyLeft | SyncAction::CopyRight => {
                    let parents: Vec<PathBuf> = n
                        .path
                        .ancestors()
                        .skip(1)
                        .filter(|a| !a.as_os_str().is_empty())
                        .map(Path::to_path_buf)
                        .collect();
                    for a in parents {
                        let Ok(k) = self
                            .plan
                            .rows
                            .binary_search_by(|r| r.path.as_path().cmp(a.as_path()))
                        else {
                            continue;
                        };
                        if delete_undoes_copy(&self.plan.rows[k], &self.plan.rows[new]) {
                            self.plan.rows[k].action = SyncAction::None;
                            cleared += 1;
                        }
                    }
                }
                SyncAction::None | SyncAction::Error => {}
            }
        }
        cleared
    }

    /// True when a delete needs the side from the user: the direction
    /// is Both and a target row has entries on both sides.
    pub fn delete_needs_side(&self) -> bool {
        self.settings.opts.direction == Direction::Both
            && self.targets().iter().any(|&i| {
                self.plan
                    .rows
                    .get(i)
                    .is_some_and(|r| r.left.is_some() && r.right.is_some())
            })
    }

    /// Set the delete of the target rows. `side` is the side of the
    /// user, for the direction Both. The result is the number of rows
    /// that changed.
    pub fn set_delete(&mut self, side: Option<Side>) -> usize {
        let keep = self.cursor_row();
        let mut changed = 0;
        let mut set = Vec::new();
        for row in self.targets() {
            let r = &self.plan.rows[row];
            let side = match self.settings.opts.direction {
                Direction::LeftToRight => Side::Right,
                Direction::RightToLeft => Side::Left,
                Direction::Both => match (side, r.left.is_some(), r.right.is_some()) {
                    (Some(s), _, _) => s,
                    (None, true, false) => Side::Left,
                    _ => Side::Right,
                },
            };
            let action = match side {
                Side::Left => SyncAction::DeleteLeft,
                Side::Right => SyncAction::DeleteRight,
            };
            if self.can_set(row, action) && self.plan.rows[row].action != action {
                self.plan.rows[row].action = action;
                set.push(row);
            }
        }
        self.cleared = self.resolve(&set);
        changed += set.len() + self.cleared;
        self.refresh(keep);
        changed
    }

    /// The numbers of copies, deletes and bytes of the job.
    pub fn counts(&self) -> SyncCounts {
        let mut c = SyncCounts::default();
        for r in &self.plan.rows {
            match r.action {
                SyncAction::CopyRight | SyncAction::CopyLeft => {
                    c.copies += 1;
                    let src = if r.action == SyncAction::CopyRight {
                        &r.left
                    } else {
                        &r.right
                    };
                    if let Some(e) = src
                        && e.kind() != EntryKind::Dir
                    {
                        c.bytes += e.size();
                    }
                }
                SyncAction::DeleteLeft | SyncAction::DeleteRight => c.deletes += 1,
                SyncAction::None | SyncAction::Error => {}
            }
        }
        c
    }

    /// Make the sync job. It has only the rows with an action.
    pub fn job(&self) -> SyncJob {
        self.plan.job(
            self.left.clone(),
            self.right.clone(),
            self.settings.verify,
            self.settings.walk.clone(),
        )
    }

    /// Do a movement or a filter action. The other actions need the
    /// app, thus this function does nothing for them.
    pub fn handle(&mut self, action: SyncViewAction) {
        let page = isize::try_from(self.page).unwrap_or(isize::MAX);
        match action {
            SyncViewAction::Up => self.move_cursor(-1),
            SyncViewAction::Down => self.move_cursor(1),
            SyncViewAction::PageUp => self.move_cursor(-page),
            SyncViewAction::PageDown => self.move_cursor(page),
            SyncViewAction::Home => self.home_end(false),
            SyncViewAction::End => self.home_end(true),
            SyncViewAction::Scroll(d) => self.move_cursor(d),
            SyncViewAction::Select(i) => self.select(i),
            SyncViewAction::Mark => self.toggle_mark(),
            SyncViewAction::Filter(g) => self.toggle_filter(g),
            _ => {}
        }
    }
}

/// The text for the time of an entry.
pub fn time_text(t: SystemTime) -> String {
    let time: chrono::DateTime<chrono::Local> = t.into();
    time.format("%Y-%m-%d %H:%M").to_string()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::ffi::OsStr;
    use std::path::{Path, PathBuf};
    use tuifile_core::Entry;
    use tuifile_core::sync::SyncState as S;

    fn ent(name: &str, kind: EntryKind, size: u64) -> Entry {
        Entry::new(
            Box::<OsStr>::from(OsStr::new(name)),
            kind,
            size,
            0,
            0,
            0o644,
        )
    }

    fn row(name: &str, l: bool, r: bool, state: S, action: SyncAction) -> SyncRow {
        SyncRow {
            path: PathBuf::from(name),
            left: l.then(|| ent(name, EntryKind::File, 10)),
            right: r.then(|| ent(name, EntryKind::File, 20)),
            state,
            action,
        }
    }

    fn opts_for(direction: Direction) -> SyncSettings {
        SyncSettings {
            opts: SyncOptions {
                method: Method::Time,
                direction,
                delete: false,
            },
            walk: WalkOptions::default(),
            verify: false,
        }
    }

    fn preview(direction: Direction, rows: Vec<SyncRow>) -> SyncPreview {
        SyncPreview::new(
            opts_for(direction),
            Location::local("/l"),
            Location::local("/r"),
            [true, true],
            SyncPlan {
                rows,
                ..SyncPlan::default()
            },
        )
    }

    fn sample(direction: Direction) -> SyncPreview {
        preview(
            direction,
            vec![
                row("a", true, true, S::Equal, SyncAction::None),
                row("b", true, false, S::LeftOnly, SyncAction::CopyRight),
                row("c", false, true, S::RightOnly, SyncAction::CopyLeft),
                row("d", true, true, S::Conflict, SyncAction::None),
                row("e", false, true, S::RightOnly, SyncAction::DeleteRight),
            ],
        )
    }

    fn names(p: &SyncPreview) -> Vec<String> {
        p.visible()
            .iter()
            .map(|&i| p.plan.rows[i].path.display().to_string())
            .collect()
    }

    #[test]
    fn equal_rows_are_hidden_at_the_start() {
        let p = sample(Direction::Both);
        assert_eq!(names(&p), ["b", "c", "d", "e"]);
    }

    #[test]
    fn filters_show_and_hide_groups() {
        let mut p = sample(Direction::Both);
        p.toggle_filter(0);
        assert_eq!(names(&p), ["a", "b", "c", "d", "e"]);
        p.toggle_filter(1);
        p.toggle_filter(3);
        assert_eq!(names(&p), ["a", "c", "d"]);
        p.toggle_filter(4);
        assert_eq!(names(&p), ["a", "c"]);
        p.toggle_filter(9);
        assert_eq!(names(&p), ["a", "c"]);
    }

    #[test]
    fn filter_keeps_the_cursor_row() {
        let mut p = sample(Direction::Both);
        p.move_cursor(2);
        assert_eq!(p.cursor_row(), Some(3));
        p.toggle_filter(0);
        assert_eq!(p.cursor_row(), Some(3));
        p.toggle_filter(4);
        assert!(p.cursor_row().is_some());
    }

    #[test]
    fn action_changes_the_cursor_row() {
        let mut p = sample(Direction::Both);
        p.move_cursor(2);
        assert_eq!(p.set_action(SyncAction::CopyRight), 1);
        assert_eq!(p.plan.rows[3].action, SyncAction::CopyRight);
        assert_eq!(p.set_action(SyncAction::CopyRight), 0);
        assert_eq!(p.set_action(SyncAction::None), 1);
        assert_eq!(p.counts().copies, 2);
    }

    /// The directory `sub` on both sides and the file `sub/a.txt` only on
    /// the left, with a copy to the right. All rows show.
    fn sub_with_a_copy() -> SyncPreview {
        let mut sub = row("sub", true, true, S::Equal, SyncAction::None);
        sub.left = Some(ent("sub", EntryKind::Dir, 0));
        sub.right = Some(ent("sub", EntryKind::Dir, 0));
        let mut p = preview(
            Direction::LeftToRight,
            vec![
                sub,
                row("sub/a.txt", true, false, S::LeftOnly, SyncAction::CopyRight),
            ],
        );
        p.toggle_filter(0);
        p.home_end(false);
        p
    }

    // Issue 18: a delete of a directory removes the copies into it.
    #[test]
    fn delete_of_a_directory_removes_the_copies_into_it() {
        let mut p = sub_with_a_copy();
        assert_eq!(p.cursor_row(), Some(0));
        // The delete and the removed copy.
        assert_eq!(p.set_delete(None), 2);
        assert_eq!(p.plan.rows[0].action, SyncAction::DeleteRight);
        assert_eq!(p.plan.rows[1].action, SyncAction::None);
        assert!(
            p.job()
                .rows
                .iter()
                .all(|r| r.path != Path::new("sub/a.txt"))
        );
    }

    // Issue 39: a delete of an equal directory shows under the Delete
    // filter when the equal rows are hidden. The preview tells how many
    // copies the delete cleared.
    #[test]
    fn delete_of_an_equal_directory_shows_under_the_delete_filter() {
        let mut p = sub_with_a_copy();
        assert_eq!(p.set_delete(None), 2);
        assert_eq!(p.cleared(), 1);
        assert_eq!(category(&p.plan.rows[0]), 3);
        // Hide the equal rows. The delete stays visible.
        p.toggle_filter(0);
        assert!(p.visible().contains(&0));
        // Hide the deletes. The row goes.
        p.toggle_filter(3);
        assert!(!p.visible().contains(&0));
        p.toggle_filter(3);
        p.home_end(false);
        assert_eq!(p.cursor_row(), Some(0));
        // An action without a conflict clears nothing. The equal row
        // without an action is hidden again.
        assert_eq!(p.set_action(SyncAction::None), 1);
        assert_eq!(p.cleared(), 0);
        assert!(!p.visible().contains(&0));
    }

    // Issue 18: a copy into a directory removes the delete of the
    // directory.
    #[test]
    fn copy_into_a_directory_removes_its_delete() {
        let mut p = sub_with_a_copy();
        p.set_delete(None);
        p.move_cursor(1);
        assert_eq!(p.cursor_row(), Some(1));
        assert_eq!(p.set_action(SyncAction::CopyRight), 2);
        assert_eq!(p.plan.rows[0].action, SyncAction::None);
        assert_eq!(p.plan.rows[1].action, SyncAction::CopyRight);
    }

    // Issue 18: the direction Both. The user selects the side of the
    // delete.
    #[test]
    fn delete_with_a_side_removes_the_copies_into_it() {
        let mut p = sub_with_a_copy();
        p.settings.opts.direction = Direction::Both;
        assert!(p.delete_needs_side());
        assert_eq!(p.set_delete(Some(Side::Right)), 2);
        assert_eq!(p.plan.rows[0].action, SyncAction::DeleteRight);
        assert_eq!(p.plan.rows[1].action, SyncAction::None);
        // A delete on the left side does not remove a copy to the right.
        p.move_cursor(1);
        p.set_action(SyncAction::CopyRight);
        p.home_end(false);
        assert_eq!(p.set_delete(Some(Side::Left)), 1);
        assert_eq!(p.plan.rows[0].action, SyncAction::DeleteLeft);
        assert_eq!(p.plan.rows[1].action, SyncAction::CopyRight);
    }

    // Issue 35: bulk edits in a large preview. The check of conflicts
    // must not compare each changed row with each row.
    #[test]
    fn bulk_edits_of_a_large_preview_are_fast() {
        let rows = (0..200_000)
            .map(|i| {
                row(
                    &format!("f{i:06}"),
                    true,
                    true,
                    S::Different,
                    SyncAction::CopyRight,
                )
            })
            .collect();
        let mut p = preview(Direction::LeftToRight, rows);
        for _ in 0..20_000 {
            p.toggle_mark();
        }
        assert_eq!(p.mark_count(), 20_000);
        let start = std::time::Instant::now();
        assert_eq!(p.set_action(SyncAction::None), 20_000);
        assert_eq!(p.set_action(SyncAction::CopyRight), 20_000);
        assert_eq!(p.set_delete(None), 20_000);
        let took = start.elapsed();
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
    }

    // Issue 18: a delete of a directory with marks on the directory and
    // on the copy. The copy goes.
    #[test]
    fn delete_of_marked_rows_keeps_no_copy_into_a_deleted_directory() {
        let mut p = sub_with_a_copy();
        p.toggle_mark();
        p.toggle_mark();
        p.set_delete(None);
        assert_eq!(p.plan.rows[0].action, SyncAction::DeleteRight);
        assert_eq!(p.plan.rows[1].action, SyncAction::None);
    }

    #[test]
    fn copy_needs_a_source_entry_and_a_writable_target() {
        let mut p = sample(Direction::Both);
        // Row "b" has no right entry: a copy to the left is not possible.
        assert_eq!(p.set_action(SyncAction::CopyLeft), 0);
        assert_eq!(p.plan.rows[1].action, SyncAction::CopyRight);
        p.writable = [true, false];
        assert!(!p.can_set(1, SyncAction::CopyRight));
        assert!(p.can_set(2, SyncAction::CopyLeft));
        // An equal row has nothing to copy.
        assert!(!p.can_set(0, SyncAction::CopyRight));
    }

    #[test]
    fn marked_rows_get_the_action() {
        let mut p = sample(Direction::Both);
        p.toggle_mark();
        p.toggle_mark();
        assert_eq!(p.mark_count(), 2);
        assert_eq!(p.cursor_row(), Some(3));
        assert_eq!(p.targets(), vec![1, 2]);
        assert_eq!(p.set_action(SyncAction::None), 2);
        assert_eq!(p.plan.rows[1].action, SyncAction::None);
        assert_eq!(p.plan.rows[2].action, SyncAction::None);
        p.move_cursor(-1);
        p.toggle_mark();
        assert!(!p.is_marked(2));
    }

    #[test]
    fn error_and_check_rows_do_not_change() {
        let mut p = preview(
            Direction::Both,
            vec![
                row("x", true, true, S::Error, SyncAction::Error),
                row("y", true, true, S::Check, SyncAction::None),
            ],
        );
        assert_eq!(p.visible().len(), 2);
        assert_eq!(p.set_action(SyncAction::CopyRight), 0);
        p.move_cursor(1);
        assert_eq!(p.set_action(SyncAction::CopyRight), 0);
    }

    #[test]
    fn delete_uses_the_direction() {
        let mut p = sample(Direction::LeftToRight);
        assert!(!p.delete_needs_side());
        p.move_cursor(1);
        assert_eq!(p.set_delete(None), 1);
        assert_eq!(p.plan.rows[2].action, SyncAction::DeleteRight);
        let mut p = sample(Direction::RightToLeft);
        assert_eq!(p.set_delete(None), 1);
        assert_eq!(p.plan.rows[1].action, SyncAction::DeleteLeft);
    }

    #[test]
    fn delete_with_both_asks_for_a_pair() {
        let mut p = sample(Direction::Both);
        // Row "b" is only on the left side.
        assert!(!p.delete_needs_side());
        assert_eq!(p.set_delete(None), 1);
        assert_eq!(p.plan.rows[1].action, SyncAction::DeleteLeft);
        p.move_cursor(2);
        assert!(p.delete_needs_side());
        assert_eq!(p.set_delete(Some(Side::Right)), 1);
        assert_eq!(p.plan.rows[3].action, SyncAction::DeleteRight);
        p.writable = [false, true];
        p.move_cursor(-1);
        assert_eq!(p.set_delete(Some(Side::Left)), 0);
    }

    #[test]
    fn counts_and_job_use_the_actions() {
        let mut p = sample(Direction::Both);
        let c = p.counts();
        assert_eq!(c.copies, 2);
        assert_eq!(c.deletes, 1);
        assert_eq!(c.bytes, 10 + 20);
        let job = p.job();
        assert_eq!(job.rows.len(), 3);
        assert_eq!(job.left, Location::local("/l"));
        p.move_cursor(2);
        p.set_action(SyncAction::CopyRight);
        assert_eq!(p.counts().copies, 3);
        assert_eq!(p.job().rows.len(), 4);
    }

    #[test]
    fn cursor_moves_and_scrolls() {
        let rows = (0..30)
            .map(|i| {
                row(
                    &format!("f{i:02}"),
                    true,
                    false,
                    S::LeftOnly,
                    SyncAction::CopyRight,
                )
            })
            .collect();
        let mut p = preview(Direction::Both, rows);
        p.set_page(10);
        p.handle(SyncViewAction::PageDown);
        assert_eq!(p.cursor(), 10);
        assert_eq!(p.top(), 1);
        p.handle(SyncViewAction::End);
        assert_eq!(p.cursor(), 29);
        assert_eq!(p.top(), 20);
        p.handle(SyncViewAction::Scroll(-3));
        assert_eq!(p.cursor(), 26);
        p.handle(SyncViewAction::Select(0));
        assert_eq!(p.cursor(), 20);
        p.handle(SyncViewAction::Home);
        assert_eq!((p.cursor(), p.top()), (0, 0));
        p.handle(SyncViewAction::Up);
        assert_eq!(p.cursor(), 0);
    }

    #[test]
    fn symbols_follow_the_action_and_state() {
        let s = |st, a| symbol(&row("x", true, true, st, a));
        assert_eq!(s(S::LeftOnly, SyncAction::CopyRight), "→");
        assert_eq!(s(S::LeftOnly, SyncAction::DeleteLeft), "←×");
        assert_eq!(s(S::Equal, SyncAction::None), "=");
        assert_eq!(s(S::Conflict, SyncAction::None), "!");
        assert_eq!(s(S::Error, SyncAction::Error), "?");
    }

    #[test]
    fn dialog_has_the_defaults_of_the_plan() {
        let d = dialog([true, true]);
        let s = settings(&d).unwrap();
        assert_eq!(s.opts.method, Method::Time);
        assert_eq!(s.opts.direction, Direction::Both);
        assert!(!s.opts.delete && !s.verify);
        assert!(s.walk.subdirs && s.walk.hidden);
        assert_eq!(s.walk.filter, Filter::new("*").unwrap());
    }

    #[test]
    fn dialog_limits_the_direction_for_a_read_only_side() {
        let d = dialog([false, true]);
        assert_eq!(settings(&d).unwrap().opts.direction, Direction::LeftToRight);
        let d = dialog([true, false]);
        assert_eq!(settings(&d).unwrap().opts.direction, Direction::RightToLeft);
    }

    #[test]
    fn dialog_delete_has_no_effect_with_both() {
        let mut d = dialog([true, true]);
        d.toggle(field::DELETE);
        assert!(!settings(&d).unwrap().opts.delete);
        d.fields[field::DIRECTION].cycle(false);
        assert!(settings(&d).unwrap().opts.delete);
    }

    #[test]
    fn dialog_reads_the_filter_and_the_method() {
        let mut d = dialog([true, true]);
        d.fields[field::METHOD].cycle(true);
        d.fields[field::FILTER].input = crate::dialog::TextInput::new("*.txt;!a*");
        let s = settings(&d).unwrap();
        assert_eq!(s.opts.method, Method::Content);
        assert!(s.walk.filter.allows(OsStr::new("b.txt")));
        assert!(!s.walk.filter.allows(OsStr::new("a.txt")));
    }
}
