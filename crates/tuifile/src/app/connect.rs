//! Remote connections: the connection pool, the questions of the VFS
//! and the download of remote files for the viewer.
//!
//! A connection opens in a background task. The task asks the user
//! through the event loop. The questions are the host key and the
//! password. The app keeps each open connection in a pool. The pool key
//! is the key of the URL. A second request for the same key uses the
//! open connection.

use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime},
};

use async_trait::async_trait;
use tokio::sync::{mpsc, oneshot};
use tuifile_core::config::{Connection, write_connections};
use tuifile_core::ipc::{Chain, Message};
use tuifile_core::remote::{
    FtpConfig, FtpVfs, Prompter, RemoteUrl, Scheme, SecretKind, SftpConfig, SftpVfs,
};
use tuifile_core::{Location, Vfs};

use super::{AppEvent, Severity, expand_home, extract_temp};
use crate::{
    dialog::{Dialog, HOST_KEY_BUTTONS, OK_BUTTON, Purpose, Tone},
    menu::{ConnectMenu, MenuAction, MenuOutcome},
    panel::Tab,
};

/// The largest remote file that the viewer gets.
const VIEW_LIMIT: u64 = 64 * 1024 * 1024;

/// The wait before a download for follow mode starts. A fast cursor
/// stops the download before it starts.
const VIEW_DELAY: Duration = Duration::from_millis(250);

/// The number of downloaded files that the app keeps for the viewer.
const VIEW_CACHE: usize = 4;

/// The data that identifies a downloaded file: the id of the VFS, the
/// path, the size and the modification time.
pub(super) type ViewKey = (String, PathBuf, u64, SystemTime);

/// An open connection.
pub struct Session {
    /// The VFS of the connection.
    pub vfs: Arc<dyn Vfs>,
    /// The home directory of the user on the server.
    pub home: PathBuf,
    /// The private key file of the connection settings, as the user
    /// wrote it.
    pub identity: Option<String>,
    sftp: Option<Arc<SftpVfs>>,
    ftp: Option<Arc<FtpVfs>>,
}

impl Session {
    /// Make a session for a VFS that needs no close.
    pub fn new(vfs: Arc<dyn Vfs>, home: PathBuf, identity: Option<String>) -> Self {
        Self {
            vfs,
            home,
            identity,
            sftp: None,
            ftp: None,
        }
    }

    /// Close the connection.
    async fn close(&self) {
        if let Some(s) = &self.sftp {
            s.close().await;
        }
        if let Some(f) = &self.ftp {
            f.close().await;
        }
    }
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("vfs", &self.vfs.id())
            .field("home", &self.home)
            .finish()
    }
}

/// Open a connection. This is the one place that chooses the protocol.
///
/// # Errors
///
/// Returns the text for the user when the connection does not open.
pub async fn connect_session(
    url: RemoteUrl,
    identity: Option<String>,
    prompter: Arc<dyn Prompter>,
) -> Result<Session, String> {
    match url.scheme {
        Scheme::Sftp => {
            let config = SftpConfig::new(url, identity.as_deref().map(expand_home));
            let vfs = SftpVfs::connect(config, prompter)
                .await
                .map_err(|e| e.to_string())?;
            let home = vfs.home().to_path_buf();
            let sftp = Arc::new(vfs);
            let vfs: Arc<dyn Vfs> = sftp.clone();
            Ok(Session {
                vfs,
                home,
                identity,
                sftp: Some(sftp),
                ftp: None,
            })
        }
        Scheme::Ftp | Scheme::Ftps => {
            let vfs = FtpVfs::connect(FtpConfig::new(url), prompter)
                .await
                .map_err(|e| e.to_string())?;
            let home = vfs.home().to_path_buf();
            let ftp = Arc::new(vfs);
            let vfs: Arc<dyn Vfs> = ftp.clone();
            Ok(Session {
                vfs,
                home,
                identity,
                sftp: None,
                ftp: Some(ftp),
            })
        }
    }
}

/// A question of a connection to the user.
#[derive(Debug)]
pub enum Prompt {
    /// The host is not in `known_hosts`.
    HostKey {
        /// The host name.
        host: String,
        /// The port.
        port: u16,
        /// The type of the key, for example `ssh-ed25519`.
        key_type: String,
        /// The SHA256 fingerprint of the key.
        fingerprint: String,
        /// The answer. True accepts the key.
        reply: oneshot::Sender<bool>,
    },
    /// A password or a passphrase.
    Secret {
        /// The title of the dialog.
        title: String,
        /// The text of the question.
        text: String,
        /// The answer. `None` means that the user stopped.
        reply: oneshot::Sender<Option<String>>,
    },
}

/// The link between a connection task and the user. It sends each
/// question to the event loop and waits for the answer.
pub struct AppPrompter {
    tx: mpsc::UnboundedSender<AppEvent>,
}

impl AppPrompter {
    /// Make a prompter that sends its questions to `tx`.
    pub fn new(tx: mpsc::UnboundedSender<AppEvent>) -> Self {
        Self { tx }
    }
}

