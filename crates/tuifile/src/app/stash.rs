//! The stash: add entries, show the stash tab and remove entries.

use std::ffi::OsStr;
use std::sync::Arc;

use tuifile_core::{Location, Vfs};

use super::Severity;
use crate::panel::{PanelId, Tab};

impl super::App {
    /// Return true when the active tab of panel `id` shows the stash.
    pub(super) fn shows_stash(&self, id: PanelId) -> bool {
        self.panels[id].tab().location().vfs.id() == self.stash.id()
    }

    /// Read the stash again in each panel whose active tab shows it.
    fn refresh_stash_tabs(&mut self) {
        for id in 0..2 {
            if self.shows_stash(id) {
                self.refresh_tab(id);
            }
        }
    }

    /// Add the marked entries, or the cursor entry, to the stash.
    pub(super) fn add_to_stash(&mut self) {
        if self.shows_stash(self.active) {
            self.status_message = Some((
                "The entries are in the stash already".into(),
                Severity::Warn,
            ));
            return;
        }
        let locations = self.target_locations();
        if locations.is_empty() {
            return;
        }
        let added = self.stash.add_locations(locations).len();
        let total = self.stash.count();
        self.status_message = Some((
            format!("{added} entries are added to the stash. The stash has {total} entries"),
            Severity::Info,
        ));
        self.refresh_stash_tabs();
    }

    /// Show the stash in the active panel. A tab that shows the stash
    /// becomes active. Otherwise a new tab opens.
    pub(super) fn show_stash(&mut self) {
        let id = self.active;
        let existing = self.panels[id]
            .tabs()
            .iter()
            .position(|t| t.location().vfs.id() == self.stash.id());
        if let Some(index) = existing {
            self.panels[id].select_tab(index);
            let tab = self.panels[id].tab_mut();
            let generation = tab.reload(None);
            self.spawn_read(id, generation);
            return;
        }
        let vfs: Arc<dyn Vfs> = self.stash.clone();
        let path = self.stash.start().to_path_buf();
        let mut tab = Tab::new(Location::new(vfs, path));
        tab.set_order(self.panels[id].tab().order());
        self.panels[id].open_tab(tab);
        let generation = self.panels[id].tab_mut().begin_load(false);
        self.spawn_read(id, generation);
    }

    /// Remove the marked entries, or the cursor entry, from the stash.
    /// The files do not change.
    pub(super) fn remove_from_stash(&mut self) {
        if !self.shows_stash(self.active) {
            self.status_message = Some(("Open the stash with Alt+S first".into(), Severity::Error));
            return;
        }
        let entries = self.panels[self.active].tab().target_entries();
        let names: Vec<&OsStr> = entries.iter().map(|e| e.name()).collect();
        let removed = self.stash.remove(&names);
        self.status_message = Some((
            format!("{removed} entries are removed from the stash. The files do not change"),
            Severity::Info,
        ));
        self.refresh_stash_tabs();
    }
}
