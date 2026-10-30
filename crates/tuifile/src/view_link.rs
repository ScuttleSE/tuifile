//! The link to the viewer program `tuifile-view`.
//!
//! The link makes a Unix socket and starts the viewer. The viewer
//! connects to the socket. A task writes the messages to the socket.
//! When the viewer stops, the task sends [`AppEvent::ViewerClosed`].

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixListener;
use tokio::sync::mpsc;
use tuifile_core::ipc::{Message, ViewerColors, socket_path};

use crate::app::AppEvent;

/// The time that the viewer has to connect to the socket.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The program of the viewer: the file next to the program `tuifile`,
/// else the name `tuifile-view` in `PATH`.
fn viewer_program() -> Vec<OsString> {
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join("tuifile-view")))
        .filter(|p| p.is_file());
    vec![sibling.map_or_else(|| "tuifile-view".into(), PathBuf::into_os_string)]
}

struct Conn {
    tx: mpsc::UnboundedSender<Message>,
    serial: u64,
}

/// The link to the viewer. The viewer starts with the first message.
pub struct ViewLink {
    conn: Option<Conn>,
    serial: u64,
    program: Vec<OsString>,
    socket: PathBuf,
}

impl Default for ViewLink {
    fn default() -> Self {
        Self::new(viewer_program(), socket_path(std::process::id()))
    }
}

impl ViewLink {
    /// Make a link with a command line for the viewer and a socket path.
    /// The link adds `--socket <path>` to the command line.
    pub fn new(program: Vec<OsString>, socket: PathBuf) -> Self {
        ViewLink {
            conn: None,
            serial: 0,
            program,
            socket,
        }
    }

    /// Return true when the viewer runs or starts.
    pub fn is_running(&self) -> bool {
        self.conn.is_some()
    }

    /// Send a message to the viewer. Start the viewer first when it does
    /// not run. Call it inside the tokio runtime.
    pub fn send(
        &mut self,
        message: Message,
        colors: &ViewerColors,
        events: &mpsc::UnboundedSender<AppEvent>,
    ) -> Result<(), String> {
        if let Some(c) = &self.conn
            && c.tx.send(message.clone()).is_ok()
        {
            return Ok(());
        }
        self.conn = None;
        let tx = self.start(events)?;
        // The receiver is in the task that start made. Thus the sends
        // cannot fail at this time.
        let _ = tx.send(Message::Colors(colors.clone()));
        let _ = tx.send(message);
        Ok(())
    }

    /// Send a message only when the viewer runs.
    pub fn send_if_running(&mut self, message: Message) {
        if let Some(c) = &self.conn {
            let _ = c.tx.send(message);
        }
    }

    /// Record that the connection with the number `serial` closed.
    /// Return true when it was the current connection.
    pub fn closed(&mut self, serial: u64) -> bool {
        if self.conn.as_ref().is_some_and(|c| c.serial == serial) {
            self.conn = None;
            return true;
        }
        false
    }

    /// Ask the viewer to stop.
    pub fn quit(&mut self) {
        if let Some(c) = self.conn.take() {
            let _ = c.tx.send(Message::Quit);
        }
    }

