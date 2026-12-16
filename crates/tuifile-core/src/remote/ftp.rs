//! The FTP and FTPS VFS. It gives access to the files on an FTP server.
//!
//! FTPS uses explicit TLS (`AUTH TLS`). The VFS checks the certificate
//! and the host name with the root certificates of `webpki-roots`.
//! Implicit TLS is not available.
//!
//! An FTP connection has one command stream. A transfer uses the
//! command stream until the transfer ends. For this reason the VFS
//! keeps a pool of logged-in connections. A metadata operation takes
//! a connection from the pool and gives it back. `open_read` and
//! `create_new` keep their own connection until the reader or the
//! writer ends. A directory listing in a panel does not wait for a
//! transfer. The pool has a limit of [`MAX_CONNECTIONS`] connections.
//!
//! A reader that the caller drops before the end of the file, and a
//! writer that the caller drops before `finish`, close their
//! connection. The pool does not use this connection again.
//!
//! The VFS keeps the password in memory only, to send the login again when a
//! connection closes. When a connection is lost, the VFS runs the
//! operation one more time on a new connection.

use std::ffi::OsString;
use std::fmt;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex as StdMutex};
use std::task::{Context, Poll};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use chrono::{DateTime, NaiveDateTime};
use suppaftp::list::{File as ListFile, ListParser, PosixPexQuery};
use suppaftp::tokio::{
    AsyncNoTlsStream, AsyncRustlsConnector, AsyncRustlsStream, ImplAsyncFtpStream, TokioTlsStream,
    TransferStream,
};
use suppaftp::tokio_rustls::TlsConnector;
use suppaftp::tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::ring};
use suppaftp::types::FileType;
use suppaftp::{FtpError, FtpResult, Status};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::mpsc::{self, Receiver};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::sftp::{Prompter, SecretKind, random_hex};
use super::url::{RemoteUrl, Scheme};
use crate::entry::{Entry, EntryKind};
use crate::vfs::{Vfs, VfsError, VfsResult, VfsWriter};

/// The maximum number of connections to one server.
pub const MAX_CONNECTIONS: usize = 8;
const MAX_IDLE: usize = 4;
const PASSWORD_TRIES: usize = 3;
const LINK_JOBS: usize = 16;
const ANONYMOUS: &str = "anonymous";
const ANONYMOUS_PASSWORD: &str = "anonymous@";

/// The settings of an FTP or FTPS connection.
#[derive(Clone, Debug)]
pub struct FtpConfig {
    /// The URL of the server. The path is the start path.
    pub url: RemoteUrl,
    /// The time limit for the TCP connection and for each login step.
    /// An operation on an open connection has a limit of four times
    /// this time.
    pub timeout: Duration,
    /// Additional trusted root certificates in DER form. Use it only
    /// for tests and for special setups, for example a private CA. The
    /// list is empty in normal use.
    pub extra_roots: Vec<Vec<u8>>,
}

impl FtpConfig {
    /// Make the default settings for a URL. The time limit is 15
    /// seconds.
    pub fn new(url: RemoteUrl) -> Self {
        FtpConfig {
            url,
            timeout: Duration::from_secs(15),
            extra_roots: Vec::new(),
        }
    }
}

/// The commands that the server supports.
#[derive(Clone, Copy, Debug, Default)]
struct Features {
    mlst: bool,
    mfmt: bool,
}

type Ftp<T> = ImplAsyncFtpStream<T>;

/// A transport of the command stream: plain or TLS.
trait Transport: TokioTlsStream + Send + Sized + 'static {
    fn secure(
        ftp: Ftp<Self>,
        host: &str,
        tls: &Option<Arc<ClientConfig>>,
    ) -> impl Future<Output = FtpResult<Ftp<Self>>> + Send;
}

impl Transport for AsyncNoTlsStream {
    async fn secure(
        ftp: Ftp<Self>,
        _host: &str,
        _tls: &Option<Arc<ClientConfig>>,
    ) -> FtpResult<Ftp<Self>> {
        Ok(ftp)
    }
}

impl Transport for AsyncRustlsStream {
    async fn secure(
        ftp: Ftp<Self>,
        host: &str,
        tls: &Option<Arc<ClientConfig>>,
    ) -> FtpResult<Ftp<Self>> {
        let Some(config) = tls else {
            return Err(FtpError::SecureError("no TLS settings".into()));
        };
        let connector = AsyncRustlsConnector::from(TlsConnector::from(config.clone()));
        ftp.into_secure(connector, host).await
    }
}

/// Make the TLS settings. The client checks the certificate chain and
/// the host name with the standard verifier of `rustls`.
fn tls_config(extra_roots: &[Vec<u8>]) -> VfsResult<Arc<ClientConfig>> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for der in extra_roots {
        roots
            .add(der.clone().into())
            .map_err(|e| VfsError::Connection(format!("TLS: bad root certificate: {e}")))?;
    }
    let config = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| VfsError::Connection(format!("TLS: {e}")))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(config))
}

struct Inner<T: Transport> {
    cfg: FtpConfig,
    user: String,
    password: StdMutex<Option<String>>,
    tls: Option<Arc<ClientConfig>>,
    feats: Features,
    idle: StdMutex<Vec<Ftp<T>>>,
    permits: Arc<Semaphore>,
}

/// A connection that one operation uses. The connection goes back to
/// the pool only with `release`. A lease that the caller drops closes
/// the connection.
struct Lease<T: Transport> {
    inner: Arc<Inner<T>>,
    ftp: Option<Ftp<T>>,
    _permit: OwnedSemaphorePermit,
}

impl<T: Transport> Lease<T> {
    fn release(mut self) {
        if let Some(ftp) = self.ftp.take()
            && let Ok(mut idle) = self.inner.idle.lock()
            && idle.len() < MAX_IDLE
        {
            idle.push(ftp);
        }
    }
}

enum Engine {
    Plain(Arc<Inner<AsyncNoTlsStream>>),
    Tls(Arc<Inner<AsyncRustlsStream>>),
}

macro_rules! engine {
    ($s:expr, $i:ident => $body:expr) => {
        match &$s.engine {
            Engine::Plain($i) => $body,
            Engine::Tls($i) => $body,
        }
    };
}

/// A VFS for a server that speaks FTP or FTPS.
pub struct FtpVfs {
    engine: Engine,
    id: String,
    prefix: String,
    home: PathBuf,
    start: Option<PathBuf>,
    key: String,
    server: String,
}

impl fmt::Debug for FtpVfs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FtpVfs")
            .field("key", &self.id)
            .finish_non_exhaustive()
    }
}

fn text(path: &Path) -> VfsResult<String> {
    let s = path
        .to_str()
        .ok_or(VfsError::Unsupported("path is not UTF-8"))?;
    if s.contains(['\r', '\n']) {
        return Err(VfsError::Unsupported("path has a line break"));
    }
    Ok(s.to_string())
}

fn body_text(body: &[u8]) -> String {
    String::from_utf8_lossy(body).trim().to_string()
}

fn looks_missing(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    [
        "no such",
        "not found",
        "not exist",
        "doesn't exist",
        "does not exist",
    ]
    .iter()
    .any(|k| m.contains(k))
}

/// True when a reply about `path` tells that the path is missing. A
/// server can put the path or the name in the reply. Thus the check
/// removes them first. A reply that tells about a denial is not proof
/// that the path is missing.
fn says_missing(path: &Path, message: &str) -> bool {
    let rest = strip_path(path, message);
    !says_denied(&rest) && looks_missing(&rest)
}

