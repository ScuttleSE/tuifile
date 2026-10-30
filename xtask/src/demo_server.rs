//! The command `demo-server`. It starts an SFTP server and an FTP
//! server on the loopback address for UAT.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use tuifile_core::remote::test_server::{
    FtpOptions, FtpServer, SftpOptions, SftpServer, load_or_create_host_key,
};

const SFTP_PORT: u16 = 2222;
const FTP_PORT: u16 = 2121;

/// Run the command with the arguments after `demo-server`.
pub fn run(args: &[String]) -> ExitCode {
    let mut dir = None;
    let mut sftp_port = SFTP_PORT;
    let mut ftp_port = FTP_PORT;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--sftp-port" => match it.next().and_then(|n| n.parse().ok()) {
                Some(n) => sftp_port = n,
                None => return fail("--sftp-port needs a port number"),
            },
            "--ftp-port" => match it.next().and_then(|n| n.parse().ok()) {
                Some(n) => ftp_port = n,
                None => return fail("--ftp-port needs a port number"),
            },
            _ if dir.is_none() => dir = Some(PathBuf::from(a)),
            _ => return fail("too many arguments"),
        }
    }
    let Some(dir) = dir else {
        return fail("usage: cargo xtask demo-server <dir> [--sftp-port N] [--ftp-port N]");
    };
    if !dir.is_dir() {
        return fail(&format!("{} is not a directory", dir.display()));
    }
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => return fail(&e.to_string()),
    };
    match rt.block_on(serve(&dir, sftp_port, ftp_port)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e.to_string()),
    }
}

fn fail(msg: &str) -> ExitCode {
    eprintln!("demo-server: {msg}");
    ExitCode::FAILURE
}

/// The file of the fixed host key. It is in the `target` directory.
fn host_key_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("target")
        .join("tuifile-demo-hostkey")
}

async fn serve(dir: &Path, sftp_port: u16, ftp_port: u16) -> std::io::Result<()> {
    let key_path = host_key_path();
    let mut sftp = SftpOptions::new(dir);
    sftp.port = sftp_port;
    sftp.host_key = Some(load_or_create_host_key(&key_path)?);
    let sftp = SftpServer::start(sftp).await?;
    let mut ftp = FtpOptions::new(dir);
    ftp.port = ftp_port;
    let ftp = FtpServer::start(ftp).await?;
    println!("Root directory: {}", dir.display());
    println!("User: test   Password: test");
    println!("SFTP: sftp://test@{}/", sftp.addr);
    println!("      host key: {}", sftp.fingerprint());
    println!("      key file: {}", key_path.display());
    println!("FTP:  ftp://test@{}/", ftp.addr);
    println!("Press Ctrl+C to stop.");
    tokio::signal::ctrl_c().await?;
    drop(sftp);
    drop(ftp);
    Ok(())
}
