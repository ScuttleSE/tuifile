//! The single-instance mode.
//!
//! The tuifile that runs listens on the instance socket. A new start
//! sends its paths as an [`OpenRequest`] to the socket and stops. Each
//! message is one line of JSON. The answer is the line `ok`.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

use crate::ipc::WirePath;

/// The maximum length of a request in bytes.
pub const MAX_REQUEST: usize = 64 * 1024;

/// The maximum number of paths in a request.
pub const MAX_PATHS: usize = 256;

/// The time limit of a send and of the read of a request.
const TIMEOUT: Duration = Duration::from_secs(2);

/// The maximum time of [`Server::bind`] to get an answer from the
/// instance socket. It is longer than [`TIMEOUT`], because the server
/// serves one connection at a time.
const BIND_WAIT: Duration = Duration::from_secs(3);

/// The time of one check of [`Server::bind`].
const PROBE: Duration = Duration::from_millis(100);

/// Send a connection without data and wait for the answer of the
/// server. True when the server answers. False when the connection
/// closes without an answer or when no answer comes in [`PROBE`].
fn answers(mut stream: UnixStream) -> io::Result<bool> {
    stream.shutdown(std::net::Shutdown::Write)?;
    stream.set_read_timeout(Some(PROBE))?;
    let mut buf = [0u8; 1];
    match stream.read(&mut buf) {
        Ok(n) => Ok(n > 0),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::WouldBlock
                    | io::ErrorKind::TimedOut
                    | io::ErrorKind::ConnectionReset
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Connect to `path` without a wait. A full queue gives an error of
/// the kind `WouldBlock` and does not block. The stream that the
/// function gives blocks.
fn connect_now(path: &Path) -> io::Result<UnixStream> {
    use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
    let addr = SocketAddrUnix::new(path)?;
    let fd = rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::NONBLOCK | SocketFlags::CLOEXEC,
        None,
    )?;
    rustix::net::connect(&fd, &addr)?;
    let stream = UnixStream::from(fd);
    stream.set_nonblocking(false)?;
    Ok(stream)
}

/// The answer of the tuifile that runs.
const ANSWER: &str = "ok";

/// A panel in a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelSide {
    /// The left panel.
    Left,
    /// The right panel.
    Right,
}

impl PanelSide {
    /// The other panel.
    pub fn other(self) -> Self {
        match self {
            PanelSide::Left => PanelSide::Right,
            PanelSide::Right => PanelSide::Left,
        }
    }
}

/// The paths of a start of tuifile. All paths are absolute.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenRequest {
    /// The path of the option `-L`.
    pub left: Option<WirePath>,
    /// The path of the option `-R`.
    pub right: Option<WirePath>,
    /// The paths without an option, in the order of the command line.
    pub paths: Vec<WirePath>,
    /// The panel of the option `-P`.
    pub active: Option<PanelSide>,
    /// True with the option `-T`.
    pub new_tab: bool,
}

/// One path for one panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    /// The panel.
    pub side: PanelSide,
    /// The path from the request.
    pub path: PathBuf,
    /// True to open the path in a new tab.
    pub new_tab: bool,
}

/// A directory to show and the entry for the cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    /// The directory.
    pub dir: PathBuf,
    /// The name of the entry for the cursor, for a path to a file.
    pub select: Option<OsString>,
}

impl OpenRequest {
    /// True when the request has no path and no panel. The option `-P`
    /// alone makes a request that is not empty.
    pub fn is_empty(&self) -> bool {
        self.left.is_none()
            && self.right.is_none()
            && self.paths.is_empty()
            && self.active.is_none()
    }

