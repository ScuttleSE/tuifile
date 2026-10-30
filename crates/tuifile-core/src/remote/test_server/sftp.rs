//! An in-process SFTP server for tests and demos.
//!
//! The server gives access to one directory of the local file system.
//! The client sees this directory as the virtual root `/`.
//! The server uses SFTP version 3 and the OpenSSH extensions
//! `posix-rename@openssh.com` and `fsync@openssh.com`.
//!
//! The server maps paths lexically. It refuses each `..` that leaves the
//! root. It does not resolve symbolic links, so a link can point outside
//! the root. Do not use the server for security.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::net::SocketAddr;
#[cfg(test)]
use std::os::unix::fs::MetadataExt;
use std::os::unix::fs::{FileExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::{PrivateKey, PublicKey};
use russh::server::{Auth, Config, Handler as SshHandler, Msg, Server as _, Session};
use russh::{Channel, ChannelId};
use russh_sftp::protocol::{
    Attrs, Data, File as SftpFile, FileAttributes, Handle, Name, OpenFlags, Packet, Status,
    StatusCode, Version,
};
use russh_sftp::server::{Handler as SftpHandler, StatusReply};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

const POSIX_RENAME: &str = "posix-rename@openssh.com";
const FSYNC: &str = "fsync@openssh.com";
const DIR_BATCH: usize = 64;
const MAX_READ: u32 = 256 * 1024;

/// Options of an SFTP test server.
#[derive(Clone)]
pub struct SftpOptions {
    /// The directory that the server gives access to.
    pub root: PathBuf,
    /// The TCP port. Use 0 to select a free port. The server binds 127.0.0.1.
    pub port: u16,
    /// The user name that the server accepts.
    pub user: String,
    /// The password that the server accepts for `user`.
    pub password: String,
    /// A public key that the server accepts for `user`.
    pub authorized_key: Option<PublicKey>,
    /// Announce and support the extension `posix-rename@openssh.com`.
    pub posix_rename: bool,
    /// Announce and support the extension `fsync@openssh.com`.
    pub fsync: bool,
    /// The host key. The server makes a new ed25519 key when this is `None`.
    pub host_key: Option<PrivateKey>,
}

impl SftpOptions {
    /// Makes the default options for the directory `root`.
    ///
    /// The user and the password are both `test`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            port: 0,
            user: "test".to_string(),
            password: "test".to_string(),
            authorized_key: None,
            posix_rename: true,
            fsync: true,
            host_key: None,
        }
    }
}

/// A running SFTP server.
///
/// The server stops when the value is dropped.
pub struct SftpServer {
    /// The address that the server listens on.
    pub addr: SocketAddr,
    /// The public part of the host key.
    pub host_key: PublicKey,
    task: JoinHandle<()>,
}

impl SftpServer {
    /// Binds the port and starts the server in a background task.
    ///
    /// # Errors
    ///
    /// Returns an error when the port is not available or when the key
    /// cannot be made.
    pub async fn start(opts: SftpOptions) -> io::Result<SftpServer> {
        let key = match opts.host_key.clone() {
            Some(key) => key,
            None => generate_host_key()?,
        };
        let host_key = key.public_key().clone();
        let listener = TcpListener::bind(("127.0.0.1", opts.port)).await?;
        let addr = listener.local_addr()?;
        let config = Arc::new(Config {
            keys: vec![key],
            auth_rejection_time: Duration::from_millis(20),
            auth_rejection_time_initial: Some(Duration::ZERO),
            ..Default::default()
        });
        let mut server = Server {
            opts: Arc::new(opts),
        };
        let task = tokio::spawn(async move {
            let _ = server.run_on_socket(config, &listener).await;
        });
        Ok(SftpServer {
            addr,
            host_key,
            task,
        })
    }

    /// Stops the server.
    pub fn stop(self) {}

