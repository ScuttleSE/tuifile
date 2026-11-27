//! The SFTP VFS. It gives access to the files on an SSH server.
//!
//! The VFS checks the host key with `known_hosts` before it sends a
//! secret. It asks the user through a [`Prompter`]. It keeps secrets in
//! memory only, to reconnect one time when the connection closes.

use std::collections::HashMap;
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
use russh::Disconnect;
use russh::client::{self, Handle};
use russh::keys::agent::AgentIdentity;
use russh::keys::agent::client::AgentClient;
use russh::keys::{HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::{RawSftpSession, SftpSession};
use russh_sftp::protocol::{FileAttributes, OpenFlags, Packet, StatusCode};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::Mutex;
use tokio::sync::mpsc::{self, Receiver};

use super::url::RemoteUrl;
use crate::entry::{Entry, EntryKind};
use crate::vfs::{Vfs, VfsError, VfsResult, VfsWriter};

const POSIX_RENAME: &str = "posix-rename@openssh.com";
const LINK_JOBS: usize = 16;
const PASSWORD_TRIES: usize = 3;
const PASSPHRASE_TRIES: usize = 3;

/// The kind of secret that the VFS asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecretKind {
    /// The password of the user.
    Password,
    /// The passphrase of the private key file with this path.
    Passphrase(PathBuf),
}

/// The link between the VFS and the user.
#[async_trait]
pub trait Prompter: Send + Sync {
    /// The host is not in `known_hosts`. Return true to accept the key
    /// and to save it.
    async fn confirm_host_key(
        &self,
        host: &str,
        port: u16,
        key_type: &str,
        fingerprint: &str,
    ) -> bool;

    /// Ask for a secret. Return `None` when the user stops.
    async fn ask_secret(&self, kind: SecretKind, prompt: &str) -> Option<String>;
}

/// The settings of an SFTP connection.
#[derive(Clone, Debug)]
pub struct SftpConfig {
    /// The URL of the server. The path is the start path.
    pub url: RemoteUrl,
    /// A private key file from the connection settings.
    pub identity: Option<PathBuf>,
    /// The `known_hosts` file.
    pub known_hosts: PathBuf,
    /// The private key files to try when `identity` fails.
    pub default_keys: Vec<PathBuf>,
    /// Try the keys of the SSH agent.
    pub use_agent: bool,
    /// The time limit for the TCP connection, the handshake and each
    /// login step.
    pub timeout: Duration,
}

impl SftpConfig {
    /// Make the default settings for a URL.
    ///
    /// The files are in `~/.ssh`. The agent is in use when
    /// `SSH_AUTH_SOCK` is set. The time limit is 15 seconds.
    pub fn new(url: RemoteUrl, identity: Option<PathBuf>) -> Self {
        let ssh = std::env::var_os("HOME")
            .map(|h| PathBuf::from(h).join(".ssh"))
            .unwrap_or_else(|| PathBuf::from(".ssh"));
        SftpConfig {
            url,
            identity,
            known_hosts: ssh.join("known_hosts"),
            default_keys: ["id_ed25519", "id_ecdsa", "id_rsa"]
                .iter()
                .map(|n| ssh.join(n))
                .collect(),
            use_agent: std::env::var_os("SSH_AUTH_SOCK").is_some(),
            timeout: Duration::from_secs(15),
        }
    }
}

#[derive(Default)]
struct Creds {
    password: Option<String>,
    passphrases: HashMap<PathBuf, String>,
}

struct Client {
    key: Arc<StdMutex<Option<PublicKey>>>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(cert) => PublicKey::from(cert.public_key().clone()),
        };
        if let Ok(mut slot) = self.key.lock() {
            *slot = Some(key);
        }
        // The VFS checks the key before it sends a secret.
        Ok(true)
    }
}

struct Conn {
    handle: Handle<Client>,
    sftp: SftpSession,
    posix: Option<RawSftpSession>,
    generation: u64,
    host_key: PublicKey,
    home: String,
}

struct Inner {
    cfg: SftpConfig,
    user: String,
    creds: StdMutex<Creds>,
    conn: StdMutex<Arc<Conn>>,
    reconnect: Mutex<()>,
}

/// A VFS for a server that speaks SFTP.
pub struct SftpVfs {
    inner: Arc<Inner>,
    id: String,
    prefix: String,
    home: PathBuf,
}

impl fmt::Debug for SftpVfs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SftpVfs")
            .field("key", &self.id)
            .finish_non_exhaustive()
    }
}

enum Failure {
    Lost(String),
    Status(StatusCode, String),
    Other(String),
}

fn classify(err: SftpError) -> Failure {
    match err {
        SftpError::Status(s) => match s.status_code {
            StatusCode::ConnectionLost | StatusCode::NoConnection => Failure::Lost(s.error_message),
            code => Failure::Status(code, s.error_message),
        },
        SftpError::IO(m) => Failure::Lost(m),
        SftpError::Timeout => Failure::Lost("timeout".to_string()),
        SftpError::UnexpectedPacket => Failure::Lost("unexpected packet".to_string()),
        SftpError::UnexpectedBehavior(m) if m == "session closed" => Failure::Lost(m),
        other => Failure::Other(other.to_string()),
    }
}

fn map_failure(path: &Path, failure: Failure) -> VfsError {
    match failure {
        Failure::Lost(m) => VfsError::Connection(m),
        Failure::Status(StatusCode::NoSuchFile, _) => VfsError::NotFound(path.to_path_buf()),
        Failure::Status(code, m) => VfsError::Remote {
            path: path.to_path_buf(),
            message: if m.is_empty() { code.to_string() } else { m },
        },
        Failure::Other(m) => VfsError::Remote {
            path: path.to_path_buf(),
            message: m,
        },
    }
}

fn text(path: &Path) -> VfsResult<String> {
    path.to_str()
        .map(str::to_string)
        .ok_or(VfsError::Unsupported("path is not UTF-8"))
}

