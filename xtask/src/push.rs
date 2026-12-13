//! The command `cargo xtask push`. It pushes `HEAD` to `origin` and to
//! the remote `github`, if it exists. It makes a release when code
//! changed since the last release.

use std::path::Path;
use std::process::{Command, ExitCode};

/// Return `true` if the path is a document.
fn is_document(path: &str) -> bool {
    path.starts_with("docs/") || path.ends_with(".md") || path == ".doclint"
}

/// Return `true` if a release is necessary for the changed paths.
fn needs_release(changed: &[&str]) -> bool {
    changed.iter().any(|p| !is_document(p))
}

pub fn run(args: &[String]) -> ExitCode {
    if let Some(a) = args.first() {
        eprintln!("push: Unknown option {a}. The command has no options.");
        return ExitCode::from(2);
    }
    match push() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("push: {e}");
            ExitCode::FAILURE
        }
    }
}

fn push() -> Result<(), String> {
    let root = crate::release::root_dir();
    println!("Run: git push origin HEAD");
    let status = Command::new("git")
        .args(["push", "origin", "HEAD"])
        .current_dir(&root)
        .status()
        .map_err(|e| format!("Cannot run git: {e}."))?;
    if !status.success() {
        return Err("The command git push failed. No release was made.".into());
    }
    push_github(&root);
    if !release_needed(&root)? {
        return Ok(());
    }
    println!("Code changed. Make a release.");
    crate::release::release(false).map_err(|e| {
        format!(
            "The push is done, but the release failed: {e}\n\
             Run cargo xtask release to try again."
        )
    })
}

/// Push `HEAD` to the branch `main` of the remote `github`. Gitea is the
/// main repository, thus an error is only a warning.
fn push_github(root: &Path) {
    if crate::github::repo(root).is_none() {
        return;
    }
    println!("Run: git push github HEAD:main");
    let ok = Command::new("git")
        .args(["push", crate::github::REMOTE, "HEAD:main"])
        .current_dir(root)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!("push: Warning: The push to GitHub failed. Run: git push github HEAD:main");
    }
}

fn release_needed(root: &Path) -> Result<bool, String> {
    let Some(tag) = crate::release::latest_release_tag(root) else {
        return Ok(true);
    };
    let range = format!("{tag}..HEAD");
    let out = crate::release::git(root, &["diff", "--name-only", &range])?;
    let changed: Vec<&str> = out.lines().collect();
    if needs_release(&changed) {
        Ok(true)
    } else {
        println!("Only documents changed after {tag}. No release.");
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_release_table() {
        let cases: &[(&[&str], bool)] = &[
            (&[], false),
            (&["docs/x.md"], false),
            (&["docs/uat/a.txt"], false),
            (&["AGENTS.md"], false),
            (&["README.md", ".doclint"], false),
            (&["crates/a.rs"], true),
            (&["docs/x.md", "crates/a.rs"], true),
            (&["xtask/src/a.rs"], true),
            (&["Cargo.lock"], true),
            (&["scripts/pre-commit"], true),
        ];
        for (changed, expected) in cases {
            assert_eq!(needs_release(changed), *expected, "{changed:?}");
        }
    }
}
