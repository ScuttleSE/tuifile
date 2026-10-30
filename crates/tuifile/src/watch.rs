//! The watcher of the directories of the panels.
//!
//! A thread owns the `notify` watcher. It watches the directory of each
//! panel without its subdirectories. When a directory changes, the
//! thread waits until the changes stop for a short time. Then it sends
//! one [`AppEvent::DirChanged`] message. Thus a job that writes many
//! files does not make the panel read the directory for each file.

use std::{
    path::{Path, PathBuf},
    sync::mpsc as std_mpsc,
    thread,
    time::{Duration, Instant},
};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc;

use crate::{
    app::{AppEvent, Severity},
    panel::PanelId,
};

/// The time without changes before the thread sends a message.
const QUIET: Duration = Duration::from_millis(250);
/// The longest time between the first change and the message.
const MAX_WAIT: Duration = Duration::from_secs(1);

enum Msg {
    Watch(PanelId, PathBuf),
    Unwatch(PanelId),
    Event(notify::Result<notify::Event>),
}

/// The connection to the watcher thread. The thread stops when the
/// handle is dropped.
#[derive(Debug)]
pub struct WatchHandle {
    tx: std_mpsc::Sender<Msg>,
    sent: [Option<PathBuf>; 2],
}

impl std::fmt::Debug for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Msg::Watch(p, path) => write!(f, "Watch({p}, {})", path.display()),
            Msg::Unwatch(p) => write!(f, "Unwatch({p})"),
            Msg::Event(_) => write!(f, "Event"),
        }
    }
}

impl WatchHandle {
    /// Start the watcher thread. It sends its messages to `app_tx`.
    pub fn start(app_tx: mpsc::UnboundedSender<AppEvent>) -> Option<Self> {
        let (tx, rx) = std_mpsc::channel();
        let event_tx = tx.clone();
        let watcher = notify::recommended_watcher(move |ev| {
            let _ = event_tx.send(Msg::Event(ev));
        });
        let watcher = match watcher {
            Ok(w) => w,
            Err(e) => {
                tracing::warn!("cannot start the directory watcher: {e}");
                notify_user(&app_tx, "no automatic refresh");
                return None;
            }
        };
        let thread_tx = app_tx.clone();
        let spawned = thread::Builder::new()
            .name("tuifile-watch".into())
            .spawn(move || run(watcher, rx, thread_tx));
        if let Err(e) = spawned {
            tracing::warn!("cannot start the directory watcher: {e}");
            notify_user(&app_tx, "no automatic refresh");
            return None;
        }
        Some(Self {
            tx,
            sent: [None, None],
        })
    }

    /// Watch `path` for the panel `panel`. Do nothing when the path is the same.
    pub fn watch(&mut self, panel: PanelId, path: &Path) {
        if self.sent[panel].as_deref() == Some(path) {
            return;
        }
        self.sent[panel] = Some(path.to_path_buf());
        let _ = self.tx.send(Msg::Watch(panel, path.to_path_buf()));
    }

    /// Stop the watch for the panel `panel`. Use it when the panel shows
    /// a remote directory. Do nothing when no watch runs.
    pub fn unwatch(&mut self, panel: PanelId) {
        if self.sent[panel].take().is_some() {
            let _ = self.tx.send(Msg::Unwatch(panel));
        }
    }
}

/// Tell the user that a directory has no automatic refresh. The panel
/// still works. The user can read the directory again by hand.
fn notify_user(app_tx: &mpsc::UnboundedSender<AppEvent>, why: &str) {
    let text = format!("Cannot watch the directory ({why}). Press Ctrl+R to refresh");
    let _ = app_tx.send(AppEvent::Notice {
        message: (text, Severity::Warn),
    });
}

/// The directory that an event path belongs to.
fn changed_dir(path: &Path, watched: &Path) -> bool {
    path == watched || path.parent() == Some(watched)
}

fn run(
    mut watcher: RecommendedWatcher,
    rx: std_mpsc::Receiver<Msg>,
    app_tx: mpsc::UnboundedSender<AppEvent>,
) {
    let mut warned = false;
    let mut paths: [Option<PathBuf>; 2] = [None, None];
    // For each panel: the time of the first and of the last change.
    let mut pending: [Option<(Instant, Instant)>; 2] = [None, None];
    loop {
        let deadline = pending
            .iter()
            .flatten()
            .map(|&(first, last)| (last + QUIET).min(first + MAX_WAIT))
            .min();
        let msg = match deadline {
            Some(d) => match rx.recv_timeout(d.saturating_duration_since(Instant::now())) {
                Ok(m) => Some(m),
                Err(std_mpsc::RecvTimeoutError::Timeout) => None,
                Err(std_mpsc::RecvTimeoutError::Disconnected) => return,
            },
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            },
        };
        match msg {
            Some(Msg::Watch(panel, path)) => {
                if let Some(old) = paths[panel].take()
                    && paths.iter().flatten().all(|p| *p != old)
                {
                    let _ = watcher.unwatch(&old);
                }
                if paths.iter().flatten().all(|p| *p != path)
                    && let Err(e) = watcher.watch(&path, RecursiveMode::NonRecursive)
                {
                    tracing::warn!("cannot watch {}: {e}", path.display());
                    if !warned {
                        warned = true;
                        notify_user(&app_tx, &e.to_string());
                    }
                }
                paths[panel] = Some(path);
                pending[panel] = None;
            }
            Some(Msg::Unwatch(panel)) => {
                if let Some(old) = paths[panel].take()
                    && paths.iter().flatten().all(|p| *p != old)
                {
                    let _ = watcher.unwatch(&old);
                }
                pending[panel] = None;
            }
            Some(Msg::Event(Ok(ev))) => {
                if matches!(ev.kind, EventKind::Access(_)) {
                    continue;
                }
                let now = Instant::now();
                for (panel, watched) in paths.iter().enumerate() {
                    let Some(w) = watched else { continue };
                    if ev.paths.iter().any(|p| changed_dir(p, w)) {
                        let first = pending[panel].map_or(now, |(f, _)| f);
                        pending[panel] = Some((first, now));
                    }
                }
            }
            Some(Msg::Event(Err(e))) => tracing::warn!("directory watcher: {e}"),
            None => {}
        }
        let now = Instant::now();
        for (panel, p) in pending.iter_mut().enumerate() {
            if let Some((first, last)) = *p
                && (now >= last + QUIET || now >= first + MAX_WAIT)
            {
                *p = None;
                if app_tx.send(AppEvent::DirChanged { panel }).is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_failed_watch_gives_a_notice_once() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut handle = WatchHandle::start(tx).expect("watcher");
        let dir = tempfile::tempdir().unwrap();
        handle.watch(0, &dir.path().join("missing-1"));
        handle.watch(1, &dir.path().join("missing-2"));
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let AppEvent::Notice { message } = event else {
            panic!("unexpected event");
        };
        assert_eq!(message.1, Severity::Warn);
        assert!(message.0.contains("Ctrl+R"), "{}", message.0);
        // The warning comes once.
        let more = tokio::time::timeout(std::time::Duration::from_millis(300), rx.recv()).await;
        assert!(more.is_err());
    }
}
