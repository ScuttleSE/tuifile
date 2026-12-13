//! The command `cargo xtask release`. It makes a release of tuifile.
//! The document `docs/RELEASE.md` describes the steps.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use sha2::{Digest, Sha256};

use crate::gitea::{self, Client};
use crate::github;

include!("version_calc.rs");

type Res<T> = Result<T, String>;

pub fn run(args: &[String]) -> ExitCode {
    let mut dry_run = false;
    for a in args {
        match a.as_str() {
            "--dry-run" => dry_run = true,
            other => {
                eprintln!("release: Unknown option {other}.");
                return ExitCode::from(2);
            }
        }
    }
    match release(dry_run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("release: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Read the version of `[workspace.package]` from the text of
/// `Cargo.toml`.
fn workspace_version(text: &str) -> Option<String> {
    let mut in_section = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_section = line == "[workspace.package]";
        } else if in_section && let Some(rest) = line.strip_prefix("version") {
            let value = rest.trim_start().strip_prefix('=')?.trim();
            return Some(value.trim_matches('"').to_string());
        }
    }
    None
}

/// Format the release notes. Each commit is a pair of subject and
/// short hash.
fn format_notes(previous_tag: Option<&str>, commits: &[(String, String)]) -> String {
    let list: String = commits
        .iter()
        .map(|(subject, hash)| format!("- {subject} ({hash})\n"))
        .collect();
    match previous_tag {
        Some(_) if list.is_empty() => "No changes.\n".to_string(),
        Some(_) => list,
        None => format!("First release.\n\n{list}"),
    }
}

pub(crate) fn root_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Res<String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .map_err(|e| format!("Cannot run git: {e}."))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "The command git {} failed: {}",
            args.join(" "),
            err.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn run_step(root: &Path, program: &str, args: &[&str]) -> Res<()> {
    println!("Run: {program} {}", args.join(" "));
    let status = Command::new(program)
        .args(args)
        .current_dir(root)
        .status()
        .map_err(|e| format!("Cannot run {program}: {e}."))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("The command {program} {} failed.", args.join(" ")))
    }
}

fn check_preconditions(root: &Path, dry_run: bool) -> Res<()> {
    let dirty = !git(root, &["status", "--porcelain"])?.is_empty();
    let branch = git(root, &["rev-parse", "--abbrev-ref", "HEAD"])?;
    if dry_run {
        if dirty {
            eprintln!("Warning: The working tree has changes. A release needs a clean tree.");
        }
        if branch != "main" {
            eprintln!("Warning: The branch is {branch}. A release needs the branch main.");
        }
        return Ok(());
    }
    if dirty {
        return Err("The working tree has changes. Commit or remove them.".into());
    }
    if branch != "main" {
        return Err(format!(
            "The branch is {branch}. Change to the branch main."
        ));
    }
    git(root, &["fetch", "origin"])?;
    let head = git(root, &["rev-parse", "HEAD"])?;
    let remote = git(root, &["rev-parse", "origin/main"])?;
    if head != remote {
        return Err("HEAD is not the same as origin/main. Run: git push origin main".into());
    }
    Ok(())
}

fn tag_exists(root: &Path, tag: &str) -> bool {
    git(
        root,
        &["rev-parse", "-q", "--verify", &format!("refs/tags/{tag}")],
    )
    .is_ok()
}

fn run_checks(root: &Path) -> Res<()> {
    run_step(root, "cargo", &["fmt", "--all", "--", "--check"])?;
    run_step(
        root,
        "cargo",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    )?;
    run_step(root, "cargo", &["test", "--workspace"])?;
    println!("Run: cargo xtask doclint");
    match crate::doclint::run_inner(&[]) {
        Ok(true) => Ok(()),
        Ok(false) => Err("The check doclint found errors.".into()),
        Err(e) => Err(format!("The check doclint failed: {e}")),
    }
}