    /// The SHA256 fingerprint of the host key, for example
    /// `SHA256:abc...`.
    pub fn fingerprint(&self) -> String {
        self.host_key
            .fingerprint(russh::keys::HashAlg::Sha256)
            .to_string()
    }
}

/// Read an ed25519 host key from `path`. When the file does not exist,
/// make a new key and save it. A fixed key keeps the `known_hosts`
/// entry of a demo server valid.
///
/// # Errors
///
/// Returns an error when the file cannot be read, written or parsed.
pub fn load_or_create_host_key(path: &std::path::Path) -> io::Result<PrivateKey> {
    match fs::read_to_string(path) {
        Ok(text) => PrivateKey::from_openssh(text).map_err(|e| io::Error::other(e.to_string())),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let key = generate_host_key()?;
            let text = key
                .to_openssh(russh::keys::ssh_key::LineEnding::LF)
                .map_err(|e| io::Error::other(e.to_string()))?;
            if let Some(dir) = path.parent() {
                fs::create_dir_all(dir)?;
            }
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)?;
            io::Write::write_all(&mut file, text.as_bytes())?;
            Ok(key)
        }
        Err(e) => Err(e),
    }
}

impl Drop for SftpServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn generate_host_key() -> io::Result<PrivateKey> {
    let mut seed = [0u8; 32];
    rustix::rand::getrandom(&mut seed[..], rustix::rand::GetRandomFlags::empty())?;
    Ok(PrivateKey::from(Ed25519Keypair::from_seed(&seed)))
}

#[derive(Clone)]
struct Server {
    opts: Arc<SftpOptions>,
}

impl russh::server::Server for Server {
    type Handler = SshSession;

    fn new_client(&mut self, _: Option<SocketAddr>) -> SshSession {
        SshSession {
            opts: self.opts.clone(),
            channels: HashMap::new(),
        }
    }
}

struct SshSession {
    opts: Arc<SftpOptions>,
    channels: HashMap<ChannelId, Channel<Msg>>,
}

impl SshHandler for SshSession {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        if user == self.opts.user && password == self.opts.password {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn auth_publickey_offered(
        &mut self,
        user: &str,
        offer: russh::server::PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        match &self.opts.authorized_key {
            Some(key) if user == self.opts.user && offer.public_key == key => Ok(Auth::Accept),
            _ => Ok(Auth::reject()),
        }
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: russh::server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        match &self.opts.authorized_key {
            Some(allowed) if user == self.opts.user && key.public_key == allowed => {
                Ok(Auth::Accept)
            }
            _ => Ok(Auth::reject()),
        }
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: russh::server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        channel_id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        let channel = self.channels.remove(&channel_id);
        match (name, channel) {
            ("sftp", Some(channel)) => {
                session.channel_success(channel_id)?;
                let handler = SftpSession::new(self.opts.clone());
                tokio::spawn(russh_sftp::server::run(channel.into_stream(), handler));
            }
            _ => session.channel_failure(channel_id)?,
        }
        Ok(())
    }
}

enum OpenHandle {
    File(File),
    Dir(Vec<SftpFile>),
}

struct SftpSession {
    opts: Arc<SftpOptions>,
    handles: HashMap<String, OpenHandle>,
    next_handle: u64,
    initialized: bool,
}

type Fail = StatusReply;
type Res<T> = Result<T, Fail>;

fn status_ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".to_string(),
        language_tag: "en-US".to_string(),
    }
}

fn io_fail(err: io::Error) -> Fail {
    let code = match err.kind() {
        io::ErrorKind::NotFound => StatusCode::NoSuchFile,
        io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    };
    code.with_message(err.to_string())
}

fn fail(code: StatusCode, message: &str) -> Fail {
    code.with_message(message)
}