/// Remove the path and the name of `path` from a reply. Then the words
/// of the path cannot change the check of the reply.
fn strip_path(path: &Path, message: &str) -> String {
    // A server puts the full path, a relative path or only the name in
    // its reply: at the start, before a colon, or in quotes. A removal of the name in other
    // places can change the words of the reason, for example "found:" in
    // "File not found: /x/found".
    let mut rest = match path.to_str().filter(|p| !p.is_empty()) {
        Some(p) => message.replace(p, ""),
        None => message.to_string(),
    };
    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
        for form in [format!("'{name}'"), format!("\"{name}\"")] {
            rest = rest.replace(&form, "");
        }
        // Remove the code, for example "550 " or "550-". Then remove the
        // name or a relative path that ends with the name, before a colon.
        let body = match rest.as_bytes() {
            [a, b, c, d, ..]
                if [a, b, c].iter().all(|x| x.is_ascii_digit()) && matches!(d, b' ' | b'-') =>
            {
                &rest[4..]
            }
            _ => rest.as_str(),
        };
        // A relative path must be the end of the full path. Then it can
        // contain spaces, but a reason that only contains the name stays.
        let head = format!("{name}:");
        let full = path.to_str().unwrap_or_default();
        if let Some(i) = body.find(&head)
            && (i == 0 || (body[..i].ends_with('/') && full.ends_with(&body[..i + name.len()])))
        {
            rest = body[i + head.len()..].to_string();
        }
    }
    rest
}

/// True when a reply tells about a denial.
fn says_denied(message: &str) -> bool {
    let m = message.to_ascii_lowercase();
    ["denied", "permission", "not permitted", "forbidden"]
        .iter()
        .any(|k| m.contains(k))
}

/// True when the connection cannot be used again.
fn is_lost(e: &FtpError) -> bool {
    match e {
        FtpError::ConnectionError(_)
        | FtpError::SecureError(_)
        | FtpError::BadResponse
        | FtpError::InvalidAddress(_)
        | FtpError::DataConnectionAlreadyOpen => true,
        FtpError::UnexpectedResponse(r) => r.status == Status::NotAvailable,
    }
}

pub(crate) fn map_error(path: &Path, e: FtpError, always_missing: bool) -> VfsError {
    match e {
        FtpError::UnexpectedResponse(r) if r.status != Status::NotAvailable => {
            let message = body_text(&r.body);
            // A command such as MLST gives 550 only for a missing path, but
            // a denial is not proof that the path is missing.
            let missing = if always_missing {
                !says_denied(&strip_path(path, &message))
            } else {
                says_missing(path, &message)
            };
            if r.status == Status::FileUnavailable && missing {
                VfsError::NotFound(path.to_path_buf())
            } else {
                VfsError::Remote {
                    path: path.to_path_buf(),
                    message: format!("{} {message}", r.status as u32),
                }
            }
        }
        other => VfsError::Connection(other.to_string()),
    }
}

async fn within<R>(
    limit: Duration,
    what: &str,
    fut: impl Future<Output = FtpResult<R>>,
) -> VfsResult<R> {
    match tokio::time::timeout(limit, fut).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(VfsError::Connection(format!("{what}: {e}"))),
        Err(_) => Err(VfsError::Connection(format!("{what}: timed out"))),
    }
}

/// Open a connection, start TLS when needed and send the login.
async fn establish<T: Transport>(
    cfg: &FtpConfig,
    user: &str,
    password: &mut Option<String>,
    prompter: Option<&Arc<dyn Prompter>>,
    tls: &Option<Arc<ClientConfig>>,
) -> VfsResult<Ftp<T>> {
    let url = &cfg.url;
    let limit = cfg.timeout;
    let tcp = match tokio::time::timeout(
        limit,
        tokio::net::TcpStream::connect((url.host.as_str(), url.port)),
    )
    .await
    {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return Err(VfsError::Connection(format!("connect: {e}"))),
        Err(_) => return Err(VfsError::Connection("connect: timed out".into())),
    };
    let _ = tcp.set_nodelay(true);
    let ftp = within(limit, "greeting", Ftp::<T>::connect_with_stream(tcp)).await?;
    let mut ftp = within(limit, "TLS", T::secure(ftp, &url.host, tls)).await?;
    login(&mut ftp, cfg, user, password, prompter).await?;
    within(limit, "type", ftp.transfer_type(FileType::Binary)).await?;
    Ok(ftp)
}

async fn try_login<T: Transport>(
    ftp: &mut Ftp<T>,
    user: &str,
    limit: Duration,
    pw: String,
) -> VfsResult<bool> {
    match tokio::time::timeout(limit, ftp.login(user, &pw)).await {
        Ok(Ok(())) => Ok(true),
        Ok(Err(FtpError::UnexpectedResponse(_))) => Ok(false),
        Ok(Err(e)) => Err(VfsError::Connection(format!("login: {e}"))),
        Err(_) => Err(VfsError::Connection("login: timed out".into())),
    }
}

async fn login<T: Transport>(
    ftp: &mut Ftp<T>,
    cfg: &FtpConfig,
    user: &str,
    password: &mut Option<String>,
    prompter: Option<&Arc<dyn Prompter>>,
) -> VfsResult<()> {
    let host = &cfg.url.host;
    let refused = || VfsError::Auth(format!("the server {host} refused the login for {user}"));
    if user == ANONYMOUS {
        return if try_login(ftp, user, cfg.timeout, ANONYMOUS_PASSWORD.to_string()).await? {
            Ok(())
        } else {
            Err(refused())
        };
    }
    if let Some(pw) = password.clone() {
        if try_login(ftp, user, cfg.timeout, pw).await? {
            return Ok(());
        }
        *password = None;
    }
    if let Some(prompter) = prompter {
        let warning = if cfg.url.scheme == Scheme::Ftp {
            ". FTP sends the password as clear text."
        } else {
            ""
        };
        for _ in 0..PASSWORD_TRIES {
            let prompt = format!("Password for {user}@{host}{warning}");
            let Some(pw) = prompter.ask_secret(SecretKind::Password, &prompt).await else {
                return Err(VfsError::Auth("login stopped".into()));
            };
            if try_login(ftp, user, cfg.timeout, pw.clone()).await? {
                *password = Some(pw);
                return Ok(());
            }
        }
    }
    Err(refused())
}

impl FtpVfs {
    /// Connect to the server and send the login.
    ///
    /// # Errors
    ///
    /// Returns `VfsError::Connection` when the server does not answer
    /// and `VfsError::Auth` when the login is not accepted.
    pub async fn connect(cfg: FtpConfig, prompter: Arc<dyn Prompter>) -> VfsResult<FtpVfs> {
        let user = cfg
            .url
            .user
            .clone()
            .unwrap_or_else(|| ANONYMOUS.to_string());
        let id = format!(
            "{}:{}",
            if cfg.url.scheme == Scheme::Ftps {
                "ftps"
            } else {
                "ftp"
            },
            cfg.url.key()
        );
        let prefix = cfg.url.prefix();
        let key = cfg.url.key();
        let server = cfg.url.server();
        let start = cfg.url.path.as_ref().map(PathBuf::from);
        let mut password = None;
        let (engine, home) = if cfg.url.scheme == Scheme::Ftps {
            let tls = Some(tls_config(&cfg.extra_roots)?);
            let (inner, home) =
                Inner::<AsyncRustlsStream>::open(cfg, user, &mut password, &prompter, tls).await?;
            (Engine::Tls(inner), home)
        } else {
            let (inner, home) =
                Inner::<AsyncNoTlsStream>::open(cfg, user, &mut password, &prompter, None).await?;
            (Engine::Plain(inner), home)
        };
        tracing::debug!(id = %id, "ftp connected");
        Ok(FtpVfs {
            engine,
            id,
            prefix,
            home,
            start,
            key,
            server,
        })
    }

    /// The directory of the user after the login.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// The path where a panel starts: the path of the URL or the home
    /// directory.
    pub fn start_path(&self) -> PathBuf {
        self.start.clone().unwrap_or_else(|| self.home.clone())
    }

