//! The state of the application and the event loop.

use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use crossterm::event::{Event, EventStream, KeyEvent, KeyModifiers};
use futures::{Stream, StreamExt};
use ratatui::{Terminal, backend::Backend, layout::Rect};
use std::{io, pin::Pin};
use tokio::sync::mpsc;
use tuifile_core::archive::{self, ArchiveVfs};
use tuifile_core::clipfiles::ClipFiles;
use tuifile_core::compare::Method;
use tuifile_core::config::{Column, Config, Connection, PanelConfig, PanelStyle, Settings};
use tuifile_core::filegroup::FileGroups;
use tuifile_core::git::DirStatusMap;
use tuifile_core::icon;
use tuifile_core::instance::{self, OpenRequest, PanelSide, Target};
use tuifile_core::ipc::{Chain, Message, ViewerColors};
use tuifile_core::ops::{
    CHECKSUM_EXT, ConflictChoice, Control, CopyOptions, ErrorChoice, MAX_PARTS, MaskError, Mode,
    OpError, PackFormat, Report, checksum_for, parse_size, part_count,
};
use tuifile_core::theme::Theme as CoreTheme;
use tuifile_core::vfs::{SearchVfs, relative_name};
use tuifile_core::{DEFAULT_BATCH, Entry, Location, SortKey, SortOrder, Vfs, VfsError};

mod connect;
mod dnd;
mod find_dialog;
mod stash;

pub use connect::{AppPrompter, Prompt, Session, connect_session};
use connect::{RemoteState, ViewKey, remote_key, tab_local_dir};
pub use dnd::DropTarget;

use crate::config_watch::ConfigWatch;
use crate::{
    action::{Action, FilterAction},
    clipboard,
    compare::{self, CompareRun},
    dialog::{
        COMPARE_BUTTONS, CONFLICT_BUTTONS, DELETE_ANYWAY_BUTTONS, DELETE_BUTTONS,
        DELETE_CHANGED_BUTTONS, DELETE_QUEUE_BUTTONS, Dialog, DialogAction, ERROR_BUTTONS,
        EditAction, Field, OK_BUTTON, Outcome, PROGRESS_BUTTONS, Purpose, SYNC_RUN_BUTTONS,
        SYNC_SIDE_BUTTONS, TextInput, Tone, transfer_field,
    },
    external::{self, External, Programs},
    help::{Help, HelpAction},
    joblist::{JobList, JobListAction},
    keymap::{self, Keymap},
    menu::{
        AssocMenu, ConnectMenu, DirMenu, DirMenuKind, MenuAction, MenuLayout, MenuOutcome,
        OpenKind, OpenMenu, ThemeMenu, open_items,
    },
    menubar::{self, DropLayout, MenuBar, MenuBarAction},
    mouse::{self, ClickTracker, MouseInput, MouseKind},
    multi_rename::{FOCUS_CANCEL, MultiRename, RenameAction},
    ops::{Answer, Job, JobEvent, JobId, JobQueue, JobSource, JobSpec, Placement, Question},
    panel::{LoadFail, Panel, PanelId, Row, Tab},
    preview::{self, Preview},
    state::{SavedState, Side, StartPlan},
    syncview::{self, SyncPreview, SyncRun, SyncViewAction},
    theme::Theme,
    ui,
    view_link::ViewLink,
    viewer::{Content, Viewer, ViewerAction},
    watch::WatchHandle,
};

/// The error for a write operation in an archive.
const READ_ONLY: &str = "An archive is read-only. Use F5 to copy from it";
/// The default number of passes of a secure delete.
const DEFAULT_WIPE_PASSES: u32 = 3;
/// The maximum number of passes of a secure delete.
const MAX_WIPE_PASSES: u32 = 35;

/// A message of a running search to the event loop.
#[derive(Debug)]
pub enum FindUpdate {
    /// New results. The name of each entry is its path relative to the
    /// start directory.
    Hits(Vec<Entry>),
    /// The total number of errors up to now.
    Errors(u64),
    /// The search ends.
    Done {
        /// The number of errors.
        errors: u64,
        /// True when the stop flag ended the search.
        stopped: bool,
    },
}

/// The paths of a request and the result of the check of each path.
#[derive(Debug)]
pub struct OpenPaths {
    /// The request.
    pub request: OpenRequest,
    /// The result of the check of each path of the request.
    pub targets: Vec<(PathBuf, Result<Target, String>)>,
}

impl OpenPaths {
    /// Check each path of a request. This function blocks.
    pub fn resolve(request: OpenRequest) -> Self {
        let all = request
            .left
            .iter()
            .chain(request.right.iter())
            .chain(&request.paths);
        let targets = all
            .map(|w| {
                let path = w.to_path();
                let t = instance::resolve(&path).map_err(|e| e.to_string());
                (path, t)
            })
            .collect();
        Self { request, targets }
    }

    /// Check the request of the command line at the start. This function
    /// blocks. A request without a path and without a panel gives `None`.
    /// A path that the program cannot open gives an error.
    pub fn for_start(request: OpenRequest) -> Result<Option<Self>, String> {
        if request.is_empty() {
            return Ok(None);
        }
        request.place(PanelSide::Left)?;
        let open = Self::resolve(request);
        if let Some((path, Err(e))) = open.targets.iter().find(|(_, t)| t.is_err()) {
            return Err(format!("Cannot open {}: {e}", path.display()));
        }
        Ok(Some(open))
    }
}

/// A message from a background task to the event loop.
#[derive(Debug)]
#[allow(clippy::enum_variant_names)] // All messages are about directories.
pub enum AppEvent {
    /// A request of a different start of tuifile, or of the command
    /// line of this start.
    Open(OpenPaths),
    /// A batch of entries from a directory read.
    DirBatch {
        /// The number of the read. It identifies the tab. Older numbers
        /// are stale.
        generation: u64,
        /// The entries.
        batch: Vec<Entry>,
    },
    /// A directory read is complete.
    DirDone {
        /// The number of the read.
        generation: u64,
    },
    /// A directory read failed.
    DirError {
        /// The number of the read.
        generation: u64,
        /// The text of the error.
        message: String,
    },
    /// A background sort is complete.
    SortDone {
        /// The number of the read that the sort belongs to.
        generation: u64,
        /// The number of the sort request.
        sort_seq: u64,
        /// The visible entries in sort order, as indices.
        view: Vec<u32>,
    },
    /// A message from a job of the job queue.
    Job(JobEvent),
    /// The preview panel read its entry.
    PreviewLoaded {
        /// The number of the read. Older numbers are stale.
        generation: u64,
        /// The body of the preview.
        body: preview::Body,
    },
    /// The terminal viewer read its file.
    ViewLoaded {
        /// The number of the load.
        generation: u64,
        /// The content, or the text of the error.
        result: Result<Content, String>,
    },
    /// A command of the command line stopped in window mode.
    CommandDone {
        /// The command.
        command: String,
        /// The output and the exit code, or the text of the error.
        result: Result<external::Captured, String>,
    },
    /// An external program stopped. The message goes to the status bar.
    ExternalDone {
        /// The message, if any.
        message: Option<(String, Severity)>,
    },
    /// The config file changed on the disk.
    ConfigChanged,
    /// The new config file is read.
    ConfigLoaded {
        /// The config, `None` for a missing file, or the text of the
        /// error.
        result: Result<Option<Config>, String>,
    },
    /// The job for the Git status of a directory is complete.
    GitStatus {
        /// The number of the read that the job follows.
        generation: u64,
        /// The directory that the job read.
        dir: PathBuf,
        /// The status. `None` when the directory is not in a repository.
        status: Option<DirStatusMap>,
    },
    /// The calculation of the size of a directory is complete.
    DirSize {
        /// The panel.
        panel: PanelId,
        /// The directory of the tab.
        parent: PathBuf,
        /// The name of the directory in `parent`.
        name: OsString,
        /// The size. `None` when the calculation failed.
        size: Option<u64>,
    },
    /// The directory of a panel changed on the disk.
    DirChanged {
        /// The panel.
        panel: PanelId,
    },
    /// The config file exists. Edit it, or show the error.
    ConfigReady {
        /// The path of the config file or the error.
        result: Result<PathBuf, String>,
    },
    /// A file from an archive is in a temporary directory. Open it.
    Extracted {
        /// The temporary file.
        path: PathBuf,
        /// The command to open it with. `None` uses the file associations.
        command: Option<String>,
    },
    /// The desktop file of the default program of the system.
    DefaultApp {
        /// The file that the query was for.
        path: PathBuf,
        /// The name of the desktop file.
        desktop: String,
    },
    /// A background task has a message for the status bar.
    Notice {
        /// The message.
        message: (String, Severity),
    },
    /// The clipboard gave a text for a text input, or an error.
    PastedText {
        /// The text, `None` for an empty clipboard, or the text of the error.
        result: Result<Option<String>, String>,
    },
    /// The clipboard gave files, or an error.
    Pasted {
        /// The files, or the text of the error.
        result: Result<ClipFiles, String>,
    },
    /// The first phase of a directory compare is complete.
    Compared {
        /// The number of the compare.
        serial: u64,
        /// The entries to mark. For the method Content, it also has the
        /// files that need a compare of the bytes.
        diff: tuifile_core::compare::Diff,
    },
    /// The number of entries that the tree walk of a sync has read.
    SyncCount {
        /// The number of the sync run.
        serial: u64,
        /// The number of entries.
        count: u64,
    },
    /// The tree walk of a sync is complete.
    SyncWalked {
        /// The number of the sync run.
        serial: u64,
        /// The left tree and the right tree, or the error.
        result: Box<Result<(tuifile_core::sync::Tree, tuifile_core::sync::Tree), OpError>>,
    },
    /// A message from the file search.
    Find {
        /// The number of the search. See [`SearchVfs::number`].
        search: u64,
        /// The event.
        update: FindUpdate,
    },
    /// The file search did not start. An example is a bad name pattern.
    FindFailed {
        /// The number of the search.
        search: u64,
        /// The text of the error.
        message: String,
    },
    /// The viewer program stopped or did not connect.
    ViewerClosed {
        /// The number of the connection.
        serial: u64,
        /// True when the viewer stopped before it connected.
        failed: bool,
    },
    /// A connection task has a question for the user.
    Prompt(Prompt),
    /// A connection task is complete.
    Connected {
        /// The key of the connection.
        key: String,
        /// The panel that shows the directory.
        panel: PanelId,
        /// The path of the URL. `None` uses the home directory.
        path: Option<String>,
        /// The open connection, or the text of the error.
        result: Result<Session, String>,
    },
    /// The download of a remote file for the viewer is complete.
    ViewDownloaded {
        /// The file that the download is for.
        key: ViewKey,
        /// True when the viewer gets the keyboard focus.
        focus: bool,
        /// The local copy, or the text of the error.
        result: Result<PathBuf, String>,
    },
}

/// The directory for temporary files of this process. The files stay
/// after the program stops, because an external program can use them.
/// [`clean_temp`] removes them at the next start.
pub fn temp_root() -> PathBuf {
    temp_base().join(format!("tuifile-{}", std::process::id()))
}

fn temp_base() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(std::env::temp_dir)
}

/// Remove the temporary directories of processes that do not run.
/// The function blocks.
fn clean_temp() {
    let Ok(dir) = std::fs::read_dir(temp_base()) else {
        return;
    };
    for item in dir.flatten() {
        let name = item.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|n| n.strip_prefix("tuifile-"))
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let own = item.metadata().is_ok_and(|m| {
            use std::os::unix::fs::MetadataExt;
            m.is_dir() && m.uid() == rustix::process::getuid().as_raw()
        });
        if own && !Path::new(&format!("/proc/{pid}")).exists() {
            let _ = std::fs::remove_dir_all(item.path());
        }
    }
}

/// Copy a file from a VFS to a new directory in [`temp_root`]. Return
/// the path of the copy.
async fn extract_temp(location: &Location, mode: u32) -> std::io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let root = temp_root();
    let r = root.clone();
    let dir = tokio::task::spawn_blocking(move || {
        // The name of the root has the process ID. Another user can know
        // it. The check fails when the directory is not private.
        tuifile_core::safe_fs::ensure_private_dir(&r)?;
        tempfile::Builder::new().prefix("open-").tempdir_in(&r)
    })
    .await
    .map_err(std::io::Error::other)??
    .keep();
    let name = location
        .path
        .file_name()
        .map_or_else(|| OsString::from("file"), OsStr::to_os_string);
    let path = dir.join(name);
    let mut reader = location
        .vfs
        .open_read(&location.path)
        .await
        .map_err(std::io::Error::other)?;
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .await?;
    tokio::io::copy(&mut reader, &mut file).await?;
    file.sync_all().await?;
    let perm = std::fs::Permissions::from_mode((mode & 0o700) | 0o400);
    tokio::fs::set_permissions(&path, perm).await?;
    Ok(path)
}

/// An input from the frontend. The frontend is the terminal or the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// The user pressed a key.
    Key(KeyEvent),
    /// The user used the mouse.
    Mouse(MouseInput),
    /// The size of the screen changed. The size is in character cells.
    Resize {
        /// The number of columns.
        cols: u16,
        /// The number of rows.
        rows: u16,
    },
    /// The user asked to close the program, for example with the close button.
    Close,
    /// The terminal pasted a text, for example after Ctrl+Shift+V.
    /// A text input gets the text. Without a text input, the text is a
    /// drop of files.
    Paste(String),
    /// The user dropped files on the program.
    Drop {
        /// The place of the drop.
        target: DropTarget,
        /// The paths of the files.
        paths: Vec<PathBuf>,
        /// The transfer that the user selected with the modifiers.
        mode: Mode,
    },
}

impl Input {
    /// Convert a terminal event. Events that the program does not use give `None`.
    pub fn from_crossterm(event: Event) -> Option<Self> {
        match event {
            Event::Key(key) => Some(Self::Key(key)),
            Event::Resize(cols, rows) => Some(Self::Resize { cols, rows }),
            Event::Mouse(m) => MouseInput::from_crossterm(m).map(Self::Mouse),
            Event::Paste(text) => Some(Self::Paste(text)),
            _ => None,
        }
    }
}

/// A stream of inputs.
pub type InputStream = Pin<Box<dyn Stream<Item = io::Result<Input>> + Send>>;

/// Make the stream of inputs for the terminal mode.
pub fn terminal_input() -> InputStream {
    Box::pin(EventStream::new().filter_map(|event| async move {
        match event {
            Ok(event) => Input::from_crossterm(event).map(Ok),
            Err(e) => Some(Err(e)),
        }
    }))
}

/// How important a message in the status bar is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Normal information.
    Info,
    /// A warning.
    Warn,
    /// An error.
    Error,
}

/// Make the text of a read error, for example `Cannot open docs: Permission denied`.
fn read_error_text(path: &Path, error: &VfsError) -> String {
    let name = path.file_name().map_or_else(
        || path.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let reason = match error {
        VfsError::Io { source, .. } => {
            let text = source.to_string();
            let cut = text.find(" (os error").unwrap_or(text.len());
            text[..cut].to_string()
        }
        VfsError::NotFound(_) => "No such directory".to_string(),
        other => other.to_string(),
    };
    format!("Cannot open {name}: {reason}")
}

/// Replace a `~` at the start of a path with the home directory.
/// The directories of all tabs of a panel.
fn tab_paths(p: &Panel) -> Vec<PathBuf> {
    p.tabs().iter().map(tab_local_dir).collect()
}

/// The first file name that two paths have, if any.
fn duplicate_name(paths: &[PathBuf]) -> Option<&OsStr> {
    let mut seen = std::collections::HashSet::new();
    paths
        .iter()
        .filter_map(|p| p.file_name())
        .find(|n| !seen.insert(*n))
}

/// The number of the search that a location shows, if any.
fn search_number(location: &Location) -> Option<u64> {
    location.vfs.search().map(SearchVfs::number)
}

/// The local directory of a location. For a location in an archive, it
/// is the directory of the local archive file.
fn local_dir(location: &Location) -> PathBuf {
    if location.is_local() {
        return location.path.clone();
    }
    let anchor = location.local_anchor();
    anchor.parent().map_or(anchor.path, |p| p.path)
}

/// The text of an exit code. A signal gives `None`.
fn exit_text(code: Option<i32>) -> String {
    code.map_or_else(
        || "stopped by a signal".to_string(),
        |n| format!("exit code {n}"),
    )
}

fn expand_home(text: &str) -> PathBuf {
    let home = std::env::var_os("HOME");
    match (text.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            PathBuf::from(home).join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(text),
    }
}

/// Remove `.` and `..` from a path without access to the file system.
fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The pattern for a new association: `*.ext` of a file name. A name
/// without an extension is the pattern.
fn suggest_pattern(name: &str) -> String {
    match Path::new(name).extension() {
        Some(ext) if Path::new(name).file_stem().is_some_and(|s| !s.is_empty()) => {
            format!("*.{}", ext.to_string_lossy())
        }
        _ => name.to_string(),
    }
}

/// The newest list of associations that a write must save.
type PendingPairs = Arc<std::sync::Mutex<Option<Vec<(String, String)>>>>;

/// The extensions of images. F3 shows them in the viewer window.
const IMAGE_EXTENSIONS: [&str; 10] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "tif", "tiff", "svg",
];

/// Return true when the name has the extension of an image.
fn is_image_name(name: &OsStr) -> bool {
    Path::new(name)
        .extension()
        .and_then(OsStr::to_str)
        .is_some_and(|e| IMAGE_EXTENSIONS.iter().any(|i| e.eq_ignore_ascii_case(i)))
}

/// A function that gets each new theme.
pub type ThemeListener = Box<dyn Fn(&Theme) + Send>;

/// A function that gets the size of the font in points.
pub type FontListener = Box<dyn Fn(f32) + Send>;

/// A function that starts a drag of paths to a different program. The
/// window gives it. The terminal mode has none.
pub type DragOut = Box<dyn Fn(Vec<PathBuf>) + Send>;

/// The inline rename of the cursor entry of a panel.
///
/// The dialog holds the text input and the purpose. The commit uses the
/// code of the rename dialog.
pub struct InlineRename {
    /// The panel of the entry.
    pub panel: PanelId,
    /// The location of the entry.
    pub source: Location,
    /// The rename dialog. It does not open.
    pub dialog: Dialog,
}

/// The state of the application.
pub struct App {
    /// The two panels. The left panel is first.
    pub panels: [Panel; 2],
    /// The index of the active panel.
    pub active: PanelId,
    /// True when the panels show hidden entries.
    pub show_hidden: bool,
    /// The number of entry rows that a panel can show.
    pub list_rows: usize,
    /// A message for the status bar. The next action clears it.
    pub status_message: Option<(String, Severity)>,
    /// The colors.
    pub theme: Theme,
    /// Show an icon in front of each name.
    pub icons: bool,
    /// The section `[panel]` of the config.
    pub panel_config: PanelConfig,
    /// The compiled `[[file_group]]` entries of the config.
    pub file_groups: FileGroups,
    /// The action `trash` deletes the entries permanently.
    pub f8_deletes: bool,
    /// The window found a Nerd Font. The config can change the icons.
    pub icon_font: bool,
    /// The name of the theme in [`App::theme`].
    pub theme_name: String,
    /// The themes of the theme menu.
    pub themes: Vec<CoreTheme>,
    /// The theme menu, when it is open.
    pub theme_menu: Option<ThemeMenu>,
    /// The history menu or the hotlist menu, when it is open.
    pub dir_menu: Option<DirMenu>,
    /// The directories of the hotlist.
    pub hotlist: Vec<PathBuf>,
    /// The connection menu, when it is open.
    pub connect_menu: Option<ConnectMenu>,
    /// The saved connections of the config.
    pub connections: Vec<Connection>,
    remote: RemoteState,
    /// The menu "Open with", when it is open.
    pub open_menu: Option<OpenMenu>,
    /// The association editor, when it is open.
    pub assoc_menu: Option<AssocMenu>,
    /// The lines of `[open]` in the config: a pattern and a command.
    pub open_pairs: Vec<(String, String)>,
    /// The config file. The association editor writes to it.
    pub config_path: Option<PathBuf>,
    menu_keys: Keymap,
    menu_bar_keys: Keymap,
    help_keys: Keymap,
    job_list_keys: Keymap,
    sync_keys: Keymap,
    /// The preview of a synchronization, when it is open. It covers the
    /// panels.
    pub syncview: Option<SyncPreview>,
    sync_run: Option<SyncRun>,
    sync_serial: u64,
    /// The open help screen, if any.
    pub help: Option<Help>,
    /// The open job list, if any.
    pub job_list: Option<JobList>,
    /// The open menu bar, if any.
    pub menu_bar: Option<MenuBar>,
    /// A function that the app calls after each change of the theme.
    /// Window mode uses it to change the background of the window.
    pub theme_listener: Option<ThemeListener>,
    /// A function that the app calls with the font size of the config
    /// at the start and after each reload. Window mode uses it.
    pub font_listener: Option<FontListener>,
    /// Starts a drag to a different program. See [`DragOut`].
    pub drag_out: Option<DragOut>,
    /// True when the program must leave the loop.
    pub quit: bool,
    /// True when the screen must be drawn again.
    pub dirty: bool,
    /// The job queue.
    pub jobs: JobQueue,
    /// The open dialogs. The last dialog gets the keys.
    pub dialogs: Vec<Dialog>,
    /// The selected button of the progress dialog.
    pub progress_selected: usize,
    /// True when the user sent the progress dialog to the background.
    pub progress_hidden: bool,
    /// The size of the screen in character cells.
    pub screen: Rect,
    /// True in terminal mode. External programs then get the terminal.
    pub terminal_mode: bool,
    /// The text of the command line.
    pub command: TextInput,
    /// The last text that the user copied from a text input. A paste
    /// uses it when the system clipboard is not available.
    text_clip: Option<String>,
    /// The index of the dialog input where a mouse drag selects text.
    text_drag: Option<usize>,
    command_keys: Keymap,
    /// An external program that the event loop must run.
    pub external: Option<External>,
    /// The editor and terminal settings of the config.
    pub programs: Programs,
    /// The preview panel. It replaces the inactive panel when it is on.
    pub preview: Preview,
    /// The terminal viewer. It covers the panels when it is open.
    pub viewer: Option<Viewer>,
    viewer_keys: Keymap,
    view_generation: u64,
    /// The searches that can still send results. A result tab shows each.
    searches: Vec<Arc<SearchVfs>>,
    /// The search templates.
    pub find_templates: Vec<crate::state::FindTemplate>,
    /// The stash. Each stash tab shows it.
    stash: Arc<SearchVfs>,
    /// The multi-rename dialog, when it is open. It covers the panels.
    pub multi_rename: Option<MultiRename>,
    /// The inline rename of the cursor entry, if one is active.
    pub inline_rename: Option<InlineRename>,
    inline_rename_keys: Keymap,
    inline_drag: bool,
    rename_keys: Keymap,
    compare: Option<CompareRun>,
    compare_serial: u64,
    filter_keys: Keymap,
    clicks: ClickTracker,
    mark_drag: Option<mouse::MarkDrag>,
    /// The row under the pointer. A long name in it scrolls.
    pub hover: Option<mouse::Hover>,
    /// The drag of entries with the left button.
    entry_drag: Option<mouse::EntryDrag>,
    quit_pending: bool,
    dialog_keys: Keymap,
    watch: Option<WatchHandle>,
    config_watch: Option<ConfigWatch>,
    /// The config that the program uses. A reload compares the new
    /// file with it.
    applied_config: Config,
    /// The config errors that the last dialog shows. A reload with the
    /// same errors does not show a new dialog.
    shown_config_errors: ShownErrors,
    keymap: Keymap,
    first_frame_logged: bool,
    /// The paths of the command line. [`App::start`] opens them.
    pub start_paths: Option<OpenPaths>,
    /// Listen on the instance socket. [`App::start`] makes it.
    pub listen_instance: bool,
    instance_task: Option<tokio::task::AbortHandle>,
    tx: mpsc::UnboundedSender<AppEvent>,
    /// The link to the viewer program.
    pub view_link: ViewLink,
    /// True when follow mode of the viewer is on.
    pub follow: bool,
    /// The key of the location that the viewer shows in follow mode.
    followed: Option<(String, PathBuf)>,
    viewer_colors: ViewerColors,
    /// True when the viewer window can open: a Wayland display is
    /// available and the session is not an SSH session.
    pub window_viewer: bool,
    assoc_pending: PendingPairs,
}

/// The config errors that a dialog showed last.
#[derive(Debug, Default)]
enum ShownErrors {
    /// No dialog shows config errors, or the config is valid.
    #[default]
    None,
    /// The errors of the start. They also contain the errors of the
    /// theme files. Thus a reload with a part of them shows no dialog.
    Start(Vec<String>),
    /// The errors of the last reload.
    Reload(Vec<String>),
}

impl ShownErrors {
    /// Return true when a dialog showed these errors.
    fn contains(&self, errors: &[String]) -> bool {
        match self {
            ShownErrors::None => false,
            ShownErrors::Start(shown) => errors.iter().all(|e| shown.contains(e)),
            ShownErrors::Reload(shown) => shown == errors,
        }
    }
}

impl App {
    /// Make the state and the channel for background tasks.
    ///
    /// Both panels show `start_dir`.
    pub fn new(start_dir: PathBuf) -> (Self, mpsc::UnboundedReceiver<AppEvent>) {
        Self::from_plan(&StartPlan {
            left: start_dir.clone(),
            right: start_dir,
            active: Side::Left,
            show_hidden: false,
            orders: [SortOrder::default(); 2],
            theme: None,
            tabs: Default::default(),
            tab_index: [0; 2],
            hotlist: Vec::new(),
            preview_panel: false,
            find_templates: Vec::new(),
        })
    }

    /// Make the state from a start plan. Call [`App::start`] to read the
    /// directories.
    pub fn from_plan(plan: &StartPlan) -> (Self, mpsc::UnboundedReceiver<AppEvent>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let panel = |side: usize, current: &PathBuf| {
            let list = &plan.tabs[side];
            let index = plan.tab_index[side];
            if index >= list.len() {
                return Panel::new(Location::local(current.clone()));
            }
            let mut p = Panel::new(Location::local(list[0].clone()));
            for path in &list[1..] {
                p.open_tab(Tab::new(Location::local(path.clone())));
            }
            p.select_tab(index);
            *p.tab_mut() = Tab::new(Location::local(current.clone()));
            p
        };
        let mut panels = [panel(0, &plan.left), panel(1, &plan.right)];
        for (p, order) in panels.iter_mut().zip(plan.orders) {
            for t in p.tabs_mut() {
                t.set_order(order);
            }
        }
        let app = Self {
            panels,
            active: match plan.active {
                Side::Left => 0,
                Side::Right => 1,
            },
            show_hidden: plan.show_hidden,
            list_rows: ui::list_rows(24),
            status_message: None,
            theme: Theme::phosphor(),
            icons: false,
            panel_config: PanelConfig::default(),
            file_groups: FileGroups::default(),
            f8_deletes: false,
            icon_font: false,
            theme_name: tuifile_core::theme::DEFAULT_THEME.to_string(),
            themes: Settings::default().themes,
            theme_listener: None,
            font_listener: None,
            drag_out: None,
            theme_menu: None,
            dir_menu: None,
            hotlist: plan.hotlist.clone(),
            find_templates: plan.find_templates.clone(),
            stash: Arc::new(SearchVfs::new_stash(expand_home("~"))),
            connect_menu: None,
            connections: Vec::new(),
            remote: RemoteState::default(),
            open_menu: None,
            assoc_menu: None,
            open_pairs: Vec::new(),
            config_path: None,
            menu_keys: Keymap::menu(),
            menu_bar_keys: Keymap::menu_bar(),
            help_keys: Keymap::help(),
            job_list_keys: Keymap::job_list(),
            sync_keys: Keymap::sync_view(),
            syncview: None,
            sync_run: None,
            sync_serial: 0,
            help: None,
            job_list: None,
            menu_bar: None,
            quit: false,
            dirty: true,
            jobs: JobQueue::default(),
            dialogs: Vec::new(),
            progress_selected: 0,
            progress_hidden: false,
            screen: Rect::new(0, 0, 80, 24),
            clicks: ClickTracker::default(),
            mark_drag: None,
            hover: None,
            entry_drag: None,
            terminal_mode: false,
            command: TextInput::default(),
            text_clip: None,
            text_drag: None,
            command_keys: Keymap::command_line(),
            external: None,
            programs: Programs::default(),
            preview: Preview::new(plan.preview_panel),
            viewer: None,
            viewer_keys: Keymap::viewer(),
            view_generation: 0,
            searches: Vec::new(),
            multi_rename: None,
            inline_rename: None,
            rename_keys: Keymap::multi_rename(),
            inline_rename_keys: Keymap::inline_rename(),
            inline_drag: false,
            compare: None,
            compare_serial: 0,
            filter_keys: Keymap::quick_filter(),
            quit_pending: false,
            dialog_keys: Keymap::dialog(),
            watch: None,
            config_watch: None,
            applied_config: Config::default(),
            shown_config_errors: ShownErrors::default(),
            keymap: Keymap::double_commander(),
            first_frame_logged: false,
            start_paths: None,
            listen_instance: false,
            instance_task: None,
            tx,
            view_link: ViewLink::default(),
            follow: false,
            followed: None,
            viewer_colors: ViewerColors::from_theme(&CoreTheme::phosphor()),
            assoc_pending: Arc::default(),
            window_viewer: crate::window::is_available() && !crate::window::is_ssh(),
        };
        (app, rx)
    }

    /// Collect the data for the state file.
    pub fn snapshot(&self) -> SavedState {
        let [l, r] = &self.panels;
        SavedState {
            left: Some(tab_local_dir(l.tab())),
            right: Some(tab_local_dir(r.tab())),
            active: if self.active == 0 {
                Side::Left
            } else {
                Side::Right
            },
            show_hidden: self.show_hidden,
            left_sort: l.tab().order().into(),
            right_sort: r.tab().order().into(),
            theme: Some(self.theme_name.clone()),
            left_tabs: tab_paths(l),
            left_tab: l.active_index(),
            right_tabs: tab_paths(r),
            right_tab: r.active_index(),
            hotlist: self.hotlist.clone(),
            preview_panel: self.preview.on,
            find_templates: self.find_templates.clone(),
        }
    }