/// Maps a virtual path to a path below `root`.
fn map_path(root: &Path, virtual_path: &str) -> Res<PathBuf> {
    let mut parts: Vec<&str> = Vec::new();
    for part in virtual_path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(fail(
                        StatusCode::PermissionDenied,
                        "path leaves the root directory",
                    ));
                }
            }
            other => parts.push(other),
        }
    }
    let mut path = root.to_path_buf();
    path.extend(parts);
    Ok(path)
}

fn attrs_of(meta: &fs::Metadata) -> FileAttributes {
    FileAttributes::from(meta)
}

fn read_exact_at(file: &File, offset: u64, len: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; len];
    let mut done = 0;
    while done < len {
        let n = file.read_at(&mut buf[done..], offset + done as u64)?;
        if n == 0 {
            break;
        }
        done += n;
    }
    buf.truncate(done);
    Ok(buf)
}

fn apply_attrs(file: &File, attrs: &FileAttributes) -> io::Result<()> {
    if let Some(size) = attrs.size {
        file.set_len(size)?;
    }
    if let Some(mode) = attrs.permissions {
        file.set_permissions(fs::Permissions::from_mode(mode & 0o7777))?;
    }
    if attrs.atime.is_some() || attrs.mtime.is_some() {
        let mut times = fs::FileTimes::new();
        if let Some(atime) = attrs.atime {
            times = times.set_accessed(UNIX_EPOCH + Duration::from_secs(u64::from(atime)));
        }
        if let Some(mtime) = attrs.mtime {
            times = times.set_modified(UNIX_EPOCH + Duration::from_secs(u64::from(mtime)));
        }
        file.set_times(times)?;
    }
    Ok(())
}

/// Reads one SSH string (length and bytes) from the start of `data`.
fn take_string(data: &[u8]) -> Option<(String, &[u8])> {
    let len_bytes: [u8; 4] = data.get(..4)?.try_into().ok()?;
    let len = u32::from_be_bytes(len_bytes) as usize;
    let end = 4usize.checked_add(len)?;
    let text = String::from_utf8(data.get(4..end)?.to_vec()).ok()?;
    Some((text, data.get(end..)?))
}

impl SftpSession {
    fn new(opts: Arc<SftpOptions>) -> Self {
        Self {
            opts,
            handles: HashMap::new(),
            next_handle: 0,
            initialized: false,
        }
    }

    fn path(&self, virtual_path: &str) -> Res<PathBuf> {
        map_path(&self.opts.root, virtual_path)
    }

    fn add_handle(&mut self, handle: OpenHandle) -> String {
        self.next_handle += 1;
        let name = format!("h{}", self.next_handle);
        self.handles.insert(name.clone(), handle);
        name
    }

    fn file(&self, handle: &str) -> Res<&File> {
        match self.handles.get(handle) {
            Some(OpenHandle::File(file)) => Ok(file),
            _ => Err(fail(StatusCode::Failure, "invalid file handle")),
        }
    }

    fn rename_checked(&self, old: &str, new: &str, overwrite: bool) -> Res<()> {
        let old = self.path(old)?;
        let new = self.path(new)?;
        if !overwrite && fs::symlink_metadata(&new).is_ok() {
            return Err(fail(StatusCode::Failure, "file exists"));
        }
        fs::rename(old, new).map_err(io_fail)
    }
}

impl SftpHandler for SftpSession {
    type Error = Fail;

    fn unimplemented(&self) -> Fail {
        StatusCode::OpUnsupported.into()
    }

    async fn init(&mut self, _version: u32, _extensions: HashMap<String, String>) -> Res<Version> {
        if self.initialized {
            return Err(fail(StatusCode::ConnectionLost, "duplicate init"));
        }
        self.initialized = true;
        let mut version = Version::new();
        version.version = 3;
        if self.opts.posix_rename {
            version
                .extensions
                .insert(POSIX_RENAME.to_string(), "1".to_string());
        }
        if self.opts.fsync {
            version
                .extensions
                .insert(FSYNC.to_string(), "1".to_string());
        }
        Ok(version)
    }

