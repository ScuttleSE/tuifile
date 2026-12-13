# Release

This document tells how to make a release of tuifile. The command is
`cargo xtask release`. The release goes to Gitea.

## Version

The file `Cargo.toml` has the version in `[workspace.package]`. Use
only the major number and the minor number. Keep the patch number at 0.

The base tag is `vMAJOR.MINOR.0`. The patch number of a release is the
number of commits after the base tag.

- The base tag does not exist. The version is `MAJOR.MINOR.0`. The
  command makes this tag. This is the first release of the series.
- The base tag exists. Count the commits from the base tag to HEAD.
  The count is the patch number. Example: 12 commits after `v0.1.0`
  give version `0.1.12`.

The commands `tuifile --version` and `tuifile-view --version` show the
version and the short commit hash, for example `tuifile 0.1.12 (abcdef0)`.
If Git is not available at build time, they show only the version of
`Cargo.toml`.

## Go to a new minor or major version

1. Change `version` in `[workspace.package]` of `Cargo.toml`. Write
   `0.2.0` or `1.0.0`.
2. Commit and push the change.
3. Run `cargo xtask release`.

The new base tag starts the count again.

## Token

The command needs a token for the Gitea API.

1. Open Gitea. Go to Settings, then Applications.
2. Make a token. Give it only the scope "repository" with Read and
   Write access.
3. Give the token to the command in one of two ways:
   - Set the environment variable `GITEA_TOKEN`.
   - Write the token in the file `~/.config/tuifile/release-token`.
     Run `chmod 600` on the file.

The command refuses a token file that group or other users can access.
The command never shows the token.

The command reads the server and the repository from `git remote
get-url origin`. Set `GITEA_URL` to use a different server URL.

## Command

    cargo xtask release [--dry-run]

The command does these steps in this order:

1. It checks that the working tree is clean, that the branch is `main`
   and that HEAD is the same as `origin/main`.
2. It computes the version. If the release and its two assets exist, it
   shows "Release vX.Y.Z exists. Nothing to do." and stops.
3. It runs the checks: `cargo fmt`, `cargo clippy`, `cargo test` and
   `cargo xtask doclint`.
4. It builds `tuifile` and `tuifile-view` with `cargo build --release`.
5. It makes the archive and the checksum file in `target/dist/`.
6. It makes the release notes from the commit subjects since the
   previous release tag.
7. It makes the annotated tag `vX.Y.Z` and pushes it.
8. It makes the release on Gitea and uploads the two assets.
9. It shows the URL of the release.

The option `--dry-run` does steps 1 to 6 and shows the result. It
does not push, make a tag or use the network. It shows a warning, and
does not stop, when the tree has changes or the branch is not `main`.
It does not check that HEAD is the same as `origin/main`.

## Archive

The archive is `target/dist/tuifile-X.Y.Z-ARCH-linux.tar.gz`. ARCH is the architecture of the build computer, for example `x86_64` or `aarch64`. The archive has the directory `tuifile-X.Y.Z/`. The directory has these files:

- `tuifile` and `tuifile-view`, with mode 0755.
- `README.md`.
- Each file with a name that starts with `LICENSE`, if it exists.
- The directory `assets/`. It has the desktop entries `tuifile.desktop`
  and `tuifile-view.desktop`, with mode 0644.
- The directory `assets/icons/`. It has the icon in each size of
  `ICON_SIZES` in `xtask/src/release.rs`, with mode 0644.

The file list is in `xtask/src/release.rs`. A missing file stops the
release. Old releases have no desktop entries. The install
script ignores the directory when it is not in the archive.

The file `<archive>.sha256` has the checksum in the format of
`sha256sum`. Check it with `sha256sum -c <archive>.sha256`.

## Resume after a failure

Run `cargo xtask release` again. The command is safe to repeat.

- If the tag exists, the command does not make it again. It pushes the
  tag again.
- If the release exists, the command does not make it again.
- The command uploads only the assets that are not on the release.

The tag must point to HEAD. If it does not, the command stops. Do not
move a tag that is on the server.

## Push with a release

The command `cargo xtask push` pushes `HEAD` to `origin`. Then it
decides if a release is necessary.

1. It finds the latest release tag that HEAD can reach. If there is no
   tag, it makes a release.
2. It lists the paths that changed from that tag to HEAD.
3. If all changed paths are documents, it shows "Only documents changed
   after <tag>. No release." and stops.
4. Otherwise it runs `cargo xtask release`.

A document is a path under `docs/`, a file with the extension `.md`
in any directory, or the file `.doclint`.

A plain `git push` does not make a release. Use `cargo xtask push` on
the branch `main`.

If the release fails, the push is already done. Run `cargo xtask
release` to try again.
