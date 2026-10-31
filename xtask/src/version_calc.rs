// The version computation of tuifile. The files `build.rs` of the
// crates `tuifile` and `tuifile-view` and the module `release` of
// `xtask` include this file with `include!`. It uses only `std`.

/// Compute the version string from the Cargo version, the state of the
/// base tag and the number of commits since the base tag.
///
/// Return `None` when the Cargo version has no major and minor number.
#[allow(dead_code)]
fn compute_version(cargo_version: &str, base_tag_exists: bool, count: u64) -> Option<String> {
    let mut parts = cargo_version.split('.');
    let major: u64 = parts.next()?.parse().ok()?;
    let minor: u64 = parts.next()?.parse().ok()?;
    let patch = if base_tag_exists { count } else { 0 };
    Some(format!("{major}.{minor}.{patch}"))
}

/// Return the base tag for a Cargo version, for example `v0.1.0`.
#[allow(dead_code)]
fn base_tag(cargo_version: &str) -> Option<String> {
    let mut parts = cargo_version.split('.');
    let major: u64 = parts.next()?.parse().ok()?;
    let minor: u64 = parts.next()?.parse().ok()?;
    Some(format!("v{major}.{minor}.0"))
}

/// Run `git` in a directory. Return the trimmed output when the command
/// succeeds.
#[allow(dead_code)]
fn git_output(dir: &std::path::Path, args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Read the version and the short commit hash from Git.
///
/// Return `None` when Git fails or the Cargo version is not valid.
#[allow(dead_code)]
fn git_version(dir: &std::path::Path, cargo_version: &str) -> Option<(String, String)> {
    let hash = git_output(dir, &["rev-parse", "--short", "HEAD"])?;
    if hash.is_empty() {
        return None;
    }
    let base = base_tag(cargo_version)?;
    let spec = format!("refs/tags/{base}");
    let exists = git_output(dir, &["rev-parse", "-q", "--verify", &spec]).is_some();
    let count = if exists {
        let range = format!("{base}..HEAD");
        git_output(dir, &["rev-list", "--count", &range])?.parse().ok()?
    } else {
        0
    };
    Some((compute_version(cargo_version, exists, count)?, hash))
}
