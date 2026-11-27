//! The find dialog, the search and the search templates.

use std::ffi::OsStr;
use std::sync::Arc;

use tuifile_core::find::{self, EntryFilter, FindEvent, FindSpec, PermPattern};
use tuifile_core::vfs::{hit_entry, relative_name};
use tuifile_core::{Location, SearchVfs, Vfs};

use super::{AppEvent, FindUpdate, Severity};
use crate::dialog::{Dialog, FIND_BUTTONS, Field, Purpose};
use crate::panel::Tab;
use crate::state::FindTemplate;

/// The indices of the fields of the find dialog.
pub(crate) mod field {
    pub const NAMES: usize = 0;
    pub const TEXT: usize = 1;
    pub const HEX: usize = 2;
    pub const WITHOUT: usize = 3;
    pub const SIZE: usize = 4;
    pub const AGE: usize = 5;
    pub const PERMS: usize = 6;
    pub const DEPTH: usize = 7;
    pub const TEMPLATE: usize = 8;
}

/// The indices of the buttons of the find dialog.
pub(crate) mod button {
    pub const FIND: usize = 0;
    pub const LOAD: usize = 1;
    pub const SAVE: usize = 2;
}

/// Read the values of the find dialog into a template. The name of the
/// template is the field "Template".
pub(crate) fn template_of(dialog: &Dialog) -> FindTemplate {
    let text = |i| dialog.field_text(i).to_string();
    let on = |i: usize| dialog.fields.get(i).is_some_and(Field::is_on);
    FindTemplate {
        name: text(field::TEMPLATE).trim().to_string(),
        names: text(field::NAMES).trim().to_string(),
        text: text(field::TEXT),
        hex: on(field::HEX),
        without_text: on(field::WITHOUT),
        size: text(field::SIZE).trim().to_string(),
        age: text(field::AGE).trim().to_string(),
        perms: text(field::PERMS).trim().to_string(),
        depth: text(field::DEPTH).trim().to_string(),
    }
}

/// Make the spec of a search from the values of the dialog. Give an
/// error text for a bad value.
pub(crate) fn spec_of(t: &FindTemplate, start: &Location) -> Result<FindSpec, String> {
    let mut spec = FindSpec::new(start.path.clone());
    spec.names = if t.names.is_empty() {
        "*".to_string()
    } else {
        t.names.clone()
    };
    spec.text = t.text.clone();
    spec.hex = t.hex;
    spec.without_text = t.without_text;
    let (larger, smaller) = find::parse_size_filter(&t.size)?;
    let (older, newer) = find::parse_age_filter(&t.age)?;
    let perms = if t.perms.is_empty() {
        None
    } else {
        Some(PermPattern::parse(&t.perms)?)
    };
    spec.filter = EntryFilter {
        larger,
        smaller,
        newer,
        older,
        perms,
    };
    spec.max_depth = if t.depth.is_empty() {
        None
    } else {
        match t.depth.parse::<usize>() {
            Ok(n) if n > 0 => Some(n),
            _ => {
                return Err(format!(
                    "Depth \"{}\": use a number that is 1 or more",
                    t.depth
                ));
            }
        }
    };
    if spec.without_text && spec.text.is_empty() {
        return Err("\"Without the text\" needs a text".to_string());
    }
    find::check(&spec)?;
    Ok(spec)
}

/// Make the find dialog with the values of a template.
fn find_dialog(start: Location, t: &FindTemplate, templates: &[FindTemplate]) -> Dialog {
    let mut lines = vec![format!("Search in {}", start.display())];
    if !templates.is_empty() {
        let names: Vec<&str> = templates.iter().map(|t| t.name.as_str()).collect();
        lines.push(format!("Templates: {}", names.join(", ")));
    }
    let names = if t.names.is_empty() { "*" } else { &t.names };
    Dialog::form(
        "Find files",
        lines,
        vec![
            Field::new("Name (patterns, separated by ;)", names),
            Field::new("Text in the file (empty: all files)", t.text.clone()),
            Field::checkbox("The text is hexadecimal bytes", t.hex),
            Field::checkbox("Find the files without the text", t.without_text),
            Field::new("Size (for example >10K <2M)", t.size.clone()),
            Field::new("Age (for example <7d or >1y)", t.age.clone()),
            Field::new(
                "Permissions (for example ??x?????? or 755)",
                t.perms.clone(),
            ),
            Field::new("Depth (empty: no limit)", t.depth.clone()),
            Field::new("Template name (for Load and Save)", t.name.clone()),
        ],
        &FIND_BUTTONS,
        Purpose::Find { start },
    )
}

impl super::App {
    /// Open the find dialog. The search starts in the directory of the
    /// active panel. In a result tab, it starts in the start directory
    /// of the search. The stash gives an error.
    pub(super) fn open_find(&mut self) {
        let location = self.panels[self.active].tab().location();
        let start = match location.vfs.search() {
            Some(s) if s.is_stash() => {
                self.status_message = Some((
                    "You cannot search in the stash. Search in a directory".into(),
                    Severity::Error,
                ));
                return;
            }
            Some(s) => s.base().clone(),
            None => location.clone(),
        };
        let d = find_dialog(start, &FindTemplate::default(), &self.find_templates);
        self.open_dialog(d);
    }

