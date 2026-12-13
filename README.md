# tuifile

tuifile is a file manager for Linux. It has two panels, like
Midnight Commander and Double Commander. The default keymap is the
keymap of Double Commander.

tuifile shows its panels in a Wayland window. The option `--terminal`
shows them in the terminal. tuifile uses the terminal when Wayland is
not available or when it runs through SSH.

A second program, `tuifile-view`, shows files in a Wayland window. It
shows text, images, PDF files, archives and other file types.

The program is in development. `docs/STATUS.md` gives the current state.

## Build

Install a stable Rust toolchain. Then run this command:

    cargo build --release

The programs are in `target/release/`.

## Install

Run this command to install the latest release in `~/.local/bin`:

    scripts/install.sh

To use a different directory, give it as the argument. The script
downloads the archive, checks the checksum and replaces the programs.
A running program continues to use the old version.

The script also installs the desktop entries and the icon in
`~/.local/share`. Then the menu of the desktop shows tuifile. The menu
starts tuifile in a Wayland window. To remove these files, run this
command:

    rm -f ~/.local/share/applications/tuifile*.desktop ~/.local/share/icons/hicolor/*/apps/tuifile.png

The script looks for a release on Gitea, then on GitHub. It uses the archive for the architecture of the computer, for example `x86_64` or `aarch64`. When no release has this archive, the script builds the programs from the source code on GitHub. This needs `git` and a Rust toolchain from rustup. The build takes some minutes.

To build from the source code yourself, run these commands in a clone:

    cargo install --locked --path crates/tuifile
    cargo install --locked --path crates/tuifile-view

Use a clone with the tags, because the tags give the version. `cargo install --git` does not get the tags.

## Configuration

The config file is `~/.config/tuifile/config.toml`. The program reads
it again when you save it. The action `edit_config` opens the file in
the editor. When the file does not exist, the action makes it with
examples. Example:

    # The editor. It has priority over VISUAL and EDITOR.
    editor = "hx"
    theme = "mocha"
    # The size of the font in the window and in the viewer.
    font_size = 18

    [keys]
    "alt+e" = "edit_config"

    [file_icons]
    "m4b" = "audio"

Put the keys such as `editor` and `font_size` before the first section,
for example `[keys]`. A key after a section header is a part of that
section.

The variable `TUIFILE_FONT_SIZE` has priority over `font_size` in the
window. The terminal mode uses the font of the terminal.

The section "Config" in `docs/PLAN.md` gives all the keys.

## Documents

| Document | Content |
|---|---|
| `docs/PLAN.md` | The architecture and the milestones. |
| `docs/STATUS.md` | The current milestone and the latest handoff. |
| `docs/glossary.md` | The terms of the project. |
| `AGENTS.md` | The rules for the agents that write the code. |

## License

MIT or Apache-2.0.

The icon tables in `crates/tuifile-core/src/icon_lsd.rs` come from lsd
(`https://github.com/lsd-rs/lsd`). lsd has the Apache 2.0 license.