fn write_atomic_with<F>(path: &Path, fill: F) -> Res<()>
where
    F: FnOnce(&mut File) -> io::Result<()>,
{
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let result = (|| {
        let mut f = File::create(&tmp)?;
        fill(&mut f)?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        if let Some(dir) = path.parent() {
            File::open(dir)?.sync_all()?;
        }
        Ok(())
    })();
    if let Err(e) = result {
        let _: io::Result<()> = fs::remove_file(&tmp);
        let e: io::Error = e;
        return Err(format!("Cannot write {}: {e}.", path.display()));
    }
    Ok(())
}

fn sha256_hex(path: &Path) -> io::Result<String> {
    let mut f = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// Return the name of the archive for a version. The name contains the
/// architecture of the build computer, for example `x86_64` or `aarch64`.
fn archive_name(version: &str) -> String {
    format!("tuifile-{version}-{}-linux.tar.gz", std::env::consts::ARCH)
}

/// The sizes of the icons in `assets/icons/`. Each size is a size of
/// the hicolor icon theme.
const ICON_SIZES: [u32; 8] = [16, 24, 32, 48, 64, 128, 256, 512];

/// The desktop entries and the icons that `scripts/install.sh` installs.
/// The paths are relative to the root and to the top of the archive.
fn asset_files() -> Vec<String> {
    let mut files = vec![
        "assets/tuifile.desktop".to_string(),
        "assets/tuifile-view.desktop".to_string(),
    ];
    files.extend(
        ICON_SIZES
            .iter()
            .map(|n| format!("assets/icons/tuifile-{n}.png")),
    );
    files
}

/// Make the archive and its checksum file. Return both paths.
fn package(root: &Path, version: &str, mtime: u64) -> Res<(PathBuf, PathBuf)> {
    let dist = root.join("target/dist");
    fs::create_dir_all(&dist).map_err(|e| format!("Cannot make {}: {e}.", dist.display()))?;
    let top = format!("tuifile-{version}");
    let archive = dist.join(archive_name(version));

    let mut files: Vec<(PathBuf, String, u32)> = vec![
        (root.join("target/release/tuifile"), "tuifile".into(), 0o755),
        (
            root.join("target/release/tuifile-view"),
            "tuifile-view".into(),
            0o755,
        ),
        (root.join("README.md"), "README.md".into(), 0o644),
    ];
    let mut licenses: Vec<String> = fs::read_dir(root)
        .map_err(|e| format!("Cannot read {}: {e}.", root.display()))?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with("LICENSE"))
        .collect();
    licenses.sort();
    for n in licenses {
        files.push((root.join(&n), n, 0o644));
    }
    for n in asset_files() {
        files.push((root.join(&n), n, 0o644));
    }

    write_atomic_with(&archive, |out| {
        let gz = flate2::write::GzEncoder::new(&mut *out, flate2::Compression::best());
        let mut tar = tar::Builder::new(gz);
        let mut dir_header = tar::Header::new_gnu();
        dir_header.set_entry_type(tar::EntryType::Directory);
        dir_header.set_size(0);
        dir_header.set_mode(0o755);
        dir_header.set_mtime(mtime);
        tar.append_data(&mut dir_header, format!("{top}/"), io::empty())?;
        for dir in ["assets", "assets/icons"] {
            tar.append_data(&mut dir_header, format!("{top}/{dir}/"), io::empty())?;
        }
        for (path, name, mode) in &files {
            let mut f = File::open(path)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
            let mut header = tar::Header::new_gnu();
            header.set_size(f.metadata()?.len());
            header.set_mode(*mode);
            header.set_mtime(mtime);
            tar.append_data(&mut header, format!("{top}/{name}"), &mut f)?;
        }
        tar.into_inner()?.finish()?;
        Ok(())
    })?;

    let hex = sha256_hex(&archive).map_err(|e| format!("Cannot read the archive: {e}."))?;
    let file_name = archive
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("The archive name is not valid.")?
        .to_string();
    let sum_path = dist.join(format!("{file_name}.sha256"));
    write_atomic_with(&sum_path, |f| {
        f.write_all(format!("{hex}  {file_name}\n").as_bytes())
    })?;
    Ok((archive, sum_path))
}

