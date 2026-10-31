//! The watcher of the config file.
//!
//! A thread owns a `notify` watcher on the directory of the config file.
//! The thread watches the directory, because many editors write a new
//! file and rename it. When the config file changes, the thread waits
//! until the changes stop for a short time. Then it sends one
//! [`AppEvent::ConfigChanged`] message.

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
    /// its messages to `app_tx`. Return `None` when the directory of
    /// the file does not exist or the watch fails.
    pub fn start(path: &Path, app_tx: mpsc::UnboundedSender<AppEvent>) -> Option<Self> {
        let dir = path.parent()?.to_path_buf();
        let name = path.file_name()?.to_os_string();
        let (tx, rx) = std_mpsc::channel::<notify::Result<notify::Event>>();
        let mut watcher = match notify::recommended_watcher(move |ev| {
            let _ = tx.send(ev);
        }) {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("cannot start the config watcher: {e}");
                return None;
            }
        };
        if let Err(e) = watcher.watch(&dir, RecursiveMode::NonRecursive) {
            tracing::info!("cannot watch {}: {e}", dir.display());
            return None;
        }
        let (stop_tx, stop_rx) = std_mpsc::channel();
        let file = dir.join(name);
        let spawned = thread::Builder::new()
            .name("tuifile-config-watch".into())
            .spawn(move || run(watcher, rx, stop_rx, file, app_tx));
        if let Err(e) = spawned {
            tracing::warn!("cannot start the config watcher: {e}");
            return None;
        }
        Some(Self { _stop: stop_tx })
    }
}

fn run(
    _watcher: RecommendedWatcher,
    rx: std_mpsc::Receiver<notify::Result<notify::Event>>,
    stop: std_mpsc::Receiver<()>,
    file: PathBuf,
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
                if !matches!(ev.kind, EventKind::Access(_)) && ev.paths.contains(&file) {
                    last = Some(Instant::now());
                }
            }
            Ok(Err(e)) => tracing::warn!("config watcher: {e}"),
            Err(std_mpsc::RecvTimeoutError::Timeout) => {}
            Err(std_mpsc::RecvTimeoutError::Disconnected) => return,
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
