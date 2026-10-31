//! Drag and drop on the panels. See "Drag and drop" in `docs/PLAN.md`.
//!
//! The window and the terminal send [`Input::Drop`](super::Input::Drop).
//! A drop opens the copy or the move dialog. The dialog starts the job.

use std::path::PathBuf;

use tuifile_core::Location;
use tuifile_core::ops::Mode;

use super::{App, Severity};
use crate::{
    dialog::{Dialog, Purpose, TRANSFER_BUTTONS},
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
        let mut d = Dialog::input(
            title,
            format!("{title} {what}{origin} to:"),
            dest.path.to_string_lossy(),
            Purpose::Transfer {
                mode,
                sources: paths,
            },
        );
        d.buttons = TRANSFER_BUTTONS.to_vec();
        self.open_dialog(d);
    }
}

/// Remove the sources that a drop on `dest` cannot use: a file that is
/// in `dest` already, and `dest` itself.
fn drop_sources(paths: Vec<PathBuf>, dest: &Location) -> Vec<PathBuf> {
    if !dest.is_local() {
        return paths;
    }
    paths
        .into_iter()
        .filter(|p| p.parent() != Some(dest.path.as_path()) && *p != dest.path)
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn sources_of_a_drop() {
        let dest = Location::local(PathBuf::from("/d"));
        let p = |s: &str| PathBuf::from(s);
        let cases: &[(&[&str], &[&str])] = &[
            (&["/a/x", "/b/y"], &["/a/x", "/b/y"]),
            (&["/d/x"], &[]),
            (&["/d/x", "/a/y"], &["/a/y"]),
            (&["/d"], &[]),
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
        let text = d.input.as_ref().expect("input").text().to_string();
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