async fn within<T, E: fmt::Display>(
    limit: Duration,
    what: &str,
    fut: impl Future<Output = Result<T, E>>,
) -> VfsResult<T> {
    match tokio::time::timeout(limit, fut).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(VfsError::Connection(format!("{what}: {e}"))),
        Err(_) => Err(VfsError::Connection(format!("{what}: timed out"))),
    }
}

fn kind_of(mode: u32) -> EntryKind {
    match mode & 0o170000 {
        0o100000 => EntryKind::File,
        0o040000 => EntryKind::Dir,
        0o120000 => EntryKind::Symlink,
        0o010000 => EntryKind::Fifo,
        0o140000 => EntryKind::Socket,
        0o020000 => EntryKind::CharDevice,
        0o060000 => EntryKind::BlockDevice,
        _ => EntryKind::Unknown,
    }
}

fn base_entry(name: String, attrs: &FileAttributes) -> Entry {
    let mode = attrs.permissions.unwrap_or(0);
    Entry::new(
        OsString::from(name).into_boxed_os_str(),
        kind_of(mode),
        attrs.size.unwrap_or(0),
        attrs.mtime.map_or(0, i64::from),
        0,
        mode,
    )
    .with_owner(attrs.uid, attrs.gid)
}

pub(super) fn random_hex() -> String {
    let mut seed = [0u8; 8];
    if rustix::rand::getrandom(&mut seed[..], rustix::rand::GetRandomFlags::empty()).is_err() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos());
        seed[..4].copy_from_slice(&nanos.to_le_bytes());
    }
    seed.iter().map(|b| format!("{b:02x}")).collect()
}

fn ssh_string(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u32).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

impl SftpVfs {
    /// Connect to the server, check the host key and log in.
    ///
    /// # Errors
    ///
    /// Returns `VfsError::Connection` when the server does not answer
    /// and `VfsError::Auth` when the host key or the login is not
    /// accepted.
    pub async fn connect(cfg: SftpConfig, prompter: Arc<dyn Prompter>) -> VfsResult<SftpVfs> {
        let user = match &cfg.url.user {
            Some(u) => u.clone(),
            None => std::env::var("USER").unwrap_or_default(),
        };
        let mut creds = Creds::default();
        let conn = establish(&cfg, &user, &mut creds, Some(&prompter), None, 0).await?;
        let home = PathBuf::from(&conn.home);
        let id = format!("sftp:{}", cfg.url.key());
        let prefix = cfg.url.prefix();
        tracing::debug!(host = %cfg.url.host, "sftp connected");
        let inner = Inner {
            cfg,
            user,
            creds: StdMutex::new(creds),
            conn: StdMutex::new(Arc::new(conn)),
            reconnect: Mutex::new(()),
        };
        Ok(SftpVfs {
            inner: Arc::new(inner),
            id,
            prefix,
            home,
        })
    }

    /// The home directory of the user on the server.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// The path where a panel starts: the path of the URL or the home
    /// directory.
    pub fn start_path(&self) -> PathBuf {
        match &self.inner.cfg.url.path {
            Some(p) => PathBuf::from(p),
            None => self.home.clone(),
        }
    }

    /// The key of the connection, for example `sftp://user@host:22`.
    pub fn key(&self) -> String {
        self.inner.cfg.url.key()
    }

    /// Close the connection.
    pub async fn close(&self) {
        let conn = self.inner.current();
        let _ = conn.sftp.close().await;
        if let Some(raw) = &conn.posix {
            let _ = raw.close_session();
        }
        let _ = conn
            .handle
            .disconnect(Disconnect::ByApplication, "", "en")
            .await;
    }
}

