//! The GitHub copy of the repository. The remote `github` is optional.
//! The commands use `git` and the GitHub CLI `gh`.

use std::path::Path;
use std::process::Command;

/// The name of the Git remote for GitHub.
pub const REMOTE: &str = "github";

/// Return the `owner/name` of a GitHub remote URL, or `None` if the URL
/// is not a GitHub URL.
pub fn parse_repo(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("git@github.com:")
        .or_else(|| url.strip_prefix("ssh://git@github.com/"))
        .or_else(|| url.strip_prefix("https://github.com/"))?;
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    let mut parts = rest.split('/');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(owner), Some(name), None) if !owner.is_empty() && !name.is_empty() => {
            Some(format!("{owner}/{name}"))
        }
        _ => None,
    }
}

/// Return the `owner/name` of the remote `github`, or `None` if the
/// remote does not exist.
pub fn repo(root: &Path) -> Option<String> {
    let out = Command::new("git")
        .args(["remote", "get-url", REMOTE])
        .current_dir(root)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_repo(String::from_utf8_lossy(&out.stdout).trim())
}

/// Run `gh` and return its standard output.
fn gh(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("gh")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("Cannot run gh: {e}. Install the GitHub CLI."))?;
    if !out.status.success() {
        return Err(format!(
            "The command gh {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Return the names of the assets of the release, or `None` if the
/// release does not exist.
pub fn release_assets(root: &Path, repo: &str, tag: &str) -> Result<Option<Vec<String>>, String> {
    let out = Command::new("gh")
        .args([
            "release",
            "view",
            tag,
            "-R",
            repo,
            "--json",
            "assets",
            "--jq",
            ".assets[].name",
        ])
        .current_dir(root)
        .output()
        .map_err(|e| format!("Cannot run gh: {e}. Install the GitHub CLI."))?;
    if out.status.success() {
        let text = String::from_utf8_lossy(&out.stdout);
        return Ok(Some(text.lines().map(str::to_string).collect()));
    }
    let err = String::from_utf8_lossy(&out.stderr);
    if err.contains("release not found") {
        return Ok(None);
    }
    Err(format!(
        "The command gh release view failed: {}",
        err.trim()
    ))
}

/// Make the release on GitHub if it does not exist. Upload each file
/// that is not an asset of the release. The tag must be on GitHub.
pub fn publish(
    root: &Path,
    repo: &str,
    tag: &str,
    title: &str,
    notes: &str,
    files: &[&Path],
) -> Result<(), String> {
    let existing = release_assets(root, repo, tag)?;
    if existing.is_none() {
        gh(
            root,
            &[
                "release",
                "create",
                tag,
                "-R",
                repo,
                "--verify-tag",
                "--title",
                title,
                "--notes",
                notes,
            ],
        )?;
    }
    let existing = existing.unwrap_or_default();
    for path in files {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if existing.iter().any(|a| a == name) {
            continue;
        }
        println!("Upload {name} to GitHub");
        let p = path.to_string_lossy();
        gh(root, &["release", "upload", tag, "-R", repo, &p])?;
    }
    println!("GitHub release: https://github.com/{repo}/releases/tag/{tag}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_repo_table() {
        let cases = [
            (
                "git@github.com:ScuttleSE/tuifile.git",
                Some("ScuttleSE/tuifile"),
            ),
            (
                "git@github.com:ScuttleSE/tuifile",
                Some("ScuttleSE/tuifile"),
            ),
            ("ssh://git@github.com/a/b.git", Some("a/b")),
            ("https://github.com/a/b/", Some("a/b")),
            ("ssh://git@git.hemmalab.se:2222/scuttle/tuifile.git", None),
            ("https://github.com/a", None),
            ("https://github.com/a/b/c", None),
        ];
        for (url, expected) in cases {
            assert_eq!(parse_repo(url).as_deref(), expected, "{url}");
        }
    }
}
