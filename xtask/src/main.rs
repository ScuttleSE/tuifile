//! Tools for the development of tuifile.
//!
//! Usage: `cargo xtask <command>`.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("doclint") => {
            eprintln!("doclint: not available yet");
            ExitCode::FAILURE
        }
        _ => {
            eprintln!("usage: cargo xtask doclint [--comments] [FILE...]");
            ExitCode::FAILURE
        }
    }
}