#[async_trait]
impl Prompter for AppPrompter {
    async fn confirm_host_key(
        &self,
        host: &str,
        port: u16,
        key_type: &str,
        fingerprint: &str,
    ) -> bool {
        let (reply, answer) = oneshot::channel();
        let prompt = Prompt::HostKey {
            host: host.to_string(),
            port,
            key_type: key_type.to_string(),
            fingerprint: fingerprint.to_string(),
            reply,
        };
        if self.tx.send(AppEvent::Prompt(prompt)).is_err() {
            return false;
        }
        answer.await.unwrap_or(false)
    }

    async fn ask_secret(&self, kind: SecretKind, prompt: &str) -> Option<String> {
        let (reply, answer) = oneshot::channel();
        let title = match kind {
            SecretKind::Password => "Password",
            SecretKind::Passphrase(_) => "Passphrase",
        };
        let prompt = Prompt::Secret {
            title: title.to_string(),
            text: prompt.to_string(),
            reply,
        };
        self.tx.send(AppEvent::Prompt(prompt)).ok()?;
        answer.await.ok().flatten()
    }
}

/// The newest list of connections that a write must save.
type PendingConnections = Arc<Mutex<Option<Vec<Connection>>>>;

/// The state of the remote connections of the app.
#[derive(Default)]
pub(super) struct RemoteState {
    /// The open connections. The key is the key of the URL.
    pub pool: std::collections::HashMap<String, Session>,
    /// The connections that open now: the key and the host name.
    pub connecting: Vec<(String, String)>,
    prompts: VecDeque<Prompt>,
    prompt_active: Option<Prompt>,
    pending: PendingConnections,
    view_download: Option<ViewKey>,
    view_task: Option<tokio::task::AbortHandle>,
    view_cache: Vec<(ViewKey, PathBuf)>,
}

/// The key of the connection that shows a location, if any. A location
/// in an archive on a server has the key of the server.
pub(super) fn remote_key(location: &Location) -> Option<String> {
    let anchor = location.local_anchor();
    let url = anchor.vfs.url()?;
    RemoteUrl::parse(&url).ok().map(|u| u.key())
}

/// The local directory of a tab. For a remote tab, it is the directory
/// of the newest local location of the history. When the history has
/// none, it is the home directory.
pub(super) fn tab_local_dir(tab: &Tab) -> PathBuf {
    let location = tab.location();
    if remote_key(location).is_none() {
        return super::local_dir(location);
    }
    tab.last_local()
        .map_or_else(|| expand_home("~"), |l| super::local_dir(&l))
}

impl super::App {
    /// The text for the status bar while a connection opens.
    pub fn connecting_text(&self) -> Option<String> {
        let (_, host) = self.remote.connecting.first()?;
        Some(format!("Connecting to {host}"))
    }

    /// Open the connection menu.
    pub(super) fn open_connect_menu(&mut self) {
        self.connect_menu = Some(ConnectMenu::new(self.connections.len()));
    }

    /// Do an action in the connection menu.
    pub(super) fn handle_connect_menu_action(&mut self, action: MenuAction) {
        let Some(menu) = &mut self.connect_menu else {
            return;
        };
        match action {
            MenuAction::Add => self.save_current_connection(),
            MenuAction::Remove => {
                if let Some(i) = menu.selected_connection()
                    && i < self.connections.len()
                {
                    self.connections.remove(i);
                    menu.set_connections(self.connections.len(), i + 1);
                    self.connections_changed();
                }
            }
            MenuAction::Change => {}
            _ => match menu.list.handle(action) {
                MenuOutcome::Open => {}
                MenuOutcome::Revert => self.connect_menu = None,
                MenuOutcome::Keep => {
                    let Some(menu) = self.connect_menu.take() else {
                        return;
                    };
                    match menu.selected_connection() {
                        None => self.open_dialog(Dialog::input(
                            "Quick connect",
                            "URL, for example sftp://user@host:22/path:",
                            "sftp://",
                            Purpose::QuickConnect,
                        )),
                        Some(i) => self.open_saved_connection(i),
                    }
                }
            },
        }
    }

    /// Open the connection with this index in the config.
    fn open_saved_connection(&mut self, index: usize) {
        let Some(c) = self.connections.get(index) else {
            return;
        };
        match c.remote_url() {
            Ok(url) => {
                let identity = c.identity.clone();
                self.open_connection(url, identity);
            }
            Err(e) => {
                let text = format!("Bad URL in the connection \"{}\": {e}", c.name);
                self.status_message = Some((text, Severity::Error));
            }
        }
    }

