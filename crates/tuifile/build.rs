//! Set `TUIFILE_VERSION` from Git. Fall back to the Cargo version.

include!("../../xtask/src/version_calc.rs");

fn main() {
    let dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let cargo_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let text = match git_version(&dir, &cargo_version) {
        Some((version, hash)) => format!("{version} ({hash})"),
        None => cargo_version,
    };
    println!("cargo:rustc-env=TUIFILE_VERSION={text}");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../xtask/src/version_calc.rs");
    watch_git(&dir);
}

fn watch_git(dir: &std::path::Path) {
    let mut paths = vec![
        "HEAD".to_string(),
        "refs/tags".to_string(),
        "packed-refs".to_string(),
    ];
    if let Some(head_ref) = git_output(dir, &["symbolic-ref", "-q", "HEAD"]) {
        paths.push(head_ref);
    }
    for p in paths {
        if let Some(path) = git_output(dir, &["rev-parse", "--git-path", &p])
            && dir.join(&path).exists()
        {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}
