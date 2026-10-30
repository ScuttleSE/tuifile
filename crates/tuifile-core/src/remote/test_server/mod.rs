//! Servers for tests and demos. They are not part of the product.

mod ftp;
mod sftp;

pub use ftp::{FtpOptions, FtpServer};
pub use sftp::{SftpOptions, SftpServer, load_or_create_host_key};