    async fn realpath(&mut self, id: u32, path: String) -> Res<Name> {
        let mut parts: Vec<&str> = Vec::new();
        for part in path.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return Err(fail(
                            StatusCode::PermissionDenied,
                            "path leaves the root directory",
                        ));
                    }
                }
                other => parts.push(other),
            }
        }
        let name = format!("/{}", parts.join("/"));
        Ok(Name {
            id,
            files: vec![SftpFile::new(name, FileAttributes::empty())],
        })
    }

    async fn opendir(&mut self, id: u32, path: String) -> Res<Handle> {
        let dir = self.path(&path)?;
        let mut files = Vec::new();
        for entry in fs::read_dir(dir).map_err(io_fail)? {
            let entry = entry.map_err(io_fail)?;
            let meta = fs::symlink_metadata(entry.path()).map_err(io_fail)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            files.push(SftpFile::new(name, attrs_of(&meta)));
        }
        files.reverse();
        let handle = self.add_handle(OpenHandle::Dir(files));
        Ok(Handle { id, handle })
    }

    async fn readdir(&mut self, id: u32, handle: String) -> Res<Name> {
        match self.handles.get_mut(&handle) {
            Some(OpenHandle::Dir(files)) => {
                if files.is_empty() {
                    return Err(StatusCode::Eof.into());
                }
                let keep = files.len().saturating_sub(DIR_BATCH);
                let mut batch = files.split_off(keep);
                batch.reverse();
                Ok(Name { id, files: batch })
            }
            _ => Err(fail(StatusCode::Failure, "invalid directory handle")),
        }
    }

    async fn open(
        &mut self,
        id: u32,
        filename: String,
        pflags: OpenFlags,
        attrs: FileAttributes,
    ) -> Res<Handle> {
        let path = self.path(&filename)?;
        let mut options = OpenOptions::from(pflags);
        if pflags.contains(OpenFlags::CREATE) && !pflags.contains(OpenFlags::WRITE) {
            options.write(true);
        }
        options.mode(attrs.permissions.map_or(0o666, |mode| mode & 0o7777));
        let file = options.open(path).map_err(|err| {
            if err.kind() == io::ErrorKind::AlreadyExists {
                fail(StatusCode::Failure, "file exists")
            } else {
                io_fail(err)
            }
        })?;
        let handle = self.add_handle(OpenHandle::File(file));
        Ok(Handle { id, handle })
    }

    async fn close(&mut self, id: u32, handle: String) -> Res<Status> {
        match self.handles.remove(&handle) {
            Some(_) => Ok(status_ok(id)),
            None => Err(fail(StatusCode::Failure, "invalid handle")),
        }
    }

    async fn read(&mut self, id: u32, handle: String, offset: u64, len: u32) -> Res<Data> {
        let file = self.file(&handle)?;
        let data = read_exact_at(file, offset, len.min(MAX_READ) as usize).map_err(io_fail)?;
        if data.is_empty() && len > 0 {
            return Err(StatusCode::Eof.into());
        }
        Ok(Data { id, data })
    }

    async fn write(&mut self, id: u32, handle: String, offset: u64, data: Vec<u8>) -> Res<Status> {
        let file = self.file(&handle)?;
        file.write_all_at(&data, offset).map_err(io_fail)?;
        Ok(status_ok(id))
    }

    async fn stat(&mut self, id: u32, path: String) -> Res<Attrs> {
        let meta = fs::metadata(self.path(&path)?).map_err(io_fail)?;
        Ok(Attrs {
            id,
            attrs: attrs_of(&meta),
        })
    }

    async fn lstat(&mut self, id: u32, path: String) -> Res<Attrs> {
        let meta = fs::symlink_metadata(self.path(&path)?).map_err(io_fail)?;
        Ok(Attrs {
            id,
            attrs: attrs_of(&meta),
        })
    }

    async fn fstat(&mut self, id: u32, handle: String) -> Res<Attrs> {
        let meta = self.file(&handle)?.metadata().map_err(io_fail)?;
        Ok(Attrs {
            id,
            attrs: attrs_of(&meta),
        })
    }

    async fn setstat(&mut self, id: u32, path: String, attrs: FileAttributes) -> Res<Status> {
        let file = File::open(self.path(&path)?).map_err(io_fail)?;
        apply_attrs(&file, &attrs).map_err(io_fail)?;
        Ok(status_ok(id))
    }

    async fn fsetstat(&mut self, id: u32, handle: String, attrs: FileAttributes) -> Res<Status> {
        apply_attrs(self.file(&handle)?, &attrs).map_err(io_fail)?;
        Ok(status_ok(id))
    }

    async fn remove(&mut self, id: u32, filename: String) -> Res<Status> {
        fs::remove_file(self.path(&filename)?).map_err(io_fail)?;
        Ok(status_ok(id))
    }

    async fn mkdir(&mut self, id: u32, path: String, attrs: FileAttributes) -> Res<Status> {
        let path = self.path(&path)?;
        let mut builder = fs::DirBuilder::new();
        std::os::unix::fs::DirBuilderExt::mode(
            &mut builder,
            attrs.permissions.map_or(0o777, |mode| mode & 0o7777),
        );
        builder.create(path).map_err(io_fail)?;
        Ok(status_ok(id))
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Res<Status> {
        fs::remove_dir(self.path(&path)?).map_err(io_fail)?;
        Ok(status_ok(id))
    }

    async fn rename(&mut self, id: u32, oldpath: String, newpath: String) -> Res<Status> {
        self.rename_checked(&oldpath, &newpath, false)?;
        Ok(status_ok(id))
    }

    async fn readlink(&mut self, id: u32, path: String) -> Res<Name> {
        let target = fs::read_link(self.path(&path)?).map_err(io_fail)?;
        let target = target.to_string_lossy().into_owned();
        Ok(Name {
            id,
            files: vec![SftpFile::new(target, FileAttributes::empty())],
        })
    }

    /// The first field is the link target and the second is the link path.
    /// This is the order that OpenSSH uses, not the order of the draft.
    async fn symlink(&mut self, id: u32, target: String, linkpath: String) -> Res<Status> {
        let link = self.path(&linkpath)?;
        std::os::unix::fs::symlink(target, link).map_err(io_fail)?;
        Ok(status_ok(id))
    }

    async fn extended(&mut self, id: u32, request: String, data: Vec<u8>) -> Res<Packet> {
        let bad = || fail(StatusCode::BadMessage, "bad extended request");
        match request.as_str() {
            POSIX_RENAME if self.opts.posix_rename => {
                let (old, rest) = take_string(&data).ok_or_else(bad)?;
                let (new, _) = take_string(rest).ok_or_else(bad)?;
                self.rename_checked(&old, &new, true)?;
                Ok(Packet::Status(status_ok(id)))
            }
            FSYNC if self.opts.fsync => {
                let (handle, _) = take_string(&data).ok_or_else(bad)?;
                self.file(&handle)?.sync_all().map_err(io_fail)?;
                Ok(Packet::Status(status_ok(id)))
            }
            _ => Err(StatusCode::OpUnsupported.into()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use russh::client;
    use russh::keys::{Algorithm, PrivateKeyWithHashAlg};
    use russh_sftp::client::{RawSftpSession, SftpSession};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct Client {
        expected: PublicKey,
    }

    impl client::Handler for Client {
        type Error = russh::Error;

        async fn check_server_key(
            &mut self,
            key: &russh::keys::PublicKeyOrCertificate,
        ) -> Result<bool, Self::Error> {
            Ok(
                matches!(key, russh::keys::PublicKeyOrCertificate::PublicKey { key: k, .. } if *k == self.expected),
            )
        }
    }

    async fn connect(server: &SftpServer) -> client::Handle<Client> {
        let handler = Client {
            expected: server.host_key.clone(),
        };
        client::connect(Arc::new(client::Config::default()), server.addr, handler)
            .await
            .unwrap()
    }

    async fn sftp_of(handle: &client::Handle<Client>) -> SftpSession {
        let channel = handle.channel_open_session().await.unwrap();
        channel.request_subsystem(true, "sftp").await.unwrap();
        SftpSession::new(channel.into_stream()).await.unwrap()
    }

    async fn login(server: &SftpServer) -> (client::Handle<Client>, SftpSession) {
        let mut handle = connect(server).await;
        assert!(
            handle
                .authenticate_password("test", "test")
                .await
                .unwrap()
                .success()
        );
        let sftp = sftp_of(&handle).await;
        (handle, sftp)
    }

    fn tmp_root() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn password_login_and_wrong_password() {
        let root = tmp_root();
        let server = SftpServer::start(SftpOptions::new(root.path()))
            .await
            .unwrap();
        let mut bad = connect(&server).await;
        assert!(
            !bad.authenticate_password("test", "nope")
                .await
                .unwrap()
                .success()
        );
        let mut other = connect(&server).await;
        assert!(
            !other
                .authenticate_password("root", "test")
                .await
                .unwrap()
                .success()
        );
        let (_h, sftp) = login(&server).await;
        assert_eq!(sftp.canonicalize(".").await.unwrap(), "/");
        server.stop();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn public_key_login() {
        let root = tmp_root();
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[7u8; 32]));
        assert_eq!(key.algorithm(), Algorithm::Ed25519);
        let mut opts = SftpOptions::new(root.path());
        opts.authorized_key = Some(key.public_key().clone());
        let server = SftpServer::start(opts).await.unwrap();
        let mut handle = connect(&server).await;
        let result = handle
            .authenticate_publickey("test", PrivateKeyWithHashAlg::new(Arc::new(key), None))
            .await
            .unwrap();
        assert!(result.success());
        let other = PrivateKey::from(Ed25519Keypair::from_seed(&[8u8; 32]));
        let mut handle = connect(&server).await;
        let result = handle
            .authenticate_publickey("test", PrivateKeyWithHashAlg::new(Arc::new(other), None))
            .await
            .unwrap();
        assert!(!result.success());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn list_directory_with_symlink() {
        let root = tmp_root();
        fs::write(root.path().join("file.txt"), b"hello").unwrap();
        fs::create_dir(root.path().join("sub")).unwrap();
        std::os::unix::fs::symlink("file.txt", root.path().join("link")).unwrap();
        let server = SftpServer::start(SftpOptions::new(root.path()))
            .await
            .unwrap();
        let (_h, sftp) = login(&server).await;
        let mut names: Vec<String> = sftp
            .read_dir("/")
            .await
            .unwrap()
            .map(|e| e.file_name())
            .collect();
        names.sort();
        assert_eq!(names, ["file.txt", "link", "sub"]);
        assert!(
            sftp.symlink_metadata("/link")
                .await
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(sftp.metadata("/link").await.unwrap().file_type().is_file());
        assert!(sftp.metadata("/sub").await.unwrap().file_type().is_dir());
        assert_eq!(sftp.read_link("/link").await.unwrap(), "file.txt");
        sftp.symlink("file.txt", "/link2").await.unwrap();
        assert_eq!(
            fs::read_link(root.path().join("link2")).unwrap(),
            Path::new("file.txt")
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn exclusive_create_write_and_read() {
        let root = tmp_root();
        let server = SftpServer::start(SftpOptions::new(root.path()))
            .await
            .unwrap();
        let (_h, sftp) = login(&server).await;
        let flags = OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE;
        let mut file = sftp.open_with_flags("/new.txt", flags).await.unwrap();
        file.write_all(b"some data").await.unwrap();
        file.sync_all().await.unwrap();
        file.shutdown().await.unwrap();
        let mut file = sftp.open("/new.txt").await.unwrap();
        let mut text = String::new();
        file.read_to_string(&mut text).await.unwrap();
        assert_eq!(text, "some data");
        assert!(sftp.open_with_flags("/new.txt", flags).await.is_err());
        assert_eq!(fs::read(root.path().join("new.txt")).unwrap(), b"some data");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn rename_semantics() {
        let root = tmp_root();
        fs::write(root.path().join("a"), b"A").unwrap();
        fs::write(root.path().join("b"), b"B").unwrap();
        let server = SftpServer::start(SftpOptions::new(root.path()))
            .await
            .unwrap();
        let (_h, sftp) = login(&server).await;
        assert!(sftp.rename("/a", "/b").await.is_err());
        assert_eq!(fs::read(root.path().join("b")).unwrap(), b"B");
        sftp.rename("/a", "/c").await.unwrap();
        assert!(sftp.rename("/nothing", "/d").await.is_err());

        let handle = connect(&server).await;
        let mut handle = handle;
        assert!(
            handle
                .authenticate_password("test", "test")
                .await
                .unwrap()
                .success()
        );
        let channel = handle.channel_open_session().await.unwrap();
        channel.request_subsystem(true, "sftp").await.unwrap();
        let raw = RawSftpSession::new(channel.into_stream());
        let version = raw.init().await.unwrap();
        assert_eq!(
            version.extensions.get(POSIX_RENAME).map(String::as_str),
            Some("1")
        );
        let mut data = Vec::new();
        for s in ["/c", "/b"] {
            data.extend((s.len() as u32).to_be_bytes());
            data.extend(s.as_bytes());
        }
        raw.extended(POSIX_RENAME, data).await.unwrap();
        assert_eq!(fs::read(root.path().join("b")).unwrap(), b"A");
        assert!(!root.path().join("c").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn parent_escape_is_refused() {
        let root = tmp_root();
        let server = SftpServer::start(SftpOptions::new(root.path()))
            .await
            .unwrap();
        let (_h, sftp) = login(&server).await;
        assert!(sftp.metadata("/../etc").await.is_err());
        assert!(sftp.read("../x").await.is_err());
        assert!(sftp.canonicalize("/a/../..").await.is_err());
        fs::create_dir(root.path().join("a")).unwrap();
        assert_eq!(sftp.canonicalize("/a/../a/.").await.unwrap(), "/a");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn setstat_sets_mtime_and_mode() {
        let root = tmp_root();
        fs::write(root.path().join("f"), b"x").unwrap();
        let server = SftpServer::start(SftpOptions::new(root.path()))
            .await
            .unwrap();
        let (_h, sftp) = login(&server).await;
        let attrs = FileAttributes {
            atime: Some(1_000_000_000),
            mtime: Some(1_000_000_000),
            permissions: Some(0o600),
            ..Default::default()
        };
        sftp.set_metadata("/f", attrs).await.unwrap();
        let meta = fs::metadata(root.path().join("f")).unwrap();
        assert_eq!(meta.mtime(), 1_000_000_000);
        assert_eq!(meta.permissions().mode() & 0o777, 0o600);
        let remote = sftp.metadata("/f").await.unwrap();
        assert_eq!(remote.mtime, Some(1_000_000_000));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn mkdir_rmdir_remove() {
        let root = tmp_root();
        let server = SftpServer::start(SftpOptions::new(root.path()))
            .await
            .unwrap();
        let (_h, sftp) = login(&server).await;
        sftp.create_dir("/d").await.unwrap();
        assert!(sftp.create_dir("/d").await.is_err());
        sftp.create("/d/f").await.unwrap().shutdown().await.unwrap();
        assert!(sftp.remove_dir("/d").await.is_err());
        sftp.remove_file("/d/f").await.unwrap();
        sftp.remove_dir("/d").await.unwrap();
        assert!(sftp.metadata("/d").await.is_err());
    }
}