impl Inner {
    fn current(&self) -> Arc<Conn> {
        match self.conn.lock() {
            Ok(g) => g.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    async fn reconnect(&self, generation: u64) -> VfsResult<Arc<Conn>> {
        let _guard = self.reconnect.lock().await;
        let old = self.current();
        if old.generation != generation {
            return Ok(old);
        }
        tracing::debug!("sftp reconnect");
        let mut creds = match self.creds.lock() {
            Ok(g) => Creds {
                password: g.password.clone(),
                passphrases: g.passphrases.clone(),
            },
            Err(_) => Creds::default(),
        };
        let conn = Arc::new(
            establish(
                &self.cfg,
                &self.user,
                &mut creds,
                None,
                Some(&old.host_key),
                generation + 1,
            )
            .await?,
        );
        match self.conn.lock() {
            Ok(mut g) => *g = conn.clone(),
            Err(poisoned) => *poisoned.into_inner() = conn.clone(),
        }
        Ok(conn)
    }

    /// Run an operation. When the connection is lost, reconnect one
    /// time and run the operation again.
    async fn run<T, Fut>(&self, path: &Path, op: impl Fn(Arc<Conn>) -> Fut) -> VfsResult<T>
    where
        Fut: Future<Output = Result<T, SftpError>>,
    {
        let mut conn = self.current();
        let mut retried = false;
        loop {
            match op(conn.clone()).await {
                Ok(v) => return Ok(v),
                Err(e) => match classify(e) {
                    Failure::Lost(m) if !retried => {
                        tracing::debug!(error = %m, "sftp connection lost");
                        retried = true;
                        conn = self.reconnect(conn.generation).await?;
                    }
                    failure => return Err(map_failure(path, failure)),
                },
            }
        }
    }

    async fn lstat(&self, path: &Path) -> VfsResult<FileAttributes> {
        let p = text(path)?;
        self.run(path, |c| {
            let p = p.clone();
            async move { c.sftp.symlink_metadata(p).await }
        })
        .await
    }

    async fn make_entry(&self, name: String, full: &Path, attrs: &FileAttributes) -> Entry {
        let entry = base_entry(name, attrs);
        if entry.kind() != EntryKind::Symlink {
            return entry;
        }
        let Ok(p) = text(full) else { return entry };
        let target = self
            .run(full, |c| {
                let p = p.clone();
                async move { c.sftp.read_link(p).await }
            })
            .await
            .ok();
        let resolved = self
            .run(full, |c| {
                let p = p.clone();
                async move { c.sftp.metadata(p).await }
            })
            .await;
        let to_dir = resolved.as_ref().is_ok_and(|m| m.is_dir());
        entry
            .with_link(
                target.map(|t| OsString::from(t).into_boxed_os_str()),
                to_dir,
            )
            .with_broken_link(resolved.is_err())
    }
}

async fn establish(
    cfg: &SftpConfig,
    user: &str,
    creds: &mut Creds,
    prompter: Option<&Arc<dyn Prompter>>,
    pinned: Option<&PublicKey>,
    generation: u64,
) -> VfsResult<Conn> {
    let url = &cfg.url;
    let stream = within(
        cfg.timeout,
        "connect",
        tokio::net::TcpStream::connect((url.host.as_str(), url.port)),
    )
    .await?;
    let _ = stream.set_nodelay(true);
    let slot = Arc::new(StdMutex::new(None));
    let config = Arc::new(client::Config {
        keepalive_interval: Some(Duration::from_secs(30)),
        ..Default::default()
    });
    let mut handle = within(
        cfg.timeout,
        "handshake",
        client::connect_stream(config, stream, Client { key: slot.clone() }),
    )
    .await?;
    let server_key = slot.lock().ok().and_then(|mut s| s.take());
    let Some(server_key) = server_key else {
        return Err(VfsError::Connection("the server sent no host key".into()));
    };
    if let Err(e) = verify_host(cfg, &server_key, prompter, pinned).await {
        let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
        return Err(e);
    }
    if let Err(e) = authenticate(&mut handle, cfg, user, creds, prompter).await {
        let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
        return Err(e);
    }
    let timeout_secs = cfg.timeout.as_secs().max(1);
    let sftp = within(cfg.timeout, "open sftp", async {
        let channel = handle
            .channel_open_session()
            .await
            .map_err(|e| e.to_string())?;
        channel
            .request_subsystem(true, "sftp")
            .await
            .map_err(|e| e.to_string())?;
        SftpSession::new(channel.into_stream())
            .await
            .map_err(|e| e.to_string())
    })
    .await?;
    sftp.set_timeout(timeout_secs);
    let home = within(cfg.timeout, "realpath", sftp.canonicalize(".")).await?;
    let posix = open_posix(&handle, cfg.timeout).await;
    Ok(Conn {
        handle,
        sftp,
        posix,
        generation,
        host_key: server_key,
        home,
    })
}

/// Open a second channel for `posix-rename@openssh.com`. Return `None`
/// when the server does not announce the extension.
async fn open_posix(handle: &Handle<Client>, limit: Duration) -> Option<RawSftpSession> {
    let raw = tokio::time::timeout(limit, async {
        let channel = handle.channel_open_session().await.ok()?;
        channel.request_subsystem(true, "sftp").await.ok()?;
        let raw = RawSftpSession::new(channel.into_stream());
        let version = raw.init().await.ok()?;
        if version
            .extensions
            .get(POSIX_RENAME)
            .is_some_and(|v| v == "1")
        {
            Some(raw)
        } else {
            let _ = raw.close_session();
            None
        }
    })
    .await
    .ok()
    .flatten();
    tracing::debug!(posix_rename = raw.is_some(), "sftp extensions");
    raw
}

async fn verify_host(
    cfg: &SftpConfig,
    key: &PublicKey,
    prompter: Option<&Arc<dyn Prompter>>,
    pinned: Option<&PublicKey>,
) -> VfsResult<()> {
    let host = cfg.url.host.as_str();
    let port = cfg.url.port;
    if let Some(pinned) = pinned {
        return if pinned == key {
            Ok(())
        } else {
            Err(VfsError::Auth(format!(
                "the host key of {host} is different from the key that you accepted"
            )))
        };
    }
    match russh::keys::check_known_hosts_path(host, port, key, &cfg.known_hosts) {
        Ok(true) => Ok(()),
        Ok(false) => {
            let Some(prompter) = prompter else {
                return Err(VfsError::Auth(format!("the host {host} is not known")));
            };
            let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
            let accepted = prompter
                .confirm_host_key(host, port, key.algorithm().as_str(), &fingerprint)
                .await;
            if !accepted {
                return Err(VfsError::Auth("host key not accepted".into()));
            }
            let (path, host, key) = (cfg.known_hosts.clone(), host.to_string(), key.clone());
            let saved =
                tokio::task::spawn_blocking(move || learn_host(&host, port, &key, &path)).await;
            match saved {
                Ok(Ok(())) => Ok(()),
                Ok(Err(e)) => Err(VfsError::Auth(format!("cannot save the host key: {e}"))),
                Err(e) => Err(VfsError::Auth(format!("cannot save the host key: {e}"))),
            }
        }
        Err(russh::keys::Error::KeyChanged { line }) => Err(VfsError::Auth(format!(
            "the host key of {host} is different from the key in {} (line {line}). \
             Correct the file if you trust the server",
            cfg.known_hosts.display()
        ))),
        Err(e) => Err(VfsError::Auth(format!(
            "cannot read {}: {e}",
            cfg.known_hosts.display()
        ))),
    }
}

fn learn_host(host: &str, port: u16, key: &PublicKey, path: &Path) -> io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
    }
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)?;
    russh::keys::known_hosts::learn_known_hosts_path(host, port, key, path)
        .map_err(|e| io::Error::other(e.to_string()))
}

async fn rsa_hash(handle: &Handle<Client>) -> Option<HashAlg> {
    handle
        .best_supported_rsa_hash()
        .await
        .ok()
        .flatten()
        .flatten()
}