    /// The settings that the drawing of the panels uses.
    pub fn panel_view(&self) -> ui::PanelView<'_> {
        ui::PanelView {
            config: &self.panel_config,
            groups: &self.file_groups,
            file_colors: self.file_colors(),
            icons: self.icons,
        }
    }

    /// True when the panels show the column `git`.
    fn git_wanted(&self) -> bool {
        self.panel_config.style == PanelStyle::Lsd
            && self.panel_config.columns.contains(&Column::Git)
    }

    /// Read the Git status of the directory of the tab with the read
    /// number `generation` in a background task. Do nothing when the
    /// panels do not show the column `git` or when the tab is not local.
    fn start_git_status(&mut self, generation: u64) {
        if !self.git_wanted() || tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let Some(tab) = self.tab_by_generation(generation) else {
            return;
        };
        if !tab.git_eligible() {
            return;
        }
        let dir = tab.location().path.clone();
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let status = tuifile_core::git::dir_status(&dir);
            let _ = tx.send(AppEvent::GitStatus {
                generation,
                dir,
                status,
            });
        });
    }

    /// Start the Git status job for each tab, or drop the status when
    /// the panels do not show the column `git`.
    fn restart_git_status(&mut self) {
        let generations: Vec<u64> = self
            .panels
            .iter()
            .flat_map(|p| p.tabs().iter().map(Tab::generation))
            .collect();
        if !self.git_wanted() {
            for p in &mut self.panels {
                for t in p.tabs_mut() {
                    t.clear_git();
                }
            }
            return;
        }
        for g in generations {
            self.start_git_status(g);
        }
    }

    /// Read the user and group names in a background task. The lsd
    /// style needs them for the columns `user` and `group`.
    fn refresh_owners(&self) {
        let cfg = &self.panel_config;
        let needed = cfg.style == PanelStyle::Lsd
            && cfg
                .columns
                .iter()
                .any(|c| matches!(c, Column::User | Column::Group));
        if needed && tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::spawn_blocking(tuifile_core::owner::refresh);
        }
    }

    /// True when the names use the file groups and the icon groups.
    fn file_colors(&self) -> bool {
        self.panel_config
            .file_colors
            .unwrap_or(self.panel_config.style == PanelStyle::Lsd)
    }

    /// Use the settings of the config. Show the errors of the config
    /// files in a dialog. `saved_theme` is the theme of the state file.
    pub fn configure(&mut self, mut settings: Settings, saved_theme: Option<&str>) {
        let theme = settings.start_theme(saved_theme);
        self.set_theme(&theme);
        let (programs, errors) = Programs::new(&settings.config);
        self.programs = programs;
        self.open_pairs = settings.config.open.clone();
        self.connections = settings.config.connections.clone();
        self.icons = settings.config.icons.unwrap_or(self.icon_font);
        self.panel_config = settings.config.panel.clone();
        match FileGroups::new(&settings.config.file_groups) {
            Ok(g) => self.file_groups = g,
            Err(e) => {
                self.file_groups = FileGroups::default();
                settings.errors.push(e);
            }
        }
        self.refresh_owners();
        self.f8_deletes = settings.config.trash == Some(false);
        tuifile_core::size::set_base(settings.config.size_base);
        self.jobs
            .set_device_limit(settings.config.jobs_per_device());
        self.config_path = tuifile_core::config::config_dir().map(|d| d.join("config.toml"));
        settings.errors.extend(errors);
        let (icons, errors) = icon::user_icons(&settings.config.file_icons);
        icon::set_user_icons(icons);
        settings.errors.extend(errors);
        let mut keymap = Keymap::double_commander();
        settings.errors.extend(keymap.apply(&settings.config.keys));
        self.keymap = keymap;
        self.shown_config_errors = ShownErrors::Start(settings.errors.clone());
        if !settings.errors.is_empty() {
            for e in &settings.errors {
                tracing::warn!("config: {e}");
            }
            let mut lines = vec!["The program uses the defaults for these errors:".to_string()];
            lines.extend(settings.errors.iter().cloned());
            self.open_dialog(Dialog::confirm(
                "Config errors",
                lines,
                &OK_BUTTON,
                Tone::Warn,
                Purpose::Notice,
            ));
        }
        self.themes = std::mem::take(&mut settings.themes);
        if let Some(f) = &self.font_listener {
            f(settings.config.font_size());
        }
        self.applied_config = settings.config;
    }

    /// Read the config file again in a background task.
    fn read_config(&mut self) {
        let Some(path) = self.config_path.clone() else {
            return;
        };
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let result = Config::read(&path);
            let _ = tx.send(AppEvent::ConfigLoaded { result });
        });
    }

    /// Use a new config file. When the file has an error, keep the
    /// current config and show the errors in a dialog. A missing file
    /// has no effect.
    pub fn reload_config(&mut self, result: Result<Option<Config>, String>) {
        let config = match result {
            Ok(Some(c)) => c,
            Ok(None) => {
                self.shown_config_errors = ShownErrors::default();
                return;
            }
            Err(e) => return self.reload_failed(vec![e]),
        };
        if config == self.applied_config {
            self.shown_config_errors = ShownErrors::default();
            return;
        }
        let (programs, mut errors) = Programs::new(&config);
        let mut keymap = Keymap::double_commander();
        errors.extend(keymap.apply(&config.keys));
        let (file_icons, icon_errors) = icon::user_icons(&config.file_icons);
        errors.extend(icon_errors);
        let file_groups = match FileGroups::new(&config.file_groups) {
            Ok(g) => g,
            Err(e) => {
                errors.push(e);
                FileGroups::default()
            }
        };
        let theme = match &config.theme {
            Some(name) if config.theme != self.applied_config.theme => {
                match self.themes.iter().find(|t| t.name == *name) {
                    Some(t) => Some(t.clone()),
                    None => {
                        errors.push(format!("config.toml: the theme \"{name}\" does not exist"));
                        None
                    }
                }
            }
            _ => None,
        };
        if !errors.is_empty() {
            return self.reload_failed(errors);
        }
        if let Some(t) = theme {
            self.set_theme(&t);
        }
        self.programs = programs;
        self.keymap = keymap;
        if config.open != self.open_pairs {
            self.open_pairs = config.open.clone();
            self.open_menu = None;
            self.assoc_menu = None;
        }
        if config.connections != self.connections {
            self.connections = config.connections.clone();
            self.connect_menu = None;
        }
        self.icons = config.icons.unwrap_or(self.icon_font);
        self.panel_config = config.panel.clone();
        self.file_groups = file_groups;
        self.refresh_owners();
        self.restart_git_status();
        self.f8_deletes = config.trash == Some(false);
        tuifile_core::size::set_base(config.size_base);
        self.jobs.set_device_limit(config.jobs_per_device());
        icon::set_user_icons(file_icons);
        if config.font_size != self.applied_config.font_size
            && let Some(f) = &self.font_listener
        {
            f(config.font_size());
        }
        self.applied_config = config;
        self.shown_config_errors = ShownErrors::default();
        self.status_message = Some(("Reloaded the config file".into(), Severity::Info));
        self.dirty = true;
    }

    /// Show the errors of a new config file. The current config stays.
    fn reload_failed(&mut self, errors: Vec<String>) {
        for e in &errors {
            tracing::warn!("config reload: {e}");
        }
        if self.shown_config_errors.contains(&errors) {
            let text = "The config file still has errors";
            self.status_message = Some((text.into(), Severity::Warn));
            return;
        }
        self.shown_config_errors = ShownErrors::Reload(errors.clone());
        let mut lines =
            vec!["The program did not reload the config file. Correct these errors:".to_string()];
        lines.extend(errors);
        self.open_dialog(Dialog::confirm(
            "Config errors",
            lines,
            &OK_BUTTON,
            Tone::Warn,
            Purpose::Notice,
        ));
    }

    /// Use a theme.
    pub fn set_theme(&mut self, theme: &CoreTheme) {
        self.theme = Theme::from(theme);
        self.theme_name.clone_from(&theme.name);
        self.viewer_colors = ViewerColors::from_theme(theme);
        self.view_link
            .send_if_running(Message::Colors(self.viewer_colors.clone()));
        if let Some(f) = &self.theme_listener {
            f(&self.theme);
        }
        self.dirty = true;
    }

    /// Start the first read of both panels. Call it inside the runtime.
    pub fn start(&mut self) {
        self.watch = WatchHandle::start(self.tx.clone());
        if let Some(path) = &self.config_path {
            self.config_watch = ConfigWatch::start(path, self.tx.clone());
        }
        tokio::task::spawn_blocking(clean_temp);
        for id in 0..2 {
            let generation = self.panels[id].tab_mut().begin_load(false);
            self.spawn_read(id, generation);
        }
        if let Some(open) = self.start_paths.take() {
            self.open_paths(open);
        }
        if self.listen_instance {
            self.start_instance_socket();
        }
    }

    fn start_instance_socket(&mut self) {
        let tx = self.tx.clone();
        // `Server::bind` can wait some seconds for an answer of a
        // different tuifile. Thus it does not run in the UI thread.
        let task = tokio::spawn(async move {
            let path = instance::socket_path();
            let p = path.clone();
            let bound = tokio::task::spawn_blocking(move || instance::Server::bind(&p)).await;
            let server = match bound {
                Ok(Ok(Some(s))) => s,
                Ok(Ok(None)) => {
                    tracing::info!("a different tuifile has the instance socket");
                    return;
                }
                Ok(Err(e)) => {
                    tracing::warn!("cannot make the instance socket {}: {e}", path.display());
                    return;
                }
                Err(e) => {
                    tracing::error!("the instance socket task failed: {e}");
                    return;
                }
            };
            loop {
                let req = match server.next().await {
                    Ok(r) => r,
                    Err(e) => {
                        tracing::warn!("bad request on the instance socket: {e}");
                        continue;
                    }
                };
                let resolved = tokio::task::spawn_blocking(move || OpenPaths::resolve(req)).await;
                match resolved {
                    Ok(open) => {
                        if tx.send(AppEvent::Open(open)).is_err() {
                            break;
                        }
                    }
                    Err(e) => tracing::error!("the path check failed: {e}"),
                }
            }
        });
        self.instance_task = Some(task.abort_handle());
    }

    /// Open the paths of a request in the panels.
    fn open_paths(&mut self, open: OpenPaths) {
        let current = if self.active == 0 {
            PanelSide::Left
        } else {
            PanelSide::Right
        };
        let (active, placements) = match open.request.place(current) {
            Ok(p) => p,
            Err(e) => {
                self.status_message = Some((e, Severity::Error));
                return;
            }
        };
        let mut errors = Vec::new();
        for pl in placements {
            let target = open
                .targets
                .iter()
                .find(|(p, _)| *p == pl.path)
                .map(|(_, t)| t);
            let target = match target {
                Some(Ok(t)) => t.clone(),
                Some(Err(e)) => {
                    errors.push(format!("{}: {e}", pl.path.display()));
                    continue;
                }
                None => continue,
            };
            let id = match pl.side {
                PanelSide::Left => 0,
                PanelSide::Right => 1,
            };
            let location = Location::local(target.dir);
            if pl.new_tab {
                let mut new = Tab::new(location.clone());
                new.set_order(self.panels[id].tab().order());
                self.panels[id].open_tab(new);
                let generation = self.panels[id].tab_mut().reload(target.select);
                self.spawn_read(id, generation);
            } else {
                self.navigate_panel(id, Some((location, target.select)));
            }
        }
        self.active = match active {
            PanelSide::Left => 0,
            PanelSide::Right => 1,
        };
        if let Some(first) = errors.first() {
            let text = if errors.len() == 1 {
                format!("Cannot open {first}")
            } else {
                format!("Cannot open {} paths. The first is {first}", errors.len())
            };
            self.status_message = Some((text, Severity::Error));
        }
        self.dirty = true;
    }

    /// Set the size of the lists from the height of the terminal.
    pub fn set_terminal_height(&mut self, height: u16) {
        self.list_rows = ui::list_rows(height);
        self.fix_scroll();
        self.dirty = true;
    }

    /// Set the size of the screen in character cells.
    pub fn set_screen_size(&mut self, cols: u16, rows: u16) {
        self.screen = Rect::new(0, 0, cols, rows);
        self.set_terminal_height(rows);
        let page = ui::help_rows(self.screen);
        if let Some(h) = &mut self.help {
            h.set_page(page);
        }
    }

    /// Start a read of the directory of a panel in a background task.
    ///
    /// The task sends its data as [`AppEvent`] messages. The tab stops
    /// the task of the previous read.
    fn spawn_read(&mut self, id: PanelId, generation: u64) {
        let location = self.panels[id].tab().load_location().clone();
        let tx = self.tx.clone();
        // A result tab copies its list of results now. Results that arrive
        // later go to the tab as batches. Thus no result shows twice.
        let snapshot = location
            .vfs
            .search()
            .filter(|s| s.start() == location.path)
            .map(|s| s.read_snapshot(DEFAULT_BATCH));
        let handle = tokio::spawn(async move {
            let mut rx =
                snapshot.unwrap_or_else(|| location.vfs.read_dir(&location.path, DEFAULT_BATCH));
            while let Some(result) = rx.recv().await {
                let event = match result {
                    Ok(batch) => AppEvent::DirBatch { generation, batch },
                    Err(e) => {
                        let _ = tx.send(AppEvent::DirError {
                            generation,
                            message: read_error_text(&location.path, &e),
                        });
                        return;
                    }
                };
                if tx.send(event).is_err() {
                    return;
                }
            }
            let _ = tx.send(AppEvent::DirDone { generation });
        });
        self.panels[id].tab_mut().set_abort(handle.abort_handle());
    }

    fn navigate(&mut self, target: Option<(Location, Option<OsString>)>) {
        self.navigate_panel(self.active, target);
    }

    fn navigate_panel(&mut self, id: PanelId, target: Option<(Location, Option<OsString>)>) {
        if let Some((location, select)) = target {
            let generation = self.panels[id].tab_mut().begin_navigate(location, select);
            self.spawn_read(id, generation);
        }
    }

    /// Start the background sorts that the tabs request.
    ///
    /// The job sends [`AppEvent::SortDone`] after it drops its data.
    fn dispatch_sorts(&mut self) {
        for p in &mut self.panels {
            for job in p.tabs_mut().iter_mut().filter_map(Tab::take_sort_job) {
                let tx = self.tx.clone();
                tokio::task::spawn_blocking(move || {
                    let (generation, sort_seq) = (job.generation, job.sort_seq);
                    let view = job.run();
                    let _ = tx.send(AppEvent::SortDone {
                        generation,
                        sort_seq,
                        view,
                    });
                });
            }
        }
    }

    fn fix_scroll(&mut self) {
        let rows = self.list_rows;
        for p in &mut self.panels {
            p.tab_mut().fix_scroll(rows);
        }
    }

    /// Change the state for an action.
    pub fn handle_action(&mut self, action: Action) {
        self.status_message = None;
        let show_hidden = self.show_hidden;
        let page = self.list_rows.saturating_sub(1).max(1) as isize;
        let id = self.active;
        match action {
            Action::Quit => self.request_quit(),
            Action::CursorUp => self.panels[id].tab_mut().move_cursor(-1),
            Action::CursorDown => self.panels[id].tab_mut().move_cursor(1),
            Action::PageUp => self.panels[id].tab_mut().move_cursor(-page),
            Action::PageDown => self.panels[id].tab_mut().move_cursor(page),
            Action::CursorHome => self.panels[id].tab_mut().cursor_home(),
            Action::CursorEnd => self.panels[id].tab_mut().cursor_end(),
            Action::Open => self.open_cursor(),
            Action::Find => self.open_find(),
            Action::StopSearch => self.stop_active_search(),
            Action::MenuBar => {
                if let Some(run) = &self.sync_run
                    && run.content.is_none()
                {
                    run.ctl.stop();
                    self.status_message = Some(("Sync: stopping…".into(), Severity::Warn));
                } else if self.active_search_running() {
                    self.stop_active_search();
                } else {
                    self.menu_bar = Some(MenuBar::new());
                }
            }
            Action::MenuBarNav(a) => self.handle_menu_bar_action(a),
            Action::About => self.open_about(),
            Action::ShowHelp => self.open_help(),
            Action::Help(a) => self.handle_help_action(a),
            Action::MultiRename => self.open_multi_rename(),
            Action::Compare => self.open_compare(),
            Action::Synchronize => self.open_sync(),
            Action::SyncView(a) => self.handle_sync_view_action(a),
            Action::PreviewPanel => {
                self.preview.toggle();
                self.sync_preview(Duration::ZERO);
            }
            Action::PreviewScroll(delta) => self.preview.scroll(delta),
            Action::AddToStash => self.add_to_stash(),
            Action::ShowStash => self.show_stash(),
            Action::RemoveFromStash => self.remove_from_stash(),
            Action::MultiRenameDialog(a) => self.handle_multi_rename_action(a),
            Action::QuickFilter => self.panels[id].tab_mut().open_filter(),
            Action::Filter(a) => self.handle_filter_action(a, page),
            Action::Parent => {
                let target = self.panels[id].tab().parent_target();
                self.navigate(target);
            }
            Action::SwitchPanel => self.active = 1 - self.active,
            Action::ToggleHidden => {
                self.show_hidden = !show_hidden;
                for t in self.panels.iter_mut().flat_map(Panel::tabs_mut) {
                    t.resort(self.show_hidden);
                }
            }
            Action::SortByName => self.panels[id]
                .tab_mut()
                .sort_by(SortKey::Name, show_hidden),
            Action::SortByExtension => self.panels[id]
                .tab_mut()
                .sort_by(SortKey::Extension, show_hidden),
            Action::SortBySize => self.panels[id]
                .tab_mut()
                .sort_by(SortKey::Size, show_hidden),
            Action::SortByTime => self.panels[id]
                .tab_mut()
                .sort_by(SortKey::Time, show_hidden),
            Action::Refresh => {
                let name = self.panels[id]
                    .tab()
                    .cursor_entry()
                    .map(|e| e.name().to_os_string());
                let generation = self.panels[id].tab_mut().reload(name);
                self.spawn_read(id, generation);
            }
            Action::ToggleMark => self.panels[id].tab_mut().toggle_mark_cursor(),
            Action::ToggleMarkSize => {
                self.calc_cursor_dir_size(id);
                self.panels[id].tab_mut().toggle_mark_cursor();
            }
            Action::InvertMarks => self.panels[id].tab_mut().invert_marks(),
            Action::MarkAll => self.panels[id].tab_mut().mark_all(true),
            Action::MarkPattern | Action::UnmarkPattern => {
                let on = action == Action::MarkPattern;
                self.open_dialog(Dialog::input(
                    if on { "Mark" } else { "Unmark" },
                    "Pattern, for example *.txt;*.md:",
                    "*",
                    Purpose::MarkPattern { on },
                ));
            }
            Action::Copy => self.open_transfer(Mode::Copy),
            Action::Pack => self.open_pack(),
            Action::Split => self.open_split(),
            Action::Combine => self.open_combine(),
            Action::SecureDelete => self.open_secure_delete(),
            Action::Follow => self.toggle_follow(),
            Action::ViewFocused => self.view_focused(),
            Action::ClipCopy => self.clip_copy(false),
            Action::ClipCut => self.clip_copy(true),
            Action::ClipPaste => self.clip_paste(),
            Action::CopyPaths => self.copy_paths(),
            Action::Move => self.open_transfer(Mode::Move),
            Action::Rename => self.open_rename(),
            Action::RenameDialog => self.open_rename_dialog(),
            Action::InlineRename(a) => self.handle_inline_rename_action(a),
            Action::MakeDir => self.open_make_dir(),
            Action::Trash => self.open_remove(self.f8_deletes),
            Action::Delete => self.open_remove(true),
            Action::ShowJobs => self.job_list = Some(JobList::default()),
            Action::JobList(a) => self.handle_job_list_action(a),
            Action::ActivatePanel(panel) => self.active = panel,
            Action::ClickRow { panel, row } => {
                self.active = panel;
                self.panels[panel].tab_mut().set_cursor(row);
            }
            Action::OpenRow { panel, row } => {
                self.active = panel;
                self.panels[panel].tab_mut().set_cursor(row);
                self.open_cursor();
            }
            Action::MarkRow { panel, row } => {
                self.active = panel;
                self.panels[panel].tab_mut().toggle_mark_at(row);
            }
            Action::MarkRows {
                panel,
                from,
                to,
                on,
            } => {
                self.active = panel;
                self.panels[panel].tab_mut().set_marks_between(from, to, on);
            }
            Action::Scroll { panel, delta } => {
                let rows = self.list_rows;
                self.panels[panel].tab_mut().scroll_by(delta, rows);
            }
            Action::SortColumn { panel, key } => {
                self.active = panel;
                self.panels[panel].tab_mut().sort_by(key, show_hidden);
            }
            Action::View => self.open_viewer(),
            Action::Edit => self.open_editor(),
            Action::EditConfig => self.edit_config(),
            Action::CommandLine(a) => self.handle_command_line(a),
            Action::Viewer(a) => self.handle_viewer_action(a),
            Action::FunctionKey(n) => {
                let key = KeyEvent::new(crossterm::event::KeyCode::F(n), KeyModifiers::NONE);
                let keymap = if self.viewer.is_some() {
                    &self.viewer_keys
                } else if self.multi_rename.is_some() {
                    &self.rename_keys
                } else {
                    &self.keymap
                };
                match keymap.action(&key) {
                    Some(Action::FunctionKey(_)) | None => {}
                    Some(a) => return self.handle_action(a),
                }
            }
            Action::ThemeMenu => {
                let current = self
                    .themes
                    .iter()
                    .position(|t| t.name == self.theme_name)
                    .unwrap_or(0);
                self.theme_menu = Some(ThemeMenu::new(current, self.themes.len()));
            }
            Action::Menu(a) => self.handle_menu_action(a),
            Action::NewTab => {
                let tab = self.panels[id].tab();
                let mut new = Tab::new(tab.location().clone());
                new.set_order(tab.order());
                let name = tab.cursor_entry().map(|e| e.name().to_os_string());
                self.panels[id].open_tab(new);
                let generation = self.panels[id].tab_mut().reload(name);
                self.spawn_read(id, generation);
            }
            Action::CloseTab => {
                if self.panels[id].close_tab() {
                    self.refresh_tab(id);
                } else {
                    self.status_message =
                        Some(("The panel has only one tab".into(), Severity::Info));
                }
            }
            Action::NextTab | Action::PrevTab => {
                let delta = if action == Action::NextTab { 1 } else { -1 };
                if self.panels[id].cycle_tab(delta) {
                    self.refresh_tab(id);
                }
            }
            Action::SwapPanels => self.panels.swap(0, 1),
            Action::OpenInOther => {
                let tab = self.panels[id].tab();
                let location = match tab.row(tab.cursor()) {
                    Some(Row::Entry(e)) if e.is_dir_like() => tab.location().join(e.name()),
                    _ => tab.location().clone(),
                };
                self.navigate_panel(1 - id, Some((location, None)));
            }
            Action::Back | Action::Forward => {
                let pos = self.panels[id].tab().history_pos();
                let target = if action == Action::Back {
                    pos.checked_sub(1)
                } else {
                    Some(pos + 1)
                };
                self.go_history(target);
            }
            Action::HistoryMenu => {
                let tab = self.panels[id].tab();
                let n = tab.history().len();
                // The newest directory is first.
                let indices: Vec<usize> = (0..n).rev().collect();
                let items = indices
                    .iter()
                    .map(|&i| PathBuf::from(tab.history()[i].display()))
                    .collect();
                let selected = n - 1 - tab.history_pos();
                self.dir_menu = Some(DirMenu::new(DirMenuKind::History, items, indices, selected));
            }
            Action::Connect => self.open_connect_menu(),
            Action::Disconnect => self.disconnect(),
            Action::Hotlist => {
                let current = &tab_local_dir(self.panels[id].tab());
                let selected = self.hotlist.iter().position(|p| p == current).unwrap_or(0);
                self.dir_menu = Some(DirMenu::new(
                    DirMenuKind::Hotlist,
                    self.hotlist.clone(),
                    Vec::new(),
                    selected,
                ));
            }
            Action::OpenWith => self.open_with_menu(),
            Action::Dialog(_) => {}
        }
        if self.active != id {
            self.panels[id].tab_mut().keep_filter();
        }
        self.check_inline_rename();
        self.update_watch();
        self.dispatch_sorts();
        self.fix_scroll();
        self.dirty = true;
    }

    fn handle_filter_action(&mut self, action: FilterAction, page: isize) {
        let tab = self.panels[self.active].tab_mut();
        match action {
            FilterAction::Up => tab.move_cursor(-1),
            FilterAction::Down => tab.move_cursor(1),
            FilterAction::PageUp => tab.move_cursor(-page),
            FilterAction::PageDown => tab.move_cursor(page),
            FilterAction::Home => tab.cursor_home(),
            FilterAction::End => tab.cursor_end(),
            FilterAction::Char(c) => tab.push_filter(c),
            FilterAction::Backspace => tab.pop_filter(),
            FilterAction::Keep => tab.keep_filter(),
            FilterAction::Clear => tab.clear_filter(),
        }
    }

    fn handle_command_line(&mut self, action: DialogAction) {
        let c = &mut self.command;
        match action {
            DialogAction::Confirm => {
                let text = std::mem::take(c).text().trim().to_string();
                // A terminal can type the URIs of dropped files. A shell
                // cannot run a URI. Thus the text is a drop.
                match tuifile_core::clipfiles::parse_typed_uris(&text) {
                    Some(paths) => self.handle_drop(DropTarget::ActivePanel, paths, Mode::Copy),
                    None => self.run_command(&text),
                }
            }
            DialogAction::Cancel => *c = TextInput::default(),
            DialogAction::Left => c.move_cursor(-1),
            DialogAction::Right => c.move_cursor(1),
            DialogAction::Home => c.home_end(false),
            DialogAction::End => c.home_end(true),
            DialogAction::Backspace => c.backspace(),
            DialogAction::Delete => c.delete(),
            DialogAction::Char(ch) => c.insert(ch),
            DialogAction::Edit(e) => {
                c.select(e);
                self.clip_edit(e);
            }
            DialogAction::NextButton | DialogAction::PrevButton | DialogAction::Push(_) => {}
        }
    }

    /// The text input that gets the keys, and true when its text is
    /// secret. Without a text input, the result is `None`.
    fn focused_text_input(&mut self) -> Option<(&mut TextInput, bool)> {
        if !self.dialogs.is_empty() {
            let d = self.dialogs.last_mut()?;
            let secret = d.focused_input_secret();
            return d.focused_input_mut().map(|i| (i, secret));
        }
        if self.progress_visible() {
            return None;
        }
        if let Some(m) = &mut self.multi_rename {
            return m.focused_input_mut().map(|i| (i, false));
        }
        if let Some(ir) = &mut self.inline_rename {
            return ir.dialog.input.as_mut().map(|i| (i, false));
        }
        let overlay = self.help.is_some()
            || self.job_list.is_some()
            || self.syncview.is_some()
            || self.menu_bar.is_some()
            || self.theme_menu.is_some()
            || self.dir_menu.is_some()
            || self.connect_menu.is_some()
            || self.open_menu.is_some()
            || self.assoc_menu.is_some()
            || self.viewer.is_some()
            || self.panels[self.active].tab().filter_open();
        (!overlay).then_some((&mut self.command, false))
    }

    /// Calculate the new names of the multi-rename dialog after a change
    /// of a field.
    fn text_input_changed(&mut self) {
        if self.dialogs.is_empty()
            && let Some(m) = &mut self.multi_rename
        {
            m.recompute();
        }
        self.dirty = true;
    }

    /// Do the clipboard part of an edit action in the focused text input.
    /// Copy and cut use the selection, or all the text without a
    /// selection. A paste reads the clipboard in a blocking task.
    fn clip_edit(&mut self, e: EditAction) {
        match e {
            EditAction::Copy | EditAction::Cut => {
                let Some((input, secret)) = self.focused_text_input() else {
                    return;
                };
                if secret {
                    self.status_message =
                        Some(("You cannot copy a secret text".into(), Severity::Error));
                    return;
                }
                if input.selection().is_none() {
                    input.select_all();
                }
                let text = input.selected_text().unwrap_or_default().to_string();
                if e == EditAction::Cut {
                    input.delete_selection();
                    self.text_input_changed();
                }
                if text.is_empty() {
                    return;
                }
                self.text_clip = Some(text.clone());
                let message = if e == EditAction::Cut {
                    "Cut the text to the clipboard"
                } else {
                    "Copied the text to the clipboard"
                };
                // The tests must not change the clipboard of the user.
                if cfg!(not(test)) {
                    self.clipboard_task(move || {
                        clipboard::copy_text(text).map(|()| message.into())
                    });
                }
            }
            EditAction::Paste => {
                let tx = self.tx.clone();
                tokio::task::spawn_blocking(move || {
                    let result = clipboard::paste_text();
                    let _ = tx.send(AppEvent::PastedText { result });
                });
            }
            EditAction::SelectLeft
            | EditAction::SelectRight
            | EditAction::SelectHome
            | EditAction::SelectEnd
            | EditAction::SelectAll
            | EditAction::WordLeft
            | EditAction::WordRight
            | EditAction::SelectWordLeft
            | EditAction::SelectWordRight
            | EditAction::DeleteWordLeft
            | EditAction::DeleteWordRight => {}
        }
    }

    /// Put the text of the clipboard in the focused text input. When the
    /// system clipboard is not available, the last copied text is used.
    fn pasted_text(&mut self, result: Result<Option<String>, String>) {
        let text = match result {
            Ok(Some(t)) => t,
            Ok(None) => match self.text_clip.clone() {
                Some(t) => t,
                None => return,
            },
            Err(e) => match self.text_clip.clone() {
                Some(t) => t,
                None => {
                    self.status_message = Some((e, Severity::Error));
                    return;
                }
            },
        };
        self.insert_text(&text);
    }

    /// Put a text at the cursor of the focused text input.
    fn insert_text(&mut self, text: &str) {
        if let Some((input, _)) = self.focused_text_input() {
            input.insert_str(text);
            self.text_input_changed();
        }
    }

    /// Use a text that the terminal pasted. A dialog or a command line
    /// with text gets the text. Otherwise, paths of files are a drop and
    /// other text goes to the command line.
    fn terminal_paste(&mut self, text: &str) {
        let editing = !self.dialogs.is_empty()
            || self.multi_rename.is_some()
            || self.inline_rename.is_some()
            || !self.command.text().is_empty();
        if !editing && let Some(paths) = tuifile_core::clipfiles::parse_dropped_text(text) {
            self.handle_drop(DropTarget::ActivePanel, paths, Mode::Copy);
            return;
        }
        self.insert_text(text);
    }

    /// Run a command of the command line in the directory of the active panel.
    ///
    /// The command `cd` changes the directory of the active panel.
    fn run_command(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let location = self.panels[self.active].tab().location().clone();
        let location = &location;
        let dir = tab_local_dir(self.panels[self.active].tab());
        let cd = text
            .strip_prefix("cd")
            .filter(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace));
        if let Some(rest) = cd {
            let rest = rest.trim();
            let target = if rest.is_empty() { "~" } else { rest };
            let location = if location.is_remote() {
                let home = remote_key(location)
                    .and_then(|k| self.remote.pool.get(&k))
                    .map(|s| s.home.clone());
                let path = match (target.strip_prefix('~'), home) {
                    (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
                        home.join(rest.trim_start_matches('/'))
                    }
                    _ => location.path.join(target),
                };
                Location::new(location.vfs.clone(), normalize(&path))
            } else if location.is_local() {
                let path = normalize(&dir.join(expand_home(target)));
                Location::new(location.vfs.clone(), path)
            } else if target.starts_with('/') || target.starts_with('~') {
                Location::local(normalize(&dir.join(expand_home(target))))
            } else {
                let path = normalize(&location.path.join(target));
                Location::new(location.vfs.clone(), path)
            };
            self.navigate(Some((location, None)));
            return;
        }
        if location.is_remote() {
            let text = "Commands run only in local directories";
            self.status_message = Some((text.into(), Severity::Error));
            return;
        }
        self.external = Some(External::Shell {
            command: text.to_string(),
            dir,
        });
    }

    /// Open the cursor entry of the active panel. A directory opens in
    /// the panel. A file opens with the program of the file associations.
    fn open_cursor(&mut self) {
        let tab = self.panels[self.active].tab();
        if let Some(target) = tab.open_target() {
            self.navigate(Some(target));
            return;
        }
        let Some(e) = tab.cursor_entry() else {
            return;
        };
        let location = tab.location().join(e.name());
        if archive::format_from_name(e.name()).is_some() {
            let vfs: Arc<dyn Vfs> = Arc::new(ArchiveVfs::new(location));
            self.navigate(Some((Location::new(vfs, "/"), None)));
        } else if location.is_local() {
            self.external = Some(External::Open {
                path: location.path,
            });
        } else {
            self.extract_and_open(location, e.mode(), None);
        }
    }

    /// Calculate the size of the cursor directory in a background task
    /// when the mark goes on. Only local directories have a size.
    fn calc_cursor_dir_size(&mut self, panel: PanelId) {
        let tab = self.panels[panel].tab();
        if !tab.location().is_local() || tab.is_marked(tab.cursor()) {
            return;
        }
        let Some(e) = tab.cursor_entry() else {
            return;
        };
        if e.kind() != tuifile_core::EntryKind::Dir || tab.dir_size(e.name()).is_some() {
            return;
        }
        let name = e.name().to_os_string();
        let parent = tab.location().path.clone();
        let path = parent.join(&name);
        self.panels[panel]
            .tab_mut()
            .set_dir_size(name.clone(), None);
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let stop = std::sync::atomic::AtomicBool::new(false);
            let size = tuifile_core::dir_size::dir_size(&path, &stop)
                .ok()
                .flatten();
            let _ = tx.send(AppEvent::DirSize {
                panel,
                parent,
                name,
                size,
            });
        });
    }

    /// Open the menu "Open with" for the cursor file of the active panel.
    fn open_with_menu(&mut self) {
        let tab = self.panels[self.active].tab();
        let Some(e) = tab.cursor_entry().filter(|e| !e.is_dir_like()) else {
            self.status_message = Some(("Alt+O opens only files".into(), Severity::Warn));
            return;
        };
        let location = tab.location().join(e.name());
        let items = open_items(&self.open_pairs, &e.name().to_string_lossy());
        if location.is_local() {
            let path = location.path.clone();
            let tx = self.tx.clone();
            tokio::task::spawn_blocking(move || {
                if let Some(desktop) = external::default_desktop_file(&path) {
                    let _ = tx.send(AppEvent::DefaultApp { path, desktop });
                }
            });
        }
        self.open_menu = Some(OpenMenu::new(location, e.mode(), items));
    }

    /// Open a file with a command line. A file in an archive goes to a
    /// temporary directory first.
    fn open_with(&mut self, location: Location, mode: u32, command: String) {
        if location.is_local() {
            self.external = Some(External::OpenWith {
                path: location.path,
                command,
            });
        } else {
            self.extract_and_open(location, mode, Some(command));
        }
    }

    /// Do an action in the menu "Open with".
    fn handle_open_menu_action(&mut self, action: MenuAction) {
        let Some(menu) = &mut self.open_menu else {
            return;
        };
        match menu.list.handle(action) {
            MenuOutcome::Open => {}
            MenuOutcome::Revert => self.open_menu = None,
            MenuOutcome::Keep => {
                let Some(menu) = self.open_menu.take() else {
                    return;
                };
                let Some(item) = menu.selected().cloned() else {
                    return;
                };
                let (location, mode) = (menu.location, menu.mode);
                match item.kind {
                    OpenKind::Command(c) => self.open_with(location, mode, c),
                    OpenKind::SystemDefault => self.open_with(location, mode, "xdg-open".into()),
                    OpenKind::Other => self.open_dialog(Dialog::input(
                        "Open with",
                        "Command. The file is the last argument:",
                        "",
                        Purpose::OpenWithCommand { location, mode },
                    )),
                    OpenKind::Edit => {
                        let name = location.path.file_name().unwrap_or_default();
                        let name = name.to_string_lossy().into_owned();
                        self.assoc_menu = Some(AssocMenu::new(name, self.open_pairs.len()));
                    }
                }
            }
        }
    }

    /// Do an action in the association editor.
    fn handle_assoc_action(&mut self, action: MenuAction) {
        let Some(menu) = &mut self.assoc_menu else {
            return;
        };
        let selected = menu.list.selected;
        let len = self.open_pairs.len();
        match action {
            MenuAction::Add => self.ask_assoc_pattern(selected.min(len), false),
            MenuAction::Change | MenuAction::Confirm => {
                if selected < len {
                    self.ask_assoc_pattern(selected, true);
                }
            }
            MenuAction::Remove => {
                if selected < len {
                    self.open_pairs.remove(selected);
                    menu.set_len(len - 1, selected);
                    self.assoc_changed();
                }
            }
            MenuAction::Cancel => self.assoc_menu = None,
            _ => {
                menu.list.handle(action);
            }
        }
    }

    /// Ask for the pattern of a line of the association editor.
    fn ask_assoc_pattern(&mut self, index: usize, change: bool) {
        let text = match (self.open_pairs.get(index), &self.assoc_menu) {
            (Some((pattern, _)), _) if change => pattern.clone(),
            (_, Some(menu)) => suggest_pattern(&menu.name),
            _ => String::new(),
        };
        self.open_dialog(Dialog::input(
            "File associations",
            "Pattern. Use ; between patterns:",
            text,
            Purpose::AssocPattern { index, change },
        ));
    }

    /// Check the pattern of a line. Ask for the command when it is good.
    fn finish_assoc_pattern(&mut self, index: usize, change: bool, text: &str) {
        let pattern = text.trim().to_string();
        let problem = if !pattern.split(';').any(|p| !p.trim().is_empty()) {
            Some("The pattern is empty".to_string())
        } else if let Err(e) = external::pattern_set(&pattern) {
            Some(format!("Bad pattern: {e}"))
        } else if self
            .open_pairs
            .iter()
            .enumerate()
            .any(|(i, (p, _))| *p == pattern && !(change && i == index))
        {
            Some(format!("The pattern {pattern} exists already"))
        } else {
            None
        };
        if let Some(p) = problem {
            self.status_message = Some((p, Severity::Error));
            return;
        }
        let command = match self.open_pairs.get(index) {
            Some((_, c)) if change => c.clone(),
            _ => String::new(),
        };
        self.open_dialog(Dialog::input(
            "File associations",
            format!("Command for {pattern}. The file is the last argument:"),
            command,
            Purpose::AssocCommand {
                index,
                change,
                pattern,
            },
        ));
    }

    /// Add or change a line of the association editor.
    fn finish_assoc_command(&mut self, index: usize, change: bool, pattern: String, text: &str) {
        let command = text.trim().to_string();
        if command.is_empty() {
            self.status_message = Some(("The command is empty".into(), Severity::Error));
            return;
        }
        let at = if change && index < self.open_pairs.len() {
            self.open_pairs[index] = (pattern, command);
            index
        } else {
            let at = index.min(self.open_pairs.len());
            self.open_pairs.insert(at, (pattern, command));
            at
        };
        if let Some(menu) = &mut self.assoc_menu {
            menu.set_len(self.open_pairs.len(), at);
        }
        self.assoc_changed();
    }

    /// Use the new lines of `[open]` and write them to the config file.
    fn assoc_changed(&mut self) {
        self.programs.set_open(&self.open_pairs);
        self.applied_config.open = self.open_pairs.clone();
        let Some(path) = self.config_path.clone() else {
            self.status_message = Some((
                "No config file. The change is not saved".into(),
                Severity::Error,
            ));
            return;
        };
        // The writes run one at a time. Each write takes the newest
        // list. Thus an old list never replaces a newer list.
        *self
            .assoc_pending
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(self.open_pairs.clone());
        let pending = Arc::clone(&self.assoc_pending);
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let Some(pairs) = guard.take() else {
                return;
            };
            let message = match tuifile_core::config::write_open(&path, &pairs) {
                Ok(()) => ("Saved the file associations".to_string(), Severity::Info),
                Err(e) => (e, Severity::Error),
            };
            let _ = tx.send(AppEvent::Notice { message });
        });
    }

    /// Copy a file from an archive to a temporary directory in a
    /// background task. Then open the copy with the file associations.
    fn extract_and_open(&mut self, location: Location, mode: u32, command: Option<String>) {
        let text = if location.is_remote() {
            "Downloading…"
        } else {
            "Extracting…"
        };
        self.status_message = Some((text.into(), Severity::Info));
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let event = match extract_temp(&location, mode).await {
                Ok(path) => AppEvent::Extracted { path, command },
                Err(e) => AppEvent::ExternalDone {
                    message: Some((
                        format!("Cannot extract {}: {e}", location.display()),
                        Severity::Error,
                    )),
                },
            };
            let _ = tx.send(event);
        });
    }

    /// Ask the event loop to edit the cursor file.
    fn open_editor(&mut self) {
        if self.panels[self.active].tab().location().is_remote() {
            let text = "Use F5 to download the file first";
            self.status_message = Some((text.into(), Severity::Error));
            return;
        }
        if !self.active_writable() {
            return;
        }
        let tab = self.panels[self.active].tab();
        match tab.cursor_entry() {
            Some(e) if !e.is_dir_like() => {
                let path = tab.location().path.join(e.name());
                self.external = Some(External::Edit { path });
            }
            Some(_) => {
                self.status_message = Some(("F4 edits only files".into(), Severity::Warn));
            }
            None => {}
        }
    }

    /// Make the config file when it does not exist. Then edit it.
    fn edit_config(&mut self) {
        let Some(path) = self.config_path.clone() else {
            self.status_message = Some(("No config directory".into(), Severity::Error));
            return;
        };
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let result = tuifile_core::config::create_config(&path).map(|()| path);
            let _ = tx.send(AppEvent::ConfigReady { result });
        });
    }

    /// The tab with the read or the sort with number `generation`.
    fn tab_by_generation(&mut self, generation: u64) -> Option<&mut Tab> {
        self.panels
            .iter_mut()
            .find_map(|p| p.tab_by_generation(generation))
    }

    /// Tell the watcher the directories of the active tabs.
    fn update_watch(&mut self) {
        if let Some(w) = &mut self.watch {
            for (id, p) in self.panels.iter().enumerate() {
                let location = p.tab().location();
                if location.is_remote() {
                    w.unwatch(id);
                } else {
                    w.watch(id, &local_dir(location));
                }
            }
        }
    }

    /// Read the directory of the active tab of a panel again, when no
    /// read runs. A tab that was not active can have old data.
    fn refresh_tab(&mut self, id: PanelId) {
        let tab = self.panels[id].tab_mut();
        // A read that runs can predate the job. Then the tab reads again.
        let job_select = tab.take_job_select();
        if job_select.is_some() || !tab.is_loading() {
            let name = job_select.or_else(|| tab.cursor_entry().map(|e| e.name().to_os_string()));
            let generation = tab.reload(name);
            self.spawn_read(id, generation);
        }
    }

    /// Read the directories of both panels again. The cursors stay on their entries.
    fn reload_panels(&mut self) {
        for id in 0..2 {
            let tab = self.panels[id].tab_mut();
            let name = tab.cursor_entry().map(|e| e.name().to_os_string());
            let generation = tab.reload(name);
            self.spawn_read(id, generation);
        }
    }

    /// Start the program that opens a file. A command that is not a
    /// graphical program runs in a terminal. The function blocks.
    fn start_open(
        programs: &Programs,
        argv: Vec<OsString>,
        needs_terminal: bool,
        path: &Path,
        name: &str,
    ) -> Option<(String, Severity)> {
        let program = argv
            .first()
            .map_or_else(String::new, |p| p.to_string_lossy().into_owned());
        if !needs_terminal {
            return match external::run_detached(&argv, path.parent()) {
                Ok(s) if s.success() => None,
                Ok(s) => Some((
                    format!("{program} cannot open {name}: {}", exit_text(s.code())),
                    Severity::Error,
                )),
                Err(e) => Some((format!("Cannot start {program}: {e}"), Severity::Error)),
            };
        }
        if let Some(t) = programs.find_terminal() {
            let argv = external::terminal_argv(&t, argv);
            external::run_detached(&argv, path.parent())
                .err()
                .map(|e| (format!("Cannot start {t}: {e}"), Severity::Error))
        } else {
            Some((
                "No terminal emulator found. Set the variable TERMINAL.".to_string(),
                Severity::Error,
            ))
        }
    }

    /// Start an external program in window mode. The TUI continues.
    fn spawn_external(&mut self, ext: External) {
        let tx = self.tx.clone();
        match ext {
            External::Edit { path } => {
                let programs = self.programs.clone();
                tokio::task::spawn_blocking(move || {
                    let editor = programs.editor(&path);
                    let message = if programs.is_gui_editor(&editor) {
                        external::run_detached(&external::gui_editor_argv(editor), path.parent())
                            .err()
                            .map(|e| (format!("Cannot start the editor: {e}"), Severity::Error))
                    } else if let Some(t) = programs.find_terminal() {
                        let argv = external::terminal_argv(&t, editor);
                        external::run_detached(&argv, path.parent())
                            .err()
                            .map(|e| (format!("Cannot start {t}: {e}"), Severity::Error))
                    } else {
                        Some((
                            "No terminal emulator found. Set the variable TERMINAL.".to_string(),
                            Severity::Error,
                        ))
                    };
                    let _ = tx.send(AppEvent::ExternalDone { message });
                });
            }
            External::Open { path } => {
                let name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                self.status_message = Some((format!("Opening {name}"), Severity::Info));
                let programs = self.programs.clone();
                tokio::task::spawn_blocking(move || {
                    let (argv, needs_terminal) = programs.open_argv(&path);
                    let message = Self::start_open(&programs, argv, needs_terminal, &path, &name);
                    let _ = tx.send(AppEvent::ExternalDone { message });
                });
            }
            External::OpenWith { path, command } => {
                let name = path
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                self.status_message = Some((format!("Opening {name}"), Severity::Info));
                let programs = self.programs.clone();
                tokio::task::spawn_blocking(move || {
                    let (argv, needs_terminal) = programs.open_with_argv(&command, &path);
                    let message = Self::start_open(&programs, argv, needs_terminal, &path, &name);
                    let _ = tx.send(AppEvent::ExternalDone { message });
                });
            }
            External::Shell { command, dir } => {
                self.status_message = Some((format!("Running: {command}"), Severity::Info));
                tokio::task::spawn_blocking(move || {
                    let result = external::capture(&command, &dir).map_err(|e| e.to_string());
                    let _ = tx.send(AppEvent::CommandDone { command, result });
                });
            }
        }
    }

    /// Show the result of a command of the command line in window mode.
    ///
    /// The output opens in the terminal viewer. A command without output
    /// gives a message in the status bar.
    fn command_done(&mut self, command: String, result: Result<external::Captured, String>) {
        self.reload_panels();
        let c = match result {
            Ok(c) => c,
            Err(e) => {
                self.status_message = Some((format!("Cannot run {command}: {e}"), Severity::Error));
                return;
            }
        };
        let code = c.code.map_or_else(
            || "stopped by a signal".to_string(),
            |n| format!("exit code {n}"),
        );
        if c.output.is_empty() {
            let severity = if c.code == Some(0) {
                Severity::Info
            } else {
                Severity::Warn
            };
            self.status_message = Some((format!("{command}: {code}"), severity));
            return;
        }
        if self.viewer.is_some() {
            // Do not replace a file in the viewer. Only report the end.
            self.status_message = Some((format!("{command}: {code}"), Severity::Info));
            return;
        }
        let size = c.output.len() as u64;
        let mut v = Viewer::new(Path::new(""), 0);
        v.title = format!("$ {command} ({code})");
        v.loaded(Ok(Content::new(c.output, size)));
        v.mode = crate::viewer::ViewMode::Text;
        self.viewer = Some(v);
    }

    /// Run an external program with the terminal. Call it after
    /// [`crate::terminal::suspend`]. Return a message for the status bar.
    async fn run_suspended(ext: External, programs: Programs) -> Option<(String, Severity)> {
        let result = tokio::task::spawn_blocking(move || match ext {
            External::Edit { path } => {
                let argv = programs.editor(&path);
                external::run_in_terminal(&argv, path.parent()).map(|_| None)
            }
            External::Open { path } => {
                let (argv, _) = programs.open_argv(&path);
                external::run_in_terminal(&argv, path.parent()).map(|_| None)
            }
            External::OpenWith { path, command } => {
                let (argv, _) = programs.open_with_argv(&command, &path);
                external::run_in_terminal(&argv, path.parent()).map(|_| None)
            }
            External::Shell { command, dir } => {
                use std::io::Write;
                let mut out = std::io::stdout();
                let _ = writeln!(out, "{}$ {command}", dir.display());
                let status =
                    external::run_in_terminal(&external::shell_argv(&command), Some(&dir))?;
                let code = status.code().map_or_else(
                    || "stopped by a signal".to_string(),
                    |n| format!("exit code {n}"),
                );
                let _ = write!(out, "\n[{code}] Push Enter to go back to tuifile.");
                let _ = out.flush();
                let mut line = String::new();
                let _ = std::io::stdin().read_line(&mut line);
                Ok(Some((format!("{command}: {code}"), Severity::Info)))
            }
        })
        .await;
        match result {
            Ok(Ok(message)) => message,
            Ok(Err(e)) => Some((format!("Cannot start the program: {e}"), Severity::Error)),
            Err(e) => Some((format!("The program failed: {e}"), Severity::Error)),
        }
    }

    /// Open the cursor entry in the terminal viewer. A directory opens in the panel.
    fn open_viewer(&mut self) {
        let tab = self.panels[self.active].tab();
        let Some(e) = tab.cursor_entry() else {
            return;
        };
        if e.is_dir_like() {
            let target = tab.open_target();
            self.navigate(target);
            return;
        }
        if self.window_viewer && is_image_name(e.name()) {
            self.view_focused();
            return;
        }
        let dir = tab.location();
        let location = Location::new(dir.vfs.clone(), dir.path.join(e.name()));
        self.start_viewer(location);
    }

    /// Open a file in the terminal viewer. The load runs in a background task.
    fn start_viewer(&mut self, location: Location) {
        self.view_generation += 1;
        let generation = self.view_generation;
        self.viewer = Some(Viewer::new(Path::new(&location.display()), generation));
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let result = crate::viewer::load(&location).await;
            let _ = tx.send(AppEvent::ViewLoaded { generation, result });
        });
    }

    /// The search did not start. Show the error in the status bar.
    fn find_failed(&mut self, number: u64, message: &str) {
        if let Some(s) = self.searches.iter().find(|s| s.number() == number) {
            s.finish(true, 0);
            self.status_message = Some((message.to_string(), Severity::Error));
        }
        self.searches.retain(|s| s.number() != number);
    }

    /// Whether the active tab shows the results of a search that runs.
    fn active_search_running(&self) -> bool {
        self.panels[self.active]
            .tab()
            .location()
            .vfs
            .search()
            .is_some_and(|s| s.is_running())
    }

    /// Stop the search of the active result tab. The results stay.
    fn stop_active_search(&mut self) {
        if let Some(s) = self.panels[self.active].tab().location().vfs.search()
            && s.is_running()
        {
            s.stop();
            self.status_message = Some(("The search stops".into(), Severity::Info));
        }
    }

    /// Stop each search that no tab shows or reads. For example, Ctrl+W
    /// closed its tab or the tab opened a different directory.
    fn stop_unseen_searches(&mut self) {
        for s in &self.searches {
            let n = Some(s.number());
            let seen =
                self.panels.iter().flat_map(|p| p.tabs()).any(|t| {
                    search_number(t.location()) == n || search_number(t.load_location()) == n
                });
            if !seen {
                s.stop();
            }
        }
    }

    /// Return true when the active tab of panel `id` is a result tab.
    /// Then show the error `message` in the status bar.
    fn refuse_result_tab(&mut self, id: PanelId, message: &str) -> bool {
        let refused = self.panels[id].tab().location().vfs.search().is_some();
        if refused {
            self.status_message = Some((message.to_string(), Severity::Error));
        }
        refused
    }

    /// Open the multi-rename dialog for the marked entries that show, or
    /// else for the cursor entry. An archive gives an error.
    fn open_multi_rename(&mut self) {
        if self.refuse_result_tab(
            self.active,
            "You cannot use multi-rename in a result tab. Use Shift+F6",
        ) {
            return;
        }
        let tab = self.panels[self.active].tab();
        let location = tab.location();
        if !location.is_local() {
            let text = if remote_key(location).is_some() {
                "Multi-rename works only in local directories"
            } else {
                READ_ONLY
            };
            self.open_dialog(Dialog::confirm(
                "Multi-rename",
                vec![text.into()],
                &OK_BUTTON,
                Tone::Danger,
                Purpose::Notice,
            ));
            return;
        }
        let targets = tab.target_entries();
        if targets.is_empty() {
            self.status_message = Some(("No entry to rename".into(), Severity::Info));
            return;
        }
        let names: std::collections::HashSet<&std::ffi::OsStr> =
            targets.iter().map(|e| e.name()).collect();
        let others = tab
            .all_entries()
            .iter()
            .map(Entry::name)
            .filter(|n| !names.contains(n))
            .map(OsString::from)
            .collect();
        let inputs = targets
            .iter()
            .map(|e| tuifile_core::rename::RenameInput {
                name: e.name().to_os_string(),
                is_dir: e.is_dir_like(),
                mtime: Some(e.mtime()),
            })
            .collect();
        let dir = location.path.clone();
        let parent = dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.multi_rename = Some(MultiRename::new(dir, parent, inputs, others));
    }

    /// Open the dialog that asks for the method of the compare.
    fn open_compare(&mut self) {
        if self.refuse_result_tab(0, "You cannot compare a result tab")
            || self.refuse_result_tab(1, "You cannot compare a result tab")
        {
            return;
        }
        if self.compare.is_some() || self.sync_run.is_some() {
            self.status_message = Some(("A compare runs".into(), Severity::Warn));
            return;
        }
        if !self.panels.iter().all(|p| p.tab().is_settled()) {
            self.status_message = Some((
                "Wait until both panels show their directories".into(),
                Severity::Warn,
            ));
            return;
        }
        self.open_dialog(Dialog::confirm(
            "Compare directories",
            vec![
                "Compare the active tabs of the two panels.".into(),
                "Choose the method. The different entries get a mark.".into(),
            ],
            &COMPARE_BUTTONS,
            Tone::Normal,
            Purpose::Compare,
        ));
    }

    /// Start the compare of the active tabs. The first phase runs in a
    /// background task. It compares all entries. The panels mark only the
    /// entries that show.
    fn start_compare(&mut self, method: Method) {
        let (lt, rt) = (self.panels[0].tab(), self.panels[1].tab());
        if self.compare.is_some() || !(lt.is_settled() && rt.is_settled()) {
            self.status_message = Some((
                "Wait until both panels show their directories".into(),
                Severity::Warn,
            ));
            return;
        }
        if method == Method::Content
            && (remote_key(lt.location()).is_some() || remote_key(rt.location()).is_some())
        {
            self.status_message = Some((
                "Compare by content works only in local directories. Use Time or Size".into(),
                Severity::Error,
            ));
            return;
        }
        if lt.location() == rt.location() {
            let marks = compare::Marks::default();
            self.apply_compare(&marks);
            return;
        }
        self.compare_serial += 1;
        let serial = self.compare_serial;
        let entries = [lt.entries_shared(), rt.entries_shared()];
        let generations = [lt.generation(), rt.generation()];
        self.compare = Some(CompareRun {
            serial,
            generations,
            method,
            entries: entries.clone(),
            diff: None,
        });
        self.status_message = Some(("Comparing…".into(), Severity::Info));
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let diff = tuifile_core::compare::compare(&entries[0], &entries[1], method);
            let _ = tx.send(AppEvent::Compared { serial, diff });
        });
    }

    /// True when both panels still show the directories of the compare.
    fn compare_is_current(&self, run: &CompareRun) -> bool {
        (0..2).all(|i| {
            let t = self.panels[i].tab();
            t.generation() == run.generations[i] && t.is_settled()
        })
    }

    /// Use the result of the first phase. The method Content starts the
    /// job for the files with the same size. The other methods are complete.
    fn compare_diff_ready(&mut self, serial: u64, diff: tuifile_core::compare::Diff) {
        let Some(mut run) = self.compare.take().filter(|r| r.serial == serial) else {
            return;
        };
        if !self.compare_is_current(&run) {
            self.status_message = Some((
                "Compare: a directory changed. Compare again".into(),
                Severity::Warn,
            ));
            return;
        }
        if run.method != Method::Content || diff.pairs.is_empty() {
            self.apply_compare(&compare::merge(diff, &[], 0));
            return;
        }
        let names = diff
            .pairs
            .iter()
            .map(|&(l, _)| {
                let e = &run.entries[0][l];
                (e.name().to_os_string(), e.size())
            })
            .collect();
        let spec = JobSpec::Compare {
            left: self.panels[0].tab().location().clone(),
            right: self.panels[1].tab().location().clone(),
            names,
        };
        run.diff = Some(diff);
        self.compare = Some(run);
        self.push_job(Job {
            spec,
            source: None,
            select: None,
        });
    }

    /// Use the result of the job of the method Content.
    fn compare_job_done(&mut self, report: &Report) {
        let Some(mut run) = self.compare.take() else {
            return;
        };
        if report.stopped {
            self.status_message = Some(("Compare: stopped".into(), Severity::Warn));
            return;
        }
        if !self.compare_is_current(&run) {
            self.status_message = Some((
                "Compare: a directory changed. Compare again".into(),
                Severity::Warn,
            ));
            return;
        }
        if let Some(diff) = run.diff.take() {
            self.apply_compare(&compare::merge(diff, &report.differ, report.errors));
        }
    }

    /// Remove all old marks in the two panels. Set the new marks and show
    /// the result in the status bar.
    fn apply_compare(&mut self, marks: &compare::Marks) {
        let set_left = self.panels[0].tab_mut().replace_marks(&marks.left);
        let set_right = self.panels[1].tab_mut().replace_marks(&marks.right);
        self.status_message = Some(compare::summary(marks, set_left, set_right));
        self.dirty = true;
    }

    /// True when the synchronization can write in the panel.
    fn sync_writable(&self, id: PanelId) -> bool {
        let l = self.panels[id].tab().location();
        l.is_local() || l.vfs.is_writable()
    }

    /// Open the sync dialog. A result tab, the same directory in both
    /// panels, a directory in the other directory or two panels that
    /// cannot be a target give an error.
    fn open_sync(&mut self) {
        if self.refuse_result_tab(0, "You cannot synchronize a result tab")
            || self.refuse_result_tab(1, "You cannot synchronize a result tab")
        {
            return;
        }
        if self.sync_run.is_some() || self.compare.is_some() {
            self.status_message = Some(("A compare or a sync runs".into(), Severity::Warn));
            return;
        }
        if !self.panels.iter().all(|p| p.tab().is_settled()) {
            self.status_message = Some((
                "Wait until both panels show their directories".into(),
                Severity::Warn,
            ));
            return;
        }
        let writable = [self.sync_writable(0), self.sync_writable(1)];
        let (left, right) = (
            self.panels[0].tab().location(),
            self.panels[1].tab().location(),
        );
        let error = if left == right {
            Some("The two panels show the same directory")
        } else if tuifile_core::sync::roots_overlap(left, right) {
            Some("One panel directory contains the other panel directory")
        } else if !writable[0] && !writable[1] {
            Some("An archive is read-only. One panel must be a directory or a server")
        } else {
            None
        };
        if let Some(text) = error {
            self.open_dialog(Dialog::confirm(
                "Synchronize directories",
                vec![text.into()],
                &OK_BUTTON,
                Tone::Danger,
                Purpose::Notice,
            ));
            return;
        }
        self.open_dialog(syncview::dialog(writable));
    }

    /// Start the tree walks of the active tabs in a background task.
    fn start_sync(&mut self, dialog: &Dialog) {
        let settings = match syncview::settings(dialog) {
            Ok(s) => s,
            Err(e) => {
                self.status_message = Some((format!("Pattern error: {e}"), Severity::Error));
                self.open_dialog(dialog.clone());
                return;
            }
        };
        let left = self.panels[0].tab().location().clone();
        let right = self.panels[1].tab().location().clone();
        let writable = [self.sync_writable(0), self.sync_writable(1)];
        self.begin_sync_walk(settings, left, right, writable);
    }

    fn begin_sync_walk(
        &mut self,
        settings: syncview::SyncSettings,
        left: Location,
        right: Location,
        writable: [bool; 2],
    ) {
        self.sync_serial += 1;
        let serial = self.sync_serial;
        let ctl = Control::new();
        let run = SyncRun {
            serial,
            settings: settings.clone(),
            left: left.clone(),
            right: right.clone(),
            writable,
            ctl: ctl.clone(),
            content: None,
        };
        self.sync_run = Some(run);
        self.status_message = Some((
            "Reading directories: 0 entries. Esc stops".into(),
            Severity::Info,
        ));
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let count = std::sync::atomic::AtomicU64::new(0);
            let walks = async {
                let (l, r) = tokio::join!(
                    tuifile_core::sync::walk_counted(
                        left.vfs.clone(),
                        &left.path,
                        &settings.walk,
                        &ctl,
                        &count,
                    ),
                    tuifile_core::sync::walk_counted(
                        right.vfs.clone(),
                        &right.path,
                        &settings.walk,
                        &ctl,
                        &count,
                    ),
                );
                if l.is_err() || r.is_err() {
                    ctl.stop();
                }
                match (l, r) {
                    (Ok(l), Ok(r)) => Ok((l, r)),
                    (Err(e), _) | (_, Err(e)) => Err(e),
                }
            };
            tokio::pin!(walks);
            let mut tick = tokio::time::interval(Duration::from_millis(150));
            let result = loop {
                tokio::select! {
                    r = &mut walks => break r,
                    _ = tick.tick() => {
                        let n = count.load(std::sync::atomic::Ordering::Relaxed);
                        let _ = tx.send(AppEvent::SyncCount { serial, count: n });
                    }
                }
            };
            let _ = tx.send(AppEvent::SyncWalked {
                serial,
                result: Box::new(result),
            });
        });
    }

    /// Use the trees of the walk. The method Content starts the job that
    /// compares the files. Else the preview opens.
    fn sync_walked(
        &mut self,
        serial: u64,
        result: Result<(tuifile_core::sync::Tree, tuifile_core::sync::Tree), OpError>,
    ) {
        let Some(mut run) = self.sync_run.take().filter(|r| r.serial == serial) else {
            return;
        };
        let (l, r) = match result {
            Ok(trees) => trees,
            Err(OpError::Stopped) => {
                self.status_message = Some(("Sync: stopped".into(), Severity::Warn));
                return;
            }
            Err(e) => {
                self.status_message = Some((format!("Sync: {e}"), Severity::Error));
                return;
            }
        };
        let plan = tuifile_core::sync::plan_owned(l, r, &run.settings.opts);
        let checked = plan.check_rows();
        if checked.is_empty() {
            self.open_sync_preview(run, plan);
            return;
        }
        let names = checked
            .iter()
            .map(|&i| {
                let row = &plan.rows[i];
                let size = row.left.as_ref().map_or(0, Entry::size);
                (row.path.clone().into_os_string(), size)
            })
            .collect();
        let spec = JobSpec::Compare {
            left: run.left.clone(),
            right: run.right.clone(),
            names,
        };
        run.content = Some((plan, checked));
        self.sync_run = Some(run);
        self.status_message = Some(("Comparing the content…".into(), Severity::Info));
        self.push_job(Job {
            spec,
            source: None,
            select: None,
        });
    }

    /// Use the result of the content compare of a sync.
    fn sync_content_done(&mut self, report: &Report) {
        let Some(mut run) = self.sync_run.take() else {
            return;
        };
        if report.stopped {
            self.status_message = Some(("Sync: stopped".into(), Severity::Warn));
            return;
        }
        let Some((mut plan, checked)) = run.content.take() else {
            return;
        };
        tuifile_core::sync::apply_content(
            &mut plan,
            &run.settings.opts,
            &checked,
            &report.differ,
            &report.errored,
        );
        self.open_sync_preview(run, plan);
    }

    fn open_sync_preview(&mut self, run: SyncRun, plan: tuifile_core::sync::SyncPlan) {
        let mut v = SyncPreview::new(run.settings, run.left, run.right, run.writable, plan);
        v.set_page(ui::sync_rows(self.screen));
        self.status_message = None;
        self.syncview = Some(v);
        self.dirty = true;
    }

    /// Tell the number of rows that an action in the preview changed.
    /// Also tell the number of actions that the preview removed because
    /// they conflict with the new action.
    fn sync_changed_message(&mut self, changed: usize) {
        let cleared = self.syncview.as_ref().map_or(0, SyncPreview::cleared);
        if changed == 0 {
            self.status_message = Some((
                "This sync action is not available for the row".into(),
                Severity::Warn,
            ));
        } else if cleared > 0 {
            self.status_message = Some((
                format!("The preview removed {cleared} actions that conflict with this action"),
                Severity::Warn,
            ));
        }
        self.dirty = true;
    }

    /// Do an action in the sync preview.
    fn handle_sync_view_action(&mut self, action: SyncViewAction) {
        use tuifile_core::sync::SyncAction;
        let page = ui::sync_rows(self.screen);
        let Some(v) = &mut self.syncview else {
            return;
        };
        v.set_page(page);
        self.dirty = true;
        match action {
            SyncViewAction::Close => self.syncview = None,
            SyncViewAction::CopyRight => {
                let n = v.set_action(SyncAction::CopyRight);
                self.sync_changed_message(n);
            }
            SyncViewAction::CopyLeft => {
                let n = v.set_action(SyncAction::CopyLeft);
                self.sync_changed_message(n);
            }
            SyncViewAction::Skip => {
                v.set_action(SyncAction::None);
            }
            SyncViewAction::Delete => {
                if v.delete_needs_side() {
                    self.open_dialog(Dialog::confirm(
                        "Delete",
                        vec!["Delete the entries on which side?".into()],
                        &SYNC_SIDE_BUTTONS,
                        Tone::Danger,
                        Purpose::SyncDeleteSide,
                    ));
                } else {
                    let n = v.set_delete(None);
                    self.sync_changed_message(n);
                }
            }
            SyncViewAction::Run => self.confirm_sync_job(),
            other => v.handle(other),
        }
    }

    /// Ask the user to confirm the sync job. The dialog shows the
    /// numbers of copies and deletes.
    fn confirm_sync_job(&mut self) {
        let Some(v) = &self.syncview else {
            return;
        };
        if v.running {
            self.status_message = Some(("The sync job runs".into(), Severity::Warn));
            return;
        }
        let c = v.counts();
        if c.copies + c.deletes == 0 {
            self.status_message = Some(("Sync: nothing to do".into(), Severity::Info));
            return;
        }
        let tone = if c.deletes > 0 {
            Tone::Danger
        } else {
            Tone::Normal
        };
        self.open_dialog(Dialog::confirm(
            "Synchronize",
            vec![
                format!("Copy {} entries ({}).", c.copies, ui::status_size(c.bytes)),
                format!("Delete {} entries.", c.deletes),
            ],
            &SYNC_RUN_BUTTONS,
            tone,
            Purpose::SyncRun,
        ));
    }

    /// Put the sync job in the job queue.
    fn run_sync_job(&mut self) {
        let Some(v) = &mut self.syncview else {
            return;
        };
        v.running = true;
        let job = Box::new(v.job());
        self.push_job(Job {
            spec: JobSpec::Sync { job },
            source: None,
            select: None,
        });
    }

    /// The sync job ended. The panels read their directories again. An
    /// open preview reads the two trees again.
    fn sync_job_done(&mut self, job: Job, report: Report) {
        self.job_done(job, report);
        if let Some(v) = self.syncview.take() {
            self.begin_sync_walk(v.settings, v.left, v.right, v.writable);
        }
    }

    /// The number of rows of the list of the multi-rename dialog.
    fn rename_rows(&self) -> usize {
        ui::rename_list_rows(self.screen)
    }

    fn handle_multi_rename_action(&mut self, action: RenameAction) {
        let rows = self.rename_rows();
        let Some(m) = &mut self.multi_rename else {
            return;
        };
        match action {
            RenameAction::Close => self.multi_rename = None,
            RenameAction::Confirm => {
                if m.focus == FOCUS_CANCEL {
                    self.multi_rename = None;
                } else if m.can_rename() {
                    self.start_multi_rename();
                }
            }
            RenameAction::Edit(e) => {
                m.handle(action, rows);
                self.clip_edit(e);
            }
            other => m.handle(other, rows),
        }
    }

    /// Close the dialog and start the job. The cursor goes to the new
    /// name of the cursor entry. After a job without a skip, the panel
    /// loses all marks.
    fn start_multi_rename(&mut self) {
        let Some(m) = self.multi_rename.take() else {
            return;
        };
        let select = self.panels[self.active]
            .tab()
            .cursor_entry()
            .and_then(|e| m.new_name_of(e.name()));
        self.push_job(Job {
            spec: JobSpec::MultiRename {
                dir: m.dir.clone(),
                pairs: m.pairs(),
            },
            source: self.job_source(),
            select,
        });
    }

    /// Change the state for a mouse input in the multi-rename dialog.
    fn handle_rename_mouse(&mut self, m: MouseInput) {
        if self.rename_text_mouse(m) {
            self.dirty = true;
            return;
        }
        let action = match m.kind {
            MouseKind::WheelUp => Some(RenameAction::Scroll(-mouse::WHEEL_ROWS)),
            MouseKind::WheelDown => Some(RenameAction::Scroll(mouse::WHEEL_ROWS)),
            MouseKind::Left => {
                if let Some(focus) =
                    ui::RenameAreas::new(self.screen).and_then(|a| a.focus_at(m.col, m.row))
                {
                    self.handle_multi_rename_action(RenameAction::Focus(focus));
                    match focus {
                        crate::multi_rename::FOCUS_REGEX | crate::multi_rename::FOCUS_CASE => {
                            Some(RenameAction::Char(' '))
                        }
                        crate::multi_rename::FOCUS_RENAME | FOCUS_CANCEL => {
                            Some(RenameAction::Confirm)
                        }
                        _ => None,
                    }
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(a) = action {
            self.handle_multi_rename_action(a);
        }
        self.dirty = true;
    }

    /// Put the text cursor of a wide field of the multi-rename dialog at
    /// a click, or extend the selection with a drag. The result is true
    /// when the mouse input was in a text.
    fn rename_text_mouse(&mut self, m: MouseInput) -> bool {
        let Some(areas) = ui::RenameAreas::new(self.screen) else {
            return false;
        };
        let now = std::time::Instant::now();
        let Some(r) = &mut self.multi_rename else {
            return false;
        };
        let (focus, select) = match m.kind {
            MouseKind::LeftUp => return self.text_drag.take().is_some(),
            MouseKind::LeftDrag => match self.text_drag {
                Some(f) => (f, true),
                None => return false,
            },
            MouseKind::Left => {
                let pos = ratatui::layout::Position::new(m.col, m.row);
                let hit = [
                    crate::multi_rename::FOCUS_PATTERN,
                    crate::multi_rename::FOCUS_SEARCH,
                    crate::multi_rename::FOCUS_REPLACE,
                ]
                .into_iter()
                .find(|&f| areas.text_area(f).is_some_and(|a| a.contains(pos)));
                match hit {
                    Some(f) => (f, false),
                    None => return false,
                }
            }
            _ => return false,
        };
        let Some(area) = areas.text_area(focus) else {
            return false;
        };
        r.focus = focus;
        let Some(input) = r.focused_input_mut() else {
            return false;
        };
        let column = usize::from(m.col.saturating_sub(area.x));
        let pos = ui::input_position(input, false, usize::from(area.width), column);
        if select {
            input.set_cursor(pos, true);
        } else if self.clicks.click(m.col, m.row, now) {
            input.select_word(pos);
        } else {
            input.set_cursor(pos, false);
        }
        self.text_drag = Some(focus);
        true
    }

    /// The size of the text area of the terminal viewer: columns and rows.
    fn viewer_size(&self) -> (usize, usize) {
        let body = ui::viewer_body(self.screen);
        (usize::from(body.width), usize::from(body.height))
    }

    fn handle_viewer_action(&mut self, action: ViewerAction) {
        let (width, height) = self.viewer_size();
        let Some(v) = &mut self.viewer else {
            return;
        };
        match action {
            ViewerAction::Close => self.viewer = None,
            ViewerAction::Search => {
                let needle = v.needle.clone();
                self.open_dialog(Dialog::input(
                    "Search",
                    "Text to find. Upper case letters make the case important:",
                    needle,
                    Purpose::ViewerSearch,
                ));
            }
            ViewerAction::SearchNext | ViewerAction::SearchPrev => {
                let forward = action == ViewerAction::SearchNext;
                if !v.needle.is_empty() && !v.find(forward, width) {
                    let text = format!("Not found: {}", v.needle);
                    self.status_message = Some((text, Severity::Warn));
                }
            }
            other => v.handle(other, width, height),
        }
    }

    /// Change the state for a message from a background task.
    pub fn handle_app_event(&mut self, event: AppEvent) {
        self.handle_app_event_inner(event);
        self.check_inline_rename();
    }

    fn handle_app_event_inner(&mut self, event: AppEvent) {
        let show_hidden = self.show_hidden;
        match event {
            AppEvent::Open(open) => self.open_paths(open),
            AppEvent::DirBatch { generation, batch } => {
                if let Some(t) = self.tab_by_generation(generation) {
                    t.apply_batch(generation, batch, show_hidden);
                }
            }
            AppEvent::DirDone { generation } => {
                if let Some(t) = self.tab_by_generation(generation)
                    && t.finish_load(generation)
                {
                    self.start_git_status(generation);
                }
            }
            AppEvent::GitStatus {
                generation,
                dir,
                status,
            } => {
                if let Some(t) = self.tab_by_generation(generation) {
                    t.set_git(&dir, status);
                }
            }
            AppEvent::DirError {
                generation,
                message,
            } => {
                let result = self
                    .tab_by_generation(generation)
                    .map_or(LoadFail::Stale, |t| {
                        t.fail_load(generation, message.clone())
                    });
                if result == LoadFail::Kept {
                    self.status_message = Some((message, Severity::Error));
                }
            }
            AppEvent::SortDone {
                generation,
                sort_seq,
                view,
            } => {
                if let Some(t) = self.tab_by_generation(generation) {
                    t.apply_sort(generation, sort_seq, view, show_hidden);
                }
            }
            AppEvent::Job(event) => {
                if let Some((job, report)) = self.jobs.handle(event, &self.tx) {
                    if matches!(job.spec, JobSpec::Compare { .. }) && self.sync_run.is_some() {
                        self.sync_content_done(&report);
                    } else if matches!(job.spec, JobSpec::Compare { .. }) {
                        self.compare_job_done(&report);
                    } else if matches!(job.spec, JobSpec::Sync { .. }) {
                        self.sync_job_done(job, report);
                    } else {
                        self.job_done(job, report);
                    }
                }
                self.show_question();
                if self.quit_pending && self.jobs.is_idle() {
                    self.quit = true;
                }
            }
            AppEvent::Compared { serial, diff } => self.compare_diff_ready(serial, diff),
            AppEvent::SyncCount { serial, count } => {
                if self.sync_run.as_ref().is_some_and(|r| r.serial == serial) {
                    self.status_message = Some((
                        format!("Reading directories: {count} entries. Esc stops"),
                        Severity::Info,
                    ));
                }
            }
            AppEvent::SyncWalked { serial, result } => self.sync_walked(serial, *result),
            AppEvent::ViewLoaded { generation, result } => {
                if let Some(v) = &mut self.viewer
                    && v.generation == generation
                {
                    v.loaded(result);
                }
            }
            AppEvent::Find { search, update } => self.apply_find(search, update),
            AppEvent::FindFailed { search, message } => self.find_failed(search, &message),
            AppEvent::CommandDone { command, result } => self.command_done(command, result),
            AppEvent::ExternalDone { message } => {
                if message.is_some() {
                    self.status_message = message;
                }
                self.reload_panels();
            }
            AppEvent::DirChanged { panel } => {
                let tab = self.panels[panel].tab_mut();
                if !tab.is_loading() {
                    let name = tab.cursor_entry().map(|e| e.name().to_os_string());
                    let generation = tab.reload(name);
                    self.spawn_read(panel, generation);
                }
            }
            AppEvent::ConfigReady { result } => match result {
                Ok(path) => self.external = Some(External::Edit { path }),
                Err(e) => {
                    self.status_message =
                        Some((format!("Cannot make the config file: {e}"), Severity::Error));
                }
            },
            AppEvent::Extracted { path, command } => {
                self.status_message = None;
                self.external = Some(match command {
                    Some(command) => External::OpenWith { path, command },
                    None => External::Open { path },
                });
            }
            AppEvent::DefaultApp { path, desktop } => {
                if let Some(m) = self.open_menu.as_mut().filter(|m| m.location.path == path) {
                    m.set_desktop(&desktop);
                    self.dirty = true;
                }
            }
            AppEvent::PreviewLoaded { generation, body } => {
                self.preview.accept(generation, body);
            }
            AppEvent::Notice { message } => self.status_message = Some(message),
            AppEvent::DirSize {
                panel,
                parent,
                name,
                size,
            } => {
                let tab = self.panels[panel].tab_mut();
                if tab.location().is_local() && tab.location().path == parent {
                    match size {
                        Some(n) => tab.set_dir_size(name, Some(n)),
                        None => tab.clear_dir_size(&name),
                    }
                }
            }
            AppEvent::ConfigChanged => self.read_config(),
            AppEvent::ConfigLoaded { result } => self.reload_config(result),
            AppEvent::Pasted { result } => self.pasted(result),
            AppEvent::PastedText { result } => self.pasted_text(result),
            AppEvent::Prompt(prompt) => self.add_prompt(prompt),
            AppEvent::Connected {
                key,
                panel,
                path,
                result,
            } => self.connected(key, panel, path, result),
            AppEvent::ViewDownloaded { key, focus, result } => {
                self.view_downloaded(key, focus, result);
            }
            AppEvent::ViewerClosed { serial, failed } => {
                if self.view_link.closed(serial) {
                    self.followed = None;
                    if failed {
                        self.follow = false;
                        self.status_message = Some((
                            "The viewer did not start. It needs a Wayland session".into(),
                            Severity::Error,
                        ));
                    } else if self.follow {
                        self.follow = false;
                        self.status_message = Some((
                            "The viewer stopped. Follow mode is off".into(),
                            Severity::Info,
                        ));
                    }
                }
            }
        }
        self.show_prompt();
        self.sync_follow();
        self.sync_preview(preview::DEBOUNCE);
        self.update_watch();
        self.dispatch_sorts();
        self.fix_scroll();
        self.dirty = true;
    }

    /// Add a job at the end of queue 1. The job starts after the jobs
    /// before it.
    pub fn push_job(&mut self, job: Job) {
        self.push_job_at(job, Placement::Queue(1));
    }

    /// Add a job to the job queue with a placement.
    pub fn push_job_at(&mut self, job: Job, placement: Placement) {
        if self.jobs.is_idle() {
            self.progress_hidden = false;
            self.progress_selected = 0;
        }
        self.jobs.push(job, placement, &self.tx);
        self.dirty = true;
    }

    /// Open a dialog on top of the other dialogs.
    pub fn open_dialog(&mut self, dialog: Dialog) {
        self.dialogs.push(dialog);
        self.dirty = true;
    }

    /// Quit, or ask first when jobs run.
    fn request_quit(&mut self) {
        if self.jobs.is_idle() {
            self.quit = true;
            return;
        }
        if self.dialogs.iter().any(|d| d.purpose == Purpose::Quit) {
            return;
        }
        let waiting = self.jobs.waiting();
        let mut lines = vec![match self.jobs.started() {
            1 => "A job runs. Stop it and quit?".to_string(),
            n => format!("{n} jobs run. Stop them and quit?"),
        }];
        if waiting > 0 {
            lines.push(format!("{waiting} more jobs wait. They do not start."));
        }
        lines.push("The files of a stopped job stay complete or do not change.".to_string());
        self.open_dialog(Dialog::confirm(
            "Quit",
            lines,
            &crate::dialog::OK_CANCEL,
            Tone::Warn,
            Purpose::Quit,
        ));
    }

    /// True when the progress dialog shows and gets the keys.
    pub fn progress_visible(&self) -> bool {
        self.dialogs.is_empty()
            && self.job_list.is_none()
            && !self.progress_hidden
            && self.jobs.running().is_some_and(|r| r.show_progress())
    }

    /// Open a dialog for the question of the running job, if it has no dialog yet.
    fn show_question(&mut self) {
        // Close the question dialogs of jobs that stopped or ended.
        let before = self.dialogs.len();
        let jobs = &self.jobs;
        self.dialogs.retain(|d| match d.purpose {
            Purpose::JobError(i)
            | Purpose::JobConflict(i)
            | Purpose::JobDeleteAnyway(i)
            | Purpose::JobDeleteChanged(i) => jobs.get(i).is_some_and(|j| j.question.is_some()),
            _ => true,
        });
        if self.dialogs.len() != before {
            self.dirty = true;
        }
        let Some((id, q)) = self.jobs.question() else {
            return;
        };
        let title = self.jobs.get(id).map_or("Job", |j| j.job.spec.title());
        // One question shows at a time. The next shows after the answer.
        let shown = self.dialogs.iter().any(|d| {
            matches!(
                d.purpose,
                Purpose::JobError(_)
                    | Purpose::JobConflict(_)
                    | Purpose::JobDeleteAnyway(_)
                    | Purpose::JobDeleteChanged(_)
            )
        });
        if shown {
            return;
        }
        let dialog = match q {
            Question::Error(message) => Dialog::confirm(
                format!("{title}: error"),
                vec![message.clone()],
                &ERROR_BUTTONS,
                Tone::Danger,
                Purpose::JobError(id),
            ),
            Question::DeleteAnyway(message) => Dialog::confirm(
                format!("{title}: delete anyway?"),
                vec![message.clone()],
                &DELETE_ANYWAY_BUTTONS,
                Tone::Danger,
                Purpose::JobDeleteAnyway(id),
            ),
            Question::DeleteChanged {
                path,
                walked_info,
                now_info,
            } => Dialog::confirm(
                format!("{title}: the entry changed. Delete it?"),
                vec![
                    format!("Entry: {}", path.display()),
                    format!("Now:            {now_info}"),
                    format!("At the compare: {walked_info}"),
                ],
                &DELETE_CHANGED_BUTTONS,
                Tone::Danger,
                Purpose::JobDeleteChanged(id),
            ),
            Question::Conflict {
                src,
                dst,
                src_info,
                dst_info,
            } => Dialog::confirm(
                format!("{title}: the target exists"),
                vec![
                    format!("Target: {}", dst.display()),
                    format!("        {dst_info}"),
                    format!("Source: {}", src.display()),
                    format!("        {src_info}"),
                ],
                &CONFLICT_BUTTONS,
                Tone::Warn,
                Purpose::JobConflict(id),
            ),
        };
        self.open_dialog(dialog);
    }

    /// Change the state for a dialog action.
    fn handle_dialog_action(&mut self, action: DialogAction) {
        if let DialogAction::Edit(e) = action {
            if let Some(top) = self.dialogs.last_mut() {
                top.handle(action);
                self.clip_edit(e);
            }
            return;
        }
        if let Some(top) = self.dialogs.last_mut() {
            let outcome = top.handle(action);
            let button = match outcome {
                Outcome::Open => return,
                Outcome::Pushed(i) => Some(i),
                Outcome::Cancelled => None,
            };
            if let Some(d) = self.dialogs.pop() {
                self.finish_dialog(d, button);
            }
            self.show_question();
            self.show_prompt();
        } else if self.progress_visible() {
            let mut d = self.progress_dialog_state();
            match d.handle(action) {
                Outcome::Open => self.progress_selected = d.selected,
                // Esc only hides the dialog. The job continues.
                Outcome::Pushed(0) | Outcome::Cancelled => self.progress_hidden = true,
                Outcome::Pushed(_) => {
                    if let Some(id) = self.jobs.running().map(|r| r.id) {
                        self.jobs.stop(id, &self.tx);
                    }
                }
            }
            self.show_question();
        }
    }

    /// The state of the buttons of the progress dialog.
    fn progress_dialog_state(&self) -> Dialog {
        let mut d = Dialog::confirm(
            "",
            Vec::new(),
            &PROGRESS_BUTTONS,
            Tone::Normal,
            Purpose::Progress,
        );
        d.selected = self.progress_selected;
        d
    }

    /// Do the work of a closed dialog. `button` is `None` after Esc.
    fn finish_dialog(&mut self, dialog: Dialog, button: Option<usize>) {
        match &dialog.purpose {
            Purpose::Split { source, size } => {
                if button == Some(0) {
                    let dest = dialog.field_text(0).to_string();
                    let part = dialog.field_text(1).to_string();
                    self.finish_split(source.clone(), *size, &dest, &part);
                }
                return;
            }
            Purpose::Combine { checksum } => {
                if button == Some(0) {
                    let dest = dialog.field_text(0).to_string();
                    self.finish_combine(checksum.clone(), &dest);
                }
                return;
            }
            Purpose::SecureDelete { paths } => {
                if button == Some(1) {
                    let passes = dialog.field_text(0).to_string();
                    self.finish_secure_delete(paths.clone(), &passes);
                }
                return;
            }
            _ => {}
        }
        if let Purpose::Find { start } = &dialog.purpose {
            let start = start.clone();
            self.finish_find(&dialog, &start, button);
            return;
        }
        let mut text = dialog.text().to_string();
        let mut copy = None;
        if let Purpose::Transfer { .. } = dialog.purpose {
            text = dialog.field_text(transfer_field::DEST).to_string();
            copy = Some(dialog.copy_options());
        }
        match dialog.purpose {
            Purpose::JobError(id) => {
                let choice = match button {
                    Some(0) => ErrorChoice::Retry,
                    Some(1) => ErrorChoice::Skip,
                    Some(2) => ErrorChoice::SkipAll,
                    _ => ErrorChoice::Stop,
                };
                self.jobs.answer(id, Answer::Error(choice));
            }
            Purpose::JobConflict(id) => {
                let choice = match button {
                    Some(0) => ConflictChoice::Overwrite,
                    Some(1) => ConflictChoice::OverwriteAll,
                    Some(2) => ConflictChoice::Skip,
                    Some(3) => ConflictChoice::SkipAll,
                    _ => ConflictChoice::Stop,
                };
                self.jobs.answer(id, Answer::Conflict(choice));
            }
            Purpose::JobDeleteChanged(id) => {
                let choice = match button {
                    Some(0) => ConflictChoice::Overwrite,
                    Some(1) => ConflictChoice::Skip,
                    Some(2) => ConflictChoice::SkipAll,
                    _ => ConflictChoice::Stop,
                };
                self.jobs.answer(id, Answer::Conflict(choice));
            }
            Purpose::JobDeleteAnyway(id) => {
                self.jobs
                    .answer(id, Answer::DeleteAnyway(button == Some(0)));
            }
            Purpose::Quit => {
                if button == Some(0) {
                    self.jobs.stop_all();
                    self.quit_pending = true;
                    self.status_message = Some(("Stopping the jobs…".into(), Severity::Warn));
                }
            }
            Purpose::Sync => {
                if button == Some(0) {
                    self.start_sync(&dialog);
                }
            }
            Purpose::SyncDeleteSide => {
                let side = match button {
                    Some(0) => Some(syncview::Side::Left),
                    Some(1) => Some(syncview::Side::Right),
                    _ => None,
                };
                if let (Some(side), Some(v)) = (side, &mut self.syncview) {
                    let n = v.set_delete(Some(side));
                    self.sync_changed_message(n);
                }
            }
            Purpose::SyncRun => {
                if button == Some(0) {
                    self.run_sync_job();
                }
            }
            Purpose::Compare => match button {
                Some(0) => self.start_compare(Method::Time),
                Some(1) => self.start_compare(Method::Size),
                Some(2) => self.start_compare(Method::Content),
                _ => {}
            },
            Purpose::HostKey => self.answer_host_key(button == Some(0)),
            Purpose::Secret => self.answer_secret((button == Some(0)).then_some(text)),
            Purpose::Progress | Purpose::Notice => {}
            other => self.finish_command_dialog(other, button, &text, copy),
        }
    }

    /// The paths of the marked entries, or of the cursor entry.
    fn target_paths(&self) -> Vec<PathBuf> {
        let tab = self.panels[self.active].tab();
        let dir = &tab.location().path;
        tab.target_entries()
            .iter()
            .map(|e| dir.join(e.name()))
            .collect()
    }

    /// A short text for a list of entries: the name of one entry, or a count.
    fn describe(paths: &[PathBuf]) -> String {
        match paths {
            [one] => format!(
                "\"{}\"",
                one.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            ),
            many => format!("{} entries", many.len()),
        }
    }

    /// Return true when the active panel shows a local directory or a
    /// writable VFS. Otherwise show an error: an archive is read-only.
    fn active_writable(&mut self) -> bool {
        let location = self.panels[self.active].tab().location();
        let writable = location.is_local() || location.vfs.is_writable();
        if !writable {
            self.status_message = Some((READ_ONLY.into(), Severity::Error));
        }
        writable
    }

    /// The locations of the marked entries, or of the cursor entry.
    fn target_locations(&self) -> Vec<Location> {
        let tab = self.panels[self.active].tab();
        if tab.location().is_local() {
            return self
                .target_paths()
                .into_iter()
                .map(Location::local)
                .collect();
        }
        tab.target_entries()
            .iter()
            .map(|e| tab.location().join(e.name()))
            .collect()
    }

    fn open_transfer(&mut self, mode: Mode) {
        if self.refuse_result_tab(1 - self.active, "You cannot copy or move to a result tab") {
            return;
        }
        if mode == Mode::Move && !self.active_writable() {
            return;
        }
        let other = self.panels[1 - self.active].tab().location().clone();
        if !other.is_local() && !other.vfs.is_writable() {
            self.status_message = Some((READ_ONLY.into(), Severity::Error));
            return;
        }
        let (title, verb) = match mode {
            Mode::Copy => ("Copy", "Copy"),
            Mode::Move => ("Move", "Move"),
        };
        if !other.is_local() {
            let sources = self.target_locations();
            let paths: Vec<PathBuf> = sources.iter().map(|l| l.path.clone()).collect();
            if sources.is_empty() {
                return;
            }
            let d = Dialog::input(
                title,
                format!(
                    "{verb} {} to this directory on the server:",
                    Self::describe(&paths)
                ),
                other.path.to_string_lossy().into_owned(),
                Purpose::Upload {
                    mode,
                    sources,
                    dest: other,
                },
            );
            self.open_dialog(d);
            return;
        }
        let tab = self.panels[self.active].tab();
        if !tab.location().is_local() {
            let sources = self.target_locations();
            let paths: Vec<PathBuf> = sources.iter().map(|l| l.path.clone()).collect();
            if sources.is_empty() {
                return;
            }
            let source = if remote_key(tab.location()).is_some() {
                "the server"
            } else {
                "the archive"
            };
            let title = if mode == Mode::Copy { "Extract" } else { title };
            let d = Dialog::input(
                title,
                format!("{verb} {} from {source} to:", Self::describe(&paths)),
                other.path.to_string_lossy(),
                Purpose::Extract { mode, sources },
            );
            self.open_dialog(d);
            return;
        }
        let sources = self.target_paths();
        if sources.is_empty() {
            return;
        }
        let dest = other.path;
        let d = Dialog::transfer(
            title,
            format!("{verb} {} to:", Self::describe(&sources)),
            dest.to_string_lossy(),
            mode,
            Purpose::Transfer { mode, sources },
        );
        self.open_dialog(d);
    }

    /// Open the dialog of Alt+F5. The archive goes to the directory of
    /// the other panel. The extension of the name gives the format.
    fn open_pack(&mut self) {
        if self.panels[self.active].tab().location().is_remote() {
            let text = "Pack works only in local directories. Use F5 to download the files first";
            self.status_message = Some((text.into(), Severity::Error));
            return;
        }
        if !self.active_writable() {
            return;
        }
        let sources = self.target_paths();
        let Some(first) = sources.first() else {
            return;
        };
        if let Some(name) = duplicate_name(&sources) {
            self.status_message = Some((
                format!(
                    "Two entries have the name \"{}\". Pack them separately",
                    name.to_string_lossy()
                ),
                Severity::Error,
            ));
            return;
        }
        let stem = if sources.len() == 1 {
            first.file_name().map(OsStr::to_os_string)
        } else {
            first
                .parent()
                .and_then(Path::file_name)
                .map(OsStr::to_os_string)
        }
        .unwrap_or_else(|| OsString::from("archive"));
        let mut name = stem;
        name.push(".zip");
        let other = self.panels[1 - self.active].tab().location();
        let dir = if other.is_local() {
            other.path.clone()
        } else {
            tab_local_dir(self.panels[self.active].tab())
        };
        let formats: Vec<&str> = PackFormat::ALL.iter().map(|f| f.extension()).collect();
        let d = Dialog::input(
            "Pack",
            format!(
                "Pack {} into the archive. Formats: {}",
                Self::describe(&sources),
                formats.join(", ")
            ),
            dir.join(name).to_string_lossy(),
            Purpose::Pack { sources },
        );
        self.open_dialog(d);
    }

    /// The directory for the result of a split or a combine: the
    /// directory of the other panel when it is local, else the active
    /// directory.
    fn split_target_dir(&self) -> PathBuf {
        let other = self.panels[1 - self.active].tab().location();
        if other.is_local() {
            other.path.clone()
        } else {
            self.panels[self.active].tab().location().path.clone()
        }
    }

    /// Open the dialog of the menu choice "Split file".
    fn open_split(&mut self) {
        let tab = self.panels[self.active].tab();
        if !tab.location().is_local() {
            let text = "Split works only in local directories. Use F5 to copy the file first";
            self.status_message = Some((text.into(), Severity::Error));
            return;
        }
        let Some(e) = tab.cursor_entry() else {
            return;
        };
        if e.is_dir_like() || e.name() == ".." {
            let text = "Split works only with a file. Put the cursor on a file";
            self.status_message = Some((text.into(), Severity::Error));
            return;
        }
        let source = tab.location().path.join(e.name());
        let size = e.size();
        let name = e.name().to_string_lossy().into_owned();
        let base = tuifile_core::size::base();
        let d = Dialog::form(
            "Split file",
            vec![
                format!(
                    "Split \"{name}\" ({}) into parts {name}.001, {name}.002 and so on.",
                    tuifile_core::size::format_size(size)
                ),
                format!("The job also writes the checksum file {name}.{CHECKSUM_EXT}."),
            ],
            vec![
                Field::new(
                    "Target directory:",
                    self.split_target_dir().to_string_lossy(),
                ),
                Field::new(
                    format!(
                        "Part size (K, M or G; 1K = {base} bytes), for example 100M, 700M, 4G:"
                    ),
                    "100M",
                ),
            ],
            &crate::dialog::OK_CANCEL,
            Purpose::Split { source, size },
        );
        self.open_dialog(d);
    }

    fn finish_split(&mut self, source: PathBuf, size: u64, dest: &str, part: &str) {
        let dest = dest.trim();
        if dest.is_empty() {
            return;
        }
        let part_size = match parse_size(part, tuifile_core::size::base()) {
            Ok(p) => p,
            Err(e) => {
                self.status_message = Some((e, Severity::Error));
                return;
            }
        };
        let count = part_count(size, part_size);
        if count > MAX_PARTS {
            self.status_message = Some((
                format!(
                    "The split makes {count} parts. The maximum is {MAX_PARTS}. Use a larger part size"
                ),
                Severity::Error,
            ));
            return;
        }
        let active_dir = tab_local_dir(self.panels[self.active].tab());
        self.push_job(Job {
            spec: JobSpec::Split {
                source,
                dest: active_dir.join(expand_home(dest)),
                part_size,
            },
            source: self.job_source(),
            select: None,
        });
    }

    /// Open the dialog of the menu choice "Combine files". The cursor is
    /// on a part (`name.001`) or on the checksum file (`name.blake3`).
    fn open_combine(&mut self) {
        let tab = self.panels[self.active].tab();
        if !tab.location().is_local() {
            let text = "Combine works only in local directories. Use F5 to copy the parts first";
            self.status_message = Some((text.into(), Severity::Error));
            return;
        }
        let Some(e) = tab.cursor_entry() else {
            return;
        };
        let path = tab.location().path.join(e.name());
        let Some(checksum) = checksum_for(&path).filter(|_| !e.is_dir_like()) else {
            let text = format!(
                "Put the cursor on a part (name.001) or on a checksum file (name.{CHECKSUM_EXT})"
            );
            self.status_message = Some((text, Severity::Error));
            return;
        };
        let name = checksum
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let d = Dialog::form(
            "Combine files",
            vec![
                format!("Combine the parts in \"{name}\" into one file."),
                "The job checks the BLAKE3 checksum of each part and of the file.".into(),
            ],
            vec![Field::new(
                "Target directory:",
                self.split_target_dir().to_string_lossy(),
            )],
            &crate::dialog::OK_CANCEL,
            Purpose::Combine { checksum },
        );
        self.open_dialog(d);
    }

    fn finish_combine(&mut self, checksum: PathBuf, dest: &str) {
        let dest = dest.trim();
        if dest.is_empty() {
            return;
        }
        let active_dir = tab_local_dir(self.panels[self.active].tab());
        self.push_job(Job {
            spec: JobSpec::Combine {
                checksum,
                dest: active_dir.join(expand_home(dest)),
            },
            source: self.job_source(),
            select: None,
        });
    }

    /// Open the dialog of the menu choice "Wipe (secure delete)".
    fn open_secure_delete(&mut self) {
        if !self.panels[self.active].tab().location().is_local() {
            let text = "Secure delete works only in local directories";
            self.status_message = Some((text.into(), Severity::Error));
            return;
        }
        if !self.active_writable() {
            return;
        }
        let paths = self.target_paths();
        if paths.is_empty() {
            return;
        }
        let what = Self::describe(&paths);
        let mut d = Dialog::form(
            "Wipe (secure delete)",
            vec![
                format!("Write over the contents of {what}, then delete permanently?"),
                "You cannot restore the entries.".to_string(),
                "WARNING: secure delete is not reliable on SSDs and flash memory.".to_string(),
                "It does not work on copy-on-write file systems, for example btrfs or zfs."
                    .to_string(),
                "The job does not follow links. It only removes them.".to_string(),
            ],
            vec![Field::new(
                format!(
                    "Number of passes (1 to {MAX_WIPE_PASSES}; the last pass writes zeros, the other passes write random data):"
                ),
                DEFAULT_WIPE_PASSES.to_string(),
            )],
            &DELETE_BUTTONS,
            Purpose::SecureDelete { paths },
        );
        d.tone = Tone::Danger;
        self.open_dialog(d);
    }

    fn finish_secure_delete(&mut self, paths: Vec<PathBuf>, passes: &str) {
        let passes = match passes.trim().parse::<u32>() {
            Ok(n @ 1..=MAX_WIPE_PASSES) => n,
            _ => {
                let text = format!("The number of passes must be 1 to {MAX_WIPE_PASSES}");
                self.status_message = Some((text, Severity::Error));
                return;
            }
        };
        self.push_job(Job {
            spec: JobSpec::SecureDelete { paths, passes },
            source: self.job_source(),
            select: None,
        });
    }

    /// Make the rename dialog for the cursor entry of the active panel.
    /// The result has the location of the entry. It is `None` when the
    /// panel is not writable or has no cursor entry.
    fn rename_dialog(&mut self) -> Option<(Dialog, Location)> {
        if !self.active_writable() {
            return None;
        }
        let tab = self.panels[self.active].tab();
        let e = tab.cursor_entry()?;
        let source = tab.location().join(e.name());
        let (name, purpose) = if tab.location().is_local() {
            let from = tab.location().path.join(e.name());
            let name = from
                .file_name()
                .unwrap_or_else(|| e.name())
                .to_string_lossy()
                .into_owned();
            (name, Purpose::Rename { from })
        } else {
            let name = e.name().to_string_lossy().into_owned();
            (
                name,
                Purpose::VfsRename {
                    from: source.clone(),
                },
            )
        };
        let mut d = Dialog::input("Rename", format!("New name for \"{name}\":"), name, purpose);
        if let Some(i) = &mut d.input {
            i.select_all();
        }
        Some((d, source))
    }

    /// Open the rename dialog for the cursor entry.
    fn open_rename_dialog(&mut self) {
        if let Some((d, _)) = self.rename_dialog() {
            self.open_dialog(d);
        }
    }

    /// Start the inline rename of the cursor entry.
    fn open_rename(&mut self) {
        if let Some((dialog, source)) = self.rename_dialog() {
            self.inline_rename = Some(InlineRename {
                panel: self.active,
                source,
                dialog,
            });
            self.dirty = true;
        }
    }

    /// Do an action of the inline rename.
    fn handle_inline_rename_action(&mut self, action: DialogAction) {
        let Some(ir) = &mut self.inline_rename else {
            return;
        };
        match action {
            DialogAction::Cancel => self.inline_rename = None,
            DialogAction::Confirm => {
                if let Some(ir) = self.inline_rename.take() {
                    // The rename uses the code of the rename dialog.
                    self.finish_dialog(ir.dialog, Some(0));
                }
            }
            DialogAction::Edit(e) => {
                ir.dialog.handle(action);
                self.clip_edit(e);
            }
            other => {
                ir.dialog.handle(other);
            }
        }
        self.dirty = true;
    }

    /// Stop the inline rename when its entry is not the cursor entry
    /// of the active panel.
    fn check_inline_rename(&mut self) {
        let Some(ir) = &self.inline_rename else {
            return;
        };
        if ir.panel != self.active || self.cursor_location().as_ref() != Some(&ir.source) {
            self.inline_rename = None;
            self.dirty = true;
        }
    }

    fn open_make_dir(&mut self) {
        if self.refuse_result_tab(self.active, "You cannot make a directory in a result tab") {
            return;
        }
        if !self.active_writable() {
            return;
        }
        let location = self.panels[self.active].tab().location().clone();
        if !location.is_local() {
            self.open_dialog(Dialog::input(
                "Make directory",
                "Name of the new directory:",
                "",
                Purpose::VfsMakeDir { dir: location },
            ));
            return;
        }
        let dir = location.path;
        self.open_dialog(Dialog::input(
            "Make directory",
            "Name of the new directory:",
            "",
            Purpose::MakeDir { dir },
        ));
    }

    fn open_remove(&mut self, permanent: bool) {
        if !self.active_writable() {
            return;
        }
        if !self.panels[self.active].tab().location().is_local() {
            let targets = self.target_locations();
            if targets.is_empty() {
                return;
            }
            let paths: Vec<PathBuf> = targets.iter().map(|l| l.path.clone()).collect();
            let what = Self::describe(&paths);
            self.open_dialog(Dialog::confirm(
                "Delete",
                vec![
                    format!("Delete {what} permanently?"),
                    "A remote directory has no trash. You cannot restore the entries.".to_string(),
                ],
                &DELETE_BUTTONS,
                Tone::Danger,
                Purpose::VfsDelete { targets },
            ));
            return;
        }
        let paths = self.target_paths();
        if paths.is_empty() {
            return;
        }
        let what = Self::describe(&paths);
        let d = if permanent {
            Dialog::confirm(
                "Delete",
                vec![
                    format!("Delete {what} permanently?"),
                    "You cannot restore the entries.".to_string(),
                ],
                &DELETE_QUEUE_BUTTONS,
                Tone::Danger,
                Purpose::Delete { paths },
            )
        } else {
            Dialog::confirm(
                "Trash",
                vec![format!("Move {what} to the trash?")],
                &crate::dialog::TRASH_BUTTONS,
                Tone::Warn,
                Purpose::Trash { paths },
            )
        };
        self.open_dialog(d);
    }

    /// Mark or unmark the files that match `pattern`. A `;` separates patterns.
    fn mark_pattern(&mut self, on: bool, pattern: &str) {
        let set = match external::pattern_set(pattern) {
            Ok(set) => set,
            Err(e) => {
                self.status_message = Some((format!("Pattern error: {e}"), Severity::Error));
                return;
            }
        };
        let n = self.panels[self.active]
            .tab_mut()
            .mark_matching(on, |name| set.is_match(name));
        let verb = if on { "Marked" } else { "Unmarked" };
        self.status_message = Some((format!("{verb} {n} files"), Severity::Info));
    }

    /// Check a name from an input dialog. Show an error in the status bar
    /// when the name is not valid.
    fn valid_name(&mut self, name: &str) -> bool {
        let problem = if name.is_empty() {
            Some("The name is empty")
        } else if name.contains('/') {
            Some("The name must not contain \"/\"")
        } else if name == "." || name == ".." {
            Some("The name is not valid")
        } else {
            None
        };
        if let Some(p) = problem {
            self.status_message = Some((p.to_string(), Severity::Error));
        }
        problem.is_none()
    }

    /// Do the work of a dialog that starts a command.
    ///
    /// `copy` has the options of the copy and the move dialog.
    fn finish_command_dialog(
        &mut self,
        purpose: Purpose,
        button: Option<usize>,
        text: &str,
        copy: Option<Result<CopyOptions, MaskError>>,
    ) {
        let active_dir = tab_local_dir(self.panels[self.active].tab());
        if let (Purpose::MarkPattern { on }, Some(0)) = (&purpose, button) {
            self.mark_pattern(*on, text);
            return;
        }
        match (&purpose, button) {
            (Purpose::OpenWithCommand { location, mode }, Some(0)) => {
                let command = text.trim().to_string();
                if command.is_empty() {
                    self.status_message = Some(("The command is empty".into(), Severity::Error));
                } else {
                    self.open_with(location.clone(), *mode, command);
                }
                return;
            }
            (Purpose::QuickConnect, Some(0)) => {
                self.quick_connect(text);
                return;
            }
            (Purpose::AssocPattern { index, change }, Some(0)) => {
                self.finish_assoc_pattern(*index, *change, text);
                return;
            }
            (
                Purpose::AssocCommand {
                    index,
                    change,
                    pattern,
                },
                Some(0),
            ) => {
                self.finish_assoc_command(*index, *change, pattern.clone(), text);
                return;
            }
            _ => {}
        }
        if let (Purpose::ViewerSearch, Some(0)) = (&purpose, button) {
            if let Some(v) = &mut self.viewer {
                v.needle = text.to_string();
                v.found = None;
            }
            self.handle_viewer_action(ViewerAction::SearchNext);
            return;
        }
        let now = matches!(
            (&purpose, button),
            (Purpose::Transfer { .. }, Some(2))
                | (Purpose::Delete { .. }, Some(2))
                | (Purpose::Trash { .. }, Some(1))
        );
        let (spec, select) = match (purpose, button) {
            (Purpose::Transfer { mode, sources }, Some(b @ (0..=2))) => {
                // A space at the start or the end is part of a valid name.
                if text.trim().is_empty() {
                    return;
                }
                let copy = match copy.unwrap_or_else(|| Ok(CopyOptions::default())) {
                    Ok(c) => c,
                    Err(e) => {
                        self.status_message = Some((e.to_string(), Severity::Error));
                        return;
                    }
                };
                let dest = active_dir.join(expand_home(text));
                let spec = JobSpec::Transfer {
                    mode,
                    sources,
                    dest,
                    check_content: b == 1,
                    copy,
                };
                (spec, None)
            }
            (Purpose::Extract { mode, sources }, Some(0)) => {
                if text.trim().is_empty() {
                    return;
                }
                let dest = active_dir.join(expand_home(text));
                let spec = JobSpec::Extract {
                    mode,
                    sources,
                    dest,
                };
                (spec, None)
            }
            (
                Purpose::Upload {
                    mode,
                    sources,
                    dest,
                },
                Some(0),
            ) => {
                // A space at the start or the end is part of a valid name.
                if text.trim().is_empty() {
                    return;
                }
                // The path is a path on the server. It is relative to the
                // directory of the target panel.
                let path = dest.path.join(text);
                let dest = Location::new(dest.vfs, path);
                let spec = JobSpec::Upload {
                    mode,
                    sources,
                    dest,
                };
                (spec, None)
            }
            (Purpose::VfsDelete { targets }, Some(1)) => (JobSpec::VfsDelete { targets }, None),
            (Purpose::VfsMakeDir { dir }, Some(0)) => {
                if !self.valid_name(text) {
                    return;
                }
                let spec = JobSpec::VfsMakeDir {
                    path: dir.join(text),
                };
                (spec, Some(OsString::from(text)))
            }
            (Purpose::VfsRename { from }, Some(0)) => {
                if !self.valid_name(text) {
                    return;
                }
                if unchanged_name(&from.path, text) {
                    return;
                }
                let to = from.path.with_file_name(text);
                if to == from.path {
                    return;
                }
                (JobSpec::VfsRename { from, to }, Some(OsString::from(text)))
            }
            (Purpose::Pack { sources }, Some(0)) => {
                let text = text.trim();
                let archive = active_dir.join(expand_home(text));
                let name = archive
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let Some(format) = PackFormat::from_name(&name) else {
                    let text = "Unknown archive format. Use an extension, for example .zip";
                    self.status_message = Some((text.into(), Severity::Error));
                    return;
                };
                let spec = JobSpec::Pack {
                    sources,
                    archive,
                    format,
                };
                (spec, None)
            }
            (Purpose::Delete { paths }, Some(1 | 2)) => (JobSpec::Delete { paths }, None),
            (Purpose::Trash { paths }, Some(0 | 1)) => (JobSpec::Trash { paths }, None),
            (Purpose::MakeDir { dir }, Some(0)) => {
                if !self.valid_name(text) {
                    return;
                }
                let spec = JobSpec::MakeDir {
                    path: dir.join(text),
                };
                (spec, Some(OsString::from(text)))
            }
            (Purpose::Rename { from }, Some(0)) => {
                if !self.valid_name(text) {
                    return;
                }
                // The input shows a name that is not UTF-8 with
                // replacement characters. The unchanged text keeps the name.
                if unchanged_name(&from, text) {
                    return;
                }
                let to = from.with_file_name(text);
                if to == from {
                    return;
                }
                let mut select = OsString::from(text);
                if let Some(s) = self.panels[self.active].tab().location().vfs.search()
                    && let Some(rel) = relative_name(s.start(), &to)
                {
                    // The tab reads the results again after the job. Then
                    // only the old name or the new name exists.
                    select = OsString::from(&*rel);
                    s.add_hits([rel]);
                }
                (JobSpec::Rename { from, to }, Some(select))
            }
            _ => return,
        };
        let placement = if now {
            Placement::Now
        } else {
            Placement::Queue(1)
        };
        let job = Job {
            spec,
            source: self.job_source(),
            select,
        };
        self.push_job_at(job, placement);
    }

    /// Show the result of a job and read the directories again.
    fn job_done(&mut self, job: Job, report: Report) {
        let title = job.spec.title();
        self.status_message = Some(if report.stopped {
            (format!("{title}: stopped"), Severity::Warn)
        } else if report.skipped > 0 {
            (
                format!("{title}: {} skipped", report.skipped),
                Severity::Warn,
            )
        } else {
            (format!("{title}: complete"), Severity::Info)
        });
        if !report.left.is_empty() {
            let mut lines = vec!["These entries keep a temporary name:".to_string()];
            lines.extend(report.left.iter().map(|p| p.display().to_string()));
            self.open_dialog(Dialog::confirm(
                "Multi-rename",
                lines,
                &OK_BUTTON,
                Tone::Danger,
                Purpose::Notice,
            ));
        }
        let clean = !report.stopped && report.skipped == 0;
        let is_source = |tab: &Tab| {
            job.source
                .as_ref()
                .is_some_and(|s| s.tab == tab.id() && s.location == *tab.location())
        };
        for id in 0..2 {
            let active = self.panels[id].active_index();
            for (index, tab) in self.panels[id].tabs_mut().iter_mut().enumerate() {
                if !is_source(tab) {
                    continue;
                }
                if clean {
                    tab.mark_all(false);
                }
                if let (true, Some(name), Some(source)) =
                    (index != active, &job.select, &job.source)
                {
                    // The tab reads its directory when it becomes active.
                    tab.set_job_select(&source.location, name.clone());
                }
            }
            let tab = self.panels[id].tab_mut();
            let select = if is_source(tab) {
                job.select.clone()
            } else {
                None
            }
            .or_else(|| tab.cursor_entry().map(|e| e.name().to_os_string()));
            let generation = tab.reload(select);
            self.spawn_read(id, generation);
        }
    }

    /// The source of a job that the active tab starts.
    fn job_source(&self) -> Option<JobSource> {
        let tab = self.panels[self.active].tab();
        Some(JobSource {
            tab: tab.id(),
            location: tab.location().clone(),
        })
    }

    /// Go to the directory with `index` in the history of the active tab.
    fn go_history(&mut self, index: Option<usize>) {
        let id = self.active;
        match index.and_then(|i| self.panels[id].tab_mut().begin_history(i)) {
            Some(generation) => self.spawn_read(id, generation),
            None => {
                self.status_message = Some(("No more history".into(), Severity::Info));
            }
        }
    }

    /// Do an action in the history menu or in the hotlist menu.
    fn handle_dir_menu_action(&mut self, action: MenuAction) {
        let Some(menu) = &mut self.dir_menu else {
            return;
        };
        let hotlist = menu.kind == DirMenuKind::Hotlist;
        match action {
            MenuAction::Add
                if hotlist && remote_key(self.panels[self.active].tab().location()).is_some() =>
            {
                let text = "The hotlist keeps only local directories";
                self.status_message = Some((text.into(), Severity::Warn));
            }
            MenuAction::Add if hotlist => {
                let path = tab_local_dir(self.panels[self.active].tab());
                let index = match self.hotlist.iter().position(|p| *p == path) {
                    Some(i) => i,
                    None => {
                        self.hotlist.push(path);
                        self.hotlist.len() - 1
                    }
                };
                menu.set_items(self.hotlist.clone(), index);
            }
            MenuAction::Remove if hotlist => {
                let i = menu.list.selected;
                if i < self.hotlist.len() {
                    self.hotlist.remove(i);
                    menu.set_items(self.hotlist.clone(), i);
                }
            }
            MenuAction::Add | MenuAction::Remove => {}
            _ => match menu.list.handle(action) {
                MenuOutcome::Open => {}
                MenuOutcome::Revert => self.dir_menu = None,
                MenuOutcome::Keep => {
                    let menu = self.dir_menu.take();
                    let Some(menu) = menu else { return };
                    let Some(path) = menu.selected().cloned() else {
                        return;
                    };
                    if menu.kind == DirMenuKind::History {
                        self.go_history(menu.indices.get(menu.list.selected).copied());
                    } else {
                        self.navigate(Some((Location::local(path), None)));
                    }
                }
            },
        }
    }

    /// Do an action in the theme menu. Each move shows the selected theme.
    fn handle_menu_action(&mut self, action: MenuAction) {
        if self.dir_menu.is_some() {
            return self.handle_dir_menu_action(action);
        }
        if self.connect_menu.is_some() {
            return self.handle_connect_menu_action(action);
        }
        if self.open_menu.is_some() {
            return self.handle_open_menu_action(action);
        }
        if self.assoc_menu.is_some() {
            return self.handle_assoc_action(action);
        }
        let Some(menu) = &mut self.theme_menu else {
            return;
        };
        let index = match menu.handle(action) {
            MenuOutcome::Open => menu.selected,
            MenuOutcome::Keep => {
                let i = menu.selected;
                self.theme_menu = None;
                i
            }
            MenuOutcome::Revert => {
                let i = menu.original;
                self.theme_menu = None;
                i
            }
        };
        if let Some(t) = self.themes.get(index).cloned()
            && t.name != self.theme_name
        {
            self.set_theme(&t);
        }
    }

    /// The text of the key that runs an action in the panels. It is empty
    /// when no key runs the action.
    pub fn key_label(&self, action: Action) -> String {
        self.keymap.key_label(action)
    }

    /// The area of the open menu of the menu bar.
    pub fn menu_bar_layout(&self) -> Option<DropLayout> {
        let bar = self.menu_bar.as_ref()?;
        let keys = bar
            .current()
            .items
            .iter()
            .map(|i| self.key_label(i.action).chars().count())
            .max()
            .unwrap_or(0);
        Some(DropLayout::new(self.screen, bar, keys))
    }

    /// Do an action in the menu bar. An item closes the bar and then
    /// runs its action.
    fn handle_menu_bar_action(&mut self, action: MenuBarAction) {
        if let MenuBarAction::Open(i) = action {
            self.menu_bar.get_or_insert_with(MenuBar::new).open(i);
            return;
        }
        let Some(bar) = &mut self.menu_bar else {
            return;
        };
        let mut run = false;
        match action {
            MenuBarAction::Left => bar.left(),
            MenuBarAction::Right => bar.right(),
            MenuBarAction::Up => bar.up(),
            MenuBarAction::Down => bar.down(),
            MenuBarAction::Home => bar.home(),
            MenuBarAction::End => bar.end(),
            MenuBarAction::Confirm => run = true,
            MenuBarAction::Close => self.menu_bar = None,
            MenuBarAction::Click(i) => {
                bar.item = i;
                run = true;
            }
            MenuBarAction::Letter(c) => {
                if let Some(i) = bar.item_for_letter(c) {
                    bar.item = i;
                    run = true;
                }
            }
            MenuBarAction::Open(_) => {}
        }
        if run {
            self.run_menu_bar_item();
        }
    }

    /// Close the menu bar. Run the action of the selected item.
    fn run_menu_bar_item(&mut self) {
        let Some(bar) = self.menu_bar.take() else {
            return;
        };
        if let Some(action) = bar.action() {
            self.handle_action(action);
        }
    }

    /// Open the help screen. It lists the keys of the keymaps that the
    /// program uses now.
    fn open_help(&mut self) {
        let groups = [
            ("Panels", vec![&self.keymap]),
            ("Viewer", vec![&self.viewer_keys]),
            ("Command line", vec![&self.command_keys]),
            ("Dialogs", vec![&self.dialog_keys]),
            ("Menus", vec![&self.menu_keys, &self.menu_bar_keys]),
            ("Multi-rename", vec![&self.rename_keys]),
            ("Inline rename", vec![&self.inline_rename_keys]),
            ("Quick filter", vec![&self.filter_keys]),
            ("Help screen", vec![&self.help_keys]),
            ("Job list", vec![&self.job_list_keys]),
            ("Synchronization preview", vec![&self.sync_keys]),
        ];
        let mut help = Help::new(&groups);
        help.set_page(ui::help_rows(self.screen));
        self.help = Some(help);
    }

    /// Do an action in the job list.
    fn handle_job_list_action(&mut self, action: JobListAction) {
        let Some(list) = &mut self.job_list else {
            return;
        };
        let id = list.selected(self.jobs.jobs());
        match action {
            JobListAction::Close => {
                self.job_list = None;
                // The progress dialog stays hidden after the job list.
                self.progress_hidden = true;
            }
            JobListAction::Pause => {
                if let Some(id) = id {
                    self.jobs.toggle_pause(id);
                }
            }
            JobListAction::Stop => {
                if let Some(id) = id {
                    self.jobs.stop(id, &self.tx);
                }
            }
            JobListAction::MoveUp | JobListAction::MoveDown => {
                let delta = if action == JobListAction::MoveUp {
                    -1
                } else {
                    1
                };
                if let Some(id) = id
                    && !self.jobs.move_job(id, delta, &self.tx)
                {
                    self.job_list_refused(id);
                }
            }
            JobListAction::NextQueue => {
                if let Some(id) = id {
                    let next = self.jobs.get(id).map(|j| j.placement.next());
                    if !next.is_some_and(|p| self.jobs.set_placement(id, p, &self.tx)) {
                        self.job_list_refused(id);
                    }
                }
            }
            _ => list.navigate(self.jobs.jobs(), action),
        }
        self.show_question();
        self.dirty = true;
    }

    /// Tell the user why a job cannot move.
    fn job_list_refused(&mut self, id: JobId) {
        if self.jobs.get(id).is_some_and(|j| j.is_started()) {
            self.status_message = Some((
                "The job started. Only a job that waits can move".into(),
                Severity::Warn,
            ));
        }
    }

    /// Do an action in the help screen.
    fn handle_help_action(&mut self, action: HelpAction) {
        if action == HelpAction::Close {
            self.help = None;
        } else if let Some(h) = &mut self.help {
            h.handle(action);
        }
    }

    /// Show the version of the program and the path of the config file.
    fn open_about(&mut self) {
        let config = self
            .config_path
            .as_ref()
            .map_or_else(|| "none".to_string(), |p| p.display().to_string());
        self.open_dialog(Dialog::confirm(
            "About tuifile",
            vec![
                format!("tuifile {}", env!("CARGO_PKG_VERSION")),
                format!("Config file: {config}"),
            ],
            &OK_BUTTON,
            Tone::Normal,
            Purpose::Notice,
        ));
    }

    /// Change the state for an input of the frontend.
    pub fn handle_input(&mut self, input: Input) {
        match input {
            Input::Key(key) => {
                if !self.dialogs.is_empty() || self.progress_visible() {
                    if let Some(Action::Dialog(a)) = self.dialog_keys.dialog_action(&key) {
                        self.status_message = None;
                        self.handle_dialog_action(a);
                        self.dirty = true;
                    }
                } else if self.help.is_some() {
                    if let Some(action) = self.help_keys.help_action(&key) {
                        self.handle_action(action);
                    }
                } else if self.job_list.is_some() {
                    if let Some(action) = self.job_list_keys.action(&key) {
                        self.handle_action(action);
                    }
                } else if self.menu_bar.is_some() {
                    if let Some(action) = self.menu_bar_keys.menu_bar_action(&key) {
                        self.handle_action(action);
                    }
                } else if self.theme_menu.is_some()
                    || self.dir_menu.is_some()
                    || self.connect_menu.is_some()
                    || self.open_menu.is_some()
                    || self.assoc_menu.is_some()
                {
                    if let Some(action) = self.menu_keys.action(&key) {
                        self.handle_action(action);
                    }
                } else if self.viewer.is_some() {
                    if let Some(action) = self.viewer_keys.action(&key) {
                        self.handle_action(action);
                    }
                } else if self.syncview.is_some() {
                    if let Some(action) = self.sync_keys.action(&key) {
                        self.handle_action(action);
                    }
                } else if self.multi_rename.is_some() {
                    if let Some(action) = self.rename_keys.multi_rename_action(&key) {
                        self.handle_action(action);
                    }
                } else if self.inline_rename.is_some() {
                    if let Some(action) = self.inline_rename_keys.inline_rename_action(&key) {
                        self.handle_action(action);
                    }
                } else if self.panels[self.active].tab().filter_open() {
                    if let Some(action) = self.filter_keys.filter_action(&key) {
                        self.handle_action(action);
                    }
                } else if !self.command.text().is_empty()
                    && let Some(action) = self.command_keys.action(&key)
                {
                    self.handle_action(action);
                } else if let Some(c) =
                    keymap::text_char(&key).filter(|_| !self.command.text().is_empty())
                {
                    self.handle_action(Action::CommandLine(DialogAction::Char(c)));
                } else if let Some(action) = self.keymap.action(&key) {
                    self.handle_action(action);
                } else if let Some(c) = keymap::text_char(&key) {
                    self.handle_action(Action::CommandLine(DialogAction::Char(c)));
                }
            }
            Input::Mouse(m) => self.handle_mouse(m, std::time::Instant::now()),
            Input::Resize { cols, rows } => self.set_screen_size(cols, rows),
            Input::Close => {
                self.request_quit();
                self.dirty = true;
            }
            Input::Paste(text) => self.terminal_paste(&text),
            Input::Drop {
                target,
                paths,
                mode,
            } => self.handle_drop(target, paths, mode),
        }
        self.check_inline_rename();
        self.stop_unseen_searches();
        self.sync_follow();
        self.sync_preview(preview::DEBOUNCE);
    }

    /// The location of the cursor entry of the active panel. The row
    /// `..` gives `None`.
    fn cursor_location(&self) -> Option<Location> {
        let tab = self.panels[self.active].tab();
        let e = tab.cursor_entry()?;
        Some(tab.location().join(e.name()))
    }

    /// Send a message to the viewer. Show an error in the status bar
    /// when the viewer cannot start.
    fn send_to_viewer(&mut self, message: Message) -> bool {
        match self.view_link.send(message, &self.viewer_colors, &self.tx) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("viewer: {e}");
                self.status_message = Some((e, Severity::Error));
                false
            }
        }
    }

    /// Run a clipboard function in a blocking task. Send its message to
    /// the status bar.
    fn clipboard_task(&self, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let message = match f() {
                Ok(text) => (text, Severity::Info),
                Err(e) => (e, Severity::Error),
            };
            let _ = tx.send(AppEvent::Notice { message });
        });
    }

    /// Put the target entries in the clipboard. With `cut`, a paste
    /// moves them.
    fn clip_copy(&mut self, cut: bool) {
        if !self.panels[self.active].tab().location().is_local() {
            self.status_message = Some((
                "The clipboard takes only local files. Use Alt+C to copy the paths".into(),
                Severity::Error,
            ));
            return;
        }
        let paths = self.target_paths();
        if paths.is_empty() {
            return;
        }
        let text = format!(
            "{} {} to the clipboard",
            if cut { "Cut" } else { "Copied" },
            Self::describe(&paths)
        );
        let files = ClipFiles { cut, paths };
        self.clipboard_task(move || clipboard::copy_files(&files).map(|()| text));
    }

    /// Put the full paths of the target entries in the clipboard.
    fn copy_paths(&mut self) {
        let tab = self.panels[self.active].tab();
        let lines: Vec<String> = tab
            .target_entries()
            .iter()
            .map(|e| tab.location().join(e.name()).display())
            .collect();
        if lines.is_empty() {
            return;
        }
        let text = format!("Copied {} paths to the clipboard", lines.len());
        self.clipboard_task(move || clipboard::copy_text(lines.join("\n")).map(|()| text));
    }

    /// Read the files of the clipboard in a blocking task.
    fn clip_paste(&mut self) {
        if self.refuse_result_tab(self.active, "You cannot paste into a result tab") {
            return;
        }
        if !self.active_writable() {
            return;
        }
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let result = clipboard::paste_files();
            let _ = tx.send(AppEvent::Pasted { result });
        });
    }

    /// Open the copy or move dialog for the files of the clipboard. The
    /// target is the directory of the active panel.
    fn pasted(&mut self, result: Result<ClipFiles, String>) {
        let files = match result {
            Ok(f) => f,
            Err(e) => {
                self.status_message = Some((e, Severity::Error));
                return;
            }
        };
        if !self.active_writable() {
            return;
        }
        let mode = if files.cut { Mode::Move } else { Mode::Copy };
        let location = self.panels[self.active].tab().location().clone();
        self.open_import(location, files.paths, mode, " from the clipboard");
    }

    /// Start or stop follow mode.
    fn toggle_follow(&mut self) {
        self.follow = !self.follow;
        self.followed = None;
        self.cancel_remote_view();
        if self.follow {
            self.sync_follow();
            if self.follow {
                self.status_message = Some(("Follow mode is on".into(), Severity::Info));
            }
        } else {
            self.status_message = Some(("Follow mode is off".into(), Severity::Info));
        }
    }

    /// In follow mode, show the cursor entry in the viewer when it
    /// changed.
    fn sync_follow(&mut self) {
        if !self.follow || self.quit {
            return;
        }
        let location = self.cursor_location();
        let key = location
            .as_ref()
            .map(|l| (l.vfs.id().to_string(), l.path.clone()));
        if key.is_some() && key == self.followed {
            return;
        }
        if key.is_none() && self.followed.is_none() && self.view_link.is_running() {
            return;
        }
        self.cancel_remote_view();
        let chain = location.as_ref().and_then(Chain::from_location);
        if chain.is_none()
            && let Some(remote) = location.filter(|l| remote_key(l).is_some())
        {
            self.followed = key;
            self.request_remote_view(remote, false);
            return;
        }
        let message = match chain {
            Some(location) => Message::Show {
                location,
                focus: false,
            },
            None => Message::Clear,
        };
        if self.send_to_viewer(message) {
            self.followed = key;
        } else {
            self.follow = false;
        }
    }

    /// When the preview panel is on, show the cursor entry of the active
    /// panel in it. A new entry starts a read in a background task after
    /// `delay`. The task of an older entry stops.
    fn sync_preview(&mut self, delay: Duration) {
        if !self.preview.on || self.quit {
            return;
        }
        let tab = self.panels[self.active].tab();
        let entry = tab.cursor_entry();
        let location = entry.map(|e| tab.location().join(e.name()));
        let target = entry.zip(location.as_ref()).map(|(e, l)| (l, e));
        let Some(generation) = self.preview.retarget(target) else {
            return;
        };
        let (Some(location), Some(dir_like)) = (location, entry.map(Entry::is_dir_like)) else {
            return;
        };
        let tx = self.tx.clone();
        let handle = tokio::spawn(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            let body = preview::load(&location, dir_like, generation).await;
            let _ = tx.send(AppEvent::PreviewLoaded { generation, body });
        });
        self.preview.set_task(handle.abort_handle());
    }

    /// Show the cursor entry in the viewer and give it the keyboard focus.
    fn view_focused(&mut self) {
        let Some(location) = self.cursor_location() else {
            return;
        };
        self.cancel_remote_view();
        let key = (location.vfs.id().to_string(), location.path.clone());
        let Some(chain) = Chain::from_location(&location) else {
            if remote_key(&location).is_some() {
                self.followed = Some(key);
                self.request_remote_view(location, true);
            }
            return;
        };
        if self.send_to_viewer(Message::Show {
            location: chain,
            focus: true,
        }) {
            self.followed = Some(key);
        }
    }

    /// Change the state for a mouse input. `now` is the time of the input.
    /// True when the pointer is on a name that is too long for its column.
    fn marquee_active(&self) -> bool {
        let Some(h) = self.hover else {
            return false;
        };
        if self.viewer.is_some()
            || self.help.is_some()
            || self.job_list.is_some()
            || self.syncview.is_some()
            || self.multi_rename.is_some()
        {
            return false;
        }
        let Some(areas) = ui::Areas::new(self.screen) else {
            return false;
        };
        if self.preview.on && h.panel != self.active {
            return false;
        }
        let tab = self.panels[h.panel].tab();
        match tab.row(h.row) {
            Some(crate::panel::Row::Entry(e)) => ui::name_overflows(
                e,
                usize::from(areas.lists[h.panel].width),
                self.icons,
                &self.panel_config,
            ),
            _ => false,
        }
    }

    /// Put the text cursor of a dialog input at a click. A double click
    /// selects a word. A click in a field of a form moves the focus to it.
    fn click_dialog_text(
        &mut self,
        layout: &ui::DialogLayout,
        index: usize,
        col: u16,
        double: bool,
    ) {
        let Some(area) = layout.inputs.get(index).copied() else {
            return;
        };
        let Some(d) = self.dialogs.last_mut() else {
            return;
        };
        if !d.fields.is_empty() {
            d.focus = index;
            if d.fields.get(index).is_some_and(Field::is_toggle) {
                d.toggle(index);
                self.dirty = true;
                return;
            }
        }
        let secret = d.focused_input_secret();
        let Some(input) = d.focused_input_mut() else {
            return;
        };
        let column = usize::from(col.saturating_sub(area.x));
        let pos = ui::input_position(input, secret, usize::from(area.width), column);
        if double {
            input.select_word(pos);
        } else {
            input.set_cursor(pos, false);
        }
        self.text_drag = Some(index);
        self.dirty = true;
    }

    /// Extend the text selection of a dialog input to the mouse.
    fn drag_dialog_text(&mut self, m: MouseInput) {
        let Some(index) = self.text_drag else {
            return;
        };
        let Some(d) = self.dialogs.last_mut() else {
            return;
        };
        let layout = ui::DialogLayout::new(self.screen, d);
        let Some(area) = layout.inputs.get(index).copied() else {
            return;
        };
        let secret = d.focused_input_secret();
        let Some(input) = d.focused_input_mut() else {
            return;
        };
        let column = usize::from(m.col.saturating_sub(area.x));
        let pos = ui::input_position(input, secret, usize::from(area.width), column);
        input.set_cursor(pos, true);
        self.dirty = true;
    }

    /// The text cells of the inline rename on the screen.
    fn inline_rename_area(&self) -> Option<Rect> {
        let ir = self.inline_rename.as_ref()?;
        let areas = ui::Areas::new(self.screen)?;
        let list = *areas.lists.get(ir.panel)?;
        ui::inline_rename_cell(list, self.panels[ir.panel].tab(), &self.panel_view())
    }

    /// Give a mouse input to the inline rename. A click in the name cell
    /// moves the text cursor, a double click selects a word and a drag
    /// selects text. A click outside the cell stops the rename. Return
    /// true when the inline rename used the input.
    fn mouse_inline_rename(&mut self, m: MouseInput, now: std::time::Instant) -> bool {
        let area = self.inline_rename_area();
        let inside = area.is_some_and(|a| a.contains(ratatui::layout::Position::new(m.col, m.row)));
        match m.kind {
            MouseKind::Left if inside => {
                let double = self.clicks.click(m.col, m.row, now);
                self.inline_text_at(m.col, |input, pos| {
                    if double {
                        input.select_word(pos);
                    } else {
                        input.set_cursor(pos, false);
                    }
                });
                self.inline_drag = true;
                true
            }
            MouseKind::LeftDrag if self.inline_drag => {
                self.inline_text_at(m.col, |input, pos| input.set_cursor(pos, true));
                true
            }
            MouseKind::LeftUp if self.inline_drag => {
                self.inline_drag = false;
                true
            }
            MouseKind::Left | MouseKind::Right => {
                self.inline_rename = None;
                self.inline_drag = false;
                false
            }
            _ => false,
        }
    }

    /// Call `f` with the text input of the inline rename and the text
    /// position at the screen column `col`.
    fn inline_text_at(&mut self, col: u16, f: impl FnOnce(&mut TextInput, usize)) {
        let Some(area) = self.inline_rename_area() else {
            return;
        };
        let Some(input) = self
            .inline_rename
            .as_mut()
            .and_then(|ir| ir.dialog.input.as_mut())
        else {
            return;
        };
        let column = usize::from(col.saturating_sub(area.x));
        let pos = ui::input_position(input, false, usize::from(area.width), column);
        f(input, pos);
    }

    fn handle_mouse(&mut self, m: MouseInput, now: std::time::Instant) {
        if self.inline_rename.is_some() && self.mouse_inline_rename(m, now) {
            self.dirty = true;
            return;
        }
        if m.kind == MouseKind::Left {
            // A new push of the button ends an old drag.
            self.entry_drag = None;
            self.text_drag = None;
        }
        if !self.dialogs.is_empty() || self.progress_visible() {
            if m.kind == MouseKind::LeftUp {
                self.text_drag = None;
                return;
            }
            if m.kind == MouseKind::LeftDrag {
                self.drag_dialog_text(m);
                return;
            }
            if m.kind != MouseKind::Left {
                return;
            }
            let layout = match (self.dialogs.last(), self.jobs.running()) {
                (Some(d), _) => ui::DialogLayout::new(self.screen, d),
                (None, Some(r)) => {
                    let others = self.jobs.jobs().len().saturating_sub(1);
                    let d = ui::progress_dialog(r, others, self.progress_selected);
                    ui::DialogLayout::new(self.screen, &d)
                }
                (None, None) => return,
            };
            if let Some(i) = layout.input_at(m.col, m.row) {
                let double = self.clicks.click(m.col, m.row, now);
                self.click_dialog_text(&layout, i, m.col, double);
                return;
            }
            if let Some(i) = layout.button_at(m.col, m.row) {
                self.status_message = None;
                self.handle_dialog_action(DialogAction::Push(i));
                self.dirty = true;
            }
            return;
        }
        if self.help.is_some() {
            let delta = match m.kind {
                MouseKind::WheelUp => -3,
                MouseKind::WheelDown => 3,
                _ => return,
            };
            self.handle_action(Action::Help(HelpAction::Scroll(delta)));
            return;
        }
        if self.job_list.is_some() {
            let action = match m.kind {
                MouseKind::WheelUp => JobListAction::Up,
                MouseKind::WheelDown => JobListAction::Down,
                MouseKind::Left => {
                    match ui::job_list_row(self.screen, self.jobs.jobs().len(), m.col, m.row) {
                        Some(row) => JobListAction::Select(row),
                        None => return,
                    }
                }
                _ => return,
            };
            self.handle_action(Action::JobList(action));
            return;
        }
        if self.syncview.is_some() {
            let action = match m.kind {
                MouseKind::WheelUp => SyncViewAction::Scroll(-3),
                MouseKind::WheelDown => SyncViewAction::Scroll(3),
                MouseKind::Left => match ui::sync_row_at(self.screen, m.col, m.row) {
                    Some(place) => SyncViewAction::Select(place),
                    None => return,
                },
                _ => return,
            };
            self.handle_action(Action::SyncView(action));
            return;
        }
        if self.menu_bar.is_some() {
            if m.kind == MouseKind::Left {
                let bar_row = ui::Areas::new(self.screen).map_or(0, |a| a.menu.y);
                let title = (m.row == bar_row)
                    .then(|| menubar::title_at(m.col))
                    .flatten();
                let item = self.menu_bar_layout().and_then(|l| {
                    let len = self.menu_bar.map_or(0, |b| b.current().items.len());
                    l.item_at(m.col, m.row, len)
                });
                if let Some(i) = title {
                    self.handle_action(Action::MenuBarNav(MenuBarAction::Open(i)));
                } else if let Some(i) = item {
                    self.handle_action(Action::MenuBarNav(MenuBarAction::Click(i)));
                } else {
                    self.menu_bar = None;
                }
            }
            return;
        }
        let wide = |list: &ThemeMenu| {
            (
                MenuLayout::with_width(self.screen, list, crate::menu::DIR_MENU_WIDTH),
                list.len,
            )
        };
        let menu_state = if let Some(d) = &self.dir_menu {
            Some(wide(&d.list))
        } else if let Some(c) = &self.connect_menu {
            Some(wide(&c.list))
        } else if let Some(o) = &self.open_menu {
            Some(wide(&o.list))
        } else if let Some(a) = &self.assoc_menu {
            Some(wide(&a.list))
        } else {
            self.theme_menu
                .as_ref()
                .map(|m| (MenuLayout::new(self.screen, m), m.len))
        };
        if let Some((layout, len)) = menu_state {
            let wheel = match m.kind {
                MouseKind::WheelUp => Some(MenuAction::Up),
                MouseKind::WheelDown => Some(MenuAction::Down),
                _ => None,
            };
            if let Some(a) = wheel {
                self.handle_action(Action::Menu(a));
            } else if m.kind == MouseKind::Left {
                let double = self.clicks.click(m.col, m.row, now);
                if let Some(i) = layout.theme_at(m.col, m.row, len) {
                    self.handle_action(Action::Menu(MenuAction::Select(i)));
                    if double {
                        self.handle_action(Action::Menu(MenuAction::Confirm));
                    }
                }
            }
            return;
        }
        if self.viewer.is_none() && self.multi_rename.is_some() {
            return self.handle_rename_mouse(m);
        }
        if self.viewer.is_some() {
            let bar = ui::viewer_key_bar(self.screen);
            let action = match m.kind {
                MouseKind::WheelUp => {
                    Some(Action::Viewer(ViewerAction::Scroll(-mouse::WHEEL_ROWS)))
                }
                MouseKind::WheelDown => {
                    Some(Action::Viewer(ViewerAction::Scroll(mouse::WHEEL_ROWS)))
                }
                MouseKind::Left if m.row == bar.y && bar.height > 0 => {
                    ui::function_key_at(m.col, bar.width).map(|n| Action::FunctionKey(n + 1))
                }
                _ => None,
            };
            if let Some(a) = action {
                self.handle_action(a);
            }
            return;
        }
        let Some(areas) = ui::Areas::new(self.screen) else {
            return;
        };
        if m.kind == MouseKind::Left && m.row == areas.menu.y {
            if let Some(i) = menubar::title_at(m.col) {
                self.handle_action(Action::MenuBarNav(MenuBarAction::Open(i)));
            }
            return;
        }
        if self.preview.on && areas.panels[1 - self.active].contains((m.col, m.row).into()) {
            match m.kind {
                MouseKind::WheelUp => self.handle_action(Action::PreviewScroll(-mouse::WHEEL_ROWS)),
                MouseKind::WheelDown => {
                    self.handle_action(Action::PreviewScroll(mouse::WHEEL_ROWS))
                }
                MouseKind::RightUp => self.mark_drag = None,
                _ => {}
            }
            return;
        }
        if m.kind == MouseKind::Move {
            let tabs = [self.panels[0].tab(), self.panels[1].tab()];
            let target = mouse::row_target(&areas, tabs, m);
            if target != self.hover.map(|h| (h.panel, h.row)) {
                self.hover = target.map(|(panel, row)| mouse::Hover {
                    panel,
                    row,
                    since: now,
                });
                self.dirty = true;
            }
            return;
        }
        let double = m.kind == MouseKind::Left && self.clicks.click(m.col, m.row, now);
        if self.handle_entry_drag(m) {
            return;
        }
        let tabs = [self.panels[0].tab(), self.panels[1].tab()];
        let target = mouse::row_target(&areas, tabs, m);
        match m.kind {
            MouseKind::RightUp => {
                self.mark_drag = None;
                return;
            }
            MouseKind::RightDrag => {
                if let (Some(d), Some((panel, row))) = (self.mark_drag, target)
                    && d.panel == panel
                    && d.row != row
                {
                    self.mark_drag = Some(mouse::MarkDrag { row, ..d });
                    self.handle_action(Action::MarkRows {
                        panel,
                        from: d.row,
                        to: row,
                        on: d.on,
                    });
                }
                return;
            }
            _ => {}
        }
        if let Some(action) = mouse::action(&areas, tabs, &self.panel_config, m, double) {
            self.handle_action(action);
        }
        if m.kind == MouseKind::Left {
            self.begin_entry_drag(target.filter(|_| !double), m);
        }
        if m.kind == MouseKind::Right {
            self.mark_drag = target.map(|(panel, row)| mouse::MarkDrag {
                panel,
                on: self.panels[panel].tab().is_marked(row),
                row,
            });
        }
    }

    /// Run the event loop until the user quits.
    ///
    /// `input` gives the inputs of the frontend. `terminal` draws the
    /// screen. The loop draws only when the state changes. The caller
    /// closes the frontend after the loop ends.
    pub async fn run<B: Backend>(
        &mut self,
        terminal: &mut Terminal<B>,
        mut input: InputStream,
        mut rx: mpsc::UnboundedReceiver<AppEvent>,
    ) -> anyhow::Result<()> {
        let size = terminal.size()?;
        self.set_screen_size(size.width, size.height);
        self.start();
        while !self.quit {
            if self.dirty {
                terminal.draw(|f| ui::draw(f, self))?;
                self.dirty = false;
                if !self.first_frame_logged {
                    self.first_frame_logged = true;
                    tracing::info!(
                        "first frame in {} ms",
                        crate::process_start().elapsed().as_millis()
                    );
                }
            }
            tokio::select! {
                ev = input.next() => match ev {
                    Some(Ok(ev)) => self.handle_input(ev),
                    Some(Err(e)) => return Err(e.into()),
                    None => break,
                },
                Some(msg) = rx.recv() => self.handle_app_event(msg),
                // While a job runs, wake for the delay of the progress dialog.
                () = tokio::time::sleep(crate::ops::PROGRESS_DELAY / 2),
                    if self.jobs.running().is_some() => self.dirty = true,
                // While the pointer is on a long name, wake for the next step of the scroll.
                () = tokio::time::sleep(ui::MARQUEE_STEP),
                    if self.marquee_active() => self.dirty = true,
            }
            if let Some(ext) = self.external.take() {
                // A graphical editor has its own window. It does not get the terminal.
                let gui_edit = matches!(&ext, External::Edit { path }
                    if self.programs.is_gui_editor(&self.programs.editor(path)));
                let gui_open = match &ext {
                    External::Open { path } => !self.programs.open_argv(path).1,
                    External::OpenWith { path, command } => {
                        !self.programs.open_with_argv(command, path).1
                    }
                    _ => false,
                };
                if self.terminal_mode && !gui_edit && !gui_open {
                    // Drop the input stream first, so that it does not read
                    // the keys of the program.
                    drop(input);
                    crate::terminal::suspend();
                    let message = Self::run_suspended(ext, self.programs.clone()).await;
                    crate::terminal::resume()?;
                    input = terminal_input();
                    terminal.clear()?;
                    let _ = self.tx.send(AppEvent::ExternalDone { message });
                } else {
                    self.spawn_external(ext);
                }
                self.dirty = true;
            }
        }
        self.view_link.quit();
        if let Some(task) = self.instance_task.take() {
            task.abort();
        }
        self.close_connections().await;
        // Give the task time to send the message before the runtime stops.
        tokio::task::yield_now().await;
        Ok(())
    }
}

