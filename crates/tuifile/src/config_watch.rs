//! The watcher of the config file.
//!
//! A thread owns a `notify` watcher on the directory of the config file.
//! The thread watches the directory, because many editors write a new
//! file and rename it. When the config file changes, the thread waits
//! until the changes stop for a short time. Then it sends one
//! [`AppEvent::ConfigChanged`] message. When the directory does not
//! exist yet, the thread watches the nearest directory above it.

use std::{
    path::{Path, PathBuf},
    sync::mpsc as std_mpsc,
    thread,
    time::{Duration, Instant},
};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;

use crate::app::AppEvent;

/// The time without changes before the thread sends a message.
const QUIET: Duration = Duration::from_millis(300);

/// The connection to the watcher thread. The thread stops when the
/// handle is dropped.
#[derive(Debug)]
pub struct ConfigWatch {
    _stop: std_mpsc::Sender<()>,
}

impl ConfigWatch {
    /// Start the watcher thread for the config file `path`. It sends
    /// its messages to `app_tx`. Return `None` when the watch fails.
    ///
    /// The directory of the file can be missing at the start. Then the
    /// thread watches the nearest directory above it that exists. When
    /// the directory of the file appears, the thread watches it.
    pub fn start(path: &Path, app_tx: mpsc::UnboundedSender<AppEvent>) -> Option<Self> {
        let dir = path.parent()?.to_path_buf();
        let name = path.file_name()?.to_os_string();
        let (tx, rx) = std_mpsc::channel::<notify::Result<notify::Event>>();
        let watcher = match notify::recommended_watcher(move |ev| {
            let _ = tx.send(ev);
        }) {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("cannot start the config watcher: {e}");
                return None;
            }
        };
        let mut target = Target {
            watcher,
            file: dir.join(name),
            dir,
            watched: None,
            failed: None,
        };
        // The file can change after the first read of the settings and
        // before the watch starts. Then no event comes. Thus a file that
        // exists now gives one message. The app ignores a config that
        // did not change.
        if target.update() {
            let _ = app_tx.send(AppEvent::ConfigChanged);
        }
        target.watched.as_ref()?;
        let (stop_tx, stop_rx) = std_mpsc::channel();
        let spawned = thread::Builder::new()
            .name("tuifile-config-watch".into())
            .spawn(move || run(target, rx, stop_rx, app_tx));
        if let Err(e) = spawned {
            tracing::warn!("cannot start the config watcher: {e}");
            return None;
        }
        Some(Self { _stop: stop_tx })
    }
}

/// The directory that the watcher watches, and its identity.
struct Watched {
    path: PathBuf,
    id: (u64, u64),
}

/// The watcher and the paths that it must watch.
struct Target {
    watcher: RecommendedWatcher,
    /// The config file.
    file: PathBuf,
    /// The directory of the config file.
    dir: PathBuf,
    watched: Option<Watched>,
    /// The last path that the watcher cannot watch. It prevents a
    /// log message at each try.
    failed: Option<PathBuf>,
}

/// The device and the inode of a directory. Other types give `None`.
fn dir_id(path: &Path) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata(path)
        .ok()
        .filter(std::fs::Metadata::is_dir)
        .map(|m| (m.dev(), m.ino()))
}

impl Target {
    /// Watch the directory of the file, or the nearest directory above
    /// it that exists. Return true when the watch of the directory of
    /// the file starts again and the file exists. Then the file can
    /// have changes that the watcher did not see.
    fn update(&mut self) -> bool {
        let found = self
            .dir
            .ancestors()
            .find_map(|p| dir_id(p).map(|id| (p.to_path_buf(), id)));
        let Some((path, id)) = found else {
            return false;
        };
        if let Some(w) = &self.watched
            && w.path == path
            && w.id == id
        {
            return false;
        }
        // A watch of the same path is gone already. Remove it first,
        // because the new watch uses the same path.
        if let Some(old) = self.watched.take_if(|w| w.path == path) {
            let _ = self.watcher.unwatch(&old.path);
        }
        if let Err(e) = self.watcher.watch(&path, RecursiveMode::NonRecursive) {
            if self.failed.as_ref() != Some(&path) {
                tracing::info!("cannot watch {}: {e}", path.display());
                self.failed = Some(path);
            }
            return false;
        }
        self.failed = None;
        // Keep the old watch until the new watch starts.
        if let Some(old) = self.watched.take() {
            let _ = self.watcher.unwatch(&old.path);
        }
        let at_dir = path == self.dir;
        self.watched = Some(Watched { path, id });
        at_dir && self.file.exists()
    }
}

