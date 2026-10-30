//! Tools for the development of tuifile.
//!
//! Usage: `cargo xtask <command>`.

mod doclint;
mod text;

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("doclint") => doclint::run(&args[1..]),
        _ => {
            eprintln!("usage: cargo xtask doclint [--comments] [FILE...]");
            ExitCode::FAILURE
        }
    }
}
