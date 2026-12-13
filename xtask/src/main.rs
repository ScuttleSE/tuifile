//! Tools for the development of tuifile.
//!
//! Usage: `cargo xtask <command>`.

mod demo;
mod demo16;
mod demo17;
mod demo18;
mod demo8;
mod demo9;
mod demo_audit;
mod demo_server;
mod doclint;
mod gitea;
mod github;
mod push;
mod release;
mod text;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("doclint") => doclint::run(&args[1..]),
        Some("demo-dir") => demo::run(&args[1..]),
        Some("demo-server") => demo_server::run(&args[1..]),
        Some("push") => push::run(&args[1..]),
        Some("release") => release::run(&args[1..]),
        _ => {
            eprintln!("usage: cargo xtask doclint [--comments] [FILE...]");
            eprintln!("       cargo xtask demo-dir <path> [--force] [--many N] [--big MIB]");
            eprintln!("       cargo xtask demo-server <dir> [--sftp-port N] [--ftp-port N]");
            eprintln!("       cargo xtask release [--dry-run]");
            eprintln!("       cargo xtask push");
            ExitCode::FAILURE
        }
    }
}