/// Return the latest release tag that HEAD can reach.
pub(crate) fn latest_release_tag(root: &Path) -> Option<String> {
    git(
        root,
        &[
            "describe",
            "--tags",
            "--abbrev=0",
            "--match",
            "v[0-9]*",
            "HEAD",
        ],
    )
    .ok()
    .filter(|t| !t.is_empty())
}

fn notes(root: &Path, tag: &str) -> Res<String> {
    let previous = git(
        root,
        &[
            "describe",
            "--tags",
            "--abbrev=0",
            "--match",
            "v[0-9]*",
            "HEAD^",
        ],
    )
    .ok()
    .filter(|t| t != tag);
    let log = |range: Option<&str>| -> Res<Vec<(String, String)>> {
        let mut args = vec!["log", "--format=%s%x1f%h"];
        match range {
            Some(r) => args.push(r),
            None => args.extend(["-n", "20"]),
        }
        let out = git(root, &args)?;
        Ok(out
            .lines()
            .filter_map(|l| l.split_once('\u{1f}'))
            .map(|(s, h)| (s.to_string(), h.to_string()))
            .collect())
    };
    let commits = match &previous {
        Some(p) => log(Some(&format!("{p}..HEAD")))?,
        None => log(None)?,
    };
    Ok(format_notes(previous.as_deref(), &commits))
}

pub(crate) fn release(dry_run: bool) -> Res<()> {
    let root = root_dir();
    check_preconditions(&root, dry_run)?;

    let manifest = fs::read_to_string(root.join("Cargo.toml"))
        .map_err(|e| format!("Cannot read Cargo.toml: {e}."))?;
    let cargo_version = workspace_version(&manifest)
        .ok_or("Cannot find the version in [workspace.package] of Cargo.toml.")?;
    let (version, hash) = git_version(&root, &cargo_version)
        .ok_or("Cannot compute the version. Check the version in Cargo.toml and run git.")?;
    let tag = format!("v{version}");
    let archive_name = archive_name(&version);
    let asset_names = [archive_name.clone(), format!("{archive_name}.sha256")];
    println!("Version {version} ({hash}), tag {tag}.");

    let remote_url = git(&root, &["remote", "get-url", "origin"])?;
    let remote = gitea::parse_remote(&remote_url)?;
    let github_repo = github::repo(&root);
    let mut client = None;
    let mut existing = None;
    if !dry_run {
        let token = gitea::read_token()?;
        let c = Client::new(&remote, std::env::var("GITEA_URL").ok(), token);
        existing = c.get_release(&tag)?;
        let gitea_done = existing
            .as_ref()
            .is_some_and(|r| asset_names.iter().all(|n| r.assets.contains(n)));
        let github_done = match &github_repo {
            None => true,
            Some(repo) => github::release_assets(&root, repo, &tag)?
                .is_some_and(|a| asset_names.iter().all(|n| a.contains(n))),
        };
        if gitea_done && github_done {
            println!("Release {tag} exists. Nothing to do.");
            return Ok(());
        }
        if gitea_done && let Some(repo) = &github_repo {
            let archive = root.join("target/dist").join(&archive_name);
            let sum_path = root
                .join("target/dist")
                .join(format!("{archive_name}.sha256"));
            if archive.is_file() && sum_path.is_file() {
                println!("Release {tag} exists on Gitea. Copy it to GitHub.");
                return publish_github(&root, repo, &tag, &version, &[&archive, &sum_path]);
            }
        }
        client = Some(c);
    }
    let tag_present = tag_exists(&root, &tag);
    if tag_present {
        let tagged = git(&root, &["rev-parse", &format!("{tag}^{{commit}}")])?;
        let head = git(&root, &["rev-parse", "HEAD"])?;
        if tagged != head {
            return Err(format!(
                "The tag {tag} points to a different commit than HEAD."
            ));
        }
    }

    run_checks(&root)?;
    run_step(
        &root,
        "cargo",
        &["build", "--release", "-p", "tuifile", "-p", "tuifile-view"],
    )?;
    let out = Command::new(root.join("target/release/tuifile"))
        .arg("--version")
        .output()
        .map_err(|e| format!("Cannot run the new tuifile: {e}."))?;
    let reported = String::from_utf8_lossy(&out.stdout);
    if !reported.starts_with(&format!("tuifile {version} ")) {
        return Err(format!(
            "The new tuifile reports \"{}\" and not version {version}.",
            reported.trim()
        ));
    }

    let mtime = git(&root, &["show", "-s", "--format=%ct", "HEAD"])?
        .parse()
        .unwrap_or(0);
    let (archive, sum_path) = package(&root, &version, mtime)?;
    let sum_text = fs::read_to_string(&sum_path)
        .map_err(|e| format!("Cannot read {}: {e}.", sum_path.display()))?;
    let release_notes = notes(&root, &tag)?;

    if dry_run {
        println!("Version: {version}");
        println!("Archive: {}", archive.display());
        println!("SHA-256: {}", sum_text.trim());
        println!("Release notes:\n{release_notes}");
        println!("Dry run. No tag and no upload.");
        return Ok(());
    }

    if !tag_present {
        git(
            &root,
            &["tag", "-a", &tag, "-m", &format!("Release {version}")],
        )?;
    }
    git(&root, &["push", "origin", &tag])?;

    let client = client.ok_or("Internal error: no client.")?;
    let release = match existing {
        Some(r) => r,
        None => client.create_release(&tag, &format!("tuifile {version}"), &release_notes)?,
    };
    for path in [&archive, &sum_path] {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();
        if release.assets.iter().any(|a| a == name) {
            continue;
        }
        println!("Upload {name}");
        client.upload_asset(release.id, path)?;
    }
    println!("Release: {}", release.html_url);
    if let Some(repo) = &github_repo {
        publish_github(&root, repo, &tag, &version, &[&archive, &sum_path])?;
    }
    Ok(())
}