    fn start(
        &mut self,
        events: &mpsc::UnboundedSender<AppEvent>,
    ) -> Result<mpsc::UnboundedSender<Message>, String> {
        let (program, args) = self
            .program
            .split_first()
            .ok_or_else(|| "No viewer program".to_string())?;
        let socket_error =
            |e: std::io::Error| format!("Cannot make the socket {}: {e}", self.socket.display());
        tuifile_core::ipc::prepare_socket_dir(&self.socket).map_err(socket_error)?;
        tuifile_core::safe_fs::remove_stale_socket(&self.socket).map_err(socket_error)?;
        let listener = UnixListener::bind(&self.socket).map_err(socket_error)?;
        // The directory is private. Mode 0600 is a second protection.
        let _ = std::fs::set_permissions(
            &self.socket,
            std::os::unix::fs::PermissionsExt::from_mode(0o600),
        );
        let mut child = tokio::process::Command::new(program)
            .args(args)
            .arg("--socket")
            .arg(&self.socket)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                let _ = std::fs::remove_file(&self.socket);
                format!("Cannot start {}: {e}", program.to_string_lossy())
            })?;
        self.serial += 1;
        let serial = self.serial;
        let (tx, mut rx) = mpsc::unbounded_channel::<Message>();
        self.conn = Some(Conn {
            tx: tx.clone(),
            serial,
        });
        let socket = self.socket.clone();
        let events = events.clone();
        tokio::spawn(async move {
            let accepted = tokio::select! {
                r = tokio::time::timeout(CONNECT_TIMEOUT, listener.accept()) => r,
                status = child.wait() => {
                    tracing::warn!("viewer stopped before it connected: {status:?}");
                    let _ = std::fs::remove_file(&socket);
                    let _ = events.send(AppEvent::ViewerClosed {
                        serial,
                        failed: true,
                    });
                    return;
                }
            };
            // Only one viewer connects. Remove the path at once.
            let _ = std::fs::remove_file(&socket);
            drop(listener);
            let failed = !matches!(accepted, Ok(Ok(_)));
            match accepted {
                Ok(Ok((stream, _))) => {
                    let (mut reader, mut writer) = stream.into_split();
                    let write = async {
                        while let Some(m) = rx.recv().await {
                            let quit = m == Message::Quit;
                            if writer.write_all(m.encode().as_bytes()).await.is_err() || quit {
                                break;
                            }
                        }
                    };
                    let mut buf = [0u8; 256];
                    let read =
                        async { while matches!(reader.read(&mut buf).await, Ok(n) if n > 0) {} };
                    tokio::select! {
                        () = write => {}
                        () = read => {}
                        _ = child.wait() => {}
                    }
                }
                Ok(Err(e)) => tracing::warn!("viewer socket: {e}"),
                Err(_) => tracing::warn!("the viewer did not connect"),
            }
            let _ = tokio::time::timeout(Duration::from_millis(500), child.wait()).await;
            let _ = child.start_kill();
            let _ = events.send(AppEvent::ViewerClosed { serial, failed });
        });
        Ok(tx)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use tuifile_core::ipc::Chain;

    #[tokio::test]
    async fn link_starts_sends_and_reports_close() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("private/v.sock");
        // A fake viewer that waits. The test connects to the socket.
        let program = vec![
            "sh".into(),
            "-c".into(),
            "exec sleep 30".into(),
            "sh".into(),
        ];
        let mut link = ViewLink::new(program, socket.clone());
        let (tx, mut rx) = mpsc::unbounded_channel();
        let colors = ViewerColors::from_theme(&tuifile_core::theme::Theme::phosphor());
        let show = Message::Show {
            location: Chain(vec![tuifile_core::ipc::WirePath::Text("/x".into())]),
            focus: false,
        };
        link.send(show.clone(), &colors, &tx).unwrap();
        assert!(link.is_running());
        let path = socket.clone();
        let lines = tokio::task::spawn_blocking(move || {
            let stream = std::os::unix::net::UnixStream::connect(path).unwrap();
            let mut reader = BufReader::new(stream);
            let mut lines = Vec::new();
            for _ in 0..2 {
                let mut l = String::new();
                reader.read_line(&mut l).unwrap();
                lines.push(Message::decode(&l).unwrap());
            }
            lines
        })
        .await
        .unwrap();
        assert_eq!(lines, vec![Message::Colors(colors.clone()), show]);
        let event = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let AppEvent::ViewerClosed { serial, .. } = event else {
            panic!("unexpected event");
        };
        assert!(link.closed(serial));
        assert!(!link.is_running());
        assert!(!socket.exists());
    }

    #[tokio::test]
    async fn viewer_that_exits_at_once_reports_failure() {
        let dir = tempfile::tempdir().unwrap();
        let program = vec!["sh".into(), "-c".into(), "exit 1".into(), "sh".into()];
        let mut link = ViewLink::new(program, dir.path().join("private/s"));
        let (tx, mut rx) = mpsc::unbounded_channel();
        let colors = ViewerColors::from_theme(&tuifile_core::theme::Theme::phosphor());
        link.send(Message::Clear, &colors, &tx).unwrap();
        let event = tokio::time::timeout(Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(event, AppEvent::ViewerClosed { failed: true, .. }));
    }

    #[tokio::test]
    async fn missing_program_gives_error() {
        let dir = tempfile::tempdir().unwrap();
        let mut link = ViewLink::new(vec!["/no/such/viewer".into()], dir.path().join("private/s"));
        let (tx, _rx) = mpsc::unbounded_channel();
        let colors = ViewerColors::from_theme(&tuifile_core::theme::Theme::phosphor());
        let err = link.send(Message::Clear, &colors, &tx).unwrap_err();
        assert!(err.contains("Cannot start"), "{err}");
        assert!(!link.is_running());
    }

    #[tokio::test]
    async fn old_file_that_is_not_a_socket_stays() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        std::fs::write(&target, "keep").unwrap();
        let colors = ViewerColors::from_theme(&tuifile_core::theme::Theme::phosphor());
        let (tx, _rx) = mpsc::unbounded_channel();
        for planted in ["file", "link"] {
            let socket = dir.path().join("private").join(planted);
            std::fs::create_dir_all(socket.parent().unwrap()).unwrap();
            std::fs::set_permissions(
                socket.parent().unwrap(),
                std::os::unix::fs::PermissionsExt::from_mode(0o700),
            )
            .unwrap();
            if planted == "file" {
                std::fs::write(&socket, "data").unwrap();
            } else {
                symlink(&target, &socket).unwrap();
            }
            let mut link = ViewLink::new(vec!["true".into()], socket.clone());
            let err = link.send(Message::Clear, &colors, &tx).unwrap_err();
            assert!(err.contains("Cannot make the socket"), "{err}");
            assert!(std::fs::symlink_metadata(&socket).is_ok());
        }
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "keep");
    }

    #[tokio::test]
    async fn socket_has_mode_0600() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("sub/v.sock");
        let program = vec![
            "sh".into(),
            "-c".into(),
            "exec sleep 30".into(),
            "sh".into(),
        ];
        let mut link = ViewLink::new(program, socket.clone());
        let (tx, _rx) = mpsc::unbounded_channel();
        let colors = ViewerColors::from_theme(&tuifile_core::theme::Theme::phosphor());
        link.send(Message::Clear, &colors, &tx).unwrap();
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&socket), 0o600);
        assert_eq!(mode(socket.parent().unwrap()), 0o700);
        link.quit();
    }
}
