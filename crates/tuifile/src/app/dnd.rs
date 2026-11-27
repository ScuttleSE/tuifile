//! Drag and drop on the panels. See "Drag and drop" in `docs/PLAN.md`.
//!
//! The window and the terminal send [`Input::Drop`](super::Input::Drop).
//! A drop opens the copy or the move dialog. The dialog starts the job.

use std::path::PathBuf;

use tuifile_core::Location;
use tuifile_core::ops::Mode;

use super::{App, Severity};
use crate::{
    dialog::{Dialog, Purpose},
    mouse::{self, MouseInput, MouseKind},
    panel::Row,
    ui,
};

/// The place of a drop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropTarget {
    /// A character cell of the screen.
    Cell {
        /// The column of the cell.
        col: u16,
        /// The row of the cell.
        row: u16,
    },
    /// The directory of the active panel.
    ActivePanel,
}

impl App {
    /// Remember a push of the left button on an entry row. A later move
    /// to a different cell starts a drag. The row `..` and a tab that is
    /// not local cannot start a drag.
    pub(super) fn begin_entry_drag(&mut self, target: Option<(usize, usize)>, m: MouseInput) {
        self.entry_drag = target
            .filter(|&(panel, row)| {
                let tab = self.panels[panel].tab();
                tab.location().is_local()
                    && tab.location().vfs.search().is_none()
                    && matches!(tab.row(row), Some(Row::Entry(_)))
            })
            .map(|_| mouse::EntryDrag {
                origin: (m.col, m.row),
                paths: Vec::new(),
            });
    }

    /// Handle a move or a release of the left button during a drag of
    /// entries. Return true when the input belongs to the drag.
    ///
    /// The first move to a different cell starts the drag. In window
    /// mode, [`App::drag_out`] gets the paths. Then the compositor does
    /// the drag. In terminal mode, the release of the button on a panel
    /// is the drop.
    pub(super) fn handle_entry_drag(&mut self, m: MouseInput) -> bool {
        match m.kind {
            MouseKind::LeftDrag => {
                let Some(drag) = &mut self.entry_drag else {
                    return false;
                };
                if !drag.paths.is_empty() || drag.origin == (m.col, m.row) {
                    return true;
                }
                // The push of the button moved the cursor to the entry.
                let tab = self.panels[self.active].tab();
                let paths = if tab.is_marked(tab.cursor()) {
                    self.target_paths()
                } else {
                    tab.cursor_entry()
                        .map(|e| vec![tab.location().path.join(e.name())])
                        .unwrap_or_default()
                };
                if paths.is_empty() {
                    self.entry_drag = None;
                } else if let Some(out) = &self.drag_out {
                    out(paths);
                    self.entry_drag = None;
                } else if let Some(drag) = &mut self.entry_drag {
                    drag.paths = paths;
                }
                true
            }
            MouseKind::LeftUp => {
                let Some(drag) = self.entry_drag.take() else {
                    return false;
                };
                if !drag.paths.is_empty()
                    && let Some((panel, row)) = self.drop_cell(m.col, m.row)
                {
                    self.drop_on(panel, row, drag.paths, Mode::Copy);
                }
                true
            }
            _ => false,
        }
    }

    /// Open the copy or the move dialog for files that the user dropped.
    pub(super) fn handle_drop(&mut self, target: DropTarget, paths: Vec<PathBuf>, mode: Mode) {
        if paths.is_empty() {
            return;
        }
        if !self.dialogs.is_empty() || self.progress_visible() || self.viewer.is_some() {
            self.status_message = Some((
                "Close the dialog before you drop files".into(),
                Severity::Error,
            ));
            self.dirty = true;
            return;
        }
        let (panel, row) = match target {
            DropTarget::ActivePanel => (self.active, None),
            DropTarget::Cell { col, row } => match self.drop_cell(col, row) {
                Some(t) => t,
                None => return,
            },
        };
        self.drop_on(panel, row, paths, mode);
    }