    /// Make the line of the request, without the line feed.
    pub fn encode(&self) -> String {
        // A struct of strings, lists and enums always serializes.
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Read a request from one line. Check the number of paths and
    /// that each path is absolute.
    pub fn decode(line: &str) -> Result<Self, String> {
        let req: OpenRequest =
            serde_json::from_str(line.trim_end()).map_err(|e| format!("bad request: {e}"))?;
        if req.paths.len() > MAX_PATHS {
            return Err(format!("the request has more than {MAX_PATHS} paths"));
        }
        let all = req.left.iter().chain(req.right.iter()).chain(&req.paths);
        for p in all {
            if !p.to_path().is_absolute() {
                return Err(format!(
                    "the path {} is not absolute",
                    p.to_path().display()
                ));
            }
        }
        Ok(req)
    }

    /// Give a panel to each path.
    ///
    /// `current` is the active panel when the request has no `-P`. The
    /// first path goes to the active panel, the second path to the
    /// other panel. With `-T`, all paths go to new tabs of the active
    /// panel. `-L` and `-R` come last. The function returns the active
    /// panel and the placements in order.
    pub fn place(&self, current: PanelSide) -> Result<(PanelSide, Vec<Placement>), String> {
        let active = self.active.unwrap_or(current);
        let mut out = Vec::new();
        if self.new_tab {
            out.extend(self.paths.iter().map(|p| Placement {
                side: active,
                path: p.to_path(),
                new_tab: true,
            }));
        } else {
            if self.paths.len() > 2 {
                return Err("Give a maximum of two paths, or use -T".to_string());
            }
            for (p, side) in self.paths.iter().zip([active, active.other()]) {
                out.push(Placement {
                    side,
                    path: p.to_path(),
                    new_tab: false,
                });
            }
        }
        for (p, side) in [
            (&self.left, PanelSide::Left),
            (&self.right, PanelSide::Right),
        ] {
            if let Some(p) = p {
                out.push(Placement {
                    side,
                    path: p.to_path(),
                    new_tab: self.new_tab,
                });
            }
        }
        Ok((active, out))
    }
}

/// Find the directory and the cursor entry for a path. This function
/// blocks.
///
/// A directory gives itself. A file gives its directory and its name.
/// A path that does not exist gives an error.
pub fn resolve(path: &Path) -> io::Result<Target> {
    let path = std::fs::canonicalize(path)?;
    if path.is_dir() {
        return Ok(Target {
            dir: path,
            select: None,
        });
    }
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) => Ok(Target {
            dir: dir.to_path_buf(),
            select: Some(name.to_os_string()),
        }),
        _ => Err(io::Error::other("the path has no directory")),
    }
}

/// The path of the instance socket.
pub fn socket_path() -> PathBuf {
    let name = "tuifile-instance.sock";
    match std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) {
        Some(d) => PathBuf::from(d).join(name),
        None => std::env::temp_dir()
            .join(format!("tuifile-{}", rustix::process::getuid().as_raw()))
            .join(name),
    }
}

/// Send a request to the tuifile that runs. This function blocks.
///
/// `Ok(false)` tells that no tuifile listens on `socket`.
pub fn send(socket: &Path, req: &OpenRequest) -> io::Result<bool> {
    let mut stream = match UnixStream::connect(socket) {
        Ok(s) => s,
        Err(e) if is_no_server(&e) => return Ok(false),
        Err(e) => return Err(e),
    };
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let line = req.encode();
    if line.len() >= MAX_REQUEST {
        return Err(io::Error::other("the request is too long"));
    }
    stream.write_all(line.as_bytes())?;
    stream.write_all(b"\n")?;
    let mut answer = String::new();
    BufReader::new(stream.take(64)).read_line(&mut answer)?;
    if answer.trim_end() == ANSWER {
        Ok(true)
    } else {
        Err(io::Error::other(format!(
            "bad answer from tuifile: {}",
            answer.trim_end()
        )))
    }
}

fn is_no_server(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
    )
}

/// The instance socket of the tuifile that runs.
///
/// Drop removes the socket file when it is still the file of this
/// server.
pub struct Server {
    listener: tokio::net::UnixListener,
    path: PathBuf,
    id: (u64, u64),
}

impl Server {
    /// Make the instance socket at `path`. Call this function in a
    /// tokio runtime.
    ///
    /// `Ok(None)` tells that a different tuifile has the socket. An old
    /// socket file that no process accepts is removed first.
    ///
    /// A process that another thread starts has a copy of each open
    /// socket until it starts its program. Then a connection to an old
    /// socket succeeds, but no server answers. Thus the function sends a
    /// check and waits for the answer of [`Server::next`]. Without an
    /// answer, it connects again until [`BIND_WAIT`] is over. Then it
    /// gives `Ok(None)`, because a slow instance can have the socket.
    ///
    /// A full queue of the socket does not block the function. It is
    /// the same as a check without an answer. The function stops after
    /// a maximum of [`BIND_WAIT`] and two times [`PROBE`].
    pub fn bind(path: &Path) -> io::Result<Option<Server>> {
        Self::bind_with(path, &mut || {})
    }