/// True when `text` is the name of `path` as the rename dialog shows it.
fn unchanged_name(path: &Path, text: &str) -> bool {
    path.file_name()
        .is_some_and(|n| n.to_string_lossy() == text)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    async fn settle(app: &mut App, rx: &mut mpsc::UnboundedReceiver<AppEvent>) {
        while app
            .panels
            .iter()
            .any(|p| p.tab().is_loading() || p.tab().is_sorting())
        {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
    }

    #[test]
    fn terminal_paste_of_paths_is_a_drop() {
        let input = Input::from_crossterm(Event::Paste("'/a b' /c".into()));
        assert_eq!(input, Some(Input::Paste("'/a b' /c".into())));
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        app.handle_input(Input::Paste("ls -l".into()));
        assert_eq!(app.command.text(), "ls -l");
    }

    #[test]
    fn terminal_paste_goes_to_the_dialog_input() {
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        app.open_dialog(Dialog::input(
            "Rename",
            "New name:",
            "a.txt",
            Purpose::Rename {
                from: PathBuf::from("/a.txt"),
            },
        ));
        app.handle_input(Input::Paste("/b c\n".into()));
        assert_eq!(app.dialogs.last().map(Dialog::text), Some("a.txt/b c"));
        assert_eq!(app.command.text(), "");
    }

    #[test]
    fn copy_and_paste_between_dialogs_without_a_clipboard() {
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        let rename = |name: &str| {
            Dialog::input(
                "Rename",
                "New name:",
                name,
                Purpose::Rename {
                    from: PathBuf::from("/x"),
                },
            )
        };
        app.open_dialog(rename("first.txt"));
        app.handle_dialog_action(DialogAction::Edit(EditAction::Copy));
        assert_eq!(app.text_clip.as_deref(), Some("first.txt"));
        app.dialogs.clear();
        app.open_dialog(rename("second.txt"));
        app.handle_dialog_action(DialogAction::Edit(EditAction::SelectAll));
        app.pasted_text(Err("Cannot use the clipboard".into()));
        assert_eq!(app.dialogs.last().map(Dialog::text), Some("first.txt"));
    }

    #[test]
    fn secret_text_is_not_copied() {
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        let mut d = Dialog::secret_input("Password", "Password:", Purpose::Secret);
        if let Some(i) = d.focused_input_mut() {
            i.insert_str("hunter2");
        }
        app.open_dialog(d);
        app.handle_dialog_action(DialogAction::Edit(EditAction::Copy));
        assert_eq!(app.text_clip, None);
    }

    #[test]
    fn quit_sets_flag() {
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        app.dirty = false;
        app.handle_action(Action::Quit);
        assert!(app.quit);
        assert!(app.dirty);
    }

    fn open_request(paths: &[&std::path::Path], new_tab: bool) -> OpenPaths {
        OpenPaths::resolve(OpenRequest {
            paths: paths
                .iter()
                .map(|p| tuifile_core::ipc::WirePath::new(p))
                .collect(),
            new_tab,
            ..Default::default()
        })
    }

    #[tokio::test]
    async fn start_option_p_without_paths_sets_the_panel() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = std::fs::canonicalize(dir.path()).expect("canonicalize");
        std::fs::create_dir_all(d.join("l")).expect("mkdir");
        std::fs::create_dir_all(d.join("r")).expect("mkdir");
        for (saved, wanted) in [
            (Side::Left, PanelSide::Right),
            (Side::Right, PanelSide::Left),
        ] {
            let saved_state = SavedState {
                left: Some(d.join("l")),
                right: Some(d.join("r")),
                active: saved,
                ..Default::default()
            };
            let plan = crate::state::plan_start(Some(&saved_state), None, &d, Path::is_dir);
            let request = OpenRequest {
                active: Some(wanted),
                ..Default::default()
            };
            let open = OpenPaths::for_start(request).expect("request");
            let (mut app, mut rx) = App::from_plan(&plan);
            app.start_paths = open;
            app.start();
            settle(&mut app, &mut rx).await;
            let index = usize::from(wanted == PanelSide::Right);
            assert_eq!(app.active, index, "saved {saved:?}");
            assert_eq!(app.panels[0].tab().location().path, d.join("l"));
            assert_eq!(app.panels[1].tab().location().path, d.join("r"));
        }
        assert!(
            OpenPaths::for_start(OpenRequest::default())
                .expect("empty")
                .is_none()
        );
    }

    #[tokio::test]
    async fn start_paths_open_dirs_and_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = std::fs::canonicalize(dir.path()).expect("canonicalize");
        std::fs::create_dir_all(d.join("a")).expect("mkdir");
        std::fs::create_dir_all(d.join("b")).expect("mkdir");
        std::fs::write(d.join("b/f.txt"), b"x").expect("write");
        let (mut app, mut rx) = App::new(d.clone());
        app.start_paths = Some(open_request(&[&d.join("a"), &d.join("b/f.txt")], false));
        app.start();
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].tab().location().path, d.join("a"));
        assert_eq!(app.panels[1].tab().location().path, d.join("b"));
        let cursor = app.panels[1]
            .tab()
            .cursor_entry()
            .map(|e| e.name().to_os_string());
        assert_eq!(cursor.as_deref(), Some(std::ffi::OsStr::new("f.txt")));
    }

    #[tokio::test]
    async fn request_opens_new_tabs_and_reports_missing_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = std::fs::canonicalize(dir.path()).expect("canonicalize");
        std::fs::create_dir_all(d.join("a")).expect("mkdir");
        let (mut app, mut rx) = App::new(d.clone());
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_app_event(AppEvent::Open(open_request(
            &[&d.join("a"), &d.join("missing")],
            true,
        )));
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].tabs().len(), 2);
        assert_eq!(app.panels[0].tab().location().path, d.join("a"));
        assert_eq!(app.panels[1].tabs().len(), 1);
        let (text, _) = app.status_message.clone().expect("message");
        assert!(text.contains("missing"), "{text}");
    }

    #[tokio::test]
    async fn marks_show_in_status_bar() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.txt"), b"hello").expect("write");
        std::fs::write(dir.path().join("b.txt"), b"x").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_action(Action::CursorDown);
        app.handle_action(Action::ToggleMark);
        let mut term = Terminal::new(TestBackend::new(120, 24)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        let text = format!("{}", term.backend());
        assert!(text.contains("Marked: 0 dirs, 1 files"), "{text}");
        app.handle_action(Action::InvertMarks);
        assert_eq!(app.panels[0].tab().marked_entries()[0].name(), "b.txt");
    }

    fn key(c: crossterm::event::KeyCode) -> Input {
        Input::Key(KeyEvent::new(c, crossterm::event::KeyModifiers::NONE))
    }

    /// Handle job messages until the job queue is idle.
    async fn run_jobs(app: &mut App, rx: &mut mpsc::UnboundedReceiver<AppEvent>) {
        while !app.jobs.is_idle() {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
    }

    fn type_text(app: &mut App, s: &str) {
        for c in s.chars() {
            app.handle_input(key(crossterm::event::KeyCode::Char(c)));
        }
    }

    fn put_cursor_on(app: &mut App, name: &str) {
        let tab = app.panels[app.active].tab_mut();
        tab.cursor_home();
        while tab.cursor_entry().is_none_or(|e| e.name() != name) {
            let before = tab.cursor();
            tab.move_cursor(1);
            assert_ne!(before, tab.cursor(), "{name} not found");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn mark_of_a_directory_calculates_its_size() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        std::fs::create_dir_all(d.join("sub/deep")).expect("mkdir");
        std::fs::write(d.join("sub/a"), [0u8; 100]).expect("write");
        std::fs::write(d.join("sub/deep/b"), [0u8; 23]).expect("write");
        let (mut app, mut rx) = App::new(d.to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "sub");
        app.handle_action(Action::ToggleMark);
        let name = std::ffi::OsStr::new("sub");
        assert_eq!(app.panels[0].tab().dir_size(name), None);
        app.handle_action(Action::ToggleMark);
        put_cursor_on(&mut app, "sub");
        app.handle_action(Action::ToggleMarkSize);
        assert!(app.panels[0].tab().dir_size(name).is_some());
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while app.panels[0].tab().dir_size(name) != Some(Some(123)) {
            assert!(std::time::Instant::now() < deadline, "no size");
            let ev = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
                .await
                .expect("event")
                .expect("open");
            app.handle_app_event(ev);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn trash_false_makes_f8_delete() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        std::fs::write(d.join("a"), "a").expect("write");
        let (mut app, mut rx) = App::new(d.to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "a");
        app.handle_action(Action::Trash);
        assert!(matches!(app.dialogs[0].purpose, Purpose::Trash { .. }));
        app.dialogs.clear();
        reloaded(&mut app, "trash = false\n");
        app.handle_action(Action::Trash);
        assert_eq!(
            app.dialogs[0].purpose,
            Purpose::Delete {
                paths: vec![d.join("a")]
            }
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn start_now_runs_the_delete_outside_the_queue() {
        use crate::ops::Placement;
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        std::fs::write(d.join("a"), "a").expect("write");
        std::fs::write(d.join("b"), "b").expect("write");
        let (mut app, mut rx) = App::new(d.to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "a");
        app.handle_action(Action::Delete);
        app.handle_input(key(KeyCode::Char('d')));
        assert!(app.dialogs.is_empty());
        let j = &app.jobs.jobs()[0];
        assert_eq!(j.placement, Placement::Queue(1));
        assert!(matches!(j.job.spec, JobSpec::Delete { .. }));
        // "Start now" runs the job outside the queue.
        put_cursor_on(&mut app, "b");
        app.handle_action(Action::Delete);
        app.handle_input(key(KeyCode::Char('n')));
        assert_eq!(app.jobs.jobs()[1].placement, Placement::Now);
        run_jobs(&mut app, &mut rx).await;
        assert!(!d.join("a").exists());
        assert!(!d.join("b").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn secure_delete_dialog_has_the_passes_and_a_warning() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        std::fs::write(d.join("a"), "a").expect("write");
        let (mut app, mut rx) = App::new(d.to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "a");
        app.handle_action(Action::SecureDelete);
        let dlg = &app.dialogs[0];
        assert_eq!(
            dlg.purpose,
            Purpose::SecureDelete {
                paths: vec![d.join("a")]
            }
        );
        assert_eq!(dlg.field_text(0), DEFAULT_WIPE_PASSES.to_string());
        assert!(dlg.lines.iter().any(|l| l.contains("SSD")));
        assert!(dlg.lines.iter().any(|l| l.contains("copy-on-write")));
        app.dialogs.clear();
        app.finish_secure_delete(vec![d.join("a")], "0");
        assert!(app.status_message.is_some());
        app.status_message = None;
        app.finish_secure_delete(vec![d.join("a")], "abc");
        assert!(app.status_message.is_some());
    }

    /// A15: a refresh between the mark and the confirmation does not
    /// change the entries of the job. The dialog keeps the paths.
    #[tokio::test(flavor = "multi_thread")]
    async fn refresh_does_not_change_the_targets_of_a_dialog() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        for n in ["a", "b", "c"] {
            std::fs::write(d.join(n), n).expect("write");
        }
        let (mut app, mut rx) = App::new(d.to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "b");
        app.handle_action(Action::ToggleMark);
        put_cursor_on(&mut app, "c");
        app.handle_action(Action::Delete);
        assert_eq!(app.dialogs.len(), 1);
        // Another program changes the directory. The order of the rows changes.
        std::fs::remove_file(d.join("a")).expect("remove");
        std::fs::write(d.join("0"), "0").expect("write");
        app.reload_panels();
        settle(&mut app, &mut rx).await;
        assert_eq!(
            app.dialogs[0].purpose,
            Purpose::Delete {
                paths: vec![d.join("b")]
            }
        );
        assert_eq!(
            app.panels[0]
                .tab()
                .marked_entries()
                .iter()
                .map(|e| e.name().to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            ["b"]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn file_commands_through_keys() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        std::fs::create_dir(d.join("t")).expect("mkdir");
        std::fs::write(d.join("a.txt"), b"a").expect("write");
        let (mut app, mut rx) = App::new(d.to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;

        // F7 makes a directory and puts the cursor on it.
        app.handle_input(key(KeyCode::F(7)));
        type_text(&mut app, "new");
        app.handle_input(key(KeyCode::Enter));
        run_jobs(&mut app, &mut rx).await;
        settle(&mut app, &mut rx).await;
        assert!(d.join("new").is_dir());
        assert_eq!(
            app.panels[0].tab().cursor_entry().map(|e| e.name()),
            Some("new".as_ref())
        );

        // F5 copies to the path in the input line.
        put_cursor_on(&mut app, "a.txt");
        app.handle_input(key(KeyCode::F(5)));
        assert_eq!(app.dialogs[0].field_text(0), d.to_string_lossy());
        type_text(&mut app, "/t");
        app.handle_input(key(KeyCode::Enter));
        run_jobs(&mut app, &mut rx).await;
        settle(&mut app, &mut rx).await;
        assert_eq!(std::fs::read(d.join("t/a.txt")).expect("copy"), b"a");

        // F5 with the mask `*.bak` copies into the same directory. An
        // empty mask shows an error and starts no job.
        put_cursor_on(&mut app, "a.txt");
        app.handle_input(key(KeyCode::F(5)));
        app.dialogs[0].fields[0].input = TextInput::new(d.to_string_lossy());
        app.dialogs[0].fields[transfer_field::MASK].input = TextInput::new("");
        app.handle_input(key(KeyCode::Enter));
        assert!(app.status_message.is_some());
        app.status_message = None;
        app.handle_input(key(KeyCode::F(5)));
        app.dialogs[0].fields[0].input = TextInput::new(d.to_string_lossy());
        app.handle_input(key(KeyCode::Tab));
        for _ in 0..3 {
            app.handle_input(key(KeyCode::Backspace));
        }
        type_text(&mut app, "*.bak");
        assert_eq!(app.dialogs[0].field_text(transfer_field::MASK), "*.bak");
        app.handle_input(key(KeyCode::Tab));
        // Space in the checkbox "Keep the owner" changes it.
        app.handle_input(key(KeyCode::Char(' ')));
        assert_eq!(
            app.dialogs[0].fields[transfer_field::OWNER].check,
            Some(false)
        );
        app.handle_input(key(KeyCode::Enter));
        run_jobs(&mut app, &mut rx).await;
        settle(&mut app, &mut rx).await;
        assert_eq!(std::fs::read(d.join("a.bak")).expect("copy"), b"a");
        assert!(d.join("a.txt").exists());

        // Shift+F6 renames. The full name is selected.
        put_cursor_on(&mut app, "a.txt");
        app.handle_input(Input::Key(KeyEvent::new(
            KeyCode::F(6),
            KeyModifiers::SHIFT,
        )));
        type_text(&mut app, "a2.txt");
        app.handle_input(key(KeyCode::Enter));
        run_jobs(&mut app, &mut rx).await;
        settle(&mut app, &mut rx).await;
        assert!(d.join("a2.txt").exists());

        // Shift+F8: Enter selects "Cancel". The letter d deletes.
        put_cursor_on(&mut app, "a2.txt");
        let shift_f8 = Input::Key(KeyEvent::new(KeyCode::F(8), KeyModifiers::SHIFT));
        app.handle_input(shift_f8.clone());
        app.handle_input(key(KeyCode::Enter));
        assert!(app.jobs.is_idle());
        assert!(d.join("a2.txt").exists());
        app.handle_input(shift_f8.clone());
        app.handle_input(key(KeyCode::Char('d')));
        run_jobs(&mut app, &mut rx).await;
        assert!(!d.join("a2.txt").exists());

        // A name with "/" is refused.
        app.handle_input(key(KeyCode::F(7)));
        type_text(&mut app, "x/y");
        app.handle_input(key(KeyCode::Enter));
        assert!(app.jobs.is_idle());
        assert!(matches!(&app.status_message, Some((_, Severity::Error))));
    }

    #[tokio::test]
    async fn pattern_marks_files() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        for n in ["a.TXT", "b.md", "c.rs"] {
            std::fs::write(dir.path().join(n), b"x").expect("write");
        }
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_input(key(KeyCode::Char('+')));
        app.handle_input(key(KeyCode::Backspace));
        type_text(&mut app, "*.txt; *.md");
        app.handle_input(key(KeyCode::Enter));
        let names: Vec<_> = app.panels[0]
            .tab()
            .marked_entries()
            .iter()
            .map(|e| e.name().to_os_string())
            .collect();
        assert_eq!(names, ["a.TXT", "b.md"]);
        app.handle_input(key(KeyCode::Char('-')));
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(app.panels[0].tab().marked_stats().count(), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn watcher_reads_changed_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        // The watcher thread gets the paths after the first event.
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        std::fs::write(dir.path().join("late.txt"), b"x").expect("write");
        let wait = async {
            loop {
                let ev = rx.recv().await.expect("channel open");
                app.handle_app_event(ev);
                if app.panels[0].tab().entry_count() == 1 && !app.panels[0].tab().is_loading() {
                    break;
                }
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), wait)
            .await
            .expect("the panel reads the new file");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn conflict_question_shows_dialog_and_hotkey_answers() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        let (src, dst) = (dir.path().join("a"), dir.path().join("t"));
        std::fs::create_dir(&dst).expect("mkdir");
        std::fs::write(&src, b"new").expect("write");
        std::fs::write(dst.join("a"), b"old").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.push_job(Job {
            spec: JobSpec::Transfer {
                mode: tuifile_core::ops::Mode::Copy,
                sources: vec![src],
                dest: dst.clone(),
                check_content: false,
                copy: tuifile_core::ops::CopyOptions::default(),
            },
            source: app.job_source(),
            select: None,
        });
        while app.dialogs.is_empty() {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
        assert!(matches!(app.dialogs[0].purpose, Purpose::JobConflict(_)));
        let mut term = Terminal::new(TestBackend::new(100, 24)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        let text = format!("{}", term.backend());
        assert!(text.contains("Copy: the target exists"), "{text}");
        assert!(text.contains("[ Overwrite ]"), "{text}");
        // Keys go to the dialog, not to the panels.
        app.handle_input(key(KeyCode::Down));
        app.handle_input(key(KeyCode::Char('o')));
        assert!(app.dialogs.is_empty());
        run_jobs(&mut app, &mut rx).await;
        assert_eq!(std::fs::read(dst.join("a")).expect("read"), b"new");
        assert!(matches!(&app.status_message, Some((m, _)) if m == "Copy: complete"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sync_delete_of_a_changed_entry_asks_to_delete() {
        use crossterm::event::KeyCode;
        use tuifile_core::Location;
        use tuifile_core::compare::Method;
        use tuifile_core::ops::Control;
        use tuifile_core::sync::{Direction, SyncOptions, WalkOptions, plan, walk};
        let (l, r) = (
            tempfile::tempdir().expect("tempdir"),
            tempfile::tempdir().expect("tempdir"),
        );
        std::fs::write(r.path().join("extra"), b"x").expect("write");
        let (left, right) = (Location::local(l.path()), Location::local(r.path()));
        let wo = WalkOptions::default();
        let ctl = Control::new();
        let tl = walk(left.vfs.clone(), l.path(), &wo, &ctl)
            .await
            .expect("walk");
        let tr = walk(right.vfs.clone(), r.path(), &wo, &ctl)
            .await
            .expect("walk");
        let o = SyncOptions {
            method: Method::Size,
            direction: Direction::LeftToRight,
            delete: true,
        };
        let plan = plan(&tl, &tr, &o);
        std::fs::write(r.path().join("extra"), b"changed").expect("write");
        let (mut app, mut rx) = App::new(l.path().to_path_buf());
        app.push_job(Job {
            spec: JobSpec::Sync {
                job: Box::new(plan.job(left, right, false, wo)),
            },
            source: None,
            select: None,
        });
        while app.dialogs.is_empty() {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
        assert!(matches!(
            app.dialogs[0].purpose,
            Purpose::JobDeleteChanged(_)
        ));
        let mut term = Terminal::new(TestBackend::new(100, 24)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        let text = format!("{}", term.backend());
        assert!(
            text.contains("Sync: the entry changed. Delete it?"),
            "{text}"
        );
        assert!(text.contains("[ Delete ]"), "{text}");
        app.handle_input(key(KeyCode::Char('s')));
        assert!(app.dialogs.is_empty());
        run_jobs(&mut app, &mut rx).await;
        assert_eq!(
            std::fs::read(r.path().join("extra")).expect("read"),
            b"changed"
        );
    }

    fn cursor_text(tab: &Tab) -> Option<String> {
        tab.cursor_entry()
            .map(|e| e.name().to_string_lossy().into_owned())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn job_done_applies_to_the_source_tab_only() {
        let dir = tempfile::tempdir().expect("tempdir");
        for d in ["a", "b"] {
            std::fs::create_dir(dir.path().join(d)).expect("mkdir");
            for f in ["x", "y", "new"] {
                std::fs::write(dir.path().join(d).join(f), b"1").expect("write");
            }
        }
        let (mut app, mut rx) = App::new(dir.path().join("a"));
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "x");
        app.panels[0].tab_mut().toggle_mark_cursor();
        let job = Job {
            spec: JobSpec::MakeDir {
                path: dir.path().join("a/new"),
            },
            source: app.job_source(),
            select: Some("new".into()),
        };
        // The user opens a second tab in the same panel and marks a file.
        app.handle_action(Action::NewTab);
        settle(&mut app, &mut rx).await;
        app.navigate(Some((Location::local(dir.path().join("b")), None)));
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "y");
        app.panels[0].tab_mut().toggle_mark_cursor();
        app.job_done(job.clone(), Report::default());
        settle(&mut app, &mut rx).await;
        let tab = app.panels[0].tab();
        assert_eq!(marked_names(&app, 0), ["y"]);
        assert_eq!(cursor_text(tab).as_deref(), Some("y"));
        // A second job without a name keeps the name of the first job.
        let plain = Job {
            select: None,
            ..job.clone()
        };
        app.job_done(plain, Report::default());
        settle(&mut app, &mut rx).await;
        // The source tab lost its marks. Its cursor goes to the new entry.
        app.handle_action(Action::PrevTab);
        settle(&mut app, &mut rx).await;
        let tab = app.panels[0].tab();
        assert!(marked_names(&app, 0).is_empty());
        assert_eq!(cursor_text(tab).as_deref(), Some("new"));

        // A swap of the panels moves the source tab to the right panel.
        put_cursor_on(&mut app, "x");
        app.panels[0].tab_mut().toggle_mark_cursor();
        let job = Job {
            source: app.job_source(),
            ..job
        };
        app.handle_action(Action::SwapPanels);
        put_cursor_on(&mut app, "x");
        app.panels[0].tab_mut().toggle_mark_cursor();
        let cursor = cursor_text(app.panels[0].tab());
        app.job_done(job.clone(), Report::default());
        settle(&mut app, &mut rx).await;
        assert_eq!(marked_names(&app, 0), ["x"]);
        assert_eq!(cursor_text(app.panels[0].tab()), cursor);
        assert!(marked_names(&app, 1).is_empty());
        assert_eq!(cursor_text(app.panels[1].tab()).as_deref(), Some("new"));

        // The user closes the source tab. The job changes no other tab.
        app.handle_action(Action::NewTab);
        settle(&mut app, &mut rx).await;
        let job = Job {
            source: app.job_source(),
            ..job
        };
        app.handle_action(Action::CloseTab);
        settle(&mut app, &mut rx).await;
        app.job_done(job, Report::default());
        settle(&mut app, &mut rx).await;
        assert_eq!(marked_names(&app, 0), ["x"]);
        assert_eq!(cursor_text(app.panels[0].tab()), cursor);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn job_done_keeps_a_navigation_in_another_tab() {
        let dir = tempfile::tempdir().expect("tempdir");
        let a = dir.path().join("a");
        std::fs::create_dir_all(a.join("b")).expect("mkdir");
        std::fs::write(a.join("b/f"), b"1").expect("write");
        let (mut app, mut rx) = App::new(a.clone());
        app.start();
        settle(&mut app, &mut rx).await;
        let job = Job {
            spec: JobSpec::MakeDir {
                path: a.join("new"),
            },
            source: app.job_source(),
            select: Some("new".into()),
        };
        app.handle_action(Action::NewTab);
        settle_all(&mut app, &mut rx).await;
        // The job ends before the first batch of the navigation.
        app.navigate(Some((Location::local(a.join("b")), None)));
        app.job_done(job, Report::default());
        settle_all(&mut app, &mut rx).await;
        let tab = app.panels[0].tab();
        assert_eq!(tab.location().path, a.join("b"));
        assert_eq!(tab.entry_count(), 1);
    }

    /// Handle events until no tab in any panel reads or sorts.
    async fn settle_all(app: &mut App, rx: &mut mpsc::UnboundedReceiver<AppEvent>) {
        while app
            .panels
            .iter()
            .any(|p| p.tabs().iter().any(|t| t.is_loading() || t.is_sorting()))
        {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn job_select_does_not_go_to_a_new_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (a, b) = (dir.path().join("a"), dir.path().join("b"));
        std::fs::create_dir(&a).expect("mkdir");
        std::fs::create_dir(&b).expect("mkdir");
        for f in ["new", "wanted"] {
            std::fs::write(b.join(f), b"1").expect("write");
        }
        let (mut app, mut rx) = App::new(a.clone());
        app.start();
        settle(&mut app, &mut rx).await;
        let job = Job {
            spec: JobSpec::MakeDir {
                path: a.join("new"),
            },
            source: app.job_source(),
            select: Some("new".into()),
        };
        // The source tab goes to B. A new tab opens before the first batch.
        app.navigate(Some((Location::local(&b), Some("wanted".into()))));
        app.handle_action(Action::NewTab);
        app.job_done(job, Report::default());
        settle_all(&mut app, &mut rx).await;
        let source = &app.panels[0].tabs()[0];
        assert_eq!(source.location(), &Location::local(&b));
        assert_eq!(cursor_text(source).as_deref(), Some("wanted"));
        app.handle_action(Action::PrevTab);
        settle_all(&mut app, &mut rx).await;
        assert_eq!(cursor_text(app.panels[0].tab()).as_deref(), Some("wanted"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn job_select_survives_a_return_during_a_refresh() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("old"), b"1").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "old");
        let job = Job {
            spec: JobSpec::MakeDir {
                path: dir.path().join("new"),
            },
            source: app.job_source(),
            select: Some("new".into()),
        };
        std::fs::write(dir.path().join("new"), b"1").expect("write");
        // The refresh reads `new`. The user goes to a new tab and back
        // before the read ends. The job ends between the two changes.
        app.refresh_tab(0);
        app.handle_action(Action::NewTab);
        app.job_done(job, Report::default());
        app.handle_action(Action::PrevTab);
        settle_all(&mut app, &mut rx).await;
        assert_eq!(cursor_text(app.panels[0].tab()).as_deref(), Some("new"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn job_select_after_the_snapshot_of_a_refresh() {
        // `back_first`: the user returns before the end of the read.
        for back_first in [false, true] {
            let dir = tempfile::tempdir().expect("tempdir");
            std::fs::write(dir.path().join("old"), b"1").expect("write");
            let (mut app, mut rx) = App::new(dir.path().to_path_buf());
            app.start();
            settle(&mut app, &mut rx).await;
            put_cursor_on(&mut app, "old");
            let job = Job {
                spec: JobSpec::MakeDir {
                    path: dir.path().join("new"),
                },
                source: app.job_source(),
                select: Some("new".into()),
            };
            app.refresh_tab(0);
            let g = app.panels[0].tab().generation();
            // Hold the end of the read. Its batches do not contain `new`.
            let done = loop {
                let ev = rx.recv().await.expect("channel open");
                match ev {
                    AppEvent::DirDone { generation } if generation == g => break ev,
                    ev => app.handle_app_event(ev),
                }
            };
            app.handle_action(Action::NewTab);
            std::fs::create_dir(dir.path().join("new")).expect("mkdir");
            app.job_done(job, Report::default());
            if back_first {
                app.handle_action(Action::PrevTab);
            }
            app.handle_app_event(done);
            settle_all(&mut app, &mut rx).await;
            if !back_first {
                app.handle_action(Action::PrevTab);
                settle_all(&mut app, &mut rx).await;
            }
            let tab = app.panels[0].tab();
            assert_eq!(tab.entry_count(), 2, "back_first = {back_first}");
            assert_eq!(
                cursor_text(tab).as_deref(),
                Some("new"),
                "back_first = {back_first}"
            );
            // The request does not stay after it is used.
            assert!(app.panels[0].tab_mut().take_job_select().is_none());
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn quit_with_running_job_asks_and_esc_keeps_running() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.push_job(Job {
            spec: JobSpec::MakeDir {
                path: dir.path().join("x"),
            },
            source: app.job_source(),
            select: None,
        });
        // F12 opens the job list. Esc closes it.
        app.handle_input(key(KeyCode::F(12)));
        assert!(app.job_list.is_some());
        assert!(!app.progress_visible());
        app.handle_input(key(KeyCode::Esc));
        assert!(app.job_list.is_none());
        app.handle_action(Action::Quit);
        assert!(!app.quit);
        assert!(matches!(app.dialogs[0].purpose, Purpose::Quit));
        app.handle_input(key(KeyCode::Esc));
        assert!(app.dialogs.is_empty());
        run_jobs(&mut app, &mut rx).await;
        assert!(!app.quit);
        app.handle_action(Action::Quit);
        assert!(app.quit);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn questions_of_two_jobs_show_one_after_the_other() {
        use crossterm::event::KeyCode;
        use tuifile_core::ops::{CopyOptions, Mode};
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        for n in ["s1", "s2"] {
            let t = dir.path().join(format!("t{n}"));
            std::fs::create_dir(&t).expect("dir");
            std::fs::write(dir.path().join(n), b"new").expect("write");
            std::fs::write(t.join(n), b"old").expect("write");
            let job = Job {
                spec: JobSpec::Transfer {
                    mode: Mode::Copy,
                    sources: vec![dir.path().join(n)],
                    dest: t,
                    check_content: false,
                    copy: CopyOptions::default(),
                },
                source: None,
                select: None,
            };
            app.push_job_at(job, crate::ops::Placement::Now);
        }
        // The two jobs run at the same time. Each job asks.
        while app
            .jobs
            .jobs()
            .iter()
            .filter(|j| j.question.is_some())
            .count()
            < 2
        {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
        assert_eq!(app.dialogs.len(), 1);
        // "o" overwrites. Then the question of the other job shows.
        app.handle_input(key(KeyCode::Char('o')));
        assert_eq!(app.dialogs.len(), 1);
        let Purpose::JobConflict(second) = app.dialogs[0].purpose else {
            panic!("no conflict dialog");
        };
        // A stop in the job list closes the dialog of the stopped job.
        app.handle_action(Action::ShowJobs);
        app.jobs.stop(second, &app.tx.clone());
        app.handle_action(Action::JobList(JobListAction::Home));
        assert!(app.dialogs.is_empty());
        run_jobs(&mut app, &mut rx).await;
        let news = ["s1", "s2"]
            .iter()
            .filter(|n| {
                let t = dir.path().join(format!("t{n}")).join(n);
                std::fs::read(t).expect("read") == b"new"
            })
            .count();
        assert_eq!(news, 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn job_list_keys_change_the_queue() {
        use crate::ops::{JobState, Placement};
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        let source = app.job_source();
        let mk = |n: &str| Job {
            spec: JobSpec::MakeDir {
                path: dir.path().join(n),
            },
            source: source.clone(),
            select: None,
        };
        // A paused job blocks queue 1. Thus the other jobs wait.
        app.push_job_at(mk("a"), Placement::Queue(1));
        app.handle_input(key(KeyCode::F(12)));
        app.handle_input(key(KeyCode::Char(' ')));
        let a = app.jobs.jobs()[0].id;
        app.push_job_at(mk("b"), Placement::Queue(1));
        app.push_job_at(mk("c"), Placement::Queue(1));
        let ids = |app: &App| app.jobs.jobs().iter().map(|j| j.id).collect::<Vec<_>>();
        let (b, c) = (ids(&app)[1], ids(&app)[2]);
        // Select c and move it up.
        app.handle_input(key(KeyCode::End));
        let ctrl_up = Input::Key(KeyEvent::new(KeyCode::Up, KeyModifiers::CONTROL));
        app.handle_input(ctrl_up);
        assert_eq!(ids(&app), vec![a, c, b]);
        // The selection stays on c. Q moves it to queue 2. It starts.
        app.handle_input(key(KeyCode::Char('q')));
        assert_eq!(
            app.jobs.get(c).map(|j| j.placement),
            Some(Placement::Queue(2))
        );
        // Del stops b, which waits. It leaves the list.
        app.handle_input(key(KeyCode::End));
        app.handle_input(key(KeyCode::Delete));
        assert!(app.jobs.get(b).is_none());
        // Space continues a.
        app.handle_input(key(KeyCode::Home));
        assert_eq!(app.jobs.get(a).map(|j| j.state()), Some(JobState::Paused));
        app.handle_input(key(KeyCode::Char(' ')));
        run_jobs(&mut app, &mut rx).await;
        assert!(dir.path().join("a").is_dir());
        assert!(!dir.path().join("b").exists());
        assert!(dir.path().join("c").is_dir());
        app.handle_input(key(KeyCode::Esc));
        assert!(app.job_list.is_none());
    }

    #[test]
    fn home_is_expanded() {
        let home = PathBuf::from(std::env::var_os("HOME").expect("HOME"));
        assert_eq!(expand_home("~/x"), home.join("x"));
        assert_eq!(expand_home("~"), home);
        assert_eq!(expand_home("~user/x"), PathBuf::from("~user/x"));
        assert_eq!(expand_home("/a"), PathBuf::from("/a"));
    }

    #[tokio::test]
    async fn alt_f5_packs_into_the_other_panel() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.txt"), b"x").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "a.txt");
        app.handle_input(Input::Key(KeyEvent::new(KeyCode::F(5), KeyModifiers::ALT)));
        assert!(app.dialogs[0].text().ends_with("a.txt.zip"));
        app.handle_input(key(KeyCode::Enter));
        run_jobs(&mut app, &mut rx).await;
        assert!(dir.path().join("a.txt.zip").is_file());
    }

    #[tokio::test]
    async fn archive_opens_as_directory() {
        use crossterm::event::KeyCode;
        use std::io::Write;
        let dir = tempfile::tempdir().expect("tempdir");
        let file = std::fs::File::create(dir.path().join("a.zip")).expect("create");
        let mut w = zip::ZipWriter::new(file);
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        w.start_file("sub/f.txt", o).expect("start");
        w.write_all(b"hello").expect("write");
        w.finish().expect("finish");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        // Row 0 is "..", row 1 is "a.zip".
        app.panels[0].tab_mut().set_cursor(1);
        app.handle_action(Action::Open);
        settle(&mut app, &mut rx).await;
        let loc = app.panels[0].tab().location().clone();
        assert!(!loc.is_local());
        assert!(loc.display().ends_with("a.zip"));
        assert_eq!(app.panels[0].tab().cursor_entry(), None);
        app.panels[0].tab_mut().set_cursor(1);
        assert_eq!(
            app.panels[0]
                .tab()
                .cursor_entry()
                .map(|e| e.name().to_owned()),
            Some("sub".into())
        );
        // Write operations show an error.
        app.handle_action(Action::MakeDir);
        assert!(app.dialogs.is_empty());
        // The snapshot keeps the directory of the archive.
        assert_eq!(app.snapshot().left, Some(dir.path().to_path_buf()));
        // F5 copies from the archive to the other panel.
        app.handle_input(key(KeyCode::F(5)));
        assert_eq!(app.dialogs.len(), 1);
        app.handle_input(key(KeyCode::Enter));
        run_jobs(&mut app, &mut rx).await;
        settle(&mut app, &mut rx).await;
        let copy = dir.path().join("sub/f.txt");
        assert_eq!(std::fs::read(copy).expect("extract"), b"hello");
        app.handle_action(Action::Parent);
        settle(&mut app, &mut rx).await;
        assert!(app.panels[0].tab().location().is_local());
        assert_eq!(
            app.panels[0]
                .tab()
                .cursor_entry()
                .map(|e| e.name().to_owned()),
            Some("a.zip".into())
        );
    }

    #[tokio::test]
    async fn pointer_on_a_long_name_starts_the_scroll() {
        use crate::mouse::{MouseInput, MouseKind};
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("a")).expect("mkdir");
        std::fs::create_dir(dir.path().join("b".repeat(80))).expect("mkdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.set_screen_size(100, 30);
        app.start();
        settle(&mut app, &mut rx).await;
        let at = |row| MouseInput {
            kind: MouseKind::Move,
            col: 3,
            row,
        };
        let t = std::time::Instant::now();
        // Line 4 is "a", line 5 is the long name.
        app.handle_mouse(at(4), t);
        assert_eq!(app.hover.map(|h| h.row), Some(1));
        assert!(!app.marquee_active());
        app.handle_mouse(at(5), t);
        assert_eq!(app.hover.map(|h| h.row), Some(2));
        assert!(app.marquee_active());
        app.handle_mouse(at(25), t);
        assert_eq!(app.hover, None);
        assert!(!app.marquee_active());
    }

    #[tokio::test]
    async fn mouse_moves_marks_and_opens() {
        use crate::mouse::{MouseInput, MouseKind};
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        std::fs::write(dir.path().join("z.txt"), b"x").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.set_screen_size(100, 30);
        app.start();
        settle(&mut app, &mut rx).await;
        let at = |kind, col, row| MouseInput { kind, col, row };
        let t = Instant::now();
        // Rows: line 3 is "..", line 4 is "sub", line 5 is "z.txt".
        app.handle_mouse(at(MouseKind::Left, 60, 5), t);
        assert_eq!(app.active, 1);
        assert_eq!(app.panels[1].tab().cursor(), 2);
        app.handle_mouse(at(MouseKind::Right, 3, 5), t);
        assert_eq!(app.active, 0);
        assert!(app.panels[0].tab().is_marked(2));
        assert_eq!(app.panels[0].tab().cursor(), 0);
        // A drag with the right button gives the mark of the first row to
        // each row that it passes. Here it removes the mark.
        app.handle_mouse(at(MouseKind::Right, 3, 4), t);
        assert!(app.panels[0].tab().is_marked(1));
        app.handle_mouse(at(MouseKind::Right, 3, 4), t);
        app.handle_mouse(at(MouseKind::RightDrag, 3, 5), t);
        assert!(!app.panels[0].tab().is_marked(1));
        assert!(!app.panels[0].tab().is_marked(2));
        app.handle_mouse(at(MouseKind::RightUp, 3, 5), t);
        app.handle_mouse(at(MouseKind::RightDrag, 3, 4), t);
        assert!(!app.panels[0].tab().is_marked(1));
        app.handle_mouse(at(MouseKind::Right, 3, 4), t);
        app.handle_mouse(at(MouseKind::RightDrag, 3, 5), t);
        assert!(app.panels[0].tab().is_marked(1) && app.panels[0].tab().is_marked(2));
        app.panels[0].tab_mut().mark_all(false);
        app.handle_mouse(at(MouseKind::Left, 3, 4), t);
        app.handle_mouse(at(MouseKind::Left, 3, 4), t + Duration::from_millis(100));
        settle(&mut app, &mut rx).await;
        assert!(app.panels[0].tab().location().path.ends_with("sub"));
        // An open dialog takes the mouse away from the panels.
        app.handle_action(Action::MakeDir);
        app.handle_mouse(at(MouseKind::Left, 60, 3), t);
        assert_eq!(app.active, 0);
        // A click on "Cancel" closes the dialog.
        let layout = ui::DialogLayout::new(app.screen, &app.dialogs[0]);
        let b = layout.buttons[1];
        app.handle_mouse(at(MouseKind::Left, b.x + 1, b.y), t);
        assert!(app.dialogs.is_empty());
        // A click on F7 in the function key bar opens the dialog again.
        app.handle_mouse(at(MouseKind::Left, 65, 29), t);
        assert!(matches!(app.dialogs[0].purpose, Purpose::MakeDir { .. }));
        // A click on the header sorts. A second click changes the direction.
        app.dialogs.clear();
        app.handle_mouse(at(MouseKind::Left, 3, 2), t);
        assert!(app.panels[0].tab().order().descending);
    }

    #[tokio::test]
    async fn viewer_opens_searches_and_closes() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        let text: String = (0..100).map(|i| format!("line {i}\n")).collect();
        std::fs::write(dir.path().join("a.txt"), text).expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.set_screen_size(80, 24);
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "a.txt");
        app.handle_input(key(KeyCode::F(3)));
        while app.viewer.as_ref().is_some_and(|v| v.content.is_none()) {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
        let mut term = Terminal::new(TestBackend::new(80, 24)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        let screen = format!("{}", term.backend());
        assert!(screen.contains("line 0"), "{screen}");
        assert!(screen.contains("Text, wrap"), "{screen}");
        assert!(screen.contains("7Search"), "{screen}");
        app.handle_input(key(KeyCode::Char('/')));
        type_text(&mut app, "line 50");
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(app.viewer.as_ref().map(|v| v.top), Some(50));
        app.handle_input(key(KeyCode::Char('n')));
        assert!(matches!(&app.status_message, Some((m, _)) if m == "Not found: line 50"));
        // The wheel scrolls. A click on F10 in the bar closes the viewer.
        app.handle_mouse(
            crate::mouse::MouseInput {
                kind: MouseKind::WheelUp,
                col: 5,
                row: 5,
            },
            std::time::Instant::now(),
        );
        assert_eq!(app.viewer.as_ref().map(|v| v.top), Some(47));
        app.handle_mouse(
            crate::mouse::MouseInput {
                kind: MouseKind::Left,
                col: 75,
                row: 23,
            },
            std::time::Instant::now(),
        );
        assert!(app.viewer.is_none());
        app.handle_input(key(KeyCode::Char('/')));
        assert!(app.dialogs.is_empty());
    }

    #[tokio::test]
    async fn f4_asks_for_the_editor() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("d")).expect("mkdir");
        std::fs::write(dir.path().join("f.txt"), b"x").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "d");
        app.handle_input(key(KeyCode::F(4)));
        assert_eq!(app.external, None);
        assert!(matches!(&app.status_message, Some((_, Severity::Warn))));
        put_cursor_on(&mut app, "f.txt");
        app.handle_input(key(KeyCode::F(4)));
        assert_eq!(
            app.external,
            Some(External::Edit {
                path: dir.path().join("f.txt")
            })
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn tabs_open_switch_and_close() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let ctrl = |c| Input::Key(KeyEvent::new(c, KeyModifiers::CONTROL));
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_input(ctrl(KeyCode::Char('t')));
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].tabs().len(), 2);
        assert_eq!(app.panels[0].active_index(), 1);
        put_cursor_on(&mut app, "sub");
        app.handle_input(key(KeyCode::Enter));
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].tab().location().path, dir.path().join("sub"));
        app.handle_input(ctrl(KeyCode::Tab));
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].active_index(), 0);
        assert_eq!(app.panels[0].tab().location().path, dir.path());
        assert!(app.panels[0].tab().row_count() > 1);
        app.handle_input(ctrl(KeyCode::PageUp));
        assert_eq!(app.panels[0].active_index(), 1);
        app.handle_input(ctrl(KeyCode::Char('w')));
        assert_eq!(app.panels[0].tabs().len(), 1);
        app.handle_input(ctrl(KeyCode::Char('w')));
        assert_eq!(app.panels[0].tabs().len(), 1);
        assert!(app.status_message.is_some());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn swap_panels_and_open_in_other() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let ctrl = |c| Input::Key(KeyEvent::new(c, KeyModifiers::CONTROL));
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        std::fs::write(dir.path().join("f"), b"").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "sub");
        app.handle_input(ctrl(KeyCode::Right));
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[1].tab().location().path, dir.path().join("sub"));
        assert_eq!(app.active, 0);
        app.handle_input(ctrl(KeyCode::Char('u')));
        assert_eq!(app.panels[0].tab().location().path, dir.path().join("sub"));
        assert_eq!(app.panels[1].tab().location().path, dir.path());
        assert_eq!(app.active, 0);
        app.handle_input(key(KeyCode::Tab));
        put_cursor_on(&mut app, "f");
        app.handle_input(ctrl(KeyCode::Left));
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].tab().location().path, dir.path());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn history_goes_back_and_forward() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let alt = |c| Input::Key(KeyEvent::new(c, KeyModifiers::ALT));
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("a/b")).expect("mkdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        let path = |app: &App| app.panels[0].tab().location().path.clone();
        for name in ["a", "b"] {
            put_cursor_on(&mut app, name);
            app.handle_input(key(KeyCode::Enter));
            settle(&mut app, &mut rx).await;
        }
        assert_eq!(path(&app), dir.path().join("a/b"));
        app.handle_input(alt(KeyCode::Left));
        settle(&mut app, &mut rx).await;
        assert_eq!(path(&app), dir.path().join("a"));
        let cursor = app.panels[0]
            .tab()
            .cursor_entry()
            .map(|e| e.name().to_os_string());
        assert_eq!(cursor.as_deref(), Some(std::ffi::OsStr::new("b")));
        app.handle_input(alt(KeyCode::Left));
        settle(&mut app, &mut rx).await;
        app.handle_input(alt(KeyCode::Left));
        assert_eq!(path(&app), dir.path());
        assert!(app.status_message.is_some());
        app.handle_input(alt(KeyCode::Right));
        settle(&mut app, &mut rx).await;
        assert_eq!(path(&app), dir.path().join("a"));
        // The menu shows the newest directory first.
        app.handle_input(alt(KeyCode::Down));
        let menu = app.dir_menu.as_ref().expect("menu");
        assert_eq!(menu.items[0], dir.path().join("a/b"));
        assert_eq!(menu.list.selected, 1);
        app.handle_input(key(KeyCode::Up));
        app.handle_input(key(KeyCode::Enter));
        settle(&mut app, &mut rx).await;
        assert!(app.dir_menu.is_none());
        assert_eq!(path(&app), dir.path().join("a/b"));
        // A new directory removes the forward part of the history.
        app.handle_input(alt(KeyCode::Left));
        settle(&mut app, &mut rx).await;
        app.handle_input(key(KeyCode::Backspace));
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].tab().history().len(), 3);
        app.handle_input(alt(KeyCode::Right));
        assert_eq!(path(&app), dir.path());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn hotlist_adds_goes_and_removes() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        let ctrl_d = Input::Key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
        app.handle_input(ctrl_d.clone());
        assert!(app.dir_menu.as_ref().is_some_and(|m| m.items.is_empty()));
        app.handle_input(key(KeyCode::Enter));
        assert!(app.dir_menu.is_none());
        app.handle_input(ctrl_d.clone());
        app.handle_input(key(KeyCode::Insert));
        app.handle_input(key(KeyCode::Insert));
        assert_eq!(app.hotlist, [dir.path()]);
        app.handle_input(key(KeyCode::Esc));
        put_cursor_on(&mut app, "sub");
        app.handle_input(key(KeyCode::Enter));
        settle(&mut app, &mut rx).await;
        app.handle_input(ctrl_d.clone());
        app.handle_input(key(KeyCode::Enter));
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].tab().location().path, dir.path());
        assert_eq!(app.snapshot().hotlist, [dir.path()]);
        app.handle_input(ctrl_d.clone());
        app.handle_input(key(KeyCode::Delete));
        assert!(app.hotlist.is_empty());
        assert!(app.dir_menu.is_some());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn open_with_menu_lists_matches_and_opens() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.txt"), b"x").expect("write");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        app.open_pairs = vec![
            ("*.pdf".into(), "zathura".into()),
            ("*.txt".into(), "hx".into()),
        ];
        let alt_o = Input::Key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::ALT));
        put_cursor_on(&mut app, "sub");
        app.handle_input(alt_o.clone());
        assert!(app.open_menu.is_none());
        put_cursor_on(&mut app, "a.txt");
        app.handle_input(alt_o.clone());
        let menu = app.open_menu.as_ref().expect("menu");
        assert_eq!(menu.items[0].label, "hx");
        assert!(menu.items[0].default);
        assert_eq!(menu.items[1].label, "zathura");
        assert_eq!(menu.items.len(), 5);
        app.handle_input(key(KeyCode::Esc));
        assert!(app.open_menu.is_none());
        app.handle_input(alt_o.clone());
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(
            app.external.take(),
            Some(External::OpenWith {
                path: dir.path().join("a.txt"),
                command: "hx".into()
            })
        );
        app.handle_input(alt_o.clone());
        app.handle_input(key(KeyCode::Down));
        app.handle_input(key(KeyCode::Down));
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(
            app.external.take(),
            Some(External::OpenWith {
                path: dir.path().join("a.txt"),
                command: "xdg-open".into()
            })
        );
        app.handle_input(alt_o.clone());
        app.handle_input(key(KeyCode::Down));
        app.handle_input(key(KeyCode::Down));
        app.handle_input(key(KeyCode::Down));
        app.handle_input(key(KeyCode::Enter));
        assert!(matches!(
            app.dialogs[0].purpose,
            Purpose::OpenWithCommand { .. }
        ));
        type_text(&mut app, "kate -n");
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(
            app.external.take(),
            Some(External::OpenWith {
                path: dir.path().join("a.txt"),
                command: "kate -n".into()
            })
        );
    }

    async fn wait_saved(app: &mut App, rx: &mut mpsc::UnboundedReceiver<AppEvent>) -> String {
        loop {
            let ev = tokio::time::timeout(std::time::Duration::from_secs(10), rx.recv())
                .await
                .expect("timeout")
                .expect("channel open");
            if let AppEvent::Notice { message } = &ev {
                let text = message.0.clone();
                app.handle_app_event(ev);
                return text;
            }
            app.handle_app_event(ev);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn config_that_starts_before_the_watch_applies() {
        use tuifile_core::config::Settings;
        let dir = tempfile::tempdir().expect("tempdir");
        let config_dir = dir.path().join("config/tuifile");
        let config = config_dir.join("config.toml");
        // The settings are read when the directory does not exist.
        let settings = Settings::load(Some(&config_dir));
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.configure(settings, None);
        app.config_path = Some(config.clone());
        std::fs::create_dir_all(&config_dir).expect("mkdir");
        std::fs::write(&config, "theme = \"amber\"\n").expect("write");
        app.start();
        let wait = async {
            while app.theme_name != "amber" {
                let ev = rx.recv().await.expect("event");
                app.handle_app_event(ev);
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), wait)
            .await
            .expect("the first config applies without a second write");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn unchanged_config_at_the_start_keeps_the_saved_theme() {
        use tuifile_core::config::Settings;
        let dir = tempfile::tempdir().expect("tempdir");
        let config_dir = dir.path().join("tuifile");
        std::fs::create_dir_all(&config_dir).expect("mkdir");
        let config = config_dir.join("config.toml");
        std::fs::write(&config, "# no theme\n").expect("write");
        let settings = Settings::load(Some(&config_dir));
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.configure(settings, Some("amber"));
        app.config_path = Some(config.clone());
        assert_eq!(app.theme_name, "amber");
        app.start();
        let wait = async {
            loop {
                let ev = rx.recv().await.expect("event");
                let loaded = matches!(ev, AppEvent::ConfigLoaded { .. });
                app.handle_app_event(ev);
                if loaded {
                    break;
                }
            }
        };
        // The old code sends no event. Then the theme also stays.
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), wait).await;
        assert_eq!(app.theme_name, "amber");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn unchanged_invalid_config_at_the_start_shows_one_dialog() {
        use tuifile_core::config::Settings;
        async fn next_load(app: &mut App, rx: &mut mpsc::UnboundedReceiver<AppEvent>) {
            let wait = async {
                loop {
                    let ev = rx.recv().await.expect("event");
                    let loaded = matches!(ev, AppEvent::ConfigLoaded { .. });
                    app.handle_app_event(ev);
                    if loaded {
                        break;
                    }
                }
            };
            tokio::time::timeout(std::time::Duration::from_secs(5), wait)
                .await
                .expect("ConfigLoaded");
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let config_dir = dir.path().join("tuifile");
        std::fs::create_dir_all(&config_dir).expect("mkdir");
        let config = config_dir.join("config.toml");
        std::fs::write(&config, "theme = [").expect("write");
        let settings = Settings::load(Some(&config_dir));
        assert_eq!(settings.errors.len(), 1);
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.configure(settings, None);
        app.config_path = Some(config.clone());
        assert_eq!(app.dialogs.len(), 1);
        app.start();
        next_load(&mut app, &mut rx).await;
        assert_eq!(app.dialogs.len(), 1, "the same error shows one time");
        assert!(matches!(app.status_message, Some((_, Severity::Warn))));
        // A different error shows a new dialog.
        std::fs::write(&config, "theme = 5\n").expect("write");
        next_load(&mut app, &mut rx).await;
        assert_eq!(app.dialogs.len(), 2);
        // After a valid config, the first error shows again.
        std::fs::write(&config, "theme = \"amber\"\n").expect("write");
        while app.theme_name != "amber" {
            next_load(&mut app, &mut rx).await;
        }
        std::fs::write(&config, "theme = [").expect("write");
        next_load(&mut app, &mut rx).await;
        assert_eq!(app.dialogs.len(), 3);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn config_that_starts_after_the_program_applies() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config_dir = dir.path().join("config/tuifile");
        let config = config_dir.join("config.toml");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.config_path = Some(config.clone());
        app.start();
        settle(&mut app, &mut rx).await;
        std::fs::create_dir_all(&config_dir).expect("mkdir");
        for theme in ["amber", "phosphor", "amber"] {
            std::fs::write(&config, format!("theme = \"{theme}\"\n")).expect("write");
            let wait = async {
                while app.theme_name != theme {
                    let ev = rx.recv().await.expect("event");
                    app.handle_app_event(ev);
                }
            };
            tokio::time::timeout(std::time::Duration::from_secs(5), wait)
                .await
                .unwrap_or_else(|_| panic!("theme {theme}"));
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn association_editor_adds_changes_and_removes() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.txt"), b"x").expect("write");
        let config = dir.path().join("config.toml");
        std::fs::write(&config, "# keep\n").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        app.config_path = Some(config.clone());
        put_cursor_on(&mut app, "a.txt");
        app.handle_input(Input::Key(KeyEvent::new(
            KeyCode::Char('o'),
            KeyModifiers::ALT,
        )));
        app.handle_input(key(KeyCode::End));
        app.handle_input(key(KeyCode::Enter));
        assert!(app.assoc_menu.is_some());
        // A bad pattern changes nothing.
        app.handle_input(key(KeyCode::Insert));
        assert_eq!(app.dialogs[0].text(), "*.txt");
        for _ in 0..5 {
            app.handle_input(key(KeyCode::Backspace));
        }
        type_text(&mut app, "[");
        app.handle_input(key(KeyCode::Enter));
        assert!(app.dialogs.is_empty());
        assert!(app.open_pairs.is_empty());
        assert!(matches!(app.status_message, Some((_, Severity::Error))));
        // Add.
        app.handle_input(key(KeyCode::Insert));
        app.handle_input(key(KeyCode::Enter));
        assert!(matches!(
            app.dialogs[0].purpose,
            Purpose::AssocCommand { .. }
        ));
        type_text(&mut app, "kate");
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(app.open_pairs, [("*.txt".to_string(), "kate".to_string())]);
        assert_eq!(
            wait_saved(&mut app, &mut rx).await,
            "Saved the file associations"
        );
        let text = std::fs::read_to_string(&config).expect("read");
        assert!(text.contains("# keep") && text.contains("kate"), "{text}");
        assert_eq!(
            app.programs.open_argv(&dir.path().join("a.txt")).0[0],
            "kate"
        );
        // A duplicate pattern is rejected.
        app.handle_input(key(KeyCode::Insert));
        app.handle_input(key(KeyCode::Enter));
        assert!(app.dialogs.is_empty());
        assert_eq!(app.open_pairs.len(), 1);
        // Change.
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(app.dialogs[0].text(), "*.txt");
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(app.dialogs[0].text(), "kate");
        for _ in 0..4 {
            app.handle_input(key(KeyCode::Backspace));
        }
        type_text(&mut app, "hx");
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(app.open_pairs, [("*.txt".to_string(), "hx".to_string())]);
        wait_saved(&mut app, &mut rx).await;
        let text = std::fs::read_to_string(&config).expect("read");
        assert!(text.contains("hx") && !text.contains("kate"), "{text}");
        // Remove.
        app.handle_input(key(KeyCode::Delete));
        assert!(app.open_pairs.is_empty());
        wait_saved(&mut app, &mut rx).await;
        let text = std::fs::read_to_string(&config).expect("read");
        assert!(!text.contains("hx"), "{text}");
        app.handle_input(key(KeyCode::Esc));
        assert!(app.assoc_menu.is_none());
    }

    #[test]
    fn suggest_pattern_uses_the_extension() {
        assert_eq!(suggest_pattern("a.txt"), "*.txt");
        assert_eq!(suggest_pattern("a.tar.gz"), "*.gz");
        assert_eq!(suggest_pattern("Makefile"), "Makefile");
        assert_eq!(suggest_pattern(".bashrc"), ".bashrc");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn enter_on_a_file_asks_to_open_it() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("f.pdf"), b"x").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "f.pdf");
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(
            app.external,
            Some(External::Open {
                path: dir.path().join("f.pdf")
            })
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn follow_mode_sends_the_cursor_entry_to_the_viewer() {
        use crossterm::event::{KeyCode, KeyEvent};
        use std::io::{BufRead, BufReader};
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.txt"), b"a").expect("write");
        std::fs::write(dir.path().join("b.txt"), b"b").expect("write");
        let socket_dir = tempfile::tempdir().expect("tempdir");
        let socket = socket_dir.path().join("private/v.sock");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.view_link = ViewLink::new(
            vec![
                "sh".into(),
                "-c".into(),
                "exec sleep 30".into(),
                "sh".into(),
            ],
            socket.clone(),
        );
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "a.txt");
        app.handle_input(key(KeyCode::F(9)));
        assert!(app.follow);
        app.handle_input(key(KeyCode::Down));
        // The same entry again does not send a message.
        app.handle_input(Input::Resize { cols: 80, rows: 24 });
        app.handle_input(Input::Key(KeyEvent::new(
            KeyCode::F(3),
            KeyModifiers::SHIFT,
        )));
        let lines = tokio::task::spawn_blocking(move || {
            let stream = std::os::unix::net::UnixStream::connect(socket).expect("connect");
            let mut reader = BufReader::new(stream);
            (0..4)
                .map(|_| {
                    let mut l = String::new();
                    reader.read_line(&mut l).expect("read");
                    Message::decode(&l).expect("decode")
                })
                .collect::<Vec<_>>()
        })
        .await
        .expect("join");
        let show = |name: &str, focus| Message::Show {
            location: Chain::from_location(&Location::local(dir.path().join(name))).expect("chain"),
            focus,
        };
        assert!(matches!(lines[0], Message::Colors(_)));
        assert_eq!(
            lines[1..],
            [
                show("a.txt", false),
                show("b.txt", false),
                show("b.txt", true)
            ]
        );
        // The client closed the socket. Follow mode stops.
        loop {
            let ev = rx.recv().await.expect("event");
            let closed = matches!(ev, AppEvent::ViewerClosed { .. });
            app.handle_app_event(ev);
            if closed {
                break;
            }
        }
        assert!(!app.follow);
        assert!(!app.view_link.is_running());
    }

    #[test]
    fn missing_open_program_gives_a_status_message() {
        let argv = vec![OsString::from("tuifile-no-such-xdg-open")];
        let message = App::start_open(
            &Programs::default(),
            argv,
            false,
            Path::new("/tmp/a.txt"),
            "a.txt",
        )
        .expect("message");
        assert_eq!(message.1, Severity::Error);
        assert!(message.0.starts_with("Cannot start"), "{}", message.0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn f3_on_an_image_opens_the_viewer_window() {
        use crossterm::event::KeyCode;
        use std::io::{BufRead, BufReader};
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.BMP"), b"BM").expect("write");
        std::fs::write(dir.path().join("b.txt"), b"b").expect("write");
        let socket_dir = tempfile::tempdir().expect("tempdir");
        let socket = socket_dir.path().join("private/v.sock");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.window_viewer = true;
        app.view_link = ViewLink::new(
            vec![
                "sh".into(),
                "-c".into(),
                "exec sleep 30".into(),
                "sh".into(),
            ],
            socket.clone(),
        );
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "b.txt");
        app.handle_input(key(KeyCode::F(3)));
        assert!(app.viewer.is_some());
        app.viewer = None;
        put_cursor_on(&mut app, "a.BMP");
        app.handle_input(key(KeyCode::F(3)));
        assert!(app.viewer.is_none());
        let line = tokio::task::spawn_blocking(move || {
            let stream = std::os::unix::net::UnixStream::connect(socket).expect("connect");
            let mut reader = BufReader::new(stream);
            let mut l = String::new();
            reader.read_line(&mut l).expect("read");
            l.clear();
            reader.read_line(&mut l).expect("read");
            Message::decode(&l).expect("decode")
        })
        .await
        .expect("join");
        assert!(matches!(line, Message::Show { focus: true, .. }));
        assert!(!is_image_name(OsStr::new("a.txt")));
    }

    // Issue 21: Enter without an edit keeps a name that is not UTF-8.
    #[tokio::test(flavor = "multi_thread")]
    async fn unchanged_rename_keeps_a_non_utf8_name() {
        use crossterm::event::KeyCode;
        use std::os::unix::ffi::OsStrExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let name = OsStr::from_bytes(b"bad\xff.txt");
        std::fs::write(dir.path().join(name), b"x").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_action(Action::CursorDown);
        for inline in [true, false] {
            if inline {
                app.open_rename();
                assert!(app.inline_rename.is_some());
                app.handle_action(Action::InlineRename(DialogAction::Confirm));
            } else {
                app.open_rename_dialog();
                assert_eq!(app.dialogs.len(), 1);
                app.handle_input(key(KeyCode::Enter));
            }
            assert!(app.jobs.is_idle(), "inline: {inline}");
            run_jobs(&mut app, &mut rx).await;
            let names: Vec<_> = std::fs::read_dir(dir.path())
                .expect("read")
                .map(|e| e.expect("entry").file_name())
                .collect();
            assert_eq!(names, vec![name.to_os_string()], "inline: {inline}");
        }
    }

    // Issue 29: the upload dialog keeps the spaces of the destination.
    #[tokio::test(flavor = "multi_thread")]
    async fn upload_keeps_the_spaces_of_the_destination() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        let server = Location::local("/srv");
        let cases = [
            (Mode::Copy, "out "),
            (Mode::Move, "out "),
            (Mode::Copy, " out"),
            (Mode::Move, " out "),
        ];
        for (i, (mode, text)) in cases.into_iter().enumerate() {
            let purpose = Purpose::Upload {
                mode,
                sources: vec![Location::local(dir.path().join("a"))],
                dest: server.clone(),
            };
            app.finish_command_dialog(purpose, Some(0), text, None);
            let JobSpec::Upload { dest, mode: m, .. } = &app.jobs.jobs()[i].job.spec else {
                panic!("not an upload: {text:?}");
            };
            assert_eq!(*m, mode);
            assert_eq!(dest.path, Path::new("/srv").join(text), "{text:?}");
        }
        // A text with only spaces does not start a job.
        let purpose = Purpose::Upload {
            mode: Mode::Move,
            sources: vec![Location::local(dir.path().join("a"))],
            dest: server,
        };
        app.finish_command_dialog(purpose, Some(0), "  ", None);
        assert_eq!(app.jobs.jobs().len(), cases.len());
    }

    // Issue 14: F5 and F6 keep a final space in the default destination.
    #[tokio::test(flavor = "multi_thread")]
    async fn transfer_keeps_a_final_space_in_the_destination() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        let d = std::fs::canonicalize(dir.path()).expect("canonicalize");
        let (src, out, spaced) = (d.join("src"), d.join("out"), d.join("out "));
        for p in [&src, &out, &spaced] {
            std::fs::create_dir(p).expect("mkdir");
        }
        std::fs::write(src.join("a"), b"a").expect("write");
        std::fs::write(src.join("b"), b"b").expect("write");
        let (mut app, mut rx) = App::new(d.clone());
        app.start_paths = Some(open_request(&[&src, &spaced], false));
        app.start();
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[1].tab().location().path, spaced);
        for (action, name) in [(Action::Copy, "a"), (Action::Move, "b")] {
            app.handle_action(Action::CursorDown);
            app.handle_action(action);
            app.handle_input(key(KeyCode::Enter));
            run_jobs(&mut app, &mut rx).await;
            settle(&mut app, &mut rx).await;
            assert!(spaced.join(name).exists(), "{name}");
            assert!(!out.join(name).exists(), "{name}");
        }
        assert!(src.join("a").exists());
        assert!(!src.join("b").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn paste_opens_the_transfer_dialog() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        let files = ClipFiles {
            cut: true,
            paths: vec![PathBuf::from("/x/a")],
        };
        app.handle_app_event(AppEvent::Pasted { result: Ok(files) });
        let d = app.dialogs.last().expect("dialog");
        assert_eq!(
            d.purpose,
            Purpose::Transfer {
                mode: Mode::Move,
                sources: vec![PathBuf::from("/x/a")]
            }
        );
        app.dialogs.clear();
        app.handle_app_event(AppEvent::Pasted {
            result: Err("The clipboard has no files".into()),
        });
        assert!(app.dialogs.is_empty());
        assert!(app.status_message.is_some());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn command_line_types_runs_and_changes_directory() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        // An empty command line: "-" opens the unmark dialog.
        app.handle_input(key(KeyCode::Char('-')));
        assert_eq!(app.dialogs.len(), 1);
        app.handle_input(key(KeyCode::Esc));
        // A letter starts the command. Then "-" and Space are text.
        type_text(&mut app, "ls -a x");
        app.handle_input(key(KeyCode::Backspace));
        app.handle_input(key(KeyCode::Left));
        app.handle_input(key(KeyCode::Delete));
        assert_eq!(app.command.text(), "ls -a");
        assert!(app.dialogs.is_empty());
        app.handle_input(key(KeyCode::Esc));
        assert_eq!(app.command.text(), "");

        // In window mode, the output opens in the terminal viewer.
        type_text(&mut app, "echo hello; touch made");
        app.handle_input(key(KeyCode::Enter));
        let ext = app.external.take().expect("a command");
        app.spawn_external(ext);
        while app.viewer.is_none() {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
        let v = app.viewer.as_ref().expect("viewer");
        assert_eq!(v.title, "$ echo hello; touch made (exit code 0)");
        assert_eq!(v.content.as_ref().map(|c| c.data()), Some(&b"hello\n"[..]));
        assert!(dir.path().join("made").exists());
        app.handle_input(key(KeyCode::Esc));

        // "cd" changes the directory of the active panel.
        type_text(&mut app, "cd sub/../sub");
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(app.external, None);
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].tab().location().path, dir.path().join("sub"));
    }

    #[test]
    fn normalize_removes_dots() {
        assert_eq!(normalize(Path::new("/a/./b/../c")), PathBuf::from("/a/c"));
        assert_eq!(normalize(Path::new("/..")), PathBuf::from("/"));
    }

    #[test]
    fn switch_panel_toggles() {
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        app.handle_action(Action::SwitchPanel);
        assert_eq!(app.active, 1);
        app.handle_action(Action::SwitchPanel);
        assert_eq!(app.active, 0);
    }

    #[tokio::test]
    async fn loads_navigates_and_draws() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("subdir")).expect("mkdir");
        std::fs::write(dir.path().join("subdir/inner.txt"), b"x").expect("write");
        std::fs::write(dir.path().join("hello.txt"), b"hello").expect("write");
        std::fs::write(dir.path().join(".secret"), b"s").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;

        let mut term = Terminal::new(TestBackend::new(120, 24)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        let text = format!("{}", term.backend());
        assert!(text.contains("hello"), "{text}");
        assert!(text.contains("subdir"), "{text}");
        assert!(text.contains("<DIR>"), "{text}");
        assert!(!text.contains(".secret"), "{text}");
        assert!(text.contains("10Exit"), "{text}");
        assert!(text.contains("1 dirs, 1 files"), "{text}");

        app.handle_action(Action::ToggleHidden);
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        assert!(format!("{}", term.backend()).contains(".secret"));

        app.handle_action(Action::CursorDown);
        app.handle_action(Action::Open);
        settle(&mut app, &mut rx).await;
        assert!(app.panels[0].tab().location().path.ends_with("subdir"));
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        assert!(format!("{}", term.backend()).contains("inner"));

        app.handle_action(Action::Parent);
        settle(&mut app, &mut rx).await;
        let t = app.panels[0].tab();
        assert_eq!(
            t.cursor_entry().map(|e| e.name().to_os_string()),
            Some(OsString::from("subdir"))
        );
    }

    #[tokio::test]
    async fn large_directory_sorts_in_background() {
        let (mut app, mut rx) = App::new(PathBuf::from("/tmp"));
        let generation = app.panels[0].tab_mut().begin_load(false);
        let entries: Vec<Entry> = (0..20_000)
            .map(|i| {
                Entry::new(
                    Box::<std::ffi::OsStr>::from(std::ffi::OsStr::new(&format!(
                        "f{:05}",
                        (i * 7919) % 20_000
                    ))),
                    tuifile_core::EntryKind::File,
                    1,
                    0,
                    0,
                    0o644,
                )
            })
            .collect();
        for chunk in entries.chunks(1024) {
            app.handle_app_event(AppEvent::DirBatch {
                generation,
                batch: chunk.to_vec(),
            });
        }
        app.handle_app_event(AppEvent::DirDone { generation });
        while app.panels[0].tab().is_sorting() {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
        let t = app.panels[0].tab();
        assert_eq!(t.row_count(), 20_001);
        assert!(matches!(t.row(1), Some(crate::panel::Row::Entry(e)) if e.name() == "f00000"));
        assert!(matches!(t.row(20_000), Some(crate::panel::Row::Entry(e)) if e.name() == "f19999"));
    }

    fn line(term: &Terminal<TestBackend>, y: u16) -> String {
        let buf = term.backend().buffer();
        (0..buf.area.width)
            .map(|x| buf[(x, y)].symbol().to_string())
            .collect()
    }

    #[tokio::test]
    async fn status_right_text_ends_at_last_column_and_header_shows() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join("subdir")).expect("mkdir");
        std::fs::write(dir.path().join("hello.txt"), b"hello").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        let mut term = Terminal::new(TestBackend::new(120, 24)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        let status = line(&term, 21);
        assert!(status.ends_with("1 dirs, 1 files, 5 B"), "{status:?}");
        let header = line(&term, 2);
        assert!(header.contains("Name↑"), "{header:?}");
        assert!(header.contains("Ext"), "{header:?}");
        assert!(header.contains("Size"), "{header:?}");
        assert!(header.contains("Date"), "{header:?}");
        app.handle_action(Action::SortBySize);
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        let header: String = line(&term, 2).chars().take(60).collect();
        assert!(header.contains("Size↑"), "{header:?}");
        assert!(!header.contains("Name↑"), "{header:?}");
        // The first row follows the header.
        assert!(line(&term, 3).contains(".."));
    }

    #[tokio::test]
    async fn unreadable_directory_is_not_entered() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let locked = dir.path().join("noaccess-dir");
        std::fs::create_dir(&locked).expect("mkdir");
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("chmod");
        if std::fs::read_dir(&locked).is_ok() {
            // The user is root. The test cannot make an unreadable directory.
            std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755))
                .expect("chmod");
            return;
        }
        std::fs::write(dir.path().join("zfile"), b"x").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_action(Action::CursorDown);
        app.handle_action(Action::Open);
        settle(&mut app, &mut rx).await;
        let t = app.panels[0].tab();
        assert_eq!(t.location().path, dir.path());
        assert_eq!(t.error(), None);
        assert_eq!(t.entry_count(), 2);
        assert_eq!(
            app.status_message,
            Some((
                "Cannot open noaccess-dir: Permission denied".to_string(),
                Severity::Error
            ))
        );
        let mut term = Terminal::new(TestBackend::new(120, 24)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        assert!(line(&term, 21).contains("Cannot open noaccess-dir: Permission denied"));
        app.handle_action(Action::CursorUp);
        assert_eq!(app.status_message, None);
        std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    #[test]
    fn theme_menu_previews_keeps_and_reverts() {
        let (mut app, _rx) = App::new("/tmp".into());
        use crossterm::event::KeyCode;
        let key = |c, m| Input::Key(KeyEvent::new(c, m));
        app.handle_input(key(KeyCode::Char('t'), KeyModifiers::ALT));
        assert_eq!(app.theme_menu.as_ref().map(|m| m.selected), Some(0));
        app.handle_input(key(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(app.theme_name, "amber");
        app.handle_input(key(KeyCode::Esc, KeyModifiers::NONE));
        assert!(app.theme_menu.is_none());
        assert_eq!(app.theme_name, "phosphor");
        app.handle_action(Action::ThemeMenu);
        app.handle_input(key(KeyCode::End, KeyModifiers::NONE));
        app.handle_input(key(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.theme_menu.is_none());
        assert_eq!(app.theme_name, "latte");
        assert_eq!(app.snapshot().theme.as_deref(), Some("latte"));
        app.handle_action(Action::ThemeMenu);
        assert_eq!(app.theme_menu.as_ref().map(|m| m.selected), Some(7));
    }

    #[test]
    fn configure_sets_theme_and_shows_errors() {
        let (mut app, _rx) = App::new("/tmp".into());
        let mut settings = Settings::default();
        settings.config.editor = Some("hx".into());
        app.configure(settings.clone(), Some("amber"));
        assert_eq!(app.theme_name, "amber");
        assert_eq!(app.programs.editor.as_deref(), Some("hx"));
        assert!(app.dialogs.is_empty());
        assert_eq!(app.snapshot().theme.as_deref(), Some("amber"));
        settings.errors.push("config.toml: bad".into());
        app.configure(settings, None);
        assert_eq!(app.theme_name, "phosphor");
        assert_eq!(app.dialogs.len(), 1);
        assert_eq!(app.dialogs[0].purpose, Purpose::Notice);
        assert!(app.dialogs[0].lines.iter().any(|l| l.contains("bad")));
    }

    fn reloaded(app: &mut App, text: &str) {
        app.reload_config(Config::parse(text).map(Some));
    }

    #[test]
    fn reload_sets_the_panel_style_and_file_groups() {
        let (mut app, _rx) = App::new("/tmp".into());
        app.configure(Settings::default(), None);
        assert_eq!(app.panel_config.style, PanelStyle::Classic);
        assert!(!app.panel_view().file_colors);
        reloaded(
            &mut app,
            "[panel]\nstyle = \"lsd\"\ncolumns = [\"size\", \"name\"]\n[[file_group]]\nname = \"n\"\npattern = \"*.md\"\n",
        );
        assert!(app.dialogs.is_empty());
        assert_eq!(app.panel_config.style, PanelStyle::Lsd);
        assert!(app.panel_view().file_colors);
        let md = tuifile_core::Entry::new(
            Box::<std::ffi::OsStr>::from(std::ffi::OsStr::new("a.md")),
            tuifile_core::EntryKind::File,
            0,
            0,
            0,
            0o644,
        );
        let class = tuifile_core::filegroup::name_class(&md, &app.file_groups, true);
        assert!(matches!(class, tuifile_core::filegroup::NameClass::User(_)));
    }

    fn git_event(app: &App, dir: &std::path::Path) -> AppEvent {
        AppEvent::GitStatus {
            generation: app.panels[0].tab().generation(),
            dir: dir.to_path_buf(),
            status: Some(DirStatusMap::default()),
        }
    }

    #[test]
    fn git_result_for_the_tab_directory_is_accepted() {
        let (mut app, _rx) = App::new("/tmp".into());
        let name = std::ffi::OsStr::new("x");
        assert!(app.panels[0].tab().git_status(name).is_none());
        let ev = git_event(&app, std::path::Path::new("/tmp"));
        app.handle_app_event(ev);
        assert!(app.panels[0].tab().git_status(name).is_some());
    }

    #[test]
    fn git_result_for_another_directory_is_dropped() {
        let (mut app, _rx) = App::new("/tmp".into());
        let ev = git_event(&app, std::path::Path::new("/usr"));
        app.handle_app_event(ev);
        assert!(
            app.panels[0]
                .tab()
                .git_status(std::ffi::OsStr::new("x"))
                .is_none()
        );
        let ev = AppEvent::GitStatus {
            generation: app.panels[0].tab().generation() + 100,
            dir: "/tmp".into(),
            status: Some(DirStatusMap::default()),
        };
        app.handle_app_event(ev);
        assert!(
            app.panels[0]
                .tab()
                .git_status(std::ffi::OsStr::new("x"))
                .is_none()
        );
    }

    #[test]
    fn the_git_job_runs_only_for_the_lsd_style_with_the_git_column() {
        let (mut app, _rx) = App::new("/tmp".into());
        assert!(!app.git_wanted());
        reloaded(
            &mut app,
            "[panel]\nstyle = \"lsd\"\ncolumns = [\"size\", \"name\"]\n",
        );
        assert!(!app.git_wanted());
        reloaded(&mut app, "[panel]\nstyle = \"lsd\"\n");
        assert!(!app.git_wanted());
        reloaded(
            &mut app,
            "[panel]\nstyle = \"lsd\"\ncolumns = [\"git\", \"name\"]\n",
        );
        assert!(app.git_wanted());
        reloaded(&mut app, "[panel]\ncolumns = [\"git\", \"name\"]\n");
        assert!(!app.git_wanted());
    }

    #[test]
    fn dropping_the_git_column_clears_the_status() {
        let (mut app, _rx) = App::new("/tmp".into());
        let ev = git_event(&app, std::path::Path::new("/tmp"));
        app.handle_app_event(ev);
        reloaded(&mut app, "editor = \"hx\"\n");
        assert!(
            app.panels[0]
                .tab()
                .git_status(std::ffi::OsStr::new("x"))
                .is_none()
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_git_job_shows_the_status_of_a_repository() {
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        // The Git hook sets GIT_DIR. Without this, the test changes the
        // repository of the project.
        let init = std::process::Command::new("git")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .arg("init")
            .arg("-q")
            .arg(d)
            .status();
        if !init.is_ok_and(|s| s.success()) {
            return;
        }
        std::fs::write(d.join("a.txt"), "a").expect("write");
        let (mut app, mut rx) = App::new(d.to_path_buf());
        reloaded(
            &mut app,
            "[panel]\nstyle = \"lsd\"\ncolumns = [\"git\", \"name\"]\n",
        );
        app.start();
        settle(&mut app, &mut rx).await;
        for _ in 0..100 {
            if app.panels[0]
                .tab()
                .git_status(std::ffi::OsStr::new("a.txt"))
                .is_some()
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
            while let Ok(ev) = rx.try_recv() {
                app.handle_app_event(ev);
            }
        }
        let st = app.panels[0]
            .tab()
            .git_status(std::ffi::OsStr::new("a.txt"))
            .expect("status");
        assert_eq!(st.worktree, tuifile_core::git::GitState::New);
    }

    #[test]
    fn a_bad_file_group_is_a_config_error() {
        let (mut app, _rx) = App::new("/tmp".into());
        app.configure(Settings::default(), None);
        let mut config = Config::default();
        config.file_groups.push(tuifile_core::config::FileGroup {
            name: "x".into(),
            pattern: "[".into(),
            color: None,
        });
        app.reload_config(Ok(Some(config)));
        assert_eq!(app.dialogs.len(), 1);
        assert!(app.file_groups.find(std::ffi::OsStr::new("a")).is_none());
        assert_eq!(app.panel_config.style, PanelStyle::Classic);
    }

    #[test]
    fn reload_uses_a_good_config() {
        let (mut app, _rx) = App::new("/tmp".into());
        app.configure(Settings::default(), Some("amber"));
        reloaded(
            &mut app,
            "editor = \"hx\"\ntheme = \"phosphor\"\n[open]\n\"*.png\" = \"pqiv\"\n",
        );
        assert!(app.dialogs.is_empty());
        assert_eq!(app.programs.editor.as_deref(), Some("hx"));
        assert_eq!(app.theme_name, "phosphor");
        assert_eq!(app.open_pairs, [("*.png".to_string(), "pqiv".to_string())]);
        assert_eq!(app.programs.open.len(), 1);
        assert!(app.status_message.is_some());
    }

    #[test]
    fn font_listener_gets_the_font_size() {
        use std::sync::{Arc, Mutex};
        let (mut app, _rx) = App::new("/tmp".into());
        let sizes = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&sizes);
        app.font_listener = Some(Box::new(move |s| seen.lock().unwrap().push(s)));
        app.configure(Settings::default(), Some("amber"));
        reloaded(&mut app, "font_size = 18\n");
        reloaded(&mut app, "font_size = 18\neditor = \"hx\"\n");
        reloaded(&mut app, "font_size = 2\n");
        reloaded(&mut app, "");
        assert_eq!(*sizes.lock().unwrap(), [15.0, 18.0, 15.0]);
    }

    #[test]
    fn reload_keeps_the_config_after_an_error() {
        let (mut app, _rx) = App::new("/tmp".into());
        let mut settings = Settings::default();
        settings.config.editor = Some("hx".into());
        settings.config.open = vec![("*.png".into(), "pqiv".into())];
        app.configure(settings, Some("amber"));
        let bad = [
            "editor = \"vim\"\n[open\n",
            "editor = \"vim\"\nunknown = 1\n",
            "editor = \"vim\"\n[open]\n\"*.[\" = \"pqiv\"\n",
            "editor = \"vim\"\n[keys]\n\"F99\" = \"quit\"\n",
            "editor = \"vim\"\ntheme = \"nothing\"\n",
        ];
        for text in bad {
            app.dialogs.clear();
            reloaded(&mut app, text);
            assert_eq!(app.dialogs.len(), 1, "{text}");
            assert_eq!(app.programs.editor.as_deref(), Some("hx"), "{text}");
            assert_eq!(app.open_pairs.len(), 1, "{text}");
            assert_eq!(app.theme_name, "amber", "{text}");
        }
    }

    #[test]
    fn reload_without_a_change_does_nothing() {
        let (mut app, _rx) = App::new("/tmp".into());
        app.configure(Settings::default(), Some("amber"));
        app.assoc_menu = Some(AssocMenu::new("a.txt".into(), 0));
        app.reload_config(Ok(Some(Config::default())));
        app.reload_config(Ok(None));
        assert!(app.assoc_menu.is_some());
        assert!(app.status_message.is_none());
        assert_eq!(app.theme_name, "amber");
    }

    #[test]
    fn plan_and_snapshot_round_trip() {
        let plan = StartPlan {
            left: "/tmp".into(),
            right: "/usr".into(),
            active: Side::Right,
            show_hidden: true,
            orders: [
                SortOrder {
                    key: SortKey::Size,
                    descending: true,
                },
                SortOrder::default(),
            ],
            theme: None,
            tabs: [vec!["/a".into(), "/b".into(), "/c".into()], Vec::new()],
            tab_index: [1, 0],
            hotlist: vec!["/h".into()],
            preview_panel: true,
            find_templates: vec![crate::state::FindTemplate {
                name: "logs".into(),
                names: "*.log".into(),
                ..Default::default()
            }],
        };
        let (app, _rx) = App::from_plan(&plan);
        assert_eq!(app.active, 1);
        let s = app.snapshot();
        assert_eq!(s.left.as_deref(), Some(Path::new("/tmp")));
        assert_eq!(s.right.as_deref(), Some(Path::new("/usr")));
        assert_eq!(s.active, Side::Right);
        assert!(s.show_hidden);
        assert_eq!(SortOrder::from(s.left_sort), plan.orders[0]);
        assert_eq!(
            s.left_tabs,
            [Path::new("/a"), Path::new("/tmp"), Path::new("/c")]
        );
        assert_eq!(s.left_tab, 1);
        assert_eq!(s.right_tabs, [Path::new("/usr")]);
        assert_eq!(s.hotlist, [Path::new("/h")]);
        assert_eq!(app.panels[0].tabs()[2].order(), plan.orders[0]);
    }

    #[test]
    fn inputs_change_the_state() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let (mut app, _rx) = App::new(PathBuf::from("/tmp"));
        app.handle_input(Input::Resize {
            cols: 100,
            rows: 30,
        });
        assert_eq!(app.list_rows, ui::list_rows(30));
        app.handle_input(Input::Key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)));
        assert_eq!(app.active, 1);
        assert!(!app.quit);
        app.handle_input(Input::Close);
        assert!(app.quit);
        let key = KeyEvent::new(KeyCode::Up, KeyModifiers::NONE);
        assert_eq!(
            Input::from_crossterm(Event::Key(key)),
            Some(Input::Key(key))
        );
        assert_eq!(
            Input::from_crossterm(Event::Resize(5, 6)),
            Some(Input::Resize { cols: 5, rows: 6 })
        );
        assert_eq!(Input::from_crossterm(Event::FocusGained), None);
    }

    /// Handle messages until no search runs and the panels are settled.
    /// Close the top dialog with the button `index`.
    fn push_button(app: &mut App, index: usize) {
        let d = app.dialogs.pop().expect("dialog");
        app.finish_dialog(d, Some(index));
    }

    async fn finish_find(app: &mut App, rx: &mut mpsc::UnboundedReceiver<AppEvent>) {
        while !app.searches.is_empty() {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
        settle(app, rx).await;
    }

    /// The names of the entries that a tab shows, in the order of the rows.
    fn names(tab: &Tab) -> Vec<String> {
        (0..tab.row_count())
            .filter_map(|i| match tab.row(i) {
                Some(crate::panel::Row::Entry(e)) => Some(e.name().to_string_lossy().into_owned()),
                _ => None,
            })
            .collect()
    }

    fn alt_f7() -> Input {
        use crossterm::event::{KeyCode, KeyModifiers};
        Input::Key(KeyEvent::new(KeyCode::F(7), KeyModifiers::ALT))
    }

    fn ctrl_m() -> Input {
        use crossterm::event::{KeyCode, KeyModifiers};
        Input::Key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::CONTROL))
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn multi_rename_dialog_runs_the_job() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        for n in ["a.txt", "b.txt", "c.md"] {
            std::fs::write(dir.path().join(n), n.as_bytes()).expect("write");
        }
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.set_screen_size(100, 30);
        app.start();
        settle(&mut app, &mut rx).await;
        // The cursor is on "..". Nothing to rename.
        app.handle_input(ctrl_m());
        assert!(app.multi_rename.is_none());
        put_cursor_on(&mut app, "a.txt");
        app.handle_action(Action::ToggleMark);
        app.handle_action(Action::ToggleMark);
        app.handle_input(ctrl_m());
        let m = app.multi_rename.as_ref().expect("dialog");
        assert_eq!(m.len(), 2);
        // The default pattern changes nothing. Enter does not start a job.
        app.handle_input(key(KeyCode::Enter));
        assert!(app.multi_rename.is_some());
        assert!(app.jobs.running().is_none());
        for _ in 0..7 {
            app.handle_input(key(KeyCode::Backspace));
        }
        type_text(&mut app, "[N]_[C].[E]");
        let mut term = Terminal::new(TestBackend::new(100, 30)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        let text = format!("{}", term.backend());
        assert!(text.contains("→ a_1.txt"), "{text}");
        assert!(text.contains("→ b_2.txt"), "{text}");
        assert!(text.contains("Name pattern"), "{text}");
        app.handle_input(key(KeyCode::Enter));
        assert!(app.multi_rename.is_none());
        run_jobs(&mut app, &mut rx).await;
        settle(&mut app, &mut rx).await;
        assert!(dir.path().join("a_1.txt").is_file());
        assert!(dir.path().join("b_2.txt").is_file());
        assert!(dir.path().join("c.md").is_file());
        assert!(!dir.path().join("a.txt").exists());
        assert_eq!(app.panels[0].tab().marked_entries().len(), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn multi_rename_uses_cursor_entry_and_escape_closes() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.txt"), b"x").expect("write");
        std::fs::write(dir.path().join("b.txt"), b"x").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.set_screen_size(100, 30);
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "b.txt");
        app.handle_input(ctrl_m());
        assert_eq!(app.multi_rename.as_ref().map(MultiRename::len), Some(1));
        // The other entry exists: the new name is a problem.
        for _ in 0..7 {
            app.handle_input(key(KeyCode::Backspace));
        }
        type_text(&mut app, "a.txt");
        assert!(!app.multi_rename.as_ref().expect("dialog").can_rename());
        app.handle_input(key(KeyCode::Enter));
        assert!(app.multi_rename.is_some());
        app.handle_input(key(KeyCode::Esc));
        assert!(app.multi_rename.is_none());
        assert!(dir.path().join("b.txt").is_file());
    }

    #[tokio::test]
    async fn multi_rename_ignores_marks_that_do_not_show() {
        let dir = tempfile::tempdir().expect("tempdir");
        for n in ["a.txt", "b.txt", "c.md"] {
            std::fs::write(dir.path().join(n), b"x").expect("write");
        }
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.set_screen_size(100, 30);
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_action(Action::MarkAll);
        app.panels[0].tab_mut().open_filter();
        type_text(&mut app, "md");
        app.handle_input(key(crossterm::event::KeyCode::Enter));
        app.handle_input(ctrl_m());
        let m = app.multi_rename.as_ref().expect("dialog");
        assert_eq!(m.len(), 1);
        assert_eq!(m.planned()[0].old, "c.md");
    }

    #[tokio::test]
    async fn multi_rename_in_an_archive_shows_an_error() {
        use std::io::Write;
        let dir = tempfile::tempdir().expect("tempdir");
        let file = std::fs::File::create(dir.path().join("a.zip")).expect("create");
        let mut w = zip::ZipWriter::new(file);
        w.start_file("f.txt", zip::write::SimpleFileOptions::default())
            .expect("start");
        w.write_all(b"hello").expect("write");
        w.finish().expect("finish");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        app.panels[0].tab_mut().set_cursor(1);
        app.handle_action(Action::Open);
        settle(&mut app, &mut rx).await;
        app.panels[0].tab_mut().set_cursor(1);
        app.handle_input(ctrl_m());
        assert!(app.multi_rename.is_none());
        assert_eq!(app.dialogs.len(), 1);
        assert_eq!(app.dialogs[0].purpose, Purpose::Notice);
    }

    fn shift_f2() -> Input {
        Input::Key(KeyEvent::new(
            crossterm::event::KeyCode::F(2),
            crossterm::event::KeyModifiers::SHIFT,
        ))
    }

    /// Two directories with the files `(name, content)`, shown in the two panels.
    async fn compare_app(
        left: &[(&str, &str)],
        right: &[(&str, &str)],
    ) -> (
        App,
        mpsc::UnboundedReceiver<AppEvent>,
        tempfile::TempDir,
        tempfile::TempDir,
    ) {
        let (l, r) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (d, files) in [(&l, left), (&r, right)] {
            for (n, c) in files {
                let p = d.path().join(n);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, c).unwrap();
            }
        }
        let (mut app, mut rx) = App::new(l.path().to_path_buf());
        app.set_screen_size(100, 30);
        app.panels[1] = Panel::new(Location::local(r.path()));
        app.start();
        settle(&mut app, &mut rx).await;
        (app, rx, l, r)
    }

    async fn wait_compare(app: &mut App, rx: &mut mpsc::UnboundedReceiver<AppEvent>) {
        while app.compare.is_some() || !app.jobs.is_idle() {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
    }

    fn marked_names(app: &App, panel: usize) -> Vec<String> {
        app.panels[panel]
            .tab()
            .marked_entries()
            .iter()
            .map(|e| e.name().to_string_lossy().into_owned())
            .collect()
    }

    fn status(app: &App) -> String {
        app.status_message
            .clone()
            .map(|(m, _)| m)
            .unwrap_or_default()
    }

    async fn wait_sync(app: &mut App, rx: &mut mpsc::UnboundedReceiver<AppEvent>) {
        while app.sync_run.is_some() || !app.jobs.is_idle() {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
    }

    async fn open_sync_preview_app(
        app: &mut App,
        rx: &mut mpsc::UnboundedReceiver<AppEvent>,
        method: usize,
    ) {
        app.handle_action(Action::Synchronize);
        assert_eq!(app.dialogs[0].purpose, Purpose::Sync);
        for _ in 0..method {
            app.dialogs[0].fields[syncview::field::METHOD].cycle(false);
        }
        app.handle_dialog_action(DialogAction::Push(0));
        assert!(app.sync_run.is_some());
        wait_sync(app, rx).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sync_dialog_walks_and_opens_the_preview() {
        let (mut app, mut rx, _l, _r) =
            compare_app(&[("a", "1"), ("same", "x")], &[("b", "22"), ("same", "x")]).await;
        open_sync_preview_app(&mut app, &mut rx, 1).await;
        let v = app.syncview.as_ref().expect("preview");
        assert_eq!(v.plan.rows.len(), 3);
        // The equal row is hidden.
        assert_eq!(v.visible().len(), 2);
        let c = v.counts();
        assert_eq!((c.copies, c.deletes), (2, 0));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sync_run_copies_after_a_confirm_and_reads_again() {
        let (mut app, mut rx, l, r) = compare_app(&[("a", "1")], &[("b", "22")]).await;
        open_sync_preview_app(&mut app, &mut rx, 1).await;
        app.handle_action(Action::SyncView(SyncViewAction::Run));
        assert_eq!(app.dialogs[0].purpose, Purpose::SyncRun);
        assert_eq!(app.dialogs[0].lines[0], "Copy 2 entries (3 B).");
        assert!(!r.path().join("a").exists());
        app.handle_dialog_action(DialogAction::Push(0));
        assert!(app.syncview.as_ref().is_some_and(|v| v.running));
        wait_sync(&mut app, &mut rx).await;
        assert_eq!(std::fs::read_to_string(r.path().join("a")).unwrap(), "1");
        assert_eq!(std::fs::read_to_string(l.path().join("b")).unwrap(), "22");
        let v = app.syncview.as_ref().expect("preview after the job");
        assert!(!v.running);
        assert_eq!(v.counts().copies, 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sync_cancel_in_the_confirm_changes_no_file() {
        let (mut app, mut rx, _l, r) = compare_app(&[("a", "1")], &[]).await;
        open_sync_preview_app(&mut app, &mut rx, 0).await;
        app.handle_action(Action::SyncView(SyncViewAction::Run));
        app.handle_dialog_action(DialogAction::Push(1));
        assert!(app.jobs.is_idle());
        assert!(!r.path().join("a").exists());
        app.handle_action(Action::SyncView(SyncViewAction::Close));
        assert!(app.syncview.is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sync_preview_changes_an_action_before_the_run() {
        let (mut app, mut rx, _l, r) = compare_app(&[("a", "1")], &[("b", "22")]).await;
        open_sync_preview_app(&mut app, &mut rx, 0).await;
        // The cursor row is "a". Space sets None.
        app.handle_action(Action::SyncView(SyncViewAction::Skip));
        assert_eq!(app.syncview.as_ref().unwrap().counts().copies, 1);
        app.handle_action(Action::SyncView(SyncViewAction::Run));
        app.handle_dialog_action(DialogAction::Push(0));
        wait_sync(&mut app, &mut rx).await;
        assert!(!r.path().join("a").exists());
    }

    // Issue 39: the status bar tells how many copies a delete of a
    // directory removed.
    #[tokio::test(flavor = "multi_thread")]
    async fn sync_delete_tells_the_number_of_cleared_copies() {
        let (mut app, mut rx, _l, _r) =
            compare_app(&[("sub/a", "1"), ("sub/b", "2")], &[("sub/c", "3")]).await;
        open_sync_preview_app(&mut app, &mut rx, 0).await;
        let v = app.syncview.as_mut().unwrap();
        v.toggle_filter(0);
        v.home_end(false);
        assert_eq!(
            v.cursor_row().map(|i| v.plan.rows[i].path.clone()),
            Some("sub".into())
        );
        // The direction Both asks for the side. Delete on the right.
        app.handle_action(Action::SyncView(SyncViewAction::Delete));
        assert_eq!(app.dialogs[0].purpose, Purpose::SyncDeleteSide);
        app.handle_dialog_action(DialogAction::Push(1));
        let (text, _) = app.status_message.clone().expect("message");
        assert!(text.contains("removed 2 actions"), "{text}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sync_content_marks_equal_size_files_that_differ() {
        let (mut app, mut rx, _l, _r) = compare_app(
            &[("f", "abc"), ("g", "same")],
            &[("f", "abd"), ("g", "same")],
        )
        .await;
        open_sync_preview_app(&mut app, &mut rx, 2).await;
        let v = app.syncview.as_ref().expect("preview");
        let f = v
            .plan
            .rows
            .iter()
            .find(|r| r.path == Path::new("f"))
            .unwrap();
        let g = v
            .plan
            .rows
            .iter()
            .find(|r| r.path == Path::new("g"))
            .unwrap();
        assert_eq!(f.state, tuifile_core::sync::SyncState::Conflict);
        assert_eq!(g.state, tuifile_core::sync::SyncState::Equal);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sync_of_the_same_directory_gives_an_error() {
        let (mut app, mut rx, l, _r) = compare_app(&[("a", "1")], &[]).await;
        app.panels[1] = Panel::new(Location::local(l.path()));
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_action(Action::Synchronize);
        assert_eq!(app.dialogs[0].purpose, Purpose::Notice);
        assert!(app.sync_run.is_none());
    }

    // Issue 16: a panel with a directory that contains the other panel
    // directory gives an error. Both nesting directions.
    #[tokio::test(flavor = "multi_thread")]
    async fn sync_of_nested_directories_gives_an_error() {
        for nested_left in [true, false] {
            let (mut app, mut rx, l, _r) = compare_app(&[("a", "1")], &[]).await;
            std::fs::create_dir(l.path().join("source")).unwrap();
            let (outer, inner) = (l.path().to_path_buf(), l.path().join("source"));
            let (a, b) = if nested_left {
                (inner, outer)
            } else {
                (outer, inner)
            };
            app.panels[0] = Panel::new(Location::local(a));
            app.panels[1] = Panel::new(Location::local(b));
            app.start();
            settle(&mut app, &mut rx).await;
            app.handle_action(Action::Synchronize);
            assert_eq!(app.dialogs.len(), 1, "{nested_left}");
            assert_eq!(app.dialogs[0].purpose, Purpose::Notice, "{nested_left}");
            assert!(app.sync_run.is_none());
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn sync_stop_with_esc_ends_the_walk() {
        let (mut app, mut rx, _l, _r) = compare_app(&[("a", "1")], &[]).await;
        app.handle_action(Action::Synchronize);
        app.handle_dialog_action(DialogAction::Push(0));
        app.handle_action(Action::MenuBar);
        wait_sync(&mut app, &mut rx).await;
        // The walk can end before the stop: both results are correct.
        assert!(app.menu_bar.is_none());
        assert!(app.sync_run.is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn compare_by_size_marks_and_removes_old_marks() {
        let (mut app, mut rx, _l, _r) = compare_app(
            &[("a", "1"), ("b", "xx"), ("only_l", "1")],
            &[("a", "22"), ("b", "yy"), ("only_r", "1")],
        )
        .await;
        put_cursor_on(&mut app, "b");
        app.handle_action(Action::ToggleMark);
        assert_eq!(marked_names(&app, 0), ["b"]);
        app.handle_input(shift_f2());
        assert_eq!(app.dialogs.len(), 1);
        assert_eq!(app.dialogs[0].purpose, Purpose::Compare);
        type_text(&mut app, "s");
        assert!(app.dialogs.is_empty());
        wait_compare(&mut app, &mut rx).await;
        assert_eq!(marked_names(&app, 0), ["a", "only_l"]);
        assert_eq!(marked_names(&app, 1), ["a", "only_r"]);
        assert_eq!(status(&app), "Compare: 2 marked left, 2 marked right");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn compare_by_time_marks_the_newer_side() {
        let (mut app, mut rx, l, r) =
            compare_app(&[("a", "1"), ("b", "1")], &[("a", "1"), ("b", "1")]).await;
        let t = std::time::SystemTime::now();
        let set = |p: std::path::PathBuf, d: u64| {
            let f = std::fs::File::options().write(true).open(p).unwrap();
            f.set_modified(t + std::time::Duration::from_secs(d))
                .unwrap();
        };
        set(l.path().join("a"), 100);
        set(r.path().join("a"), 0);
        set(l.path().join("b"), 1);
        set(r.path().join("b"), 0);
        let (g0, g1) = (
            app.panels[0].tab_mut().reload(None),
            app.panels[1].tab_mut().reload(None),
        );
        app.spawn_read(0, g0);
        app.spawn_read(1, g1);
        settle(&mut app, &mut rx).await;
        app.handle_input(shift_f2());
        type_text(&mut app, "t");
        wait_compare(&mut app, &mut rx).await;
        assert_eq!(marked_names(&app, 0), ["a"]);
        assert!(marked_names(&app, 1).is_empty());
        assert_eq!(status(&app), "Compare: 1 marked left, 0 marked right");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn compare_by_content_runs_the_job() {
        let (mut app, mut rx, _l, _r) = compare_app(
            &[("same", "abc"), ("diff", "abc"), ("size", "a")],
            &[("same", "abc"), ("diff", "abd"), ("size", "aa")],
        )
        .await;
        app.handle_input(shift_f2());
        type_text(&mut app, "o");
        assert!(app.compare.is_some());
        wait_compare(&mut app, &mut rx).await;
        assert_eq!(marked_names(&app, 0), ["diff", "size"]);
        assert_eq!(marked_names(&app, 1), ["diff", "size"]);
        assert_eq!(status(&app), "Compare: 2 marked left, 2 marked right");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn compare_content_counts_unreadable_files() {
        use std::os::unix::fs::PermissionsExt;
        let (mut app, mut rx, l, _r) = compare_app(&[("f", "abc")], &[("f", "abc")]).await;
        std::fs::set_permissions(l.path().join("f"), std::fs::Permissions::from_mode(0o0)).unwrap();
        if std::fs::File::open(l.path().join("f")).is_ok() {
            return; // The user can read all files, for example root.
        }
        app.handle_input(shift_f2());
        type_text(&mut app, "o");
        wait_compare(&mut app, &mut rx).await;
        assert_eq!(marked_names(&app, 0), ["f"]);
        assert_eq!(marked_names(&app, 1), ["f"]);
        assert_eq!(
            status(&app),
            "Compare: 1 marked left, 1 marked right, 1 not readable"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn compare_of_equal_directories_says_so() {
        let (mut app, mut rx, _l, _r) = compare_app(&[("a", "1")], &[("a", "2")]).await;
        app.handle_input(shift_f2());
        type_text(&mut app, "s");
        wait_compare(&mut app, &mut rx).await;
        assert_eq!(status(&app), "The directories are equal");
        assert!(marked_names(&app, 0).is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn compare_of_the_same_directory_is_equal() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), "1").unwrap();
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_action(Action::MarkAll);
        app.handle_input(shift_f2());
        type_text(&mut app, "o");
        assert!(app.compare.is_none());
        assert_eq!(status(&app), "The directories are equal");
        assert!(marked_names(&app, 0).is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn compare_ignores_a_result_after_a_change() {
        let (mut app, mut rx, _l, _r) = compare_app(&[("a", "1")], &[]).await;
        app.start_compare(Method::Size);
        let g = app.panels[1].tab_mut().reload(None);
        app.spawn_read(1, g);
        wait_compare(&mut app, &mut rx).await;
        settle(&mut app, &mut rx).await;
        assert!(marked_names(&app, 0).is_empty());
        assert!(status(&app).starts_with("Compare: a directory changed"));
    }

    #[tokio::test]
    async fn compare_waits_for_the_read() {
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        app.start();
        app.handle_input(shift_f2());
        assert!(app.dialogs.is_empty());
        assert!(status(&app).starts_with("Wait until"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn compare_marks_only_shown_entries() {
        let (mut app, mut rx, _l, _r) = compare_app(&[("a.txt", "1"), ("b.md", "1")], &[]).await;
        app.panels[0].tab_mut().open_filter();
        type_text(&mut app, "md");
        app.handle_input(key(crossterm::event::KeyCode::Enter));
        app.start_compare(Method::Size);
        wait_compare(&mut app, &mut rx).await;
        assert_eq!(marked_names(&app, 0), ["b.md"]);
        assert_eq!(status(&app), "Compare: 1 marked left, 0 marked right");
    }

    #[tokio::test]
    async fn quick_filter_keys_draw_and_delete_target() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let dir = tempfile::tempdir().expect("tempdir");
        for n in ["a.txt", "b.txt", "c.md"] {
            std::fs::write(dir.path().join(n), b"x").expect("write");
        }
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.set_screen_size(100, 30);
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_action(Action::MarkAll);

        app.handle_input(Input::Key(KeyEvent::new(
            KeyCode::Char('s'),
            KeyModifiers::CONTROL,
        )));
        assert!(app.panels[0].tab().filter_open());
        // Text keys go to the filter, not to the command line.
        type_text(&mut app, "md");
        assert_eq!(app.panels[0].tab().filter(), "md");
        assert!(app.command.text().is_empty());
        let mut term = Terminal::new(TestBackend::new(100, 30)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        let text = format!("{}", term.backend());
        assert!(text.contains("Filter: md"), "{text}");
        assert!(!text.contains("a.txt"), "{text}");

        // Enter keeps the filter. The delete dialog names only the shown entry.
        app.handle_input(key(KeyCode::Enter));
        assert!(!app.panels[0].tab().filter_open());
        assert_eq!(app.panels[0].tab().filter(), "md");
        let paths = app.target_paths();
        assert_eq!(paths.len(), 1);
        assert!(paths[0].ends_with("c.md"));

        // Ctrl+S opens the line again. Esc removes the filter.
        app.handle_input(Input::Key(KeyEvent::new(
            KeyCode::Char('s'),
            KeyModifiers::CONTROL,
        )));
        assert!(app.panels[0].tab().filter_open());
        app.handle_input(key(KeyCode::Esc));
        assert!(!app.panels[0].tab().has_filter());
        assert_eq!(app.panels[0].tab().row_count(), 4);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn find_in_an_archive_and_templates() {
        use crossterm::event::KeyCode;
        use std::io::Write;
        let dir = tempfile::tempdir().expect("tempdir");
        let file = std::fs::File::create(dir.path().join("a.zip")).expect("create");
        let mut w = zip::ZipWriter::new(file);
        let o = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        w.start_file("sub/f.txt", o).expect("start");
        w.write_all(b"hello needle").expect("write");
        w.start_file("g.txt", o).expect("start");
        w.write_all(b"nothing").expect("write");
        w.finish().expect("finish");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.set_screen_size(200, 40);
        app.start();
        settle(&mut app, &mut rx).await;
        app.panels[0].tab_mut().set_cursor(1);
        app.handle_action(Action::Open);
        settle(&mut app, &mut rx).await;
        assert!(!app.panels[0].tab().location().is_local());

        app.handle_input(alt_f7());
        assert_eq!(app.dialogs.len(), 1);
        app.handle_input(key(KeyCode::Tab));
        type_text(&mut app, "needle");
        app.handle_input(key(KeyCode::Enter));
        finish_find(&mut app, &mut rx).await;
        let tab = app.panels[1].tab();
        assert_eq!(names(tab), ["sub/f.txt"]);
        // A result is a real location in the archive.
        let real = tab.location().join("sub/f.txt");
        assert!(real.vfs.source().is_some());
        assert_eq!(real.path, Path::new("/sub/f.txt"));
        // A result tab of an archive is read-only.
        app.handle_action(Action::Delete);
        assert!(app.dialogs.is_empty());

        // Save a template, then load it.
        app.handle_input(alt_f7());
        app.dialogs[0].fields[find_dialog::field::NAMES].input = TextInput::new("*.txt");
        app.dialogs[0].fields[find_dialog::field::TEMPLATE].input = TextInput::new("texts");
        push_button(&mut app, find_dialog::button::SAVE);
        assert_eq!(app.find_templates.len(), 1);
        assert_eq!(app.find_templates[0].names, "*.txt");
        app.dialogs.clear();
        app.handle_input(alt_f7());
        app.dialogs[0].fields[find_dialog::field::TEMPLATE].input = TextInput::new("texts");
        push_button(&mut app, find_dialog::button::LOAD);
        assert_eq!(app.dialogs.len(), 1);
        assert_eq!(
            app.dialogs[0].field_text(find_dialog::field::NAMES),
            "*.txt"
        );
        assert!(app.dialogs[0].lines.iter().any(|l| l.contains("texts")));
        app.dialogs[0].fields[find_dialog::field::NAMES].input = TextInput::new("");
        push_button(&mut app, find_dialog::button::SAVE);
        assert!(app.find_templates.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stash_adds_shows_and_removes_entries() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        std::fs::create_dir(d.join("sub")).expect("mkdir");
        std::fs::write(d.join("a.txt"), b"x").expect("write");
        std::fs::write(d.join("sub/b.txt"), b"yy").expect("write");
        let (mut app, mut rx) = App::new(d.to_path_buf());
        app.set_screen_size(200, 30);
        app.start();
        settle(&mut app, &mut rx).await;
        let alt = |c| Input::Key(KeyEvent::new(c, KeyModifiers::ALT));

        put_cursor_on(&mut app, "a.txt");
        app.handle_input(alt(KeyCode::Char('a')));
        app.handle_input(alt(KeyCode::Char('a')));
        assert_eq!(app.stash.count(), 1);
        app.navigate(Some((Location::local(d.join("sub")), None)));
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "b.txt");
        app.handle_input(alt(KeyCode::Char('a')));
        assert_eq!(app.stash.count(), 2);

        app.handle_input(alt(KeyCode::Char('s')));
        settle(&mut app, &mut rx).await;
        assert!(app.shows_stash(0));
        let a = d.join("a.txt").display().to_string();
        let b = d.join("sub/b.txt").display().to_string();
        let mut shown = names(app.panels[0].tab());
        shown.sort();
        assert_eq!(shown, [a.clone(), b.clone()]);
        let mut term = Terminal::new(TestBackend::new(200, 30)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        let text = format!("{}", term.backend());
        assert!(text.contains("Stash · 2 entries"), "{text}");
        assert!(text.contains(":Stash"), "{text}");
        // The stash is a local list. The targets are the real paths.
        put_cursor_on(&mut app, &b);
        assert_eq!(app.target_paths(), [d.join("sub/b.txt")]);
        // The stash cannot be a target. Backspace does nothing.
        app.handle_input(key(KeyCode::Backspace));
        settle(&mut app, &mut rx).await;
        assert!(app.shows_stash(0));
        app.handle_input(key(KeyCode::F(7)));
        assert!(app.dialogs.is_empty());

        // Alt+S again selects the same tab.
        let tabs = app.panels[0].tabs().len();
        app.handle_input(alt(KeyCode::Char('s')));
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].tabs().len(), tabs);

        // Alt+Delete removes the entry from the stash, not the file.
        put_cursor_on(&mut app, &b);
        app.handle_input(alt(KeyCode::Delete));
        settle(&mut app, &mut rx).await;
        assert_eq!(names(app.panels[0].tab()), [a]);
        assert!(d.join("sub/b.txt").exists());
        // A file that does not exist now does not show.
        std::fs::remove_file(d.join("a.txt")).expect("remove");
        app.handle_action(Action::Refresh);
        settle(&mut app, &mut rx).await;
        assert!(names(app.panels[0].tab()).is_empty());
        assert_eq!(app.stash.count(), 1);
        // The state file keeps the home directory for the stash tab.
        assert!(app.snapshot().left_tabs.iter().all(|p| p.is_absolute()));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn find_opens_a_result_tab_in_the_inactive_panel() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        std::fs::create_dir(d.join("sub")).expect("mkdir");
        std::fs::write(d.join("sub/target.txt"), b"needle").expect("write");
        std::fs::write(d.join("a.txt"), b"x").expect("write");
        let (mut app, mut rx) = App::new(d.to_path_buf());
        app.set_screen_size(200, 30);
        app.start();
        settle(&mut app, &mut rx).await;

        app.handle_input(alt_f7());
        assert_eq!(app.dialogs[0].field_text(0), "*");
        app.handle_input(key(KeyCode::Tab));
        type_text(&mut app, "needle");
        app.handle_input(key(KeyCode::Enter));
        assert!(app.dialogs.is_empty());
        // The result tab opens in the other panel. That panel is active.
        assert_eq!(app.active, 1);
        assert_eq!(app.panels[1].tabs().len(), 2);
        assert_eq!(app.panels[0].tabs().len(), 1);
        finish_find(&mut app, &mut rx).await;
        let tab = app.panels[1].tab();
        assert!(tab.location().vfs.search().is_some());
        assert_eq!(names(tab), ["sub/target.txt"]);
        let mut term = Terminal::new(TestBackend::new(200, 30)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        let text = format!("{}", term.backend());
        assert!(text.contains("sub/target "), "{text}");
        assert!(text.contains("1 found · done"), "{text}");
        assert!(text.contains("2:Search"), "{text}");
        assert!(text.contains("Search: * \"needle\" in"), "{text}");

        // The quick filter matches the full relative path.
        app.handle_input(Input::Key(KeyEvent::new(
            KeyCode::Char('s'),
            KeyModifiers::CONTROL,
        )));
        type_text(&mut app, "sub/t");
        assert_eq!(app.panels[1].tab().row_count(), 2);
        app.handle_input(key(KeyCode::Esc));

        // Enter on a file result does not leave the tab. F3 views it.
        put_cursor_on(&mut app, "sub/target.txt");
        app.handle_input(key(KeyCode::F(3)));
        assert!(app.viewer.is_some());
        app.handle_input(key(KeyCode::Esc));
        assert!(app.viewer.is_none());

        // Backspace goes to the start directory. Alt+Left goes back to
        // the results without a new search.
        app.handle_input(key(KeyCode::Backspace));
        settle(&mut app, &mut rx).await;
        assert_eq!(app.panels[1].tab().location(), &Location::local(d));
        app.handle_input(Input::Key(KeyEvent::new(KeyCode::Left, KeyModifiers::ALT)));
        settle(&mut app, &mut rx).await;
        let tab = app.panels[1].tab();
        assert!(tab.location().vfs.search().is_some());
        assert_eq!(names(tab), ["sub/target.txt"]);

        // The state file keeps the start directory for a result tab.
        assert_eq!(app.snapshot().right_tabs[1], d.to_path_buf());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn result_tab_opens_a_directory_result() {
        use crossterm::event::KeyCode;
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        std::fs::create_dir_all(d.join("one/two")).expect("mkdir");
        std::fs::write(d.join("one/two/f.txt"), b"x").expect("write");
        let (mut app, mut rx) = App::new(d.to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_input(alt_f7());
        app.dialogs[0].fields[0] = crate::dialog::Field::new("Name", "two");
        app.handle_input(key(KeyCode::Enter));
        finish_find(&mut app, &mut rx).await;
        assert_eq!(names(app.panels[1].tab()), ["one/two"]);
        put_cursor_on(&mut app, "one/two");
        app.handle_input(key(KeyCode::Enter));
        settle(&mut app, &mut rx).await;
        let tab = app.panels[1].tab();
        assert_eq!(tab.location(), &Location::local(d.join("one/two")));
        assert_eq!(names(tab), ["f.txt"]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn result_tab_copy_delete_and_rename_use_the_real_paths() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let dir = tempfile::tempdir().expect("tempdir");
        let d = dir.path();
        let src = d.join("src");
        let dest = d.join("dest");
        std::fs::create_dir_all(src.join("a")).expect("mkdir");
        std::fs::create_dir_all(src.join("b")).expect("mkdir");
        std::fs::create_dir(&dest).expect("mkdir");
        std::fs::write(src.join("a/x.txt"), b"one").expect("write");
        std::fs::write(src.join("b/x.txt"), b"two").expect("write");
        std::os::unix::fs::symlink(src.join("a"), src.join("link")).expect("link");
        let (mut app, mut rx) = App::new(src.clone());
        app.start();
        settle(&mut app, &mut rx).await;

        app.handle_input(alt_f7());
        app.dialogs[0].fields[0] = crate::dialog::Field::new("Name", "x.txt;link");
        app.handle_input(key(KeyCode::Enter));
        finish_find(&mut app, &mut rx).await;
        assert_eq!(app.active, 1);
        let mut found = names(app.panels[1].tab());
        found.sort();
        assert_eq!(found, ["a/x.txt", "b/x.txt", "link"]);
        app.navigate_panel(0, Some((Location::local(&dest), None)));
        settle(&mut app, &mut rx).await;

        // `+` compares the pattern with the file name, not the path.
        app.panels[1]
            .tab_mut()
            .mark_matching(true, |n| n == "x.txt");
        assert_eq!(app.panels[1].tab().marked_stats().count(), 2);

        // F5 copies a/x.txt to dest/x.txt. The second x.txt gives a
        // conflict. It does not replace the first copy.
        app.handle_input(key(KeyCode::F(5)));
        assert_eq!(app.dialogs[0].field_text(0), dest.to_string_lossy());
        app.handle_input(key(KeyCode::Enter));
        while !app
            .dialogs
            .iter()
            .any(|dl| matches!(dl.purpose, Purpose::JobConflict(_)))
        {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
        assert_eq!(std::fs::read(dest.join("x.txt")).expect("copy"), b"one");
        assert!(!dest.join("a").exists());
        app.handle_input(key(KeyCode::Char('s')));
        run_jobs(&mut app, &mut rx).await;
        settle(&mut app, &mut rx).await;
        assert_eq!(std::fs::read(dest.join("x.txt")).expect("copy"), b"one");
        assert_eq!(std::fs::read(src.join("b/x.txt")).expect("source"), b"two");

        // F5 and F6 to a result tab are refused.
        app.handle_input(key(KeyCode::Tab));
        app.handle_input(key(KeyCode::F(5)));
        assert!(app.dialogs.is_empty());
        assert!(matches!(&app.status_message, Some((_, Severity::Error))));
        app.handle_input(key(KeyCode::Tab));

        // Shift+F8 on the link deletes the link only. The tab reads the
        // results again and drops the link.
        app.panels[1].tab_mut().mark_all(false);
        put_cursor_on(&mut app, "link");
        app.handle_input(Input::Key(KeyEvent::new(
            KeyCode::F(8),
            KeyModifiers::SHIFT,
        )));
        app.handle_input(key(KeyCode::Char('d')));
        run_jobs(&mut app, &mut rx).await;
        settle(&mut app, &mut rx).await;
        assert!(std::fs::symlink_metadata(src.join("link")).is_err());
        assert_eq!(std::fs::read(src.join("a/x.txt")).expect("kept"), b"one");
        let mut found = names(app.panels[1].tab());
        found.sort();
        assert_eq!(found, ["a/x.txt", "b/x.txt"]);

        // Shift+F6 gives the file name. The rename stays in b/.
        put_cursor_on(&mut app, "b/x.txt");
        app.handle_input(Input::Key(KeyEvent::new(
            KeyCode::F(6),
            KeyModifiers::SHIFT,
        )));
        let ir = app.inline_rename.as_ref().expect("inline rename");
        assert_eq!(ir.dialog.text(), "x.txt");
        type_text(&mut app, "x2.txt");
        app.handle_input(key(KeyCode::Enter));
        run_jobs(&mut app, &mut rx).await;
        settle(&mut app, &mut rx).await;
        assert_eq!(
            std::fs::read(src.join("b/x2.txt")).expect("renamed"),
            b"two"
        );
        let mut found = names(app.panels[1].tab());
        found.sort();
        assert_eq!(found, ["a/x.txt", "b/x2.txt"]);
        assert_eq!(
            app.panels[1].tab().cursor_entry().map(|e| e.name()),
            Some("b/x2.txt".as_ref())
        );

        // F7, Ctrl+M and Shift+F2 are refused in a result tab.
        app.handle_input(key(KeyCode::F(7)));
        assert!(app.dialogs.is_empty());
        app.handle_input(ctrl_m());
        assert!(app.multi_rename.is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn esc_and_close_tab_stop_the_search() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.txt"), b"x").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        let search = |app: &App| {
            app.panels[app.active]
                .tab()
                .location()
                .vfs
                .search()
                .map(|s| s.stop_flag())
        };

        // The search state changes only in the event loop. Thus the
        // search is still "searching" here.
        app.handle_input(alt_f7());
        app.handle_input(key(KeyCode::Enter));
        let flag = search(&app).expect("result tab");
        app.handle_input(key(KeyCode::Esc));
        assert!(flag.load(std::sync::atomic::Ordering::Relaxed));
        finish_find(&mut app, &mut rx).await;

        app.handle_input(alt_f7());
        app.handle_input(key(KeyCode::Enter));
        let flag = search(&app).expect("result tab");
        assert!(!flag.load(std::sync::atomic::Ordering::Relaxed));
        app.handle_input(Input::Key(KeyEvent::new(
            KeyCode::Char('w'),
            KeyModifiers::CONTROL,
        )));
        assert!(flag.load(std::sync::atomic::Ordering::Relaxed));

        // A bad pattern gives an error and no tab.
        let (active, tabs) = (app.active, app.panels[1 - app.active].tabs().len());
        app.handle_input(alt_f7());
        app.dialogs[0].fields[0] = crate::dialog::Field::new("Name", "[");
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(app.active, active);
        assert_eq!(app.panels[1 - active].tabs().len(), tabs);
        assert!(matches!(app.status_message, Some((_, Severity::Error))));
    }

    async fn wait_preview(app: &mut App, rx: &mut mpsc::UnboundedReceiver<AppEvent>) {
        while matches!(app.preview.body, preview::Body::Empty) {
            let ev = tokio::time::timeout(Duration::from_secs(5), rx.recv())
                .await
                .expect("preview event")
                .expect("channel open");
            app.handle_app_event(ev);
        }
    }

    fn screen_text(app: &App) -> String {
        let mut term = Terminal::new(TestBackend::new(120, 24)).expect("terminal");
        term.draw(|f| ui::draw(f, app)).expect("draw");
        format!("{}", term.backend())
    }

    #[tokio::test]
    async fn preview_panel_shows_the_cursor_entry() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.txt"), b"hello preview\nsecond").expect("write");
        std::fs::create_dir(dir.path().join("sub")).expect("dir");
        std::fs::write(dir.path().join("sub/inner.txt"), b"x").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        assert!(!screen_text(&app).contains("Preview"));
        put_cursor_on(&mut app, "a.txt");
        app.handle_input(Input::Key(KeyEvent::new(
            crossterm::event::KeyCode::Char('q'),
            KeyModifiers::ALT,
        )));
        assert!(app.preview.on);
        wait_preview(&mut app, &mut rx).await;
        let text = screen_text(&app);
        assert!(text.contains("Preview"), "{text}");
        assert!(text.contains("hello preview"), "{text}");
        assert!(text.contains("a.txt"), "{text}");
        assert!(app.snapshot().preview_panel);
        put_cursor_on(&mut app, "sub");
        app.handle_input(Input::Key(KeyEvent::new(
            crossterm::event::KeyCode::Null,
            KeyModifiers::NONE,
        )));
        assert!(matches!(app.preview.body, preview::Body::Empty));
        wait_preview(&mut app, &mut rx).await;
        assert!(screen_text(&app).contains("inner.txt"));
    }

    #[tokio::test]
    async fn preview_panel_moves_with_tab_and_keeps_the_hidden_panel() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a.txt"), b"hello").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "a.txt");
        app.handle_action(Action::PreviewPanel);
        wait_preview(&mut app, &mut rx).await;
        app.handle_action(Action::SwitchPanel);
        assert_eq!(app.active, 1);
        // The right panel is active now and the preview is on the left.
        let target = app.panels[0].tab().location().clone();
        assert_eq!(target.path, dir.path());
        app.handle_action(Action::PreviewPanel);
        assert!(!app.preview.on);
        assert!(!app.snapshot().preview_panel);
    }

    #[tokio::test]
    async fn mouse_on_the_preview_does_not_touch_the_hidden_panel() {
        let dir = tempfile::tempdir().expect("tempdir");
        for n in ["a", "b", "c"] {
            std::fs::write(dir.path().join(n), b"x").expect("write");
        }
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.set_screen_size(120, 24);
        app.start();
        settle(&mut app, &mut rx).await;
        app.handle_action(Action::PreviewPanel);
        let cursor = app.panels[1].tab().cursor();
        let at = |kind, col, row| MouseInput { kind, col, row };
        let now = std::time::Instant::now();
        app.handle_mouse(at(MouseKind::Left, 100, 6), now);
        app.handle_mouse(at(MouseKind::Right, 100, 6), now);
        assert_eq!(app.active, 0);
        assert_eq!(app.panels[1].tab().cursor(), cursor);
        assert!(app.panels[1].tab().marked_entries().is_empty());
        app.handle_mouse(at(MouseKind::WheelDown, 100, 6), now);
        assert_eq!(app.panels[1].tab().scroll(), 0);
    }

    #[tokio::test]
    async fn stale_preview_result_is_dropped() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("a"), b"first").expect("write");
        std::fs::write(dir.path().join("b"), b"second").expect("write");
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, "a");
        app.handle_action(Action::PreviewPanel);
        let old = app.preview.generation();
        put_cursor_on(&mut app, "b");
        app.sync_preview(Duration::ZERO);
        assert_ne!(old, app.preview.generation());
        app.handle_app_event(AppEvent::PreviewLoaded {
            generation: old,
            body: preview::Body::Error("old".into()),
        });
        assert!(matches!(app.preview.body, preview::Body::Empty));
        wait_preview(&mut app, &mut rx).await;
        let text = screen_text(&app);
        assert!(text.contains("second") && !text.contains("first"), "{text}");
    }

    #[test]
    fn f1_opens_the_help_screen_and_esc_closes_it() {
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        app.handle_input(Input::Key(KeyEvent::new(
            crossterm::event::KeyCode::F(1),
            KeyModifiers::NONE,
        )));
        assert!(app.help.is_some());
        app.handle_input(Input::Key(KeyEvent::new(
            crossterm::event::KeyCode::Char('q'),
            KeyModifiers::NONE,
        )));
        assert_eq!(
            app.help.as_ref().map(|h| h.filter().to_string()),
            Some("q".into())
        );
        assert!(!app.quit);
        app.handle_input(Input::Key(KeyEvent::new(
            crossterm::event::KeyCode::Esc,
            KeyModifiers::NONE,
        )));
        assert!(app.help.is_none());
    }

    #[test]
    fn esc_opens_the_menu_bar_and_esc_closes_it() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let (mut app, _rx) = App::new("/tmp".into());
        let k = |c| Input::Key(KeyEvent::new(c, KeyModifiers::NONE));
        app.handle_input(k(KeyCode::Esc));
        assert_eq!(app.menu_bar, Some(MenuBar::new()));
        app.handle_input(k(KeyCode::Right));
        assert_eq!(app.menu_bar.map(|b| b.menu), Some(1));
        app.handle_input(k(KeyCode::Left));
        app.handle_input(k(KeyCode::Left));
        assert_eq!(app.menu_bar.map(|b| b.menu), Some(5));
        app.handle_input(k(KeyCode::Down));
        app.handle_input(k(KeyCode::Esc));
        assert!(app.menu_bar.is_none());
    }

    #[test]
    fn f10_closes_the_menu_bar_and_quits_when_closed() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let (mut app, _rx) = App::new("/tmp".into());
        let k = |c| Input::Key(KeyEvent::new(c, KeyModifiers::NONE));
        app.handle_input(k(KeyCode::Esc));
        app.handle_input(k(KeyCode::F(10)));
        assert!(app.menu_bar.is_none());
        assert!(app.dialogs.is_empty() && !app.quit);
        app.handle_input(k(KeyCode::F(10)));
        assert!(app.quit || !app.dialogs.is_empty());
    }

    #[test]
    fn enter_runs_the_item_after_closing_the_bar() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let (mut app, _rx) = App::new("/tmp".into());
        let k = |c| Input::Key(KeyEvent::new(c, KeyModifiers::NONE));
        let before = app.show_hidden;
        app.handle_input(k(KeyCode::Esc));
        for _ in 0..3 {
            app.handle_input(k(KeyCode::Right));
        }
        app.handle_input(k(KeyCode::Enter));
        assert!(app.menu_bar.is_none());
        assert_eq!(app.show_hidden, !before);
    }

    #[test]
    fn a_letter_runs_the_first_matching_item() {
        use crossterm::event::{KeyCode, KeyModifiers};
        let (mut app, _rx) = App::new("/tmp".into());
        let k = |c| Input::Key(KeyEvent::new(c, KeyModifiers::NONE));
        app.handle_input(k(KeyCode::Esc));
        app.handle_input(k(KeyCode::Char('z')));
        assert!(app.menu_bar.is_some());
        app.handle_input(k(KeyCode::Left));
        app.handle_input(k(KeyCode::Char('A')));
        assert!(app.menu_bar.is_none());
        assert_eq!(app.dialogs.len(), 1);
        assert_eq!(app.dialogs[0].title, "About tuifile");
    }

    #[test]
    fn the_menu_bar_shows_the_bound_keys() {
        use crossterm::event::KeyCode;
        let (mut app, _rx) = App::new("/tmp".into());
        let mut config = tuifile_core::config::Config::default();
        config.keys.insert("ctrl+g".into(), "toggle_hidden".into());
        let mut keymap = Keymap::double_commander();
        keymap.unbind(keymap::parse_chord("ctrl+h").expect("key"));
        assert!(keymap.apply(&config.keys).is_empty());
        app.keymap = keymap;
        app.set_screen_size(100, 30);
        app.handle_input(key(KeyCode::Esc));
        let mut term = Terminal::new(TestBackend::new(100, 30)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        assert!(
            line(&term, 0).starts_with(" File  Mark  Commands"),
            "{}",
            line(&term, 0)
        );
        assert!(line(&term, 2).contains("View") && line(&term, 2).contains("F3"));
        app.handle_input(key(KeyCode::Right));
        app.handle_input(key(KeyCode::Right));
        app.handle_input(key(KeyCode::Right));
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        assert!(line(&term, 2).contains("Hidden files") && line(&term, 2).contains("Ctrl+G"));
    }

    #[test]
    fn the_mouse_opens_the_menu_bar_and_clicks_items() {
        use crate::mouse::{MouseInput, MouseKind};
        let (mut app, _rx) = App::new("/tmp".into());
        app.set_screen_size(100, 30);
        let at = |col, row| MouseInput {
            kind: MouseKind::Left,
            col,
            row,
        };
        let t = std::time::Instant::now();
        // The title "Show" starts at column 22: " File  Mark  Commands ".
        app.handle_mouse(at(23, 0), t);
        assert_eq!(app.menu_bar.map(|b| b.menu), Some(3));
        let before = app.show_hidden;
        app.handle_mouse(at(24, 2), t);
        assert!(app.menu_bar.is_none());
        assert_eq!(app.show_hidden, !before);
        app.handle_mouse(at(2, 0), t);
        assert!(app.menu_bar.is_some());
        app.handle_mouse(at(90, 20), t);
        assert!(app.menu_bar.is_none());
    }

    async fn inline_app(
        files: &[&str],
    ) -> (tempfile::TempDir, App, mpsc::UnboundedReceiver<AppEvent>) {
        let dir = tempfile::tempdir().expect("tempdir");
        for n in files {
            std::fs::write(dir.path().join(n), n.as_bytes()).expect("write");
        }
        let (mut app, mut rx) = App::new(dir.path().to_path_buf());
        app.set_screen_size(100, 30);
        app.start();
        settle(&mut app, &mut rx).await;
        put_cursor_on(&mut app, files[0]);
        (dir, app, rx)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn f2_starts_the_inline_rename_with_the_full_name_selected() {
        use crossterm::event::KeyCode;
        let (_dir, mut app, _rx) = inline_app(&["a.txt"]).await;
        app.handle_input(key(KeyCode::F(2)));
        assert!(app.dialogs.is_empty());
        let ir = app.inline_rename.as_ref().expect("inline rename");
        let input = ir.dialog.input.as_ref().expect("input");
        assert_eq!(input.text(), "a.txt");
        assert_eq!(input.cursor(), 5);
        assert_eq!(input.selection(), Some((0, 5)));
        let mut term = Terminal::new(TestBackend::new(100, 30)).expect("terminal");
        term.draw(|f| ui::draw(f, &app)).expect("draw");
        assert!(format!("{}", term.backend()).contains("a.txt"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn inline_rename_renames_a_file() {
        use crossterm::event::KeyCode;
        let (dir, mut app, mut rx) = inline_app(&["a.txt"]).await;
        app.handle_input(key(KeyCode::F(2)));
        type_text(&mut app, "abc.txt");
        app.handle_input(key(KeyCode::Enter));
        assert!(app.inline_rename.is_none());
        run_jobs(&mut app, &mut rx).await;
        settle(&mut app, &mut rx).await;
        assert!(dir.path().join("abc.txt").is_file());
        assert!(!dir.path().join("a.txt").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn inline_rename_stops_without_a_change() {
        use crossterm::event::KeyCode;
        let (dir, mut app, _rx) = inline_app(&["a.txt", "b.txt"]).await;
        app.handle_input(key(KeyCode::F(2)));
        type_text(&mut app, "x");
        app.handle_input(key(KeyCode::Esc));
        assert!(app.inline_rename.is_none());
        assert!(app.jobs.is_idle());
        app.handle_input(key(KeyCode::F(2)));
        type_text(&mut app, "x");
        app.handle_input(key(KeyCode::Down));
        assert!(app.inline_rename.is_none());
        assert!(app.jobs.is_idle());
        assert!(dir.path().join("a.txt").is_file());
        assert!(!dir.path().join("ax.txt").exists());
    }

    #[tokio::test]
    async fn inline_rename_edits_like_a_text_field() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let (_dir, mut app, _rx) = inline_app(&["my-file.txt"]).await;
        app.handle_input(key(KeyCode::F(2)));
        let cursor = |app: &App| {
            let i = app
                .inline_rename
                .as_ref()
                .and_then(|r| r.dialog.input.as_ref());
            i.map(|i| (i.cursor(), i.selected_text().map(str::to_string)))
        };
        app.handle_input(key(KeyCode::End));
        assert_eq!(cursor(&app), Some((11, None)));
        app.handle_input(key(KeyCode::Home));
        assert_eq!(cursor(&app), Some((0, None)));
        let ctrl = |code| Input::Key(KeyEvent::new(code, KeyModifiers::CONTROL));
        app.handle_input(ctrl(KeyCode::Right));
        assert_eq!(cursor(&app), Some((2, None)));
        app.handle_input(Input::Key(KeyEvent::new(
            KeyCode::Right,
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        )));
        assert_eq!(cursor(&app), Some((7, Some("-file".to_string()))));
        assert!(app.inline_rename.is_some());

        let area = app.inline_rename_area().expect("area");
        let now = std::time::Instant::now();
        let mouse = |kind, col| MouseInput {
            kind,
            col,
            row: area.y,
        };
        app.handle_mouse(mouse(MouseKind::Left, area.x + 3), now);
        assert_eq!(cursor(&app), Some((3, None)));
        app.handle_mouse(mouse(MouseKind::LeftDrag, area.x + 7), now);
        app.handle_mouse(mouse(MouseKind::LeftUp, area.x + 7), now);
        assert_eq!(cursor(&app), Some((7, Some("file".to_string()))));
        assert!(app.inline_rename.is_some());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn inline_rename_stops_on_a_click() {
        use crossterm::event::KeyCode;
        let (_dir, mut app, _rx) = inline_app(&["a.txt"]).await;
        app.handle_input(key(KeyCode::F(2)));
        app.handle_mouse(
            MouseInput {
                kind: MouseKind::Left,
                col: 1,
                row: 1,
            },
            std::time::Instant::now(),
        );
        assert!(app.inline_rename.is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rename_dialog_opens_the_dialog() {
        let (_dir, mut app, _rx) = inline_app(&["a.txt"]).await;
        app.handle_action(Action::RenameDialog);
        assert!(app.inline_rename.is_none());
        let d = app.dialogs.last().expect("dialog");
        assert_eq!(d.text(), "a.txt");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn inline_rename_to_an_existing_name_keeps_both_files() {
        use crossterm::event::KeyCode;
        let (dir, mut app, mut rx) = inline_app(&["a.txt", "b.txt"]).await;
        app.handle_input(key(KeyCode::F(2)));
        app.handle_input(key(KeyCode::Backspace));
        for _ in 0..4 {
            app.handle_input(key(KeyCode::Delete));
        }
        type_text(&mut app, "b.txt");
        app.handle_input(key(KeyCode::Enter));
        // The job gives the same error as the dialog. Both files stay.
        while !app
            .dialogs
            .iter()
            .any(|d| matches!(d.purpose, Purpose::JobConflict(_) | Purpose::JobError(_)))
        {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
        assert_eq!(
            std::fs::read(dir.path().join("a.txt")).expect("a"),
            b"a.txt"
        );
        assert_eq!(
            std::fs::read(dir.path().join("b.txt")).expect("b"),
            b"b.txt"
        );
    }
}