    /// The key of the connection, for example `ftp://user@host:21`.
    pub fn key(&self) -> String {
        self.key.clone()
    }

    /// Close all connections that the pool keeps.
    pub async fn close(&self) {
        engine!(self, i => i.close().await)
    }
}

/// An entry of a listing.
struct Parsed {
    name: String,
    kind: EntryKind,
    size: u64,
    mtime: i64,
    mode: Option<u32>,
    target: Option<String>,
}

impl Parsed {
    fn entry(&self) -> Entry {
        let (type_bits, default) = match self.kind {
            EntryKind::Dir => (0o040000, 0o755),
            EntryKind::Symlink => (0o120000, 0o777),
            EntryKind::File => (0o100000, 0o644),
            _ => (0, 0o644),
        };
        let perm = self.mode.map_or(default, |m| m & 0o7777);
        Entry::new(
            OsString::from(self.name.clone()).into_boxed_os_str(),
            self.kind,
            self.size,
            self.mtime,
            0,
            type_bits | perm,
        )
    }
}

fn parse_mlsx(line: &str) -> Option<Parsed> {
    let (facts, name) = if let Some(n) = line.strip_prefix(' ') {
        ("", n)
    } else {
        let end = line.find("; ")?;
        (&line[..=end], &line[end + 2..])
    };
    let mut p = Parsed {
        name: name.to_string(),
        kind: EntryKind::File,
        size: 0,
        mtime: 0,
        mode: None,
        target: None,
    };
    for fact in facts.split(';') {
        let Some((key, value)) = fact.split_once('=') else {
            continue;
        };
        match key.to_ascii_lowercase().as_str() {
            "type" => {
                let v = value.to_ascii_lowercase();
                p.kind = match v.as_str() {
                    "file" => EntryKind::File,
                    "dir" => EntryKind::Dir,
                    "cdir" | "pdir" => return None,
                    _ => {
                        if let Some(t) = v
                            .strip_prefix("os.unix=slink:")
                            .map(|_| value["os.unix=slink:".len()..].to_string())
                        {
                            p.target = Some(t);
                            EntryKind::Symlink
                        } else if v.starts_with("os.unix=slink") || v == "os.unix=symlink" {
                            EntryKind::Symlink
                        } else {
                            EntryKind::Unknown
                        }
                    }
                };
            }
            "size" => p.size = value.parse().unwrap_or(0),
            "modify" => {
                p.mtime = value
                    .get(..14)
                    .and_then(|v| NaiveDateTime::parse_from_str(v, "%Y%m%d%H%M%S").ok())
                    .map_or(0, |d| d.and_utc().timestamp());
            }
            "unix.mode" => p.mode = u32::from_str_radix(value, 8).ok(),
            _ => {}
        }
    }
    (p.name != "." && p.name != "..").then_some(p)
}

fn parse_list(line: &str) -> Option<Parsed> {
    let f: ListFile = ListParser::parse_posix(line)
        .or_else(|_| ListParser::parse_dos(line))
        .ok()?;
    if f.name() == "." || f.name() == ".." {
        return None;
    }
    let kind = if f.is_symlink() {
        EntryKind::Symlink
    } else if f.is_directory() {
        EntryKind::Dir
    } else {
        EntryKind::File
    };
    let bits = |who: PosixPexQuery| {
        (u32::from(f.can_read(who)) << 2)
            | (u32::from(f.can_write(who)) << 1)
            | u32::from(f.can_execute(who))
    };
    let mode = (bits(PosixPexQuery::Owner) << 6)
        | (bits(PosixPexQuery::Group) << 3)
        | bits(PosixPexQuery::Others);
    let mtime = f
        .modified()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok())
        .unwrap_or(0);
    Some(Parsed {
        name: f.name().to_string(),
        kind,
        size: f.size() as u64,
        mtime,
        mode: Some(mode),
        target: f.symlink().map(|p| p.to_string_lossy().into_owned()),
    })
}

/// Run an operation on a pooled connection. `$c` is the connection.
/// When the connection is lost, run the operation one more time on a
/// new connection.
macro_rules! run {
    ($self:expr, $path:expr, $missing:expr, |$c:ident| $op:expr) => {{
        let limit = $self.cfg.timeout * 4;
        let mut fresh = false;
        loop {
            let mut lease = $self.acquire(fresh).await?;
            let Some(ftp) = lease.ftp.as_mut() else {
                return Err(VfsError::Connection("no connection".into()));
            };
            let result = {
                let $c = ftp;
                match tokio::time::timeout(limit, async { $op }).await {
                    Ok(r) => r,
                    Err(_) => Err(FtpError::ConnectionError(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "timed out",
                    ))),
                }
            };
            match result {
                Ok(v) => {
                    lease.release();
                    break v;
                }
                Err(e) if is_lost(&e) => {
                    drop(lease);
                    if fresh {
                        return Err(map_error($path, e, $missing));
                    }
                    tracing::debug!(error = %e, "ftp connection lost");
                    fresh = true;
                }
                Err(e) => {
                    lease.release();
                    return Err(map_error($path, e, $missing));
                }
            }
        }
    }};
}

impl<T: Transport> Inner<T> {
    async fn open(
        cfg: FtpConfig,
        user: String,
        password: &mut Option<String>,
        prompter: &Arc<dyn Prompter>,
        tls: Option<Arc<ClientConfig>>,
    ) -> VfsResult<(Arc<Inner<T>>, PathBuf)> {
        let mut ftp = establish::<T>(&cfg, &user, password, Some(prompter), &tls).await?;
        let limit = cfg.timeout;
        let feats = match tokio::time::timeout(limit, ftp.feat()).await {
            Ok(Ok(map)) => {
                let has = |k: &str| map.keys().any(|f| f.eq_ignore_ascii_case(k));
                Features {
                    mlst: has("MLST"),
                    mfmt: has("MFMT"),
                }
            }
            _ => Features::default(),
        };
        let home = within(limit, "pwd", ftp.pwd()).await?;
        tracing::debug!(?feats, "ftp features");
        let inner = Inner {
            cfg,
            user,
            password: StdMutex::new(password.clone()),
            tls,
            feats,
            idle: StdMutex::new(vec![ftp]),
            permits: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
        };
        Ok((Arc::new(inner), PathBuf::from(home)))
    }

    async fn acquire(self: &Arc<Self>, fresh: bool) -> VfsResult<Lease<T>> {
        let permit = match tokio::time::timeout(
            self.cfg.timeout,
            self.permits.clone().acquire_owned(),
        )
        .await
        {
            Ok(Ok(p)) => p,
            _ => return Err(VfsError::Connection("too many connections".into())),
        };
        let pooled = if fresh {
            if let Ok(mut idle) = self.idle.lock() {
                idle.clear();
            }
            None
        } else {
            self.idle.lock().ok().and_then(|mut i| i.pop())
        };
        let ftp = match pooled {
            Some(f) => f,
            None => {
                let mut password = self.password.lock().ok().and_then(|p| p.clone());
                establish::<T>(&self.cfg, &self.user, &mut password, None, &self.tls).await?
            }
        };
        Ok(Lease {
            inner: self.clone(),
            ftp: Some(ftp),
            _permit: permit,
        })
    }

    async fn close(&self) {
        let conns: Vec<Ftp<T>> = self
            .idle
            .lock()
            .map(|mut i| std::mem::take(&mut *i))
            .unwrap_or_default();
        for mut c in conns {
            let _ = tokio::time::timeout(self.cfg.timeout, c.quit()).await;
        }
    }

    async fn list_dir(self: &Arc<Self>, dir: &Path) -> VfsResult<Vec<Parsed>> {
        let p = text(dir)?;
        if self.feats.mlst {
            let lines = run!(self, dir, true, |f| f.mlsd(Some(&p)).await);
            Ok(lines.iter().filter_map(|l| parse_mlsx(l)).collect())
        } else {
            let lines = run!(self, dir, true, |f| f.list(Some(&p)).await);
            Ok(lines.iter().filter_map(|l| parse_list(l)).collect())
        }
    }