    /// Add the remote directory of the active panel to the connections.
    fn save_current_connection(&mut self) {
        let location = self.panels[self.active].tab().location().clone();
        if !location.is_remote() {
            let text = "The panel does not show a remote directory";
            self.status_message = Some((text.into(), Severity::Warn));
            return;
        }
        // The URL parser accepts only UTF-8 paths.
        if location.path.to_str().is_none() {
            let text = "Cannot save a connection to a path that is not UTF-8";
            self.status_message = Some((text.into(), Severity::Error));
            return;
        }
        // The URL has percent codes. The name is the text for the user.
        let Some(url) = location.url() else {
            return;
        };
        // An old entry can have a raw path. Compare the parsed URLs, and
        // write the encoded URL to a matching old entry.
        let parsed = RemoteUrl::parse(&url).ok();
        let same =
            |c: &Connection| c.url == url || (parsed.is_some() && c.remote_url().ok() == parsed);
        let selected = match self.connections.iter().position(same) {
            Some(i) => {
                if self.connections[i].url != url {
                    self.connections[i].url = url;
                    self.connections_changed();
                }
                i
            }
            None => {
                let identity = remote_key(&location)
                    .and_then(|k| self.remote.pool.get(&k))
                    .and_then(|s| s.identity.clone());
                self.connections.push(Connection {
                    name: location.display(),
                    url,
                    identity,
                });
                self.connections_changed();
                self.connections.len() - 1
            }
        };
        if let Some(menu) = &mut self.connect_menu {
            menu.set_connections(self.connections.len(), selected + 1);
        }
    }