async fn authenticate(
    handle: &mut Handle<Client>,
    cfg: &SftpConfig,
    user: &str,
    creds: &mut Creds,
    prompter: Option<&Arc<dyn Prompter>>,
) -> VfsResult<()> {
    let limit = cfg.timeout;
    if cfg.use_agent && try_agent(handle, user, limit).await {
        return Ok(());
    }
    let mut files: Vec<&PathBuf> = Vec::new();
    for f in cfg.identity.iter().chain(cfg.default_keys.iter()) {
        if !files.contains(&f) && f.exists() {
            files.push(f);
        }
    }
    for file in files {
        let Some(key) = load_key(file, creds, prompter).await else {
            continue;
        };
        let wrapped = PrivateKeyWithHashAlg::new(Arc::new(key), rsa_hash(handle).await);
        match within(limit, "login", handle.authenticate_publickey(user, wrapped)).await {
            Ok(r) if r.success() => return Ok(()),
            Ok(_) => tracing::debug!(key = %file.display(), "key refused"),
            Err(e) => return Err(e),
        }
    }
    let host = &cfg.url.host;
    if let Some(pw) = creds.password.clone() {
        let r = within(limit, "login", handle.authenticate_password(user, pw)).await?;
        if r.success() {
            return Ok(());
        }
        creds.password = None;
    }
    if let Some(prompter) = prompter {
        for _ in 0..PASSWORD_TRIES {
            let prompt = format!("Password for {user}@{host}");
            let Some(pw) = prompter.ask_secret(SecretKind::Password, &prompt).await else {
                return Err(VfsError::Auth("login stopped".into()));
            };
            let r = within(
                limit,
                "login",
                handle.authenticate_password(user, pw.clone()),
            )
            .await?;
            if r.success() {
                creds.password = Some(pw);
                return Ok(());
            }
        }
    }
    Err(VfsError::Auth(format!(
        "the server {host} refused the login for {user}"
    )))
}

async fn try_agent(handle: &mut Handle<Client>, user: &str, limit: Duration) -> bool {
    let Ok(mut agent) = AgentClient::connect_env().await else {
        return false;
    };
    let Ok(identities) = agent.request_identities().await else {
        return false;
    };
    for identity in identities {
        let AgentIdentity::PublicKey { key, .. } = identity else {
            continue;
        };
        let hash = rsa_hash(handle).await;
        let attempt = tokio::time::timeout(
            limit,
            handle.authenticate_publickey_with(user, key, hash, &mut agent),
        )
        .await;
        if matches!(attempt, Ok(Ok(r)) if r.success()) {
            return true;
        }
    }
    false
}

async fn load_key(
    file: &Path,
    creds: &mut Creds,
    prompter: Option<&Arc<dyn Prompter>>,
) -> Option<PrivateKey> {
    let load = |pass: Option<String>| {
        let file = file.to_path_buf();
        async move {
            tokio::task::spawn_blocking(move || {
                russh::keys::load_secret_key(&file, pass.as_deref())
            })
            .await
        }
    };
    match load(None).await.ok()? {
        Ok(key) => return Some(key),
        Err(russh::keys::Error::KeyIsEncrypted) => {}
        Err(e) => {
            tracing::debug!(key = %file.display(), error = %e, "cannot read key");
            return None;
        }
    }
    if let Some(pass) = creds.passphrases.get(file).cloned()
        && let Ok(Ok(key)) = load(Some(pass)).await
    {
        return Some(key);
    }
    let prompter = prompter?;
    let prompt = format!("Passphrase for {}", file.display());
    for _ in 0..PASSPHRASE_TRIES {
        let pass = prompter
            .ask_secret(SecretKind::Passphrase(file.to_path_buf()), &prompt)
            .await?;
        if let Ok(Ok(key)) = load(Some(pass.clone())).await {
            creds.passphrases.insert(file.to_path_buf(), pass);
            return Some(key);
        }
    }
    None
}

struct WriterBox {
    inner: russh_sftp::client::fs::File,
    path: PathBuf,
}

impl AsyncWrite for WriterBox {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[async_trait]
impl VfsWriter for WriterBox {
    async fn finish(mut self: Box<Self>) -> VfsResult<()> {
        let path = self.path.clone();
        let io_err = |e: io::Error| VfsError::Remote {
            path: path.clone(),
            message: e.to_string(),
        };
        self.inner.flush().await.map_err(io_err)?;
        self.inner
            .sync_all()
            .await
            .map_err(|e| map_failure(&path, classify(e)))?;
        self.inner.shutdown().await.map_err(io_err)?;
        Ok(())
    }
}

#[async_trait]
impl Vfs for SftpVfs {
    fn id(&self) -> &str {
        &self.id
    }

    fn url(&self) -> Option<String> {
        Some(self.prefix.clone())
    }

    fn server(&self) -> Option<String> {
        Some(self.inner.cfg.url.server())
    }

    fn is_writable(&self) -> bool {
        true
    }

    fn read_dir(&self, path: &Path, batch_size: usize) -> Receiver<VfsResult<Vec<Entry>>> {
        let (tx, rx) = mpsc::channel(4);
        let inner = self.inner.clone();
        let dir = path.to_path_buf();
        let batch_size = batch_size.max(1);
        tokio::spawn(async move {
            let p = match text(&dir) {
                Ok(p) => p,
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    return;
                }
            };
            let listing = inner
                .run(&dir, |c| {
                    let p = p.clone();
                    async move { c.sftp.read_dir(p).await }
                })
                .await;
            let listing = match listing {
                Ok(l) => l,
                Err(e) => {
                    let _ = tx.send(Err(e)).await;
                    return;
                }
            };
            let mut pending: Vec<(String, FileAttributes)> = Vec::new();
            let mut listing = listing.map(|e| (e.file_name(), e.metadata())).peekable();
            while let Some(item) = listing.next() {
                pending.push(item);
                if pending.len() >= batch_size || listing.peek().is_none() {
                    let batch = std::mem::take(&mut pending);
                    let entries = resolve_batch(&inner, &dir, batch).await;
                    if tx.send(Ok(entries)).await.is_err() {
                        return;
                    }
                }
            }
        });
        rx
    }

    async fn metadata(&self, path: &Path) -> VfsResult<Entry> {
        let attrs = self.inner.lstat(path).await?;
        let name = path
            .file_name()
            .map_or_else(|| "/".to_string(), |n| n.to_string_lossy().into_owned());
        Ok(self.inner.make_entry(name, path, &attrs).await)
    }