    /// The panel and the row at a cell. A cell that is not on a panel
    /// gives `None`. The preview panel is not a drop target.
    fn drop_cell(&self, col: u16, row: u16) -> Option<(usize, Option<usize>)> {
        let areas = ui::Areas::new(self.screen)?;
        let pos = (col, row).into();
        let panel = areas.panels.iter().position(|r| r.contains(pos))?;
        if self.preview.on && panel != self.active {
            return None;
        }
        let tabs = [self.panels[0].tab(), self.panels[1].tab()];
        let input = MouseInput {
            kind: MouseKind::Left,
            col,
            row,
        };
        let entry_row = mouse::row_target(&areas, tabs, input)
            .filter(|(p, _)| *p == panel)
            .map(|(_, r)| r);
        Some((panel, entry_row))
    }

    /// Drop `paths` on a row of a panel. A directory entry is the drop
    /// target. Another row, or no row, gives the directory of the panel.
    pub(super) fn drop_on(
        &mut self,
        panel: usize,
        row: Option<usize>,
        paths: Vec<PathBuf>,
        mode: Mode,
    ) {
        self.dirty = true;
        if self.refuse_result_tab(panel, "You cannot drop files on a result tab") {
            return;
        }
        let tab = self.panels[panel].tab();
        let mut dest = tab.location().clone();
        if let Some(Row::Entry(e)) = row.and_then(|r| tab.row(r))
            && e.is_dir_like()
        {
            dest = dest.join(e.name());
        }
        let paths = drop_sources(paths, &dest);
        if paths.is_empty() {
            return;
        }
        self.active = panel;
        if !dest.is_local() && !dest.vfs.is_writable() {
            self.status_message = Some((super::READ_ONLY.into(), Severity::Error));
            return;
        }
        self.open_import(dest, paths, mode, "");
    }

    /// Open the copy or the move dialog for local files from outside the
    /// panels. `origin` follows the description of the files, for
    /// example " from the clipboard".
    pub(super) fn open_import(
        &mut self,
        dest: Location,
        paths: Vec<PathBuf>,
        mode: Mode,
        origin: &str,
    ) {
        let title = match mode {
            Mode::Copy => "Copy",
            Mode::Move => "Move",
        };
        let what = Self::describe(&paths);
        if !dest.is_local() {
            let d = Dialog::input(
                title,
                format!("{title} {what}{origin} to this directory on the server:"),
                dest.path.to_string_lossy().into_owned(),
                Purpose::Upload {
                    mode,
                    sources: paths.into_iter().map(Location::local).collect(),
                    dest,
                },
            );
            self.open_dialog(d);
            return;
        }
        let d = Dialog::transfer(
            title,
            format!("{title} {what}{origin} to:"),
            dest.path.to_string_lossy(),
            mode,
            Purpose::Transfer {
                mode,
                sources: paths,
            },
        );
        self.open_dialog(d);
    }
}