fn run(
    mut target: Target,
    rx: std_mpsc::Receiver<notify::Result<notify::Event>>,
    stop: std_mpsc::Receiver<()>,
    app_tx: mpsc::UnboundedSender<AppEvent>,
) {
    let mut last: Option<Instant> = None;
    loop {
        if matches!(stop.try_recv(), Err(std_mpsc::TryRecvError::Disconnected)) {
            return;
        }
        // Wake at a fixed interval to see the stop signal.
        let wait = last.map_or(QUIET, |l| {
            (l + QUIET).saturating_duration_since(Instant::now())
        });
        match rx.recv_timeout(wait) {
            Ok(Ok(ev)) => {
                if !matches!(ev.kind, EventKind::Access(_)) && ev.paths.contains(&target.file) {
                    last = Some(Instant::now());
                }
            }
            Ok(Err(e)) => tracing::warn!("config watcher: {e}"),
            Err(std_mpsc::RecvTimeoutError::Timeout) => {}
            Err(std_mpsc::RecvTimeoutError::Disconnected) => return,
        }
        // A directory can appear, or go and come back. The check also
        // runs at each timeout, because a watch can start too late to
        // see the creation of a directory below it.
        if target.update() {
            last = Some(Instant::now());
        }
        if let Some(l) = last
            && Instant::now() >= l + QUIET
        {
            last = None;
            if app_tx.send(AppEvent::ConfigChanged).is_err() {
                return;
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_change_of_the_file_gives_one_message() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        std::fs::write(&path, "theme = \"amber\"\n").unwrap();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let _watch = ConfigWatch::start(&path, tx).expect("watch");
        // A file that exists at the start gives one message.
        assert!(matches!(rx.try_recv(), Ok(AppEvent::ConfigChanged)));
        // An editor writes a temporary file and renames it.
        let tmp = dir.path().join("config.toml.tmp");
        std::fs::write(&tmp, "theme = \"phosphor\"\n").unwrap();
        std::fs::rename(&tmp, &path).unwrap();
        std::fs::write(&path, "theme = \"phosphor\"\n").unwrap();
        let ev = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(ev, AppEvent::ConfigChanged));
        let more = tokio::time::timeout(Duration::from_millis(600), rx.recv()).await;
        assert!(more.is_err(), "only one message");
    }

    async fn next_message(rx: &mut mpsc::UnboundedReceiver<AppEvent>) {
        let ev = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .expect("a message")
            .expect("channel open");
        assert!(matches!(ev, AppEvent::ConfigChanged));
    }

    #[tokio::test]
    async fn a_config_directory_that_starts_later_gives_messages() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("home/.config/tuifile");
        let path = dir.join("config.toml");
        let (tx, mut rx) = mpsc::unbounded_channel();
        let _watch = ConfigWatch::start(&path, tx).expect("watch");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "theme = \"amber\"\n").unwrap();
        next_message(&mut rx).await;
        // A later change in the same process also gives a message.
        let tmp = dir.join("config.toml.tmp");
        std::fs::write(&tmp, "theme = \"phosphor\"\n").unwrap();
        std::fs::rename(&tmp, &path).unwrap();
        next_message(&mut rx).await;
        // The directory goes and comes back.
        std::fs::remove_dir_all(root.path().join("home/.config")).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&path, "theme = \"amber\"\n").unwrap();
        next_message(&mut rx).await;
    }

    #[tokio::test]
    async fn other_files_give_no_message() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let (tx, mut rx) = mpsc::unbounded_channel();
        let _watch = ConfigWatch::start(&path, tx).expect("watch");
        std::fs::write(dir.path().join("other.toml"), "x").unwrap();
        let more = tokio::time::timeout(Duration::from_millis(800), rx.recv()).await;
        assert!(more.is_err());
    }
}