    async fn metadata(self: &Arc<Self>, path: &Path) -> VfsResult<Entry> {
        let Some(name) = path.file_name() else {
            return Ok(Parsed {
                name: "/".into(),
                kind: EntryKind::Dir,
                size: 0,
                mtime: 0,
                mode: None,
                target: None,
            }
            .entry());
        };
        let name = name.to_string_lossy().into_owned();
        let p = text(path)?;
        let parsed = if self.feats.mlst {
            let line = run!(self, path, true, |f| f.mlst(Some(&p)).await);
            let mut parsed = parse_mlsx(&line).ok_or_else(|| VfsError::Remote {
                path: path.to_path_buf(),
                message: "unknown answer of MLST".into(),
            })?;
            parsed.name = name;
            parsed
        } else {
            let parent = path.parent().unwrap_or(Path::new("/"));
            self.list_dir(parent)
                .await?
                .into_iter()
                .find(|e| e.name == name)
                .ok_or_else(|| VfsError::NotFound(path.to_path_buf()))?
        };
        Ok(self.make_entry(parsed, path).await)
    }

    async fn make_entry(self: &Arc<Self>, parsed: Parsed, full: &Path) -> Entry {
        let entry = parsed.entry();
        if parsed.kind != EntryKind::Symlink {
            return entry;
        }
        let to_dir = match text(full) {
            Ok(p) => self.cwd_ok(full, &p).await,
            Err(_) => false,
        };
        entry.with_link(
            parsed.target.map(|t| OsString::from(t).into_boxed_os_str()),
            to_dir,
        )
    }

    async fn cwd_ok(self: &Arc<Self>, full: &Path, p: &str) -> bool {
        let done: VfsResult<()> = async {
            run!(self, full, true, |c| c.cwd(p).await);
            Ok(())
        }
        .await;
        done.is_ok()
    }

    fn spawn_read_dir(
        self: &Arc<Self>,
        dir: PathBuf,
        batch_size: usize,
    ) -> Receiver<VfsResult<Vec<Entry>>> {
        let (tx, rx) = mpsc::channel(4);
        let inner = self.clone();
        let batch_size = batch_size.max(1);
        tokio::spawn(async move {
            let listing = match inner.list_dir(&dir).await {
                Ok(l) => l,
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    return;
                }
            };
            let mut iter = listing.into_iter().peekable();
            let mut pending = Vec::new();
            while let Some(item) = iter.next() {
                pending.push(item);
                if pending.len() >= batch_size || iter.peek().is_none() {
                    let batch = std::mem::take(&mut pending);
                    let entries = inner.resolve_batch(&dir, batch).await;
                    if tx.send(Ok(entries)).await.is_err() {
                        return;
                    }
                }
            }
        });
        rx
    }

    async fn resolve_batch(self: &Arc<Self>, dir: &Path, batch: Vec<Parsed>) -> Vec<Entry> {
        let mut slots: Vec<Option<Entry>> = Vec::with_capacity(batch.len());
        let mut jobs = tokio::task::JoinSet::new();
        let mut waiting = 0usize;
        for (i, parsed) in batch.into_iter().enumerate() {
            if parsed.kind != EntryKind::Symlink {
                slots.push(Some(parsed.entry()));
                continue;
            }
            slots.push(None);
            let inner = self.clone();
            let full = dir.join(&parsed.name);
            jobs.spawn(async move { (i, inner.make_entry(parsed, &full).await) });
            waiting += 1;
            if waiting >= LINK_JOBS {
                collect_one(&mut jobs, &mut slots).await;
                waiting -= 1;
            }
        }
        while collect_one(&mut jobs, &mut slots).await {}
        slots.into_iter().flatten().collect()
    }

    async fn open_read(
        self: &Arc<Self>,
        path: &Path,
    ) -> VfsResult<Box<dyn AsyncRead + Send + Unpin>> {
        let p = text(path)?;
        let mut fresh = false;
        loop {
            let mut lease = self.acquire(fresh).await?;
            let Some(ftp) = lease.ftp.as_mut() else {
                return Err(VfsError::Connection("no connection".into()));
            };
            let opened = tokio::time::timeout(self.cfg.timeout * 4, ftp.retr_as_stream(&p)).await;
            match opened {
                Ok(Ok(stream)) => {
                    return Ok(Box::new(FtpReader {
                        stream: Some(stream),
                        lease: Some(lease),
                        finishing: None,
                    }));
                }
                Ok(Err(e)) if !is_lost(&e) => {
                    lease.release();
                    return Err(map_error(path, e, false));
                }
                Ok(Err(e)) if fresh => return Err(map_error(path, e, false)),
                Err(_) if fresh => return Err(VfsError::Connection("open: timed out".into())),
                _ => fresh = true,
            }
        }
    }

    async fn create_new(self: &Arc<Self>, path: &Path) -> VfsResult<Box<dyn VfsWriter>> {
        let p = text(path)?;
        // FTP has no exclusive create. A second client can still make
        // the file between this check and `STOR`.
        match self.metadata(path).await {
            Ok(_) => return Err(VfsError::Exists(path.to_path_buf())),
            Err(VfsError::NotFound(_)) => {}
            Err(e) => return Err(e),
        }
        let mut fresh = false;
        loop {
            let mut lease = self.acquire(fresh).await?;
            let Some(ftp) = lease.ftp.as_mut() else {
                return Err(VfsError::Connection("no connection".into()));
            };
            let opened = tokio::time::timeout(self.cfg.timeout * 4, ftp.put_with_stream(&p)).await;
            match opened {
                Ok(Ok(stream)) => {
                    return Ok(Box::new(FtpWriter {
                        stream,
                        lease,
                        path: path.to_path_buf(),
                    }));
                }
                Ok(Err(e)) if !is_lost(&e) => {
                    lease.release();
                    return Err(map_error(path, e, false));
                }
                Ok(Err(e)) if fresh => return Err(map_error(path, e, false)),
                Err(_) if fresh => return Err(VfsError::Connection("open: timed out".into())),
                _ => fresh = true,
            }
        }
    }

    async fn plain_rename(self: &Arc<Self>, from: &Path, to: &Path) -> VfsResult<()> {
        let (f, t) = (text(from)?, text(to)?);
        run!(self, from, false, |c| c.rename(&f, &t).await);
        Ok(())
    }

    async fn rename(self: &Arc<Self>, from: &Path, to: &Path, overwrite: bool) -> VfsResult<()> {
        let exists = match self.metadata(to).await {
            Ok(_) => true,
            Err(VfsError::NotFound(_)) => false,
            Err(e) => return Err(e),
        };
        if !exists {
            return self.plain_rename(from, to).await;
        }
        if !overwrite {
            return Err(VfsError::Exists(to.to_path_buf()));
        }
        // FTP cannot replace a file in one step. Keep the old data
        // until the new name is in place.
        let old = to.with_file_name(format!(".tuifile-{}.old", random_hex()));
        self.plain_rename(to, &old).await?;
        if let Err(e) = self.plain_rename(from, to).await {
            if let Err(back) = self.plain_rename(&old, to).await {
                tracing::warn!(old = %old.display(), error = %back, "cannot restore the old file");
                return Err(VfsError::Remote {
                    path: to.to_path_buf(),
                    message: format!("{e}; the old data is in {}", old.display()),
                });
            }
            return Err(e);
        }
        if self.remove_file(&old).await.is_err() && self.remove_dir(&old).await.is_err() {
            tracing::warn!(old = %old.display(), "cannot remove the old file");
        }
        Ok(())
    }

    async fn remove_file(self: &Arc<Self>, path: &Path) -> VfsResult<()> {
        let p = text(path)?;
        run!(self, path, false, |c| c.rm(&p).await);
        Ok(())
    }

    async fn remove_dir(self: &Arc<Self>, path: &Path) -> VfsResult<()> {
        let p = text(path)?;
        run!(self, path, false, |c| c.rmdir(&p).await);
        Ok(())
    }

    async fn create_dir(self: &Arc<Self>, path: &Path) -> VfsResult<()> {
        let p = text(path)?;
        run!(self, path, false, |c| c.mkdir(&p).await);
        Ok(())
    }

    async fn set_metadata(
        self: &Arc<Self>,
        path: &Path,
        mtime: Option<SystemTime>,
        mode: Option<u32>,
    ) -> VfsResult<()> {
        let p = text(path)?;
        if let Some(t) = mtime
            && self.feats.mfmt
        {
            let secs = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            if let Some(dt) = i64::try_from(secs)
                .ok()
                .and_then(|s| DateTime::from_timestamp(s, 0))
            {
                let cmd = format!("MFMT {} {p}", dt.format("%Y%m%d%H%M%S"));
                let done: VfsResult<()> = async {
                    run!(self, path, false, |c| c
                        .custom_command(&cmd, &[Status::File])
                        .await
                        .map(|_| ()));
                    Ok(())
                }
                .await;
                if let Err(e) = done {
                    tracing::debug!(error = %e, "MFMT failed");
                }
            }
        }
        if let Some(m) = mode {
            let cmd = format!("CHMOD {:o} {p}", m & 0o7777);
            let done: VfsResult<()> = async {
                run!(self, path, false, |c| c.site(&cmd).await.map(|_| ()));
                Ok(())
            }
            .await;
            if let Err(e) = done {
                tracing::debug!(error = %e, "SITE CHMOD failed");
            }
        }
        Ok(())
    }
}

