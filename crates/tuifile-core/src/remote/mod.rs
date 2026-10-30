//! Remote file systems: the URL of a connection, SFTP and FTP.

pub mod ftp;
pub mod sftp;
pub mod url;

#[cfg(any(test, feature = "test-server"))]
pub mod test_server;

pub use ftp::{FtpConfig, FtpVfs};
pub use sftp::{Prompter, SecretKind, SftpConfig, SftpVfs};
pub use url::{RemoteUrl, Scheme};