/// Remove the sources that a drop on `dest` cannot use: a file that is
/// in `dest` already, `dest` itself and each directory that contains
/// `dest`.
fn drop_sources(paths: Vec<PathBuf>, dest: &Location) -> Vec<PathBuf> {
    if !dest.is_local() {
        return paths;
    }
    paths
        .into_iter()
        .filter(|p| p.parent() != Some(dest.path.as_path()) && !dest.path.starts_with(p))
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use crate::dialog::Purpose;
    use std::sync::{Arc, Mutex};

    #[test]
    fn sources_of_a_drop() {
        let dest = Location::local(PathBuf::from("/d"));
        let p = |s: &str| PathBuf::from(s);
        let cases: &[(&[&str], &[&str])] = &[
            (&["/a/x", "/b/y"], &["/a/x", "/b/y"]),
            (&["/d/x"], &[]),
            (&["/d/x", "/a/y"], &["/a/y"]),
            (&["/d"], &[]),
            (&["/"], &[]),
            (&["/d2"], &["/d2"]),
            (&["/d/sub/x"], &["/d/sub/x"]),
        ];
        for (input, want) in cases {
            let got = drop_sources(input.iter().map(|s| p(s)).collect(), &dest);
            let want: Vec<PathBuf> = want.iter().map(|s| p(s)).collect();
            assert_eq!(got, want, "input {input:?}");
        }
    }

    async fn app_in(dir: &std::path::Path) -> App {
        let (mut app, mut rx) = App::new(dir.to_path_buf());
        app.set_screen_size(120, 30);
        app.start();
        while app
            .panels
            .iter()
            .any(|p| p.tab().is_loading() || p.tab().is_sorting())
        {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
        app
    }

    fn row_of(app: &App, panel: usize, name: &str) -> usize {
        let tab = app.panels[panel].tab();
        (0..tab.row_count())
            .find(|&r| matches!(tab.row(r), Some(Row::Entry(e)) if e.name() == name))
            .expect("row")
    }

    /// The input line and the purpose of the top dialog.
    fn dialog(app: &App) -> (String, Purpose) {
        let d = app.dialogs.last().expect("dialog");
        let text = match &d.input {
            Some(i) => i.text().to_string(),
            None => d.field_text(0).to_string(),
        };
        (text, d.purpose.clone())
    }

    #[tokio::test]
    async fn drop_on_a_directory_entry_uses_the_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        std::fs::write(dir.path().join("f"), b"x").expect("write");
        let mut app = app_in(dir.path()).await;
        app.active = 1;
        let src = vec![PathBuf::from("/elsewhere/a")];
        let row = row_of(&app, 0, "sub");
        app.drop_on(0, Some(row), src.clone(), Mode::Copy);
        assert_eq!(app.active, 0);
        let (text, purpose) = dialog(&app);
        assert_eq!(PathBuf::from(text), dir.path().join("sub"));
        assert_eq!(
            purpose,
            Purpose::Transfer {
                mode: Mode::Copy,
                sources: src
            }
        );
    }

    #[tokio::test]
    async fn drop_on_a_file_entry_uses_the_panel_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("f"), b"x").expect("write");
        let mut app = app_in(dir.path()).await;
        let row = row_of(&app, 1, "f");
        app.drop_on(1, Some(row), vec![PathBuf::from("/e/a")], Mode::Move);
        let (text, purpose) = dialog(&app);
        assert_eq!(PathBuf::from(text), dir.path());
        assert!(matches!(
            purpose,
            Purpose::Transfer {
                mode: Mode::Move,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn drop_of_files_in_the_target_does_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("f"), b"x").expect("write");
        let mut app = app_in(dir.path()).await;
        app.drop_on(0, None, vec![dir.path().join("f")], Mode::Copy);
        assert!(app.dialogs.is_empty());
    }

    #[tokio::test]
    async fn drop_at_a_cell_finds_the_panel_and_the_row() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        let app = app_in(dir.path()).await;
        let areas = ui::Areas::new(app.screen).expect("areas");
        let list = areas.lists[1];
        let row = row_of(&app, 1, "sub");
        let y = list.y + u16::try_from(row).expect("small");
        assert_eq!(app.drop_cell(list.x + 1, y), Some((1, Some(row))));
        let below = list.y + list.height - 1;
        assert_eq!(app.drop_cell(list.x + 1, below), Some((1, None)));
        assert_eq!(app.drop_cell(areas.keys.x, areas.keys.y), None);
    }

    fn mouse(kind: MouseKind, col: u16, row: u16) -> MouseInput {
        MouseInput { kind, col, row }
    }

    /// The cell of a row of a panel.
    fn cell_of(app: &App, panel: usize, row: usize) -> (u16, u16) {
        let list = ui::Areas::new(app.screen).expect("areas").lists[panel];
        let y = list.y + u16::try_from(row - app.panels[panel].tab().scroll()).expect("small");
        (list.x + 1, y)
    }

    #[tokio::test]
    async fn terminal_drag_to_the_other_panel_opens_the_copy_dialog() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        std::fs::write(dir.path().join("f"), b"x").expect("write");
        let mut app = app_in(dir.path()).await;
        let now = std::time::Instant::now();
        let (c, r) = cell_of(&app, 0, row_of(&app, 0, "f"));
        app.handle_mouse(mouse(MouseKind::Left, c, r), now);
        app.handle_mouse(mouse(MouseKind::LeftDrag, c, r), now);
        assert!(app.dialogs.is_empty());
        let (c2, r2) = cell_of(&app, 1, row_of(&app, 1, "sub"));
        app.handle_mouse(mouse(MouseKind::LeftDrag, c2, r2), now);
        app.handle_mouse(mouse(MouseKind::LeftUp, c2, r2), now);
        assert_eq!(app.active, 1);
        let (text, purpose) = dialog(&app);
        assert_eq!(PathBuf::from(text), dir.path().join("sub"));
        assert_eq!(
            purpose,
            Purpose::Transfer {
                mode: Mode::Copy,
                sources: vec![dir.path().join("f")]
            }
        );
    }

    #[tokio::test]
    async fn release_without_a_move_is_not_a_drop() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        let mut app = app_in(dir.path()).await;
        let now = std::time::Instant::now();
        let (c, r) = cell_of(&app, 0, row_of(&app, 0, "sub"));
        app.handle_mouse(mouse(MouseKind::Left, c, r), now);
        app.handle_mouse(mouse(MouseKind::LeftUp, c, r), now);
        assert!(app.dialogs.is_empty());
        assert!(app.entry_drag.is_none());
    }

    #[tokio::test]
    async fn parent_row_does_not_start_a_drag() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = app_in(dir.path()).await;
        let now = std::time::Instant::now();
        let (c, r) = cell_of(&app, 0, 0);
        app.handle_mouse(mouse(MouseKind::Left, c, r), now);
        assert!(app.entry_drag.is_none());
    }

    #[tokio::test]
    async fn window_drag_gives_the_marked_entries_to_drag_out() {
        let dir = tempfile::tempdir().expect("tempdir");
        for n in ["a", "b", "c"] {
            std::fs::write(dir.path().join(n), n).expect("write");
        }
        let mut app = app_in(dir.path()).await;
        let got = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&got);
        let sink2 = Arc::clone(&got);
        app.drag_out = Some(Box::new(move |p| sink.lock().expect("lock").push(p)));
        let now = std::time::Instant::now();
        let (ra, rc) = (row_of(&app, 0, "a"), row_of(&app, 0, "c"));
        app.panels[0].tab_mut().toggle_mark_at(ra);
        app.panels[0].tab_mut().toggle_mark_at(rc);
        let (c, r) = cell_of(&app, 0, ra);
        app.handle_mouse(mouse(MouseKind::Left, c, r), now);
        app.handle_mouse(mouse(MouseKind::LeftDrag, c + 1, r), now);
        app.handle_mouse(mouse(MouseKind::LeftDrag, c + 2, r), now);
        let got = got.lock().expect("lock").clone();
        assert_eq!(got, vec![vec![dir.path().join("a"), dir.path().join("c")]]);
        assert!(app.entry_drag.is_none());
        // An entry without a mark gives only the entry.
        let (c, r) = cell_of(&app, 0, row_of(&app, 0, "b"));
        app.handle_mouse(mouse(MouseKind::Left, c, r), now);
        app.handle_mouse(mouse(MouseKind::LeftDrag, c + 1, r), now);
        let last = sink2.lock().expect("lock").last().cloned();
        assert_eq!(last, Some(vec![dir.path().join("b")]));
    }

    #[tokio::test]
    async fn typed_uri_and_enter_is_a_drop() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = app_in(dir.path()).await;
        for ch in "file:///media/a%20b.mp4 ".chars() {
            app.handle_command_line(crate::dialog::DialogAction::Char(ch));
        }
        app.handle_command_line(crate::dialog::DialogAction::Confirm);
        let (text, purpose) = dialog(&app);
        assert_eq!(PathBuf::from(text), dir.path());
        assert_eq!(
            purpose,
            Purpose::Transfer {
                mode: Mode::Copy,
                sources: vec![PathBuf::from("/media/a b.mp4")]
            }
        );
        assert!(app.command.text().is_empty());
    }

    #[tokio::test]
    async fn drop_while_a_dialog_is_open_shows_an_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut app = app_in(dir.path()).await;
        app.drop_on(0, None, vec![PathBuf::from("/e/a")], Mode::Copy);
        assert_eq!(app.dialogs.len(), 1);
        app.handle_drop(
            DropTarget::ActivePanel,
            vec![PathBuf::from("/e/b")],
            Mode::Copy,
        );
        assert_eq!(app.dialogs.len(), 1);
        assert!(app.status_message.is_some());
    }
}