    /// Write the connections to the config file in a background task.
    fn connections_changed(&mut self) {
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
            .remote
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(self.connections.clone());
        self.applied_config.connections = self.connections.clone();
        let pending = Arc::clone(&self.remote.pending);
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = pending.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(list) = guard.take() else {
                return;
            };
            let message = match write_connections(&path, &list) {
                Ok(()) => ("Saved the connections".to_string(), Severity::Info),
                Err(e) => (e, Severity::Error),
            };
            let _ = tx.send(AppEvent::Notice { message });
        });
    }

    /// Read the URL of the dialog "Quick connect" and open it.
    pub(super) fn quick_connect(&mut self, text: &str) {
        match RemoteUrl::parse(text.trim()) {
            Ok(url) => self.open_connection(url, None),
            Err(e) => self.status_message = Some((format!("Bad URL: {e}"), Severity::Error)),
        }
    }

    /// Show a remote directory in the active panel. An open connection
    /// shows it at once. Otherwise a background task opens a connection.
    pub fn open_connection(&mut self, url: RemoteUrl, identity: Option<String>) {
        let key = url.key();
        if let Some(session) = self.remote.pool.get(&key) {
            let path = url
                .path
                .as_deref()
                .map_or_else(|| session.home.clone(), PathBuf::from);
            let location = Location::new(Arc::clone(&session.vfs), path);
            self.navigate(Some((location, None)));
            return;
        }
        if self.remote.connecting.iter().any(|(k, _)| *k == key) {
            let text = format!("A connection to {} opens now", url.host);
            self.status_message = Some((text, Severity::Info));
            return;
        }
        self.remote.connecting.push((key.clone(), url.host.clone()));
        let panel = self.active;
        let path = url.path.clone();
        let tx = self.tx.clone();
        let prompter = Arc::new(AppPrompter::new(tx.clone()));
        tokio::spawn(async move {
            let result = connect_session(url, identity, prompter).await;
            let _ = tx.send(AppEvent::Connected {
                key,
                panel,
                path,
                result,
            });
        });
    }

    /// A connection task is complete.
    pub(super) fn connected(
        &mut self,
        key: String,
        panel: usize,
        path: Option<String>,
        result: Result<Session, String>,
    ) {
        self.remote.connecting.retain(|(k, _)| *k != key);
        match result {
            Ok(session) => {
                let path = path.map_or_else(|| session.home.clone(), PathBuf::from);
                let location = Location::new(Arc::clone(&session.vfs), path);
                self.remote.pool.insert(key, session);
                self.navigate_panel(panel, Some((location, None)));
            }
            Err(message) => self.open_dialog(Dialog::confirm(
                "Connection failed",
                vec![message],
                &OK_BUTTON,
                Tone::Danger,
                Purpose::Notice,
            )),
        }
    }

    /// Close the connection of the active panel. The panel goes to its
    /// last local location.
    pub(super) fn disconnect(&mut self) {
        let tab = self.panels[self.active].tab();
        let Some(key) = remote_key(tab.location()) else {
            let text = "The panel does not show a remote directory";
            self.status_message = Some((text.into(), Severity::Warn));
            return;
        };
        let target = tab
            .last_local()
            .unwrap_or_else(|| Location::local(expand_home("~")));
        self.navigate(Some((target, None)));
        self.release_unused(&key);
    }

    /// Close all connections when the program stops. The function waits
    /// at most one second. A server that does not answer does not
    /// block the exit.
    pub(super) async fn close_connections(&mut self) {
        let mut tasks = tokio::task::JoinSet::new();
        for (_, session) in self.remote.pool.drain() {
            tasks.spawn(async move { session.close().await });
        }
        let wait = async { while tasks.join_next().await.is_some() {} };
        if tokio::time::timeout(std::time::Duration::from_secs(1), wait)
            .await
            .is_err()
        {
            tracing::warn!("a connection did not close in time");
        }
    }

    /// Close the connection with this key when no tab uses it.
    fn release_unused(&mut self, key: &str) {
        let used = self
            .panels
            .iter()
            .flat_map(|p| p.tabs())
            .any(|t| remote_key(t.load_location()).as_deref() == Some(key));
        if used {
            return;
        }
        if let Some(session) = self.remote.pool.remove(key) {
            tokio::spawn(async move { session.close().await });
        }
    }

    /// Add a question of a connection. It shows when no dialog is open.
    pub(super) fn add_prompt(&mut self, prompt: Prompt) {
        self.remote.prompts.push_back(prompt);
    }

    /// Open the dialog of the next question, when no dialog is open.
    pub(super) fn show_prompt(&mut self) {
        if self.remote.prompt_active.is_some() || !self.dialogs.is_empty() {
            return;
        }
        let Some(prompt) = self.remote.prompts.pop_front() else {
            return;
        };
        let dialog = match &prompt {
            Prompt::HostKey {
                host,
                port,
                key_type,
                fingerprint,
                ..
            } => Dialog::confirm(
                "Unknown host",
                vec![
                    format!("The host {host}:{port} is not in known_hosts."),
                    format!("Key: {key_type} {fingerprint}"),
                    "Accept the key and connect?".to_string(),
                ],
                &HOST_KEY_BUTTONS,
                Tone::Warn,
                Purpose::HostKey,
            ),
            Prompt::Secret { title, text, .. } => {
                Dialog::secret_input(title.clone(), text.clone(), Purpose::Secret)
            }
        };
        self.remote.prompt_active = Some(prompt);
        self.open_dialog(dialog);
    }

    /// Answer the open question of the host key.
    pub(super) fn answer_host_key(&mut self, accept: bool) {
        if let Some(Prompt::HostKey { reply, .. }) = self.remote.prompt_active.take() {
            let _ = reply.send(accept);
        }
    }

    /// Answer the open question for a secret. `None` means that the user
    /// stopped.
    pub(super) fn answer_secret(&mut self, secret: Option<String>) {
        if let Some(Prompt::Secret { reply, .. }) = self.remote.prompt_active.take() {
            let _ = reply.send(secret);
        }
    }

    /// Show the file at the cursor of the active panel in the viewer. The
    /// file is on a server. A background task copies it to a temporary
    /// directory first. Only the newest request counts.
    pub(super) fn request_remote_view(&mut self, location: Location, focus: bool) {
        self.cancel_remote_view();
        let Some(entry) = self.panels[self.active].tab().cursor_entry() else {
            return;
        };
        if entry.is_dir_like() {
            if !focus {
                self.send_to_viewer(Message::Clear);
            }
            return;
        }
        let (size, mtime, mode) = (entry.size(), entry.mtime(), entry.mode());
        if size > VIEW_LIMIT {
            self.status_message = Some((
                "The file is larger than 64 MiB. Use F5 to download it".into(),
                Severity::Warn,
            ));
            return;
        }
        let key: ViewKey = (
            location.vfs.id().to_string(),
            location.path.clone(),
            size,
            mtime,
        );
        if let Some((_, path)) = self.remote.view_cache.iter().find(|(k, _)| *k == key) {
            let path = path.clone();
            self.show_downloaded(&path, focus);
            return;
        }
        self.remote.view_download = Some(key.clone());
        self.status_message = Some(("Downloading…".into(), Severity::Info));
        let delay = if focus { Duration::ZERO } else { VIEW_DELAY };
        let tx = self.tx.clone();
        let handle = tokio::spawn(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            let result = extract_temp(&location, mode)
                .await
                .map_err(|e| format!("Cannot download {}: {e}", location.display()));
            let _ = tx.send(AppEvent::ViewDownloaded { key, focus, result });
        });
        self.remote.view_task = Some(handle.abort_handle());
    }

    /// Stop the download for the viewer, if one runs.
    pub(super) fn cancel_remote_view(&mut self) {
        self.remote.view_download = None;
        if let Some(task) = self.remote.view_task.take() {
            task.abort();
        }
    }

    /// A download for the viewer is complete.
    pub(super) fn view_downloaded(
        &mut self,
        key: ViewKey,
        focus: bool,
        result: Result<PathBuf, String>,
    ) {
        let current = self.remote.view_download.as_ref() == Some(&key);
        if current {
            self.remote.view_download = None;
            self.remote.view_task = None;
        }
        let path = match result {
            Ok(path) => path,
            Err(message) => {
                if current {
                    self.status_message = Some((message, Severity::Error));
                }
                return;
            }
        };
        self.remote.view_cache.push((key, path.clone()));
        while self.remote.view_cache.len() > VIEW_CACHE {
            let (_, old) = self.remote.view_cache.remove(0);
            tokio::task::spawn_blocking(move || {
                if let Some(dir) = old.parent() {
                    let _ = std::fs::remove_dir_all(dir);
                }
            });
        }
        if current {
            self.status_message = None;
            self.show_downloaded(&path, focus);
        }
    }

    /// Send the local copy of a remote file to the viewer.
    fn show_downloaded(&mut self, path: &std::path::Path, focus: bool) {
        let Some(chain) = Chain::from_location(&Location::local(path)) else {
            return;
        };
        if !self.send_to_viewer(Message::Show {
            location: chain,
            focus,
        }) && !focus
        {
            self.follow = false;
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::path::Path;

    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use tokio::io::AsyncRead;
    use tokio::sync::mpsc::Receiver;
    use tuifile_core::vfs::{VfsError, VfsResult};
    use tuifile_core::{Entry, Vfs};

    use super::super::{App, Input};
    use super::*;
    use crate::action::Action;
    use tuifile_core::ops::Mode;

    #[derive(Debug)]
    struct Fake;

    #[async_trait]
    impl Vfs for Fake {
        fn id(&self) -> &str {
            "sftp:sftp://u@h:22"
        }
        fn url(&self) -> Option<String> {
            Some("sftp://u@h".into())
        }
        fn is_writable(&self) -> bool {
            true
        }
        fn read_dir(&self, _: &Path, _: usize) -> Receiver<VfsResult<Vec<Entry>>> {
            tokio::sync::mpsc::channel(1).1
        }
        async fn metadata(&self, p: &Path) -> VfsResult<Entry> {
            Err(VfsError::NotFound(p.to_path_buf()))
        }
        async fn open_read(&self, p: &Path) -> VfsResult<Box<dyn AsyncRead + Send + Unpin>> {
            Err(VfsError::NotFound(p.to_path_buf()))
        }
    }

    const KEY: &str = "sftp://u@h:22";

    fn key(code: KeyCode) -> Input {
        Input::Key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn ctrl(c: char, extra: KeyModifiers) -> Input {
        Input::Key(KeyEvent::new(
            KeyCode::Char(c),
            KeyModifiers::CONTROL | extra,
        ))
    }

    fn fake_session() -> Session {
        Session::new(Arc::new(Fake), PathBuf::from("/home/u"), None)
    }

    async fn pump(app: &mut App, rx: &mut mpsc::UnboundedReceiver<AppEvent>) {
        while app
            .panels
            .iter()
            .any(|p| p.tab().is_loading() || p.tab().is_sorting())
        {
            let ev = rx.recv().await.expect("channel open");
            app.handle_app_event(ev);
        }
    }

    async fn started(dir: &Path) -> (App, mpsc::UnboundedReceiver<AppEvent>) {
        let (mut app, mut rx) = App::new(dir.to_path_buf());
        app.start();
        pump(&mut app, &mut rx).await;
        (app, rx)
    }

    #[test]
    fn remote_helpers() {
        let remote = Location::new(Arc::new(Fake), "/srv");
        assert_eq!(remote_key(&remote).as_deref(), Some(KEY));
        assert_eq!(remote_key(&Location::local("/a")), None);
    }

    #[tokio::test]
    async fn last_local_skips_remote_locations() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = started(dir.path()).await;
        assert_eq!(tab_local_dir(app.panels[0].tab()), dir.path().to_path_buf());
        let remote = Location::new(Arc::new(Fake), "/srv");
        app.navigate(Some((remote.clone(), None)));
        pump(&mut app, &mut rx).await;
        assert!(app.panels[0].tab().location().is_remote());
        let last = app.panels[0].tab().last_local().expect("local");
        assert_eq!(last.path, dir.path());
        assert_eq!(app.snapshot().left, Some(dir.path().to_path_buf()));
        // A tab that starts on a remote location has no local history.
        app.navigate(Some((remote.join("sub"), None)));
        pump(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].tab().history().len(), 3);
        assert_eq!(
            app.panels[0].tab().last_local().expect("local").path,
            dir.path()
        );
        let tab = Tab::new(remote);
        assert!(tab.last_local().is_none());
        assert_eq!(tab_local_dir(&tab), expand_home("~"));
    }

    #[tokio::test]
    async fn ftp_dispatches_to_the_ftp_vfs() {
        let (tx, _rx) = mpsc::unbounded_channel();
        // Port 1 on the loopback address refuses the connection.
        let url = RemoteUrl::parse("ftp://127.0.0.1:1/x").expect("url");
        let error = connect_session(url, None, Arc::new(AppPrompter::new(tx)))
            .await
            .expect_err("error");
        assert!(error.contains("connect"), "{error}");
        assert!(!error.contains("not available"), "{error}");
    }

    #[tokio::test]
    async fn quick_connect_checks_the_url() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = started(dir.path()).await;
        app.handle_input(ctrl('f', KeyModifiers::NONE));
        let menu = app.connect_menu.as_ref().expect("menu");
        assert_eq!(menu.list.len, 1);
        app.handle_input(key(KeyCode::Enter));
        assert!(app.connect_menu.is_none());
        assert_eq!(app.dialogs.len(), 1);
        assert_eq!(app.dialogs[0].purpose, Purpose::QuickConnect);
        // A bad URL gives the parse error and no connection.
        let text = app.dialogs[0].text().len();
        for _ in 0..text {
            app.handle_input(key(KeyCode::Backspace));
        }
        for c in "http://x".chars() {
            app.handle_input(key(KeyCode::Char(c)));
        }
        app.handle_input(key(KeyCode::Enter));
        let (message, severity) = app.status_message.clone().expect("message");
        assert!(message.starts_with("Bad URL: the scheme"), "{message}");
        assert_eq!(severity, Severity::Error);
        assert!(app.remote.connecting.is_empty());
        // A URL that does not connect starts a task that gives the error dialog.
        app.open_connection(RemoteUrl::parse("ftp://127.0.0.1:1/").expect("url"), None);
        assert_eq!(
            app.connecting_text().as_deref(),
            Some("Connecting to 127.0.0.1")
        );
        while app.dialogs.is_empty() {
            let ev = rx.recv().await.expect("event");
            app.handle_app_event(ev);
        }
        assert_eq!(app.dialogs[0].title, "Connection failed");
        assert!(app.dialogs[0].lines[0].contains("connect"));
        assert!(app.connecting_text().is_none());
    }

    #[tokio::test]
    async fn menu_opens_and_disconnects_a_pooled_connection() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = started(dir.path()).await;
        app.connections = vec![
            Connection {
                name: "bad".into(),
                url: "nothing".into(),
                identity: None,
            },
            Connection {
                name: "web".into(),
                url: "sftp://u@h/srv".into(),
                identity: None,
            },
        ];
        app.remote.pool.insert(KEY.into(), fake_session());
        app.handle_input(ctrl('f', KeyModifiers::NONE));
        app.handle_input(key(KeyCode::Down));
        app.handle_input(key(KeyCode::Enter));
        assert!(
            app.status_message
                .as_ref()
                .is_some_and(|m| m.0.contains("Bad URL"))
        );
        app.handle_input(ctrl('f', KeyModifiers::NONE));
        app.handle_input(key(KeyCode::End));
        app.handle_input(key(KeyCode::Enter));
        pump(&mut app, &mut rx).await;
        let location = app.panels[0].tab().location().clone();
        assert_eq!(location.display(), "sftp://u@h/srv");
        assert!(app.connect_menu.is_none());
        // The tab shows a remote location. Disconnect goes back.
        app.handle_input(ctrl('f', KeyModifiers::SHIFT));
        pump(&mut app, &mut rx).await;
        assert_eq!(app.panels[0].tab().location().path, dir.path());
        assert!(app.remote.pool.is_empty());
        app.handle_input(ctrl('F', KeyModifiers::SHIFT));
        assert_eq!(
            app.status_message.as_ref().map(|m| m.0.as_str()),
            Some("The panel does not show a remote directory")
        );
    }

    #[tokio::test]
    async fn close_connections_empties_the_pool() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, _rx) = started(dir.path()).await;
        app.remote.pool.insert(KEY.into(), fake_session());
        app.close_connections().await;
        assert!(app.remote.pool.is_empty());
    }

    #[tokio::test]
    async fn disconnect_keeps_a_connection_that_another_tab_uses() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = started(dir.path()).await;
        app.remote.pool.insert(KEY.into(), fake_session());
        let url = RemoteUrl::parse("sftp://u@h/srv").expect("url");
        app.open_connection(url.clone(), None);
        pump(&mut app, &mut rx).await;
        app.active = 1;
        app.open_connection(url, None);
        pump(&mut app, &mut rx).await;
        app.handle_action(Action::Disconnect);
        pump(&mut app, &mut rx).await;
        assert!(app.panels[1].tab().location().is_local());
        assert!(app.remote.pool.contains_key(KEY));
        app.active = 0;
        app.handle_action(Action::Disconnect);
        pump(&mut app, &mut rx).await;
        assert!(app.remote.pool.is_empty());
    }

    #[tokio::test]
    async fn saved_connection_keeps_literal_percent_signs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = started(dir.path()).await;
        app.remote.pool.insert(KEY.into(), fake_session());
        let names = ["report%20final", "report final", "100%"];
        for name in names {
            let path = format!("/srv/{name}");
            let remote = Location::new(Arc::new(Fake), path.as_str());
            app.navigate(Some((remote, None)));
            pump(&mut app, &mut rx).await;
            app.save_current_connection();
        }
        assert_eq!(app.connections.len(), names.len());
        for (i, name) in names.iter().enumerate() {
            let c = &app.connections[i];
            let url = c.remote_url().expect("url");
            assert_eq!(url.path.as_deref(), Some(format!("/srv/{name}").as_str()));
            assert_eq!(c.name, format!("sftp://u@h/srv/{name}"));
            app.open_saved_connection(i);
            pump(&mut app, &mut rx).await;
            let location = app.panels[0].tab().location();
            assert_eq!(location.path, Path::new("/srv").join(name));
        }
    }

    #[tokio::test]
    async fn old_saved_connection_with_a_raw_path_opens_and_matches() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = started(dir.path()).await;
        app.remote.pool.insert(KEY.into(), fake_session());
        // Versions before the fix of #11 saved the path without percent codes.
        let names = ["report final", "100%"];
        for name in names {
            let raw = format!("sftp://u@h/srv/{name}");
            app.connections = vec![Connection {
                name: raw.clone(),
                url: raw,
                identity: None,
            }];
            app.open_saved_connection(0);
            pump(&mut app, &mut rx).await;
            let location = app.panels[0].tab().location().clone();
            assert_eq!(location.path, Path::new("/srv").join(name));
            app.save_current_connection();
            assert_eq!(app.connections.len(), 1, "{name}");
            assert_eq!(Some(&app.connections[0].url), location.url().as_ref());
            let url = app.connections[0].remote_url().expect("url");
            assert_eq!(url.path.as_deref(), Some(format!("/srv/{name}").as_str()));
        }
    }

    #[tokio::test]
    async fn saved_connection_refuses_a_path_that_is_not_utf8() {
        use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = started(dir.path()).await;
        app.remote.pool.insert(KEY.into(), fake_session());
        let path = Path::new(OsStr::from_bytes(b"/srv/bad\xff"));
        app.navigate(Some((Location::new(Arc::new(Fake), path), None)));
        pump(&mut app, &mut rx).await;
        app.save_current_connection();
        assert!(app.connections.is_empty());
        assert!(matches!(app.status_message, Some((_, Severity::Error))));
    }

    #[tokio::test]
    async fn menu_saves_and_removes_connections() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = dir.path().join("config.toml");
        std::fs::write(&config, "theme = \"amber\"\n").expect("write");
        let (mut app, mut rx) = started(dir.path()).await;
        app.config_path = Some(config.clone());
        // A local tab cannot save.
        app.handle_input(ctrl('f', KeyModifiers::NONE));
        app.handle_input(key(KeyCode::Insert));
        assert!(app.connections.is_empty());
        app.handle_input(key(KeyCode::Esc));
        let identity = Some("~/.ssh/key".to_string());
        app.remote.pool.insert(
            KEY.into(),
            Session::new(Arc::new(Fake), PathBuf::from("/home/u"), identity.clone()),
        );
        app.open_connection(RemoteUrl::parse("sftp://u@h/srv").expect("url"), None);
        pump(&mut app, &mut rx).await;
        app.handle_input(ctrl('f', KeyModifiers::NONE));
        app.handle_input(key(KeyCode::Insert));
        app.handle_input(key(KeyCode::Insert));
        assert_eq!(app.connections.len(), 1);
        assert_eq!(app.connections[0].name, "sftp://u@h/srv");
        assert_eq!(app.connections[0].url, "sftp://u@h/srv");
        assert_eq!(app.connections[0].identity, identity);
        let selected = app.connect_menu.as_ref().expect("menu").list.selected;
        assert_eq!(selected, 1);
        loop {
            let ev = rx.recv().await.expect("event");
            let saved =
                matches!(&ev, AppEvent::Notice { message } if message.0.starts_with("Saved"));
            app.handle_app_event(ev);
            if saved {
                break;
            }
        }
        let text = std::fs::read_to_string(&config).expect("read");
        let parsed = tuifile_core::config::Config::parse(&text).expect("parse");
        assert_eq!(parsed.connections, app.connections);
        assert_eq!(parsed.theme.as_deref(), Some("amber"));
        app.handle_input(key(KeyCode::Delete));
        assert!(app.connections.is_empty());
        assert_eq!(app.connect_menu.as_ref().expect("menu").list.len, 1);
        // Delete on "Quick connect" does nothing.
        app.handle_input(key(KeyCode::Delete));
        loop {
            let ev = rx.recv().await.expect("event");
            let saved =
                matches!(&ev, AppEvent::Notice { message } if message.0.starts_with("Saved"));
            app.handle_app_event(ev);
            if saved {
                break;
            }
        }
        let text = std::fs::read_to_string(&config).expect("read");
        assert!(!text.contains("connection"), "{text}");
    }

    #[tokio::test]
    async fn questions_queue_and_answer() {
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        let (host_tx, mut host_rx) = oneshot::channel();
        let (secret_tx, mut secret_rx) = oneshot::channel();
        let (stop_tx, mut stop_rx) = oneshot::channel();
        app.handle_app_event(AppEvent::Prompt(Prompt::HostKey {
            host: "h".into(),
            port: 22,
            key_type: "ssh-ed25519".into(),
            fingerprint: "SHA256:abc".into(),
            reply: host_tx,
        }));
        app.handle_app_event(AppEvent::Prompt(Prompt::Secret {
            title: "Password".into(),
            text: "Password for u@h".into(),
            reply: secret_tx,
        }));
        app.handle_app_event(AppEvent::Prompt(Prompt::Secret {
            title: "Passphrase".into(),
            text: "Passphrase for /k".into(),
            reply: stop_tx,
        }));
        // One dialog shows. The others wait.
        assert_eq!(app.dialogs.len(), 1);
        let d = &app.dialogs[0];
        assert_eq!(d.title, "Unknown host");
        assert_eq!(d.lines[0], "The host h:22 is not in known_hosts.");
        assert_eq!(d.lines[1], "Key: ssh-ed25519 SHA256:abc");
        assert_eq!(d.lines[2], "Accept the key and connect?");
        assert_eq!(d.buttons[0].label, "Accept");
        assert_eq!(d.buttons[1].label, "Stop");
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(host_rx.try_recv(), Ok(true));
        // The secret dialog is secret. The text stays in the state.
        assert_eq!(app.dialogs.len(), 1);
        assert_eq!(app.dialogs[0].lines[0], "Password for u@h");
        assert!(app.dialogs[0].secret);
        for c in "pw".chars() {
            app.handle_input(key(KeyCode::Char(c)));
        }
        assert_eq!(app.dialogs[0].text(), "pw");
        app.handle_input(key(KeyCode::Enter));
        assert_eq!(secret_rx.try_recv(), Ok(Some("pw".to_string())));
        assert_eq!(app.dialogs[0].lines[0], "Passphrase for /k");
        app.handle_input(key(KeyCode::Esc));
        assert_eq!(stop_rx.try_recv(), Ok(None));
        assert!(app.dialogs.is_empty());
    }

    #[tokio::test]
    async fn host_key_stop_and_dropped_reply() {
        let (mut app, _rx) = App::new(PathBuf::from("/"));
        let (tx, mut rx) = oneshot::channel();
        app.add_prompt(Prompt::HostKey {
            host: "h".into(),
            port: 22,
            key_type: "k".into(),
            fingerprint: "f".into(),
            reply: tx,
        });
        app.show_prompt();
        app.handle_input(key(KeyCode::Esc));
        assert_eq!(rx.try_recv(), Ok(false));
        // A task that stops leaves a question without a receiver.
        let (tx, rx) = oneshot::channel::<Option<String>>();
        drop(rx);
        app.add_prompt(Prompt::Secret {
            title: "Password".into(),
            text: "t".into(),
            reply: tx,
        });
        app.show_prompt();
        app.handle_input(key(KeyCode::Enter));
        assert!(app.dialogs.is_empty());
        // The prompter gives `None` when the app drops the reply.
        let (etx, mut erx) = mpsc::unbounded_channel();
        let prompter = AppPrompter::new(etx);
        let ask = tokio::spawn(async move { prompter.ask_secret(SecretKind::Password, "x").await });
        let Some(AppEvent::Prompt(p)) = erx.recv().await else {
            panic!("no prompt");
        };
        drop(p);
        assert_eq!(ask.await.expect("task"), None);
    }

    #[tokio::test]
    async fn write_keys_on_a_remote_tab_open_dialogs() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("f"), "x").expect("write");
        let (mut app, mut rx) = started(dir.path()).await;
        app.navigate(Some((Location::new(Arc::new(Fake), "/srv"), None)));
        pump(&mut app, &mut rx).await;
        app.handle_input(key(KeyCode::F(7)));
        assert!(matches!(
            app.dialogs[0].purpose,
            Purpose::VfsMakeDir { ref dir } if dir.path == Path::new("/srv")
        ));
        app.dialogs.clear();
        app.handle_input(key(KeyCode::F(4)));
        assert_eq!(
            app.status_message.as_ref().map(|m| m.0.as_str()),
            Some("Use F5 to download the file first")
        );
        // F5 and F6 from the local panel into the remote panel upload.
        app.active = 1;
        let tab = app.panels[1].tab_mut();
        let row = (0..3)
            .find(|&i| matches!(tab.row(i), Some(crate::panel::Row::Entry(e)) if e.name() == "f"))
            .expect("row of f");
        tab.set_cursor(row);
        for (code, mode) in [(KeyCode::F(5), Mode::Copy), (KeyCode::F(6), Mode::Move)] {
            app.handle_input(key(code));
            match &app.dialogs[0].purpose {
                Purpose::Upload {
                    mode: m,
                    sources,
                    dest,
                } => {
                    assert_eq!(*m, mode);
                    assert_eq!(sources[0].path, dir.path().join("f"));
                    assert!(sources[0].is_local());
                    assert!(dest.is_remote());
                }
                other => panic!("{other:?}"),
            }
            app.dialogs.clear();
        }
        app.active = 0;
        app.handle_action(Action::Find);
        assert_eq!(app.dialogs[0].title, "Find files");
        assert!(!app.dialogs[0].lines[0].contains("archive"));
    }

    #[tokio::test]
    async fn hotlist_refuses_a_remote_tab() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = started(dir.path()).await;
        app.navigate(Some((Location::new(Arc::new(Fake), "/srv"), None)));
        pump(&mut app, &mut rx).await;
        app.handle_input(ctrl('d', KeyModifiers::NONE));
        app.handle_input(key(KeyCode::Insert));
        assert!(app.hotlist.is_empty());
        assert_eq!(
            app.status_message.as_ref().map(|m| m.0.as_str()),
            Some("The hotlist keeps only local directories")
        );
    }

    #[tokio::test]
    async fn snapshot_of_a_remote_tab_keeps_the_local_directory() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut app, mut rx) = started(dir.path()).await;
        app.navigate(Some((Location::new(Arc::new(Fake), "/srv"), None)));
        pump(&mut app, &mut rx).await;
        app.update_watch();
        let s = app.snapshot();
        assert_eq!(s.left, Some(dir.path().to_path_buf()));
        assert_eq!(s.left_tabs, [dir.path().to_path_buf()]);
        assert_eq!(s.right, Some(dir.path().to_path_buf()));
    }
}