    /// [`Server::bind`] that calls `on_probe` after each check without
    /// an answer. The tests use it as an event.
    fn bind_with(path: &Path, on_probe: &mut dyn FnMut()) -> io::Result<Option<Server>> {
        crate::ipc::prepare_socket_dir(path)?;
        let end = std::time::Instant::now() + BIND_WAIT;
        let result = loop {
            let answered = match connect_now(path) {
                Ok(s) => answers(s)?,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => false,
                other => break other,
            };
            if answered || std::time::Instant::now() >= end {
                return Ok(None);
            }
            on_probe();
            // An older tuifile closes the check without an answer. The
            // pause prevents a flood of connections.
            std::thread::sleep(PROBE);
        };
        match result {
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                // Remove only a socket. Never remove a different file.
                let meta = std::fs::symlink_metadata(path)?;
                if !meta.file_type().is_socket() {
                    return Err(io::Error::other(format!(
                        "{} is not a socket",
                        path.display()
                    )));
                }
                std::fs::remove_file(path)?;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let listener = match tokio::net::UnixListener::bind(path) {
            Ok(l) => l,
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => return Ok(None),
            Err(e) => return Err(e),
        };
        let meta = std::fs::symlink_metadata(path)?;
        Ok(Some(Server {
            listener,
            path: path.to_path_buf(),
            id: (meta.dev(), meta.ino()),
        }))
    }

    /// Wait for the next request.
    ///
    /// The function answers `ok` to a correct request. A bad request,
    /// a too long request or a request that is too slow gives an error.
    /// The server continues after an error. A connection that closes
    /// without data is a check of [`Server::bind`]. The function answers
    /// `ok` and waits for the next request.
    pub async fn next(&self) -> io::Result<OpenRequest> {
        loop {
            let (stream, _) = self.listener.accept().await?;
            let served = tokio::time::timeout(TIMEOUT, Self::serve(stream))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "the request is too slow"))?;
            if let Some(req) = served? {
                return Ok(req);
            }
        }
    }

    async fn serve(stream: tokio::net::UnixStream) -> io::Result<Option<OpenRequest>> {
        let (read, mut write) = stream.into_split();
        let mut reader = tokio::io::BufReader::new(read.take(MAX_REQUEST as u64));
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        if line.is_empty() {
            // The answer to the check of `Server::bind`. The client can
            // be gone. This is not an error.
            let _ = write.write_all(format!("{ANSWER}\n").as_bytes()).await;
            return Ok(None);
        }
        if !line.ends_with('\n') {
            return Err(io::Error::other("the request is too long or incomplete"));
        }
        let req = OpenRequest::decode(&line).map_err(io::Error::other)?;
        write.write_all(format!("{ANSWER}\n").as_bytes()).await?;
        Ok(Some(req))
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Ok(meta) = std::fs::symlink_metadata(&self.path)
            && (meta.dev(), meta.ino()) == self.id
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn wire(p: &str) -> WirePath {
        WirePath::Text(p.to_string())
    }

    fn place(side: PanelSide, path: &str, new_tab: bool) -> Placement {
        Placement {
            side,
            path: PathBuf::from(path),
            new_tab,
        }
    }

    #[test]
    fn encode_and_decode() {
        let req = OpenRequest {
            left: Some(wire("/a")),
            right: None,
            paths: vec![wire("/b"), WirePath::Bytes(vec![b'/', 0xff])],
            active: Some(PanelSide::Right),
            new_tab: true,
        };
        let line = req.encode();
        assert!(!line.contains('\n'));
        assert_eq!(OpenRequest::decode(&line).unwrap(), req);
        assert_eq!(OpenRequest::decode("{}").unwrap(), OpenRequest::default());
    }

    #[test]
    fn decode_refuses_bad_requests() {
        assert!(OpenRequest::decode("not json").is_err());
        assert!(OpenRequest::decode(r#"{"paths":["relative"]}"#).is_err());
        assert!(OpenRequest::decode(r#"{"left":"x"}"#).is_err());
        let many = OpenRequest {
            paths: vec![wire("/a"); MAX_PATHS + 1],
            ..Default::default()
        };
        assert!(OpenRequest::decode(&many.encode()).is_err());
    }

    #[test]
    fn place_paths() {
        let req = OpenRequest {
            paths: vec![wire("/a"), wire("/b")],
            ..Default::default()
        };
        let (active, list) = req.place(PanelSide::Right).unwrap();
        assert_eq!(active, PanelSide::Right);
        assert_eq!(
            list,
            [
                place(PanelSide::Right, "/a", false),
                place(PanelSide::Left, "/b", false)
            ]
        );

        let req = OpenRequest {
            paths: vec![wire("/a"), wire("/b"), wire("/c")],
            ..Default::default()
        };
        assert!(req.place(PanelSide::Left).is_err());

        let req = OpenRequest {
            paths: vec![wire("/a"), wire("/b"), wire("/c")],
            active: Some(PanelSide::Right),
            new_tab: true,
            right: Some(wire("/r")),
            ..Default::default()
        };
        let (active, list) = req.place(PanelSide::Left).unwrap();
        assert_eq!(active, PanelSide::Right);
        assert_eq!(list.len(), 4);
        assert!(list.iter().all(|p| p.side == PanelSide::Right && p.new_tab));

        let req = OpenRequest {
            left: Some(wire("/l")),
            right: Some(wire("/r")),
            ..Default::default()
        };
        let (active, list) = req.place(PanelSide::Left).unwrap();
        assert_eq!(active, PanelSide::Left);
        assert_eq!(
            list,
            [
                place(PanelSide::Left, "/l", false),
                place(PanelSide::Right, "/r", false)
            ]
        );
    }

    #[test]
    fn resolve_dir_and_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::write(root.join("f.txt"), "x").unwrap();
        let t = resolve(&root).unwrap();
        assert_eq!(t.dir, root);
        assert_eq!(t.select, None);
        let t = resolve(&root.join("f.txt")).unwrap();
        assert_eq!(t.dir, root);
        assert_eq!(t.select.as_deref(), Some("f.txt".as_ref()));
        assert!(resolve(&root.join("missing")).is_err());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn send_to_server() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s").join("i.sock");
        assert!(!send(&path, &OpenRequest::default()).unwrap());
        let server = Server::bind(&path).unwrap().unwrap();
        // `bind_keeps_an_active_instance` checks a second `bind`.
        let req = OpenRequest {
            paths: vec![wire("/tmp")],
            ..Default::default()
        };
        let sent = req.clone();
        let p = path.clone();
        let client = tokio::task::spawn_blocking(move || send(&p, &sent));
        assert_eq!(server.next().await.unwrap(), req);
        assert!(client.await.unwrap().unwrap());
        drop(server);
        assert!(!path.exists());
    }

    /// Wait until no process accepts connections on the socket `path`.
    ///
    /// Another test can start a process while the socket of this test is
    /// open. The new process has a copy of the socket until it starts its
    /// program. During this time, a connection to the socket succeeds.
    fn wait_until_closed(path: &Path) {
        for _ in 0..500 {
            match UnixStream::connect(path) {
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => return,
                _ => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        }
        panic!("a process accepts connections on {}", path.display());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn bind_replaces_old_socket() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s").join("i.sock");
        crate::ipc::prepare_socket_dir(&path).unwrap();
        // A socket file without a process.
        drop(std::os::unix::net::UnixListener::bind(&path).unwrap());
        wait_until_closed(&path);
        assert!(path.exists());
        assert!(Server::bind(&path).unwrap().is_some());
    }

    /// Start a process that has a copy of the socket `fd`. The process
    /// stops when the test drops the stdin of the child.
    fn hold(fd: std::os::fd::OwnedFd) -> std::process::Child {
        std::process::Command::new("cat")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::from(fd))
            .spawn()
            .unwrap()
    }

    // Issue 75: a different process had a copy of the old socket, as a
    // process that another test starts. `bind` gets the socket after the
    // copy closes. The test of issue 86 covers a copy during `bind`.
    #[tokio::test(flavor = "multi_thread")]
    async fn bind_replaces_old_socket_after_a_copy_closes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s").join("i.sock");
        crate::ipc::prepare_socket_dir(&path).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let mut child = hold(std::os::fd::OwnedFd::from(listener));
        drop(child.stdin.take());
        child.wait().unwrap();
        wait_until_closed(&path);
        assert!(Server::bind(&path).unwrap().is_some());
    }

    // Issue 86: `bind` gets the socket while a short process has a copy
    // of the old socket. The copy accepts connections but never answers.
    #[tokio::test(flavor = "multi_thread")]
    async fn bind_waits_for_a_copy_of_an_old_socket() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s").join("i.sock");
        crate::ipc::prepare_socket_dir(&path).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let mut child = hold(std::os::fd::OwnedFd::from(listener));
        let (tx, rx) = std::sync::mpsc::channel();
        let p = path.clone();
        let bound = tokio::task::spawn_blocking(move || {
            Server::bind_with(&p, &mut || {
                let _ = tx.send(());
            })
            .unwrap()
        });
        // Release the copy only after a check got no answer.
        rx.recv_timeout(BIND_WAIT).unwrap();
        drop(child.stdin.take());
        child.wait().unwrap();
        assert!(bound.await.unwrap().is_some());
    }

    // Issue 95: the queue of an old socket is full and no process
    // accepts. `bind` must stop at its time limit and not block.
    #[tokio::test(flavor = "multi_thread")]
    async fn bind_stops_at_its_limit_when_the_queue_is_full() {
        use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s").join("i.sock");
        crate::ipc::prepare_socket_dir(&path).unwrap();
        let addr = SocketAddrUnix::new(&path).unwrap();
        let listener = rustix::net::socket_with(
            AddressFamily::UNIX,
            SocketType::STREAM,
            SocketFlags::CLOEXEC,
            None,
        )
        .unwrap();
        rustix::net::bind(&listener, &addr).unwrap();
        rustix::net::listen(&listener, 0).unwrap();
        let mut queued = Vec::new();
        loop {
            let c = rustix::net::socket_with(
                AddressFamily::UNIX,
                SocketType::STREAM,
                SocketFlags::NONBLOCK | SocketFlags::CLOEXEC,
                None,
            )
            .unwrap();
            match rustix::net::connect(&c, &addr) {
                Ok(()) => queued.push(c),
                Err(rustix::io::Errno::AGAIN) => break,
                Err(e) => panic!("{e}"),
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let p = path.clone();
        let worker = std::thread::spawn(move || {
            let _ = tx.send(Server::bind(&p).map(|s| s.is_some()));
        });
        let result = rx.recv_timeout(BIND_WAIT + Duration::from_secs(2));
        // Release a blocked `bind` so that the thread stops.
        drop(listener);
        drop(queued);
        worker.join().unwrap();
        assert!(!result.expect("bind did not stop at its limit").unwrap());
        assert!(path.exists());
    }

    // Issue 86: a server that closes the check without an answer, as an
    // older tuifile, keeps the socket. `bind` does not flood it.
    #[tokio::test(flavor = "multi_thread")]
    async fn bind_keeps_a_server_that_does_not_answer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s").join("i.sock");
        crate::ipc::prepare_socket_dir(&path).unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let s = Arc::clone(&stop);
        let old = std::thread::spawn(move || {
            let mut n = 0;
            while !s.load(std::sync::atomic::Ordering::SeqCst) {
                match listener.accept() {
                    Ok(_) => n += 1,
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
            n
        });
        let p = path.clone();
        let bound = tokio::task::spawn_blocking(move || Server::bind(&p).unwrap());
        assert!(bound.await.unwrap().is_none());
        stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let n = old.join().unwrap();
        assert!(
            n <= 2 * (BIND_WAIT.as_millis() / PROBE.as_millis()) as usize,
            "{n}"
        );
        assert!(path.exists());
    }

    // Issue 86: the check of `bind` does not replace an active instance.
    #[tokio::test(flavor = "multi_thread")]
    async fn bind_keeps_an_active_instance() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s").join("i.sock");
        let server = Server::bind(&path).unwrap().unwrap();
        let task = tokio::spawn(async move { server.next().await.map(|_| ()) });
        let p = path.clone();
        let second = tokio::task::spawn_blocking(move || Server::bind(&p).unwrap().is_none());
        assert!(second.await.unwrap());
        assert!(!task.is_finished());
        let p = path.clone();
        let sent = tokio::task::spawn_blocking(move || send(&p, &OpenRequest::default()));
        assert!(sent.await.unwrap().unwrap());
        task.await.unwrap().unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn bind_keeps_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s").join("i.sock");
        crate::ipc::prepare_socket_dir(&path).unwrap();
        std::fs::write(&path, "data").unwrap();
        assert!(Server::bind(&path).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "data");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn server_refuses_bad_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s").join("i.sock");
        let server = Server::bind(&path).unwrap().unwrap();
        let p = path.clone();
        let client = tokio::task::spawn_blocking(move || {
            let mut s = UnixStream::connect(&p).unwrap();
            s.write_all(b"{\"paths\":[\"rel\"]}\n").unwrap();
        });
        assert!(server.next().await.is_err());
        client.await.unwrap();
    }
}