/// Push the tag to the remote `github` and make the GitHub release with
/// the same files. The command is safe to repeat.
fn publish_github(root: &Path, repo: &str, tag: &str, version: &str, files: &[&Path]) -> Res<()> {
    let result = git(root, &["push", github::REMOTE, tag]).and_then(|_| {
        let release_notes = notes(root, tag)?;
        github::publish(
            root,
            repo,
            tag,
            &format!("tuifile {version}"),
            &release_notes,
            files,
        )
    });
    result.map_err(|e| {
        format!("The Gitea release is done, but the GitHub release failed: {e}\nRun cargo xtask release to try again.")
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn version_first_release() {
        assert_eq!(
            compute_version("0.1.0", false, 57).as_deref(),
            Some("0.1.0")
        );
    }

    #[test]
    fn version_counts_from_base_tag() {
        assert_eq!(
            compute_version("0.1.0", true, 12).as_deref(),
            Some("0.1.12")
        );
        assert_eq!(compute_version("1.0.0", true, 0).as_deref(), Some("1.0.0"));
        assert_eq!(compute_version("0.2.5", true, 3).as_deref(), Some("0.2.3"));
    }

    #[test]
    fn version_bad_input() {
        assert_eq!(compute_version("x", true, 1), None);
        assert_eq!(compute_version("1", true, 1), None);
        assert_eq!(base_tag("0.1.0").as_deref(), Some("v0.1.0"));
    }

    #[test]
    fn reads_workspace_version() {
        let text = "[workspace]\nmembers = []\n\n[workspace.package]\nversion = \"0.3.0\"\nedition = \"2024\"\n";
        assert_eq!(workspace_version(text).as_deref(), Some("0.3.0"));
        assert_eq!(workspace_version("[package]\nversion = \"1.0.0\"\n"), None);
    }

    #[test]
    fn notes_with_previous_tag() {
        let c = vec![("Add a".to_string(), "abc1234".to_string())];
        assert_eq!(format_notes(Some("v0.1.0"), &c), "- Add a (abc1234)\n");
        assert_eq!(format_notes(Some("v0.1.0"), &[]), "No changes.\n");
    }

    #[test]
    fn notes_first_release() {
        let c = vec![
            ("Add a".to_string(), "a1".to_string()),
            ("Fix b".to_string(), "b2".to_string()),
        ];
        assert_eq!(
            format_notes(None, &c),
            "First release.\n\n- Add a (a1)\n- Fix b (b2)\n"
        );
    }

    #[test]
    fn archive_name_has_architecture() {
        assert_eq!(
            archive_name("0.1.12"),
            format!("tuifile-0.1.12-{}-linux.tar.gz", std::env::consts::ARCH)
        );
    }

    #[test]
    fn checksum_of_known_data() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        fs::write(&p, b"abc").unwrap();
        assert_eq!(
            sha256_hex(&p).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    /// Read the width and the height from the IHDR chunk of a PNG file.
    fn png_size(data: &[u8]) -> (u32, u32) {
        assert_eq!(&data[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&data[12..16], b"IHDR");
        let n = |i: usize| u32::from_be_bytes(data[i..i + 4].try_into().unwrap());
        (n(16), n(20))
    }

    #[test]
    fn icons_have_their_size() {
        let root = root_dir();
        for n in ICON_SIZES {
            let data = fs::read(root.join(format!("assets/icons/tuifile-{n}.png"))).unwrap();
            assert_eq!(png_size(&data), (n, n), "tuifile-{n}.png");
        }
    }

    #[test]
    fn asset_files_exist() {
        let root = root_dir();
        for n in asset_files() {
            assert!(root.join(&n).is_file(), "{n}");
        }
        let mut icons: Vec<_> = fs::read_dir(root.join("assets/icons"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .map(|n| format!("assets/icons/{n}"))
            .collect();
        icons.sort();
        let mut listed: Vec<_> = asset_files()
            .into_iter()
            .filter(|n| n.starts_with("assets/icons/"))
            .collect();
        listed.sort();
        assert_eq!(icons, listed, "each icon must be in ICON_SIZES");
    }

    #[test]
    fn desktop_entries_start_the_programs() {
        let root = root_dir();
        for (file, exec) in [
            ("tuifile.desktop", "Exec=tuifile --window -- %F"),
            ("tuifile-view.desktop", "Exec=tuifile-view %f"),
        ] {
            let text = fs::read_to_string(root.join("assets").join(file)).unwrap();
            assert!(text.lines().any(|l| l == exec), "{file}");
            assert!(text.lines().any(|l| l == "Icon=tuifile"), "{file}");
            assert!(text.lines().any(|l| l == "Terminal=false"), "{file}");
        }
    }

    #[test]
    fn archive_contains_the_assets() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let src = root_dir();
        fs::create_dir_all(root.join("target/release")).unwrap();
        fs::create_dir_all(root.join("assets/icons")).unwrap();
        for n in ["target/release/tuifile", "target/release/tuifile-view"] {
            fs::write(root.join(n), b"bin").unwrap();
        }
        fs::copy(src.join("README.md"), root.join("README.md")).unwrap();
        for n in asset_files() {
            fs::copy(src.join(&n), root.join(&n)).unwrap();
        }
        let (archive, _) = package(root, "1.2.3", 0).unwrap();
        let gz = flate2::read::GzDecoder::new(File::open(archive).unwrap());
        let mut entries: Vec<(String, u32)> = tar::Archive::new(gz)
            .entries()
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                let path = e.path().unwrap().to_string_lossy().into_owned();
                (path, e.header().mode().unwrap())
            })
            .collect();
        entries.sort();
        for dir in ["assets/", "assets/icons/"] {
            assert!(
                entries.contains(&(format!("tuifile-1.2.3/{dir}"), 0o755)),
                "{dir}"
            );
        }
        for n in asset_files() {
            assert!(
                entries.contains(&(format!("tuifile-1.2.3/{n}"), 0o644)),
                "{n}"
            );
        }
    }
}
