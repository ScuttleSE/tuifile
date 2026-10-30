//! An in-process FTP server for tests and demos.
//!
//! The server uses `libunftp` with a storage back end on the local file
//! system. The client sees the directory `root` as the virtual root `/`.
//! The server accepts one user with a password. It can accept the user
//! `anonymous` too. Do not use the server for security.

use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use libunftp::ServerBuilder;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use unftp_core::auth::{AuthenticationError, Authenticator, Credentials, Principal};
use unftp_sbe_fs::Filesystem;

/// Options of an FTP test server.
#[derive(Clone, Debug)]
pub struct FtpOptions {
    /// The directory that the server gives access to.
    pub root: PathBuf,
    /// The TCP port. Use 0 to select a free port. The server binds 127.0.0.1.
    pub port: u16,
    /// The user name that the server accepts.
    pub user: String,
    /// The password that the server accepts for `user`.
    pub password: String,
    /// Accept the user `anonymous` with each password.
    pub allow_anonymous: bool,
    /// The PEM files of the certificate chain and of the private key.
    /// The server then accepts explicit TLS (`AUTH TLS`).
    pub tls: Option<(PathBuf, PathBuf)>,
}

impl FtpOptions {
    /// Makes the default options for the directory `root`.
    ///
    /// The user and the password are both `test`. The server refuses
    /// the user `anonymous`.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            port: 0,
            user: "test".to_string(),
            password: "test".to_string(),
            allow_anonymous: false,
            tls: None,
        }
    }
}

#[derive(Debug)]
struct Login {
    user: String,
    password: String,
    allow_anonymous: bool,
}

#[async_trait]
impl Authenticator for Login {
    async fn authenticate(
        &self,
        username: &str,
        creds: &Credentials,
    ) -> Result<Principal, AuthenticationError> {
        let principal = || Principal {
            username: username.to_string(),
        };
        if self.allow_anonymous && username == "anonymous" {
            return Ok(principal());
        }
        if username != self.user {
            return Err(AuthenticationError::BadUser);
        }
        if creds.password.as_deref() == Some(self.password.as_str()) {
            Ok(principal())
        } else {
            Err(AuthenticationError::BadPassword)
        }
    }
}

/// A running FTP server.
///
/// The server stops when the value is dropped.
pub struct FtpServer {
    /// The address that the server listens on.
    pub addr: SocketAddr,
    task: JoinHandle<()>,
}

impl FtpServer {
    /// Binds the port and starts the server in a background task.
    ///
    /// The passive data connections use the ports 49152 to 65535.
    ///
    /// # Errors
    ///
    /// Returns an error when the port is not available or when the
    /// server cannot start.
    pub async fn start(opts: FtpOptions) -> io::Result<FtpServer> {
        let listener = TcpListener::bind(("127.0.0.1", opts.port)).await?;
        let addr = listener.local_addr()?;
        let root = opts.root.clone();
        let tls = opts.tls.clone();
        let auth: Arc<Login> = Arc::new(Login {
            user: opts.user,
            password: opts.password,
            allow_anonymous: opts.allow_anonymous,
        });
        let build = move || {
            let root = root.clone();
            let builder = ServerBuilder::with_authenticator(
                Box::new(move || {
                    // The root exists, or the server refuses each login.
                    #[allow(clippy::expect_used)]
                    Filesystem::new(root.clone()).expect("the FTP root directory must exist")
                }),
                auth.clone(),
            )
            .greeting("tuifile test server");
            match &tls {
                Some((certs, key)) => builder.ftps(certs.clone(), key.clone()),
                None => builder,
            }
            .build()
        };
        // Check the settings before the task starts.
        build().map_err(|e| io::Error::other(e.to_string()))?;
        let task = tokio::spawn(async move {
            // The task accepts the connections itself. This way the port
            // is bound before `start` returns and no other process can
            // take it.
            while let Ok((stream, _)) = listener.accept().await {
                let Ok(server) = build() else { continue };
                tokio::spawn(async move {
                    let _ = server.service(stream).await;
                });
            }
        });
        Ok(FtpServer { addr, task })
    }

    /// Stops the server.
    pub fn stop(self) {}
}

impl Drop for FtpServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}