async fn collect_one(
    jobs: &mut tokio::task::JoinSet<(usize, Entry)>,
    slots: &mut [Option<Entry>],
) -> bool {
    match jobs.join_next().await {
        Some(Ok((i, entry))) => {
            if let Some(slot) = slots.get_mut(i) {
                *slot = Some(entry);
            }
            true
        }
        Some(Err(_)) => true,
        None => false,
    }
}

type Finishing = Pin<Box<dyn Future<Output = io::Result<()>> + Send>>;

/// The reader of a file. At the end of the file it completes the
/// transfer and gives the connection back to the pool. A reader that
/// the caller drops before the end closes its connection.
struct FtpReader<T: Transport> {
    stream: Option<TransferStream<T>>,
    lease: Option<Lease<T>>,
    finishing: Option<Finishing>,
}

impl<T: Transport> AsyncRead for FtpReader<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        loop {
            if let Some(fut) = this.finishing.as_mut() {
                let r = fut.as_mut().poll(cx);
                if r.is_ready() {
                    this.finishing = None;
                }
                return r;
            }
            let Some(stream) = this.stream.as_mut() else {
                return Poll::Ready(Ok(()));
            };
            if buf.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            let before = buf.filled().len();
            match Pin::new(stream).poll_read(cx, buf) {
                Poll::Ready(Ok(())) if buf.filled().len() == before => {
                    let (Some(stream), lease) = (this.stream.take(), this.lease.take()) else {
                        return Poll::Ready(Ok(()));
                    };
                    this.finishing = Some(Box::pin(async move {
                        match stream.finish().await {
                            Ok(()) => {
                                if let Some(l) = lease {
                                    l.release();
                                }
                                Ok(())
                            }
                            Err(e) => Err(io::Error::other(e.to_string())),
                        }
                    }));
                }
                other => return other,
            }
        }
    }
}

/// The writer of a new file. `finish` completes the transfer. FTP has
/// no `fsync`, so the writer cannot ask the server to flush the file.
struct FtpWriter<T: Transport> {
    stream: TransferStream<T>,
    lease: Lease<T>,
    path: PathBuf,
}

impl<T: Transport> AsyncWrite for FtpWriter<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(cx)
    }
}

#[async_trait]
impl<T: Transport> VfsWriter for FtpWriter<T> {
    async fn finish(self: Box<Self>) -> VfsResult<()> {
        let FtpWriter {
            mut stream,
            lease,
            path,
        } = *self;
        tokio::io::AsyncWriteExt::flush(&mut stream)
            .await
            .map_err(|e| VfsError::Remote {
                path: path.clone(),
                message: e.to_string(),
            })?;
        match stream.finish().await {
            Ok(()) => {
                lease.release();
                Ok(())
            }
            Err(e) => Err(map_error(&path, e, false)),
        }
    }
}

#[async_trait]
impl Vfs for FtpVfs {
    fn id(&self) -> &str {
        &self.id
    }

    fn url(&self) -> Option<String> {
        Some(self.prefix.clone())
    }

    fn server(&self) -> Option<String> {
        Some(self.server.clone())
    }

    fn is_writable(&self) -> bool {
        true
    }

    fn read_dir(&self, path: &Path, batch_size: usize) -> Receiver<VfsResult<Vec<Entry>>> {
        engine!(self, i => i.spawn_read_dir(path.to_path_buf(), batch_size))
    }

    async fn metadata(&self, path: &Path) -> VfsResult<Entry> {
        engine!(self, i => i.metadata(path).await)
    }

    async fn open_read(&self, path: &Path) -> VfsResult<Box<dyn AsyncRead + Send + Unpin>> {
        engine!(self, i => i.open_read(path).await)
    }

    async fn create_dir(&self, path: &Path) -> VfsResult<()> {
        engine!(self, i => i.create_dir(path).await)
    }

    async fn remove_file(&self, path: &Path) -> VfsResult<()> {
        engine!(self, i => i.remove_file(path).await)
    }

    async fn remove_dir(&self, path: &Path) -> VfsResult<()> {
        engine!(self, i => i.remove_dir(path).await)
    }

    async fn rename(&self, from: &Path, to: &Path, overwrite: bool) -> VfsResult<()> {
        engine!(self, i => i.rename(from, to, overwrite).await)
    }

    async fn create_new(&self, path: &Path) -> VfsResult<Box<dyn VfsWriter>> {
        engine!(self, i => i.create_new(path).await)
    }

    async fn set_metadata(
        &self,
        path: &Path,
        mtime: Option<SystemTime>,
        mode: Option<u32>,
    ) -> VfsResult<()> {
        engine!(self, i => i.set_metadata(path, mtime, mode).await)
    }