    async fn open_read(&self, path: &Path) -> VfsResult<Box<dyn AsyncRead + Send + Unpin>> {
        let p = text(path)?;
        let file = self
            .inner
            .run(path, |c| {
                let p = p.clone();
                async move { c.sftp.open(p).await }
            })
            .await?;
        Ok(Box::new(file))
    }

    async fn create_dir(&self, path: &Path) -> VfsResult<()> {
        let p = text(path)?;
        self.inner
            .run(path, |c| {
                let p = p.clone();
                async move { c.sftp.create_dir(p).await }
            })
            .await
    }

    async fn remove_file(&self, path: &Path) -> VfsResult<()> {
        let p = text(path)?;
        self.inner
            .run(path, |c| {
                let p = p.clone();
                async move { c.sftp.remove_file(p).await }
            })
            .await
    }

    async fn remove_dir(&self, path: &Path) -> VfsResult<()> {
        let p = text(path)?;
        self.inner
            .run(path, |c| {
                let p = p.clone();
                async move { c.sftp.remove_dir(p).await }
            })
            .await
    }

    async fn rename(&self, from: &Path, to: &Path, overwrite: bool) -> VfsResult<()> {
        let (f, t) = (text(from)?, text(to)?);
        if !overwrite {
            return match self.inner.lstat(to).await {
                Ok(_) => Err(VfsError::Exists(to.to_path_buf())),
                Err(VfsError::NotFound(_)) => self.plain_rename(from, &f, &t).await,
                Err(e) => Err(e),
            };
        }
        if self.inner.current().posix.is_some() {
            let mut payload = Vec::new();
            ssh_string(&mut payload, &f);
            ssh_string(&mut payload, &t);
            let done = self
                .inner
                .run(from, |c| {
                    let payload = payload.clone();
                    async move {
                        let Some(raw) = &c.posix else {
                            return Ok(None);
                        };
                        match raw.extended(POSIX_RENAME, payload).await? {
                            Packet::Status(s) if s.status_code == StatusCode::Ok => Ok(Some(())),
                            Packet::Status(s) => Err(SftpError::Status(s)),
                            _ => Err(SftpError::UnexpectedPacket),
                        }
                    }
                })
                .await?;
            if done.is_some() {
                return Ok(());
            }
        }
        self.safe_overwrite(from, to, &f, &t).await
    }

    async fn create_new(&self, path: &Path) -> VfsResult<Box<dyn VfsWriter>> {
        let p = text(path)?;
        let opened = self
            .inner
            .run(path, |c| {
                let p = p.clone();
                async move {
                    let mut attrs = FileAttributes::empty();
                    attrs.permissions = Some(0o600);
                    c.sftp
                        .open_with_flags_and_attributes(
                            p,
                            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                            attrs,
                        )
                        .await
                }
            })
            .await;
        match opened {
            Ok(file) => Ok(Box::new(WriterBox {
                inner: file,
                path: path.to_path_buf(),
            })),
            Err(VfsError::Remote { .. }) if self.inner.lstat(path).await.is_ok() => {
                Err(VfsError::Exists(path.to_path_buf()))
            }
            Err(e) => Err(e),
        }
    }

    async fn set_metadata(
        &self,
        path: &Path,
        mtime: Option<SystemTime>,
        mode: Option<u32>,
    ) -> VfsResult<()> {
        if mtime.is_none() && mode.is_none() {
            return Ok(());
        }
        let p = text(path)?;
        let secs = mtime.map(|t| {
            let s = t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
            u32::try_from(s).unwrap_or(u32::MAX)
        });
        self.inner
            .run(path, |c| {
                let p = p.clone();
                async move {
                    let mut attrs = FileAttributes::empty();
                    attrs.mtime = secs;
                    attrs.atime = secs;
                    attrs.permissions = mode.map(|m| m & 0o7777);
                    c.sftp.set_metadata(p, attrs).await
                }
            })
            .await
    }

    async fn symlink(&self, target: &Path, link: &Path) -> VfsResult<()> {
        let (t, l) = (text(target)?, text(link)?);
        self.inner
            .run(link, |c| {
                let (t, l) = (t.clone(), l.clone());
                // OpenSSH reads the target first and the link second.
                async move { c.sftp.symlink(t, l).await }
            })
            .await
    }
}

impl SftpVfs {
    async fn plain_rename(&self, from: &Path, f: &str, t: &str) -> VfsResult<()> {
        self.inner
            .run(from, |c| {
                let (f, t) = (f.to_string(), t.to_string());
                async move { c.sftp.rename(f, t).await }
            })
            .await
    }

