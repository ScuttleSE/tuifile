//! Remote file systems: the URL of a connection, SFTP and FTP.

pub mod url;

#[cfg(any(test, feature = "test-server"))]
pub mod test_server;

pub use url::{RemoteUrl, Scheme};