    /// Do the work of a closed find dialog.
    pub(super) fn finish_find(&mut self, dialog: &Dialog, start: &Location, button: Option<usize>) {
        let t = template_of(dialog);
        match button {
            Some(button::FIND) => match spec_of(&t, start) {
                Ok(spec) => self.start_find(start.clone(), spec),
                Err(e) => self.status_message = Some((e, Severity::Error)),
            },
            Some(button::LOAD) => {
                let Some(found) = self.find_templates.iter().find(|x| x.name == t.name) else {
                    self.status_message = Some((
                        format!("No search template has the name \"{}\"", t.name),
                        Severity::Error,
                    ));
                    return;
                };
                let d = find_dialog(start.clone(), found, &self.find_templates);
                self.open_dialog(d);
            }
            Some(button::SAVE) => {
                if t.name.is_empty() {
                    self.status_message = Some((
                        "Write a name in the field \"Template name\"".into(),
                        Severity::Error,
                    ));
                    return;
                }
                self.find_templates.retain(|x| x.name != t.name);
                let message = if t.names.is_empty() {
                    format!("The search template \"{}\" is removed", t.name)
                } else {
                    let message = format!("The search template \"{}\" is saved", t.name);
                    self.find_templates.push(t.clone());
                    message
                };
                self.status_message = Some((message, Severity::Info));
                let d = find_dialog(start.clone(), &t, &self.find_templates);
                self.open_dialog(d);
            }
            _ => {}
        }
    }

    /// Start the search in a background task. The results show in a new
    /// result tab of the inactive panel. That panel becomes the active
    /// panel. A local search runs in a blocking task. A search in an
    /// archive or on a server uses the VFS.
    pub(super) fn start_find(&mut self, start: Location, spec: FindSpec) {
        let search = Arc::new(SearchVfs::new_in(start.clone(), &spec.names, &spec.text));
        let number = search.number();
        let stop = search.stop_flag();
        let vfs: Arc<dyn Vfs> = search.clone();
        self.searches.push(search);
        let other = 1 - self.active;
        let mut tab = Tab::new(Location::new(vfs, start.path.clone()));
        tab.set_order(self.panels[other].tab().order());
        self.panels[other].open_tab(tab);
        self.active = other;
        let generation = self.panels[other].tab_mut().begin_load(false);
        self.spawn_read(other, generation);
        let tx = self.tx.clone();
        let root = start.path.clone();
        let sink_tx = tx.clone();
        let sink = move |event| {
            let update = match event {
                FindEvent::Hits(hits) => FindUpdate::Hits(
                    hits.into_iter()
                        .filter_map(|h| {
                            let rel = relative_name(&root, &h.path)?;
                            match h.entry {
                                Some(e) => Some(e.with_name(rel).with_hidden(false)),
                                None => hit_entry(&root, &rel),
                            }
                        })
                        .collect(),
                ),
                FindEvent::Errors(n) => FindUpdate::Errors(n),
                FindEvent::Done {
                    errors, stopped, ..
                } => FindUpdate::Done { errors, stopped },
            };
            let _ = sink_tx.send(AppEvent::Find {
                search: number,
                update,
            });
        };
        let fail = move |message| {
            let _ = tx.send(AppEvent::FindFailed {
                search: number,
                message,
            });
        };
        if start.vfs.is_local() {
            tokio::task::spawn_blocking(move || {
                if let Err(message) = find::run(&spec, &stop, sink) {
                    fail(message);
                }
            });
        } else {
            tokio::spawn(async move {
                if let Err(message) = find::run_vfs(&spec, &start, &stop, sink).await {
                    fail(message);
                }
            });
        }
    }

    /// Use a message of a search. New results go to each tab that shows
    /// the search or that reads it now.
    pub(super) fn apply_find(&mut self, number: u64, update: FindUpdate) {
        let Some(search) = self.searches.iter().find(|s| s.number() == number).cloned() else {
            return;
        };
        match update {
            FindUpdate::Hits(entries) => {
                search.add_hits(entries.iter().map(|e| Box::<OsStr>::from(e.name())));
                let show_hidden = self.show_hidden;
                for tab in self.panels.iter_mut().flat_map(|p| p.tabs_mut().iter_mut()) {
                    if super::search_number(tab.load_location()) == Some(number) {
                        let generation = tab.generation();
                        tab.apply_batch(generation, entries.clone(), show_hidden);
                    }
                }
            }
            FindUpdate::Errors(n) => search.set_errors(n),
            FindUpdate::Done { errors, stopped } => {
                search.finish(stopped, errors);
                self.searches.retain(|s| s.number() != number);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn spec_from_template() {
        let start = Location::local("/data");
        let mut t = FindTemplate {
            names: String::new(),
            size: ">1K".into(),
            age: "<2d".into(),
            perms: "??x??????".into(),
            depth: "3".into(),
            ..FindTemplate::default()
        };
        let spec = spec_of(&t, &start).unwrap();
        assert_eq!(spec.names, "*");
        assert_eq!(spec.max_depth, Some(3));
        assert!(spec.filter.larger.is_some() && spec.filter.newer.is_some());
        assert!(spec.filter.perms.is_some());
        t.depth = "0".into();
        assert!(spec_of(&t, &start).is_err());
        t.depth.clear();
        t.without_text = true;
        assert!(spec_of(&t, &start).is_err());
        t.text = "zz".into();
        t.hex = true;
        assert!(spec_of(&t, &start).is_err());
        t.text = "0a".into();
        assert!(spec_of(&t, &start).is_ok());
        t.size = "big".into();
        assert!(spec_of(&t, &start).is_err());
    }
}