    /// Replace the target and keep the old data until the new name is
    /// in place. For a short time the target name does not exist.
    async fn safe_overwrite(&self, from: &Path, to: &Path, f: &str, t: &str) -> VfsResult<()> {
        match self.inner.lstat(to).await {
            Err(VfsError::NotFound(_)) => return self.plain_rename(from, f, t).await,
            Err(e) => return Err(e),
            Ok(_) => {}
        }
        let old = to.with_file_name(format!(".tuifile-{}.old", random_hex()));
        let o = text(&old)?;
        self.plain_rename(to, t, &o).await?;
        if let Err(e) = self.plain_rename(from, f, t).await {
            if let Err(back) = self.plain_rename(&old, &o, t).await {
                tracing::warn!(old = %old.display(), error = %back, "cannot restore the old file");
                // Tell the user where the old data is.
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
}

async fn resolve_batch(
    inner: &Arc<Inner>,
    dir: &Path,
    batch: Vec<(String, FileAttributes)>,
) -> Vec<Entry> {
    let mut slots: Vec<Option<Entry>> = Vec::with_capacity(batch.len());
    let mut jobs = tokio::task::JoinSet::new();
    let mut waiting = 0usize;
    for (i, (name, attrs)) in batch.into_iter().enumerate() {
        let entry = base_entry(name.clone(), &attrs);
        if entry.kind() != EntryKind::Symlink {
            slots.push(Some(entry));
            continue;
        }
        slots.push(None);
        let inner = inner.clone();
        let full = dir.join(&name);
        jobs.spawn(async move { (i, inner.make_entry(name, &full, &attrs).await) });
        waiting += 1;
        if waiting >= LINK_JOBS {
            collect_one(&mut jobs, &mut slots).await;
            waiting -= 1;
        }
    }
    while collect_one(&mut jobs, &mut slots).await {}
    slots.into_iter().flatten().collect()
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::remote::test_server::{SftpOptions, SftpServer};
    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::keys::ssh_key::{Cipher, Kdf, LineEnding};
    use std::os::unix::fs::symlink;
    use tokio::io::AsyncReadExt;

    struct Fake {
        accept: bool,
        passwords: StdMutex<Vec<String>>,
        passphrase: Option<String>,
        host_calls: StdMutex<u32>,
        secret_calls: StdMutex<Vec<SecretKind>>,
    }

    impl Fake {
        fn new(accept: bool, passwords: &[&str]) -> Arc<Fake> {
            Arc::new(Fake {
                accept,
                passwords: StdMutex::new(passwords.iter().rev().map(|s| s.to_string()).collect()),
                passphrase: None,
                host_calls: StdMutex::new(0),
                secret_calls: StdMutex::new(Vec::new()),
            })
        }
        fn host_calls(&self) -> u32 {
            *self.host_calls.lock().unwrap()
        }
    }

    #[async_trait]
    impl Prompter for Fake {
        async fn confirm_host_key(&self, _: &str, _: u16, kt: &str, fp: &str) -> bool {
            assert_eq!(kt, "ssh-ed25519");
            assert!(fp.starts_with("SHA256:"));
            *self.host_calls.lock().unwrap() += 1;
            self.accept
        }
        async fn ask_secret(&self, kind: SecretKind, _: &str) -> Option<String> {
            self.secret_calls.lock().unwrap().push(kind.clone());
            match kind {
                SecretKind::Password => self.passwords.lock().unwrap().pop(),
                SecretKind::Passphrase(_) => self.passphrase.clone(),
            }
        }
    }

    fn new_key() -> PrivateKey {
        let mut seed = [0u8; 32];
        rustix::rand::getrandom(&mut seed[..], rustix::rand::GetRandomFlags::empty()).unwrap();
        PrivateKey::from(Ed25519Keypair::from_seed(&seed))
    }

    struct Env {
        root: tempfile::TempDir,
        _work: tempfile::TempDir,
        known: PathBuf,
        server: SftpServer,
        cfg: SftpConfig,
    }

    async fn env_with(f: impl FnOnce(&mut SftpOptions)) -> Env {
        let root = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let mut opts = SftpOptions::new(root.path());
        f(&mut opts);
        let server = SftpServer::start(opts).await.unwrap();
        let url =
            RemoteUrl::parse(&format!("sftp://test@127.0.0.1:{}", server.addr.port())).unwrap();
        let known = work.path().join("ssh").join("known_hosts");
        let mut cfg = SftpConfig::new(url, None);
        cfg.known_hosts = known.clone();
        cfg.default_keys = Vec::new();
        cfg.use_agent = false;
        cfg.timeout = Duration::from_secs(5);
        Env {
            root,
            _work: work,
            known,
            server,
            cfg,
        }
    }

    async fn env() -> Env {
        env_with(|_| {}).await
    }

    async fn connect(e: &Env) -> SftpVfs {
        let p = Fake::new(true, &["test"]);
        SftpVfs::connect(e.cfg.clone(), p).await.unwrap()
    }

    fn rd(root: &Path, name: &str) -> String {
        std::fs::read_to_string(root.join(name)).unwrap()
    }

    #[tokio::test]
    async fn unknown_host_accept_saves_key() {
        let e = env().await;
        let p = Fake::new(true, &["test"]);
        let vfs = SftpVfs::connect(e.cfg.clone(), p.clone()).await.unwrap();
        assert_eq!(p.host_calls(), 1);
        let text = std::fs::read_to_string(&e.known).unwrap();
        assert!(
            text.trim_start()
                .starts_with(&format!("[127.0.0.1]:{} ssh-ed25519", e.server.addr.port()))
        );
        vfs.close().await;
        let p2 = Fake::new(true, &["test"]);
        SftpVfs::connect(e.cfg.clone(), p2.clone()).await.unwrap();
        assert_eq!(p2.host_calls(), 0);
    }

    #[tokio::test]
    async fn rejected_host_key() {
        let e = env().await;
        let p = Fake::new(false, &["test"]);
        let err = SftpVfs::connect(e.cfg.clone(), p.clone())
            .await
            .unwrap_err();
        assert!(matches!(err, VfsError::Auth(_)), "{err}");
        assert!(p.secret_calls.lock().unwrap().is_empty());
        assert!(!e.known.exists());
    }

    #[tokio::test]
    async fn changed_host_key() {
        let e = env().await;
        std::fs::create_dir_all(e.known.parent().unwrap()).unwrap();
        let other = new_key().public_key().to_openssh().unwrap();
        std::fs::write(
            &e.known,
            format!("[127.0.0.1]:{} {other}\n", e.server.addr.port()),
        )
        .unwrap();
        let p = Fake::new(true, &["test"]);
        let err = SftpVfs::connect(e.cfg.clone(), p.clone())
            .await
            .unwrap_err();
        assert!(
            matches!(&err, VfsError::Auth(m) if m.contains("different")),
            "{err}"
        );
        assert_eq!(p.host_calls(), 0);
        assert!(p.secret_calls.lock().unwrap().is_empty());
    }

    fn cfg_for(host: &str, port: u16, known: &Path) -> SftpConfig {
        let url = RemoteUrl::parse(&format!("sftp://u@{host}:{port}")).unwrap();
        let mut cfg = SftpConfig::new(url, None);
        cfg.known_hosts = known.to_path_buf();
        cfg
    }

    const HASHED: &str = "|1|O33ESRMWPVkMYIwJ1Uw+n877jTo=|nuuC5vEqXlEZ/8BXQR7m619W6Ak= ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAILIG2T/B0l0gaqj3puu510tu9N1OkQ4znY3LYuEm5zCF\n";
    const ECDSA: &str = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBJ02X22sPTcn9vmGlZZP/g9B/9C0HNPVcZ5rhKZzoh79+3QvhocuOE6BeXLQ4c2teLs+hNKEcwyQKCN9EEx4lJk=";

    #[tokio::test]
    async fn hashed_entry_matches_and_changed_key_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let known = dir.path().join("known_hosts");
        std::fs::write(&known, HASHED).unwrap();
        let cfg = cfg_for("example.com", 22, &known);
        let good = PublicKey::from_openssh(
            HASHED
                .split(' ')
                .skip(1)
                .collect::<Vec<_>>()
                .join(" ")
                .trim(),
        )
        .unwrap();
        let p: Arc<dyn Prompter> = Fake::new(true, &[]);
        verify_host(&cfg, &good, Some(&p), None).await.unwrap();
        let other = new_key().public_key().clone();
        let err = verify_host(&cfg, &other, Some(&p), None).await.unwrap_err();
        assert!(
            matches!(&err, VfsError::Auth(m) if m.contains("different")),
            "{err}"
        );
    }

    #[tokio::test]
    async fn other_port_is_another_host() {
        let dir = tempfile::tempdir().unwrap();
        let known = dir.path().join("known_hosts");
        let other = new_key().public_key().to_openssh().unwrap();
        std::fs::write(&known, format!("[127.0.0.1]:2222 {other}\n")).unwrap();
        let cfg = cfg_for("127.0.0.1", 2223, &known);
        let key = new_key().public_key().clone();
        let fake = Fake::new(false, &[]);
        let p: Arc<dyn Prompter> = fake.clone();
        assert!(verify_host(&cfg, &key, Some(&p), None).await.is_err());
        assert_eq!(fake.host_calls(), 1);
    }

    #[tokio::test]
    async fn other_key_type_is_unknown_not_changed() {
        let dir = tempfile::tempdir().unwrap();
        let known = dir.path().join("known_hosts");
        std::fs::write(&known, format!("[127.0.0.1]:2222 {ECDSA}\n")).unwrap();
        let cfg = cfg_for("127.0.0.1", 2222, &known);
        let key = new_key().public_key().clone();
        let fake = Fake::new(true, &[]);
        let p: Arc<dyn Prompter> = fake.clone();
        verify_host(&cfg, &key, Some(&p), None).await.unwrap();
        assert_eq!(fake.host_calls(), 1);
    }

    #[tokio::test]
    async fn no_prompter_refuses_unknown_host() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = cfg_for("127.0.0.1", 2222, &dir.path().join("known_hosts"));
        let key = new_key().public_key().clone();
        assert!(verify_host(&cfg, &key, None, None).await.is_err());
        assert!(!dir.path().join("known_hosts").exists());
    }

    #[tokio::test]
    async fn password_wrong_then_right() {
        let e = env().await;
        let p = Fake::new(true, &["bad", "test"]);
        let vfs = SftpVfs::connect(e.cfg.clone(), p.clone()).await.unwrap();
        assert_eq!(p.secret_calls.lock().unwrap().len(), 2);
        assert_eq!(
            vfs.id(),
            format!("sftp:sftp://test@127.0.0.1:{}", e.server.addr.port())
        );
        let p = Fake::new(true, &["bad", "bad", "bad", "test"]);
        let err = SftpVfs::connect(e.cfg.clone(), p).await.unwrap_err();
        assert!(matches!(err, VfsError::Auth(_)));
    }

    #[tokio::test]
    async fn key_auth_and_passphrase() {
        let key = new_key();
        let e = env_with(|o| o.authorized_key = Some(key.public_key().clone())).await;
        let dir = tempfile::tempdir().unwrap();
        let plain = dir.path().join("id_plain");
        std::fs::write(&plain, key.to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
        let mut cfg = e.cfg.clone();
        cfg.identity = Some(plain);
        let p = Fake::new(true, &[]);
        SftpVfs::connect(cfg, p.clone()).await.unwrap();
        assert!(p.secret_calls.lock().unwrap().is_empty());

        let enc = key
            .encrypt_with(
                Cipher::Aes256Ctr,
                Kdf::Bcrypt {
                    salt: vec![7; 16],
                    rounds: 2,
                },
                1,
                "secret",
            )
            .unwrap();
        let file = dir.path().join("id_enc");
        std::fs::write(&file, enc.to_openssh(LineEnding::LF).unwrap().as_bytes()).unwrap();
        let mut cfg = e.cfg.clone();
        cfg.identity = Some(file.clone());
        let p = Arc::new(Fake {
            accept: true,
            passwords: StdMutex::new(Vec::new()),
            passphrase: Some("secret".into()),
            host_calls: StdMutex::new(0),
            secret_calls: StdMutex::new(Vec::new()),
        });
        SftpVfs::connect(cfg.clone(), p.clone()).await.unwrap();
        assert_eq!(
            p.secret_calls.lock().unwrap().first(),
            Some(&SecretKind::Passphrase(file.clone()))
        );
        // No passphrase: skip the key, then fail without a password.
        let p = Fake::new(true, &[]);
        let err = SftpVfs::connect(cfg, p).await.unwrap_err();
        assert!(matches!(err, VfsError::Auth(_)));
    }

    #[tokio::test]
    async fn read_side() {
        let e = env().await;
        let r = e.root.path();
        std::fs::write(r.join("a.txt"), "hello").unwrap();
        std::fs::create_dir(r.join("sub")).unwrap();
        symlink("sub", r.join("ldir")).unwrap();
        symlink("nothing", r.join("broken")).unwrap();
        symlink("a.txt", r.join("lfile")).unwrap();
        let vfs = connect(&e).await;
        assert_eq!(vfs.home(), Path::new("/"));
        assert_eq!(vfs.start_path(), PathBuf::from("/"));

        let mut rx = vfs.read_dir(Path::new("/"), 2);
        let mut all = Vec::new();
        let mut batches = 0;
        while let Some(b) = rx.recv().await {
            all.extend(b.unwrap());
            batches += 1;
        }
        assert_eq!(batches, 3);
        all.sort_by(|a, b| a.name().cmp(b.name()));
        let names: Vec<_> = all
            .iter()
            .map(|x| x.name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["a.txt", "broken", "ldir", "lfile", "sub"]);
        assert_eq!(all[0].kind(), EntryKind::File);
        assert_eq!(all[0].size(), 5);
        assert!(all[1].is_broken_link());
        assert_eq!(all[1].link_target(), Some(std::ffi::OsStr::new("nothing")));
        assert!(all[2].is_dir_like() && !all[2].is_broken_link());
        assert!(!all[3].is_dir_like());
        assert_eq!(all[4].kind(), EntryKind::Dir);

        let m = vfs.metadata(Path::new("/ldir")).await.unwrap();
        assert_eq!(m.kind(), EntryKind::Symlink);
        assert!(m.is_dir_like());
        let m = vfs.metadata(Path::new("/broken")).await.unwrap();
        assert!(m.is_broken_link());
        let m = vfs.metadata(Path::new("/a.txt")).await.unwrap();
        assert_eq!(m.size(), 5);
        assert!(matches!(
            vfs.metadata(Path::new("/nope")).await,
            Err(VfsError::NotFound(_))
        ));

        let mut buf = String::new();
        vfs.open_read(Path::new("/a.txt"))
            .await
            .unwrap()
            .read_to_string(&mut buf)
            .await
            .unwrap();
        assert_eq!(buf, "hello");

        let mut rx = vfs.read_dir(Path::new("/missing"), 10);
        assert!(matches!(rx.recv().await, Some(Err(VfsError::NotFound(_)))));
    }

    #[tokio::test]
    async fn write_side() {
        let e = env().await;
        let vfs = connect(&e).await;
        let mut w = vfs.create_new(Path::new("/new.bin")).await.unwrap();
        w.write_all(b"data").await.unwrap();
        w.finish().await.unwrap();
        assert_eq!(rd(e.root.path(), "new.bin"), "data");
        assert!(matches!(
            vfs.create_new(Path::new("/new.bin")).await,
            Err(VfsError::Exists(_))
        ));
        assert_eq!(rd(e.root.path(), "new.bin"), "data");

        vfs.create_dir(Path::new("/d")).await.unwrap();
        assert!(e.root.path().join("d").is_dir());
        vfs.remove_dir(Path::new("/d")).await.unwrap();
        assert!(!e.root.path().join("d").exists());

        let t = UNIX_EPOCH + Duration::from_secs(1_500_000_000);
        vfs.set_metadata(Path::new("/new.bin"), Some(t), Some(0o640))
            .await
            .unwrap();
        let m = vfs.metadata(Path::new("/new.bin")).await.unwrap();
        assert_eq!(m.mtime(), t);
        assert_eq!(m.mode() & 0o7777, 0o640);

        vfs.symlink(Path::new("new.bin"), Path::new("/lnk"))
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_link(e.root.path().join("lnk")).unwrap(),
            PathBuf::from("new.bin")
        );
    }

    #[tokio::test]
    async fn remove_link_keeps_dir_content() {
        let e = env().await;
        let r = e.root.path();
        std::fs::create_dir(r.join("sub")).unwrap();
        std::fs::write(r.join("sub/f"), "x").unwrap();
        symlink("sub", r.join("ldir")).unwrap();
        let vfs = connect(&e).await;
        vfs.remove_file(Path::new("/ldir")).await.unwrap();
        assert!(std::fs::symlink_metadata(r.join("ldir")).is_err());
        assert_eq!(rd(r, "sub/f"), "x");
    }

    async fn rename_case(posix: bool) {
        let e = env_with(|o| o.posix_rename = posix).await;
        let r = e.root.path();
        std::fs::write(r.join("from"), "new").unwrap();
        std::fs::write(r.join("to"), "old").unwrap();
        let vfs = connect(&e).await;
        let err = vfs
            .rename(Path::new("/from"), Path::new("/to"), false)
            .await
            .unwrap_err();
        assert!(matches!(err, VfsError::Exists(_)));
        assert_eq!(rd(r, "from"), "new");
        assert_eq!(rd(r, "to"), "old");
        vfs.rename(Path::new("/from"), Path::new("/to"), true)
            .await
            .unwrap();
        assert_eq!(rd(r, "to"), "new");
        assert!(!r.join("from").exists());
        let left: Vec<_> = std::fs::read_dir(r)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(left, [std::ffi::OsString::from("to")]);
        vfs.rename(Path::new("/to"), Path::new("/free"), false)
            .await
            .unwrap();
        assert_eq!(rd(r, "free"), "new");
        assert_eq!(vfs.inner.current().posix.is_some(), posix);
    }

    #[tokio::test]
    async fn rename_with_posix() {
        rename_case(true).await;
    }

    #[tokio::test]
    async fn rename_fallback() {
        rename_case(false).await;
    }

    #[tokio::test]
    async fn reconnect_once() {
        let e = env().await;
        std::fs::write(e.root.path().join("a"), "1").unwrap();
        let vfs = connect(&e).await;
        let gen_before = vfs.inner.current().generation;
        vfs.inner
            .current()
            .handle
            .disconnect(Disconnect::ByApplication, "", "en")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let (a, b) = tokio::join!(vfs.metadata(Path::new("/a")), vfs.metadata(Path::new("/a")));
        a.unwrap();
        b.unwrap();
        assert_eq!(vfs.inner.current().generation, gen_before + 1);
    }

    #[tokio::test]
    async fn stopped_server_gives_connection_error() {
        let e = env().await;
        let vfs = connect(&e).await;
        vfs.inner
            .current()
            .handle
            .disconnect(Disconnect::ByApplication, "", "en")
            .await
            .unwrap();
        let Env { server, .. } = e;
        server.stop();
        tokio::time::sleep(Duration::from_millis(100)).await;
        let start = std::time::Instant::now();
        let err = vfs.metadata(Path::new("/")).await.unwrap_err();
        assert!(matches!(err, VfsError::Connection(_)), "{err}");
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