    async fn symlink(&self, _target: &Path, _link: &Path) -> VfsResult<()> {
        Err(VfsError::Unsupported("FTP has no symbolic links"))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::location::Location;
    use crate::ops::{
        ConflictChoice, Control, ErrorChoice, Handler, Mode, OpError, Progress, run_upload,
    };
    use crate::remote::test_server::{FtpOptions, FtpServer};
    use std::os::unix::fs::symlink;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    // Review of PR 103: a denied MLST reply is not proof that the path is
    // missing, also with `always_missing`. Other 550 replies still give
    // `NotFound`.
    #[test]
    fn denied_mlst_is_not_missing() {
        let reply = |body: &str| {
            FtpError::UnexpectedResponse(suppaftp::types::Response::new(
                Status::FileUnavailable,
                body.as_bytes().to_vec(),
            ))
        };
        let p = Path::new("/tmp/example/D");
        let e = map_error(p, reply("550 Permission denied"), true);
        assert!(matches!(e, VfsError::Remote { .. }), "{e:?}");
        let named = Path::new("/x/permission-notes.txt");
        let e = map_error(
            named,
            reply("550 /x/permission-notes.txt: No such file"),
            true,
        );
        assert!(matches!(e, VfsError::NotFound(_)), "{e:?}");
        for body in [
            "550 No such file or directory",
            "550 Could not get file status",
        ] {
            let e = map_error(p, reply(body), true);
            assert!(matches!(e, VfsError::NotFound(_)), "{body}: {e:?}");
        }
    }

    // Issue 101: a reply that gives the path of a denied directory does
    // not prove that the directory is gone, also when the path contains
    // "not found". A real "not found" reply still gives `NotFound`.
    #[test]
    fn echoed_path_does_not_hide_a_denial() {
        let reply = |body: &str| {
            FtpError::UnexpectedResponse(suppaftp::types::Response::new(
                Status::FileUnavailable,
                body.as_bytes().to_vec(),
            ))
        };
        let denied = Path::new("/tmp/example/not found");
        match map_error(
            denied,
            reply("550 /tmp/example/not found: Permission denied"),
            false,
        ) {
            VfsError::Remote { message, .. } => assert!(message.contains("Permission denied")),
            e => panic!("{e:?}"),
        }
        let missing = Path::new("/tmp/example/D");
        let e = map_error(
            missing,
            reply("550 /tmp/example/D: No such file or directory"),
            false,
        );
        assert!(matches!(e, VfsError::NotFound(_)), "{e:?}");
        // A short name inside the words of the reply does not hide them.
        for name in ["s", "such", "no", "found"] {
            let p = PathBuf::from(format!("/x/{name}"));
            let e = map_error(
                &p,
                reply(&format!("550 /x/{name}: No such file or directory")),
                false,
            );
            assert!(matches!(e, VfsError::NotFound(_)), "{name}: {e:?}");
        }
        // A name that is also a word of the reason.
        for name in ["found", "abc"] {
            let p = PathBuf::from(format!("/x/{name}"));
            let e = map_error(&p, reply(&format!("550 File not found: /x/{name}")), false);
            assert!(matches!(e, VfsError::NotFound(_)), "{name}: {e:?}");
        }
        // A name that starts with digits, and a path relative to the
        // working directory of the server.
        for (path, body) in [
            ("/x/2024-not found", "550 2024-not found: Operation failed"),
            ("/x/sub/not found", "550 sub/not found: Operation failed"),
            (
                "/x/my dir/not found",
                "550 my dir/not found: Operation failed",
            ),
        ] {
            let e = map_error(Path::new(path), reply(body), false);
            assert!(matches!(e, VfsError::Remote { .. }), "{path}: {e:?}");
        }
        // A reply with only the name of a denied directory.
        match map_error(denied, reply("550 not found: Operation forbidden"), false) {
            VfsError::Remote { message, .. } => assert!(message.contains("forbidden")),
            e => panic!("{e:?}"),
        }
    }

    struct Fake {
        passwords: StdMutex<Vec<String>>,
        prompts: StdMutex<Vec<String>>,
    }

    impl Fake {
        fn new(passwords: &[&str]) -> Arc<Fake> {
            Arc::new(Fake {
                passwords: StdMutex::new(passwords.iter().rev().map(|s| s.to_string()).collect()),
                prompts: StdMutex::new(Vec::new()),
            })
        }
    }

    #[async_trait]
    impl Prompter for Fake {
        async fn confirm_host_key(&self, _: &str, _: u16, _: &str, _: &str) -> bool {
            true
        }
        async fn ask_secret(&self, _: SecretKind, prompt: &str) -> Option<String> {
            self.prompts.lock().unwrap().push(prompt.to_string());
            self.passwords.lock().unwrap().pop()
        }
    }

    struct Env {
        root: tempfile::TempDir,
        server: FtpServer,
    }

    async fn env_with(anonymous: bool) -> Env {
        let root = tempfile::tempdir().unwrap();
        let mut opts = FtpOptions::new(root.path());
        opts.allow_anonymous = anonymous;
        let server = FtpServer::start(opts).await.unwrap();
        Env { root, server }
    }

    async fn env() -> Env {
        env_with(false).await
    }

    fn cfg(e: &Env, user: Option<&str>) -> FtpConfig {
        let u = user.map_or(String::new(), |u| format!("{u}@"));
        let url =
            RemoteUrl::parse(&format!("ftp://{u}127.0.0.1:{}", e.server.addr.port())).unwrap();
        let mut c = FtpConfig::new(url);
        c.timeout = Duration::from_secs(5);
        c
    }

    async fn connect(e: &Env) -> FtpVfs {
        FtpVfs::connect(cfg(e, Some("test")), Fake::new(&["test"]))
            .await
            .unwrap()
    }

    fn rd(root: &Path, name: &str) -> String {
        std::fs::read_to_string(root.join(name)).unwrap()
    }

    async fn list(vfs: &FtpVfs, dir: &str) -> Vec<Entry> {
        let mut rx = vfs.read_dir(Path::new(dir), 100);
        let mut out = Vec::new();
        while let Some(batch) = rx.recv().await {
            out.extend(batch.unwrap());
        }
        out
    }

    fn leftovers(root: &Path) -> Vec<String> {
        let mut out = Vec::new();
        for e in std::fs::read_dir(root).unwrap() {
            let e = e.unwrap();
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with(".tuifile-") {
                out.push(n);
            }
        }
        out
    }

    #[tokio::test]
    async fn login_right_password_and_prompt() {
        let e = env().await;
        let p = Fake::new(&["test"]);
        let vfs = FtpVfs::connect(cfg(&e, Some("test")), p.clone())
            .await
            .unwrap();
        assert_eq!(vfs.home(), Path::new("/"));
        assert_eq!(
            vfs.id(),
            format!("ftp:ftp://test@127.0.0.1:{}", e.server.addr.port())
        );
        let prompts = p.prompts.lock().unwrap().clone();
        assert_eq!(prompts.len(), 1);
        assert_eq!(
            prompts[0],
            "Password for test@127.0.0.1. FTP sends the password as clear text."
        );
        vfs.close().await;
    }

    #[tokio::test]
    async fn login_wrong_password_three_tries() {
        let e = env().await;
        let p = Fake::new(&["a", "b", "c", "test"]);
        let err = FtpVfs::connect(cfg(&e, Some("test")), p.clone())
            .await
            .unwrap_err();
        assert!(matches!(err, VfsError::Auth(_)), "{err}");
        assert_eq!(p.prompts.lock().unwrap().len(), 3);
        let p = Fake::new(&["a", "test"]);
        FtpVfs::connect(cfg(&e, Some("test")), p.clone())
            .await
            .unwrap();
        assert_eq!(p.prompts.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn login_stopped_by_user() {
        let e = env().await;
        let err = FtpVfs::connect(cfg(&e, Some("test")), Fake::new(&[]))
            .await
            .unwrap_err();
        assert!(matches!(err, VfsError::Auth(_)), "{err}");
    }

    #[tokio::test]
    async fn anonymous_refused_and_allowed() {
        let e = env().await;
        let p = Fake::new(&[]);
        let err = FtpVfs::connect(cfg(&e, None), p.clone()).await.unwrap_err();
        assert!(matches!(err, VfsError::Auth(_)), "{err}");
        assert!(p.prompts.lock().unwrap().is_empty());
        let e = env_with(true).await;
        let p = Fake::new(&[]);
        FtpVfs::connect(cfg(&e, None), p.clone()).await.unwrap();
        assert!(p.prompts.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn read_dir_metadata_and_read() {
        let e = env().await;
        std::fs::write(e.root.path().join("a.txt"), "alpha").unwrap();
        std::fs::create_dir(e.root.path().join("sub")).unwrap();
        std::fs::write(e.root.path().join("sub/b.txt"), "beta").unwrap();
        symlink("a.txt", e.root.path().join("lnk")).unwrap();
        let vfs = connect(&e).await;
        let mut names: Vec<_> = list(&vfs, "/")
            .await
            .iter()
            .map(|e| (e.name().to_string_lossy().into_owned(), e.kind(), e.size()))
            .collect();
        names.sort_by(|a, b| a.0.cmp(&b.0));
        assert!(
            names
                .iter()
                .any(|n| n.0 == "a.txt" && n.1 == EntryKind::File && n.2 == 5)
        );
        assert!(names.iter().any(|n| n.0 == "sub" && n.1 == EntryKind::Dir));
        assert!(!names.iter().any(|n| n.0 == "." || n.0 == ".."));
        let sub = list(&vfs, "/sub").await;
        assert_eq!(sub.len(), 1);
        let m = vfs.metadata(Path::new("/a.txt")).await.unwrap();
        assert_eq!((m.kind(), m.size()), (EntryKind::File, 5));
        assert_eq!(m.name().to_string_lossy(), "a.txt");
        let d = vfs.metadata(Path::new("/sub")).await.unwrap();
        assert_eq!(d.kind(), EntryKind::Dir);
        assert_eq!(
            vfs.metadata(Path::new("/")).await.unwrap().kind(),
            EntryKind::Dir
        );
        assert!(matches!(
            vfs.metadata(Path::new("/none")).await,
            Err(VfsError::NotFound(_))
        ));
        assert!(matches!(
            vfs.read_dir(Path::new("/none"), 10).recv().await,
            Some(Err(VfsError::NotFound(_)))
        ));
        let mut r = vfs.open_read(Path::new("/sub/b.txt")).await.unwrap();
        let mut s = String::new();
        r.read_to_string(&mut s).await.unwrap();
        assert_eq!(s, "beta");
        // Some servers send the error of `RETR` after the reply 150. The
        // error then comes at the end of the data.
        let mut buf = Vec::new();
        let failed = match vfs.open_read(Path::new("/none")).await {
            Err(_) => true,
            Ok(mut r) => r.read_to_end(&mut buf).await.is_err(),
        };
        assert!(failed);
    }

    #[tokio::test]
    async fn create_new_writes_and_refuses_existing() {
        let e = env().await;
        let vfs = connect(&e).await;
        let mut w = vfs.create_new(Path::new("/new.bin")).await.unwrap();
        let data = vec![9u8; 700 * 1024];
        w.write_all(&data).await.unwrap();
        w.finish().await.unwrap();
        assert_eq!(std::fs::read(e.root.path().join("new.bin")).unwrap(), data);
        assert!(matches!(
            vfs.create_new(Path::new("/new.bin")).await,
            Err(VfsError::Exists(_))
        ));
        assert_eq!(std::fs::read(e.root.path().join("new.bin")).unwrap(), data);
        assert!(matches!(
            vfs.symlink(Path::new("a"), Path::new("/l")).await,
            Err(VfsError::Unsupported(_))
        ));
    }

    #[tokio::test]
    async fn rename_without_and_with_overwrite() {
        let e = env().await;
        std::fs::write(e.root.path().join("a"), "A").unwrap();
        std::fs::write(e.root.path().join("b"), "B").unwrap();
        let vfs = connect(&e).await;
        assert!(matches!(
            vfs.rename(Path::new("/a"), Path::new("/b"), false).await,
            Err(VfsError::Exists(_))
        ));
        assert_eq!(rd(e.root.path(), "a"), "A");
        assert_eq!(rd(e.root.path(), "b"), "B");
        vfs.rename(Path::new("/a"), Path::new("/c"), false)
            .await
            .unwrap();
        assert_eq!(rd(e.root.path(), "c"), "A");
        assert!(!e.root.path().join("a").exists());
        std::fs::write(e.root.path().join("d"), "D").unwrap();
        vfs.rename(Path::new("/d"), Path::new("/b"), true)
            .await
            .unwrap();
        assert_eq!(rd(e.root.path(), "b"), "D");
        assert!(!e.root.path().join("d").exists());
        assert!(leftovers(e.root.path()).is_empty());
        assert!(matches!(
            vfs.rename(Path::new("/zz"), Path::new("/yy"), false).await,
            Err(VfsError::NotFound(_))
        ));
    }

    fn tls_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("testdata/tls")
    }

    fn root_der(name: &str) -> Vec<u8> {
        use suppaftp::tokio_rustls::rustls::pki_types::{CertificateDer, pem::PemObject};
        let pem = std::fs::read(tls_dir().join(format!("{name}.crt"))).unwrap();
        CertificateDer::from_pem_slice(&pem).unwrap().to_vec()
    }

    async fn ftps_env(cert: &str) -> Env {
        let root = tempfile::tempdir().unwrap();
        let mut opts = FtpOptions::new(root.path());
        opts.tls = Some((
            tls_dir().join(format!("{cert}.crt")),
            tls_dir().join(format!("{cert}.key")),
        ));
        let server = FtpServer::start(opts).await.unwrap();
        Env { root, server }
    }

    fn ftps_cfg(e: &Env, trusted: Option<&str>) -> FtpConfig {
        let url =
            RemoteUrl::parse(&format!("ftps://test@127.0.0.1:{}", e.server.addr.port())).unwrap();
        let mut c = FtpConfig::new(url);
        c.timeout = Duration::from_secs(5);
        c.extra_roots = trusted.map(root_der).into_iter().collect();
        c
    }

    #[tokio::test]
    async fn ftps_trusted_certificate_works() {
        let e = ftps_env("ip").await;
        std::fs::write(e.root.path().join("a.txt"), "alpha").unwrap();
        let vfs = FtpVfs::connect(ftps_cfg(&e, Some("ip")), Fake::new(&["test"]))
            .await
            .unwrap();
        let names: Vec<_> = list(&vfs, "/")
            .await
            .into_iter()
            .map(|x| x.name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a.txt"]);
        let mut buf = String::new();
        vfs.open_read(Path::new("/a.txt"))
            .await
            .unwrap()
            .read_to_string(&mut buf)
            .await
            .unwrap();
        assert_eq!(buf, "alpha");
    }

    #[tokio::test]
    async fn ftps_self_signed_certificate_is_refused() {
        let e = ftps_env("ip").await;
        let p = Fake::new(&["test"]);
        let err = FtpVfs::connect(ftps_cfg(&e, None), p.clone())
            .await
            .err()
            .unwrap();
        assert!(matches!(err, VfsError::Connection(_)), "{err}");
        assert!(p.prompts.lock().unwrap().is_empty());
        assert!(err.to_string().contains("UnknownIssuer"), "{err}");
    }

    #[tokio::test]
    async fn ftps_wrong_host_name_is_refused() {
        let e = ftps_env("name").await;
        let p = Fake::new(&["test"]);
        let err = FtpVfs::connect(ftps_cfg(&e, Some("name")), p.clone())
            .await
            .err()
            .unwrap();
        assert!(matches!(err, VfsError::Connection(_)), "{err}");
        assert!(p.prompts.lock().unwrap().is_empty());
        assert!(err.to_string().contains("not valid for name"), "{err}");
    }

    struct Over;

    impl crate::ops::Handler for Over {
        fn progress(&mut self, _: &crate::ops::Progress) {}
        fn error(&mut self, _: &crate::ops::OpError) -> crate::ops::ErrorChoice {
            crate::ops::ErrorChoice::Stop
        }
        fn conflict(&mut self, _: &Path, _: &Path) -> crate::ops::ConflictChoice {
            crate::ops::ConflictChoice::Overwrite
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn upload_uses_a_temporary_name_and_replaces_the_target() {
        let e = env().await;
        std::fs::write(e.root.path().join("f.txt"), "old").unwrap();
        let local = tempfile::tempdir().unwrap();
        std::fs::write(local.path().join("f.txt"), "new data").unwrap();
        let vfs: Arc<dyn Vfs> = Arc::new(connect(&e).await);
        let src = crate::location::Location::local(local.path().join("f.txt"));
        let dest = crate::location::Location::new(vfs, "/");
        let rt = tokio::runtime::Handle::current();
        let report = tokio::task::spawn_blocking(move || {
            crate::ops::run_upload(
                &rt,
                &[src],
                &dest,
                crate::ops::Mode::Copy,
                &crate::ops::Control::new(),
                &mut Over,
            )
        })
        .await
        .unwrap();
        assert!(!report.stopped);
        assert_eq!(rd(e.root.path(), "f.txt"), "new data");
        assert!(leftovers(e.root.path()).is_empty());
    }

    #[tokio::test]
    async fn remove_and_directories() {
        let e = env().await;
        std::fs::write(e.root.path().join("a"), "A").unwrap();
        let vfs = connect(&e).await;
        vfs.remove_file(Path::new("/a")).await.unwrap();
        assert!(!e.root.path().join("a").exists());
        assert!(matches!(
            vfs.remove_file(Path::new("/a")).await,
            Err(VfsError::NotFound(_))
        ));
        vfs.create_dir(Path::new("/d")).await.unwrap();
        assert!(e.root.path().join("d").is_dir());
        vfs.remove_dir(Path::new("/d")).await.unwrap();
        assert!(!e.root.path().join("d").exists());
        vfs.set_metadata(Path::new("/none"), Some(UNIX_EPOCH), Some(0o644))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn read_dir_while_a_read_is_in_progress() {
        let e = env().await;
        std::fs::write(e.root.path().join("big"), vec![1u8; 3 * 1024 * 1024]).unwrap();
        let vfs = connect(&e).await;
        let mut r = vfs.open_read(Path::new("/big")).await.unwrap();
        let mut first = vec![0u8; 1024];
        r.read_exact(&mut first).await.unwrap();
        let names = tokio::time::timeout(Duration::from_secs(10), async {
            let listing = list(&vfs, "/").await;
            vfs.metadata(Path::new("/big")).await.unwrap();
            listing
        })
        .await
        .unwrap();
        assert_eq!(names.len(), 1);
        let mut rest = Vec::new();
        r.read_to_end(&mut rest).await.unwrap();
        assert_eq!(rest.len() + 1024, 3 * 1024 * 1024);
    }

    #[tokio::test]
    async fn dropped_half_read_does_not_break_the_next_operation() {
        let e = env().await;
        std::fs::write(e.root.path().join("big"), vec![1u8; 3 * 1024 * 1024]).unwrap();
        std::fs::write(e.root.path().join("small"), "small").unwrap();
        let vfs = connect(&e).await;
        for _ in 0..3 {
            let mut r = vfs.open_read(Path::new("/big")).await.unwrap();
            let mut part = vec![0u8; 100];
            r.read_exact(&mut part).await.unwrap();
            drop(r);
            assert_eq!(list(&vfs, "/").await.len(), 2);
            let mut s = String::new();
            vfs.open_read(Path::new("/small"))
                .await
                .unwrap()
                .read_to_string(&mut s)
                .await
                .unwrap();
            assert_eq!(s, "small");
        }
        // A reader that ends normally gives its connection back.
        let idle_before = match &vfs.engine {
            Engine::Plain(i) => i.idle.lock().unwrap().len(),
            Engine::Tls(_) => unreachable!(),
        };
        let mut s = Vec::new();
        vfs.open_read(Path::new("/small"))
            .await
            .unwrap()
            .read_to_end(&mut s)
            .await
            .unwrap();
        let idle_after = match &vfs.engine {
            Engine::Plain(i) => i.idle.lock().unwrap().len(),
            Engine::Tls(_) => unreachable!(),
        };
        assert_eq!(idle_after, idle_before);
    }

    #[tokio::test]
    async fn reconnects_after_the_idle_connections_close() {
        let e = env().await;
        std::fs::write(e.root.path().join("a"), "A").unwrap();
        let vfs = connect(&e).await;
        // Close the sockets of the pool. The next operation logs in again.
        if let Engine::Plain(i) = &vfs.engine {
            i.idle.lock().unwrap().clear();
        }
        assert_eq!(list(&vfs, "/").await.len(), 1);
    }

    #[derive(Default)]
    struct Script {
        errors: Vec<String>,
    }

    impl Handler for Script {
        fn progress(&mut self, _: &Progress) {}
        fn error(&mut self, e: &OpError) -> ErrorChoice {
            self.errors.push(e.to_string());
            ErrorChoice::Stop
        }
        fn conflict(&mut self, _: &Path, _: &Path) -> ConflictChoice {
            ConflictChoice::Stop
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn upload_into_the_ftp_vfs() {
        let e = env().await;
        let vfs: Arc<dyn Vfs> = Arc::new(connect(&e).await);
        let local = tempfile::tempdir().unwrap();
        let src = local.path().join("tree");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::write(src.join("a.txt"), "alpha").unwrap();
        std::fs::write(src.join("sub/b.bin"), vec![7u8; 600 * 1024]).unwrap();
        let rt = tokio::runtime::Handle::current();
        let dest = Location::new(vfs.clone(), "/");
        let (report, script) = tokio::task::spawn_blocking(move || {
            let mut s = Script::default();
            let r = run_upload(
                &rt,
                &[Location::local(&src)],
                &dest,
                Mode::Copy,
                &Control::new(),
                &mut s,
            );
            (r, s)
        })
        .await
        .unwrap();
        assert!(script.errors.is_empty(), "{:?}", script.errors);
        assert!(!report.stopped);
        assert_eq!(rd(e.root.path(), "tree/a.txt"), "alpha");
        assert_eq!(
            std::fs::read(e.root.path().join("tree/sub/b.bin")).unwrap(),
            vec![7u8; 600 * 1024]
        );
        let mut found = Vec::new();
        let mut stack = vec![e.root.path().to_path_buf()];
        while let Some(d) = stack.pop() {
            for x in std::fs::read_dir(d).unwrap() {
                let x = x.unwrap();
                if x.file_name().to_string_lossy().starts_with(".tuifile-") {
                    found.push(x.path());
                }
                if x.file_type().unwrap().is_dir() {
                    stack.push(x.path());
                }
            }
        }
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn parsers() {
        let p = parse_mlsx("type=file;size=12;modify=20240102030405.5;unix.mode=0640; a b.txt")
            .unwrap();
        assert_eq!(
            (p.name.as_str(), p.size, p.mode),
            ("a b.txt", 12, Some(0o640))
        );
        assert_eq!(p.mtime, 1_704_164_645);
        assert!(parse_mlsx("type=cdir;modify=20240102030405; .").is_none());
        assert!(parse_mlsx("type=pdir; ..").is_none());
        let l = parse_mlsx("type=OS.unix=slink:/x/y;size=1; lnk").unwrap();
        assert_eq!(l.kind, EntryKind::Symlink);
        assert_eq!(l.target.as_deref(), Some("/x/y"));
        let p = parse_list("-rw-r--r-- 1 u g 1234 Nov 5 13:46 ex ample.txt").unwrap();
        assert_eq!(
            (p.name.as_str(), p.size, p.mode),
            ("ex ample.txt", 1234, Some(0o644))
        );
        let p = parse_list("lrwxrwxrwx 1 u g 5 Nov 5 13:46 l -> a.txt").unwrap();
        assert_eq!(p.kind, EntryKind::Symlink);
        assert_eq!(p.target.as_deref(), Some("a.txt"));
        let p = parse_list("10-19-20  03:19PM       <DIR>          pub").unwrap();
        assert_eq!((p.name.as_str(), p.kind), ("pub", EntryKind::Dir));
        let p = parse_list("10-19-20  03:19PM              1,234 f.txt").unwrap();
        assert_eq!(p.size, 1234);
        assert!(parse_list("total 12").is_none());
        assert!(parse_list("drwxr-xr-x 2 u g 4096 Nov 5 13:46 .").is_none());
    }
}
