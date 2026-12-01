#!/bin/sh
# Download the latest release of tuifile and install it. If no release
# has an archive for this architecture, build tuifile from the source
# code on GitHub.
#
# Usage: scripts/install.sh [DIR]
# DIR is the install directory. The default is ~/.local/bin.
set -eu

# The API URLs of the latest release, in the order of the search.
RELEASES="https://git.hemmalab.se/api/v1/repos/scuttle/tuifile/releases/latest
https://api.github.com/repos/ScuttleSE/tuifile/releases/latest"
SOURCE="https://github.com/ScuttleSE/tuifile"
DIR="${1:-$HOME/.local/bin}"

for tool in curl tar sha256sum python3; do
    command -v "$tool" >/dev/null || { echo "error: $tool is necessary" >&2; exit 1; }
done

arch=$(uname -m)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Show the tag and the URL of the archive for this architecture in the
# release at the API URL $1. Return 1 when there is no such archive.
find_archive() {
    curl -fsL --connect-timeout 10 "$1" 2>/dev/null | python3 -c '
import json, sys
release = json.load(sys.stdin)
tag = release["tag_name"]
name = "tuifile-%s-%s-linux.tar.gz" % (tag.lstrip("v"), sys.argv[1])
urls = [a["browser_download_url"] for a in release.get("assets", []) if a["name"] == name]
if not urls:
    sys.exit(1)
print(tag, urls[0])
' "$arch" 2>/dev/null
}

# Download the archive and extract it. Set bin to the directory with
# the programs. Return 1 when no release has an archive.
download() {
    for api in $RELEASES; do
        host=$(echo "$api" | cut -d/ -f3)
        if found=$(find_archive "$api"); then
            break
        fi
        echo "No release for $arch on $host."
    done
    [ -n "${found:-}" ] || return 1
    tag=${found%% *}
    url=${found#* }
    archive=${url##*/}

    echo "Download $tag from $host"
    curl -fsSL -o "$tmp/$archive" "$url" || return 1
    curl -fsSL -o "$tmp/$archive.sha256" "$url.sha256" || return 1
    # A bad checksum is an error. Do not build from the source code.
    (cd "$tmp" && sha256sum -c --quiet "$archive.sha256") || exit 1
    tar -xzf "$tmp/$archive" -C "$tmp" || return 1
    bin="$tmp/tuifile-${tag#v}"
    assets="$bin/assets"
}

# Show the commands that build tuifile from the source code by hand.
show_manual() {
    echo "To build tuifile yourself, install Rust with rustup. Then run these commands:" >&2
    echo "    git clone $SOURCE && cd tuifile" >&2
    echo "    cargo install --locked --path crates/tuifile" >&2
    echo "    cargo install --locked --path crates/tuifile-view" >&2
}

# Ask a question with the answer yes or no. Read the answer from the
# terminal, because the script can come through stdin. Without a
# terminal, use the default answer: yes. Return 1 for no.
confirm() {
    printf '%s [Y/n] ' "$1"
    answer=
    { read -r answer </dev/tty; } 2>/dev/null || echo
    case $answer in
        [nN]*) return 1 ;;
    esac
}

# Build the programs from a clone of the source code. Use a clone,
# because "cargo install --git" does not get the tags that give the
# version. Set bin to the directory with the programs.
build() {
    # rustup puts cargo in this directory.
    PATH="$PATH:$HOME/.cargo/bin"
    for tool in git cargo; do
        if ! command -v "$tool" >/dev/null; then
            echo "error: $tool is necessary to build from the source code." >&2
            show_manual
            exit 1
        fi
    done
    echo "No release has an archive for $arch, or the release is not available from this computer."
    if ! confirm "Build tuifile from the source code? The build takes some minutes."; then
        echo "Nothing is installed." >&2
        show_manual
        exit 1
    fi
    echo "Build from $SOURCE"
    git clone --quiet "$SOURCE" "$tmp/src"
    (cd "$tmp/src" && cargo build --release --locked -p tuifile -p tuifile-view)
    bin="$tmp/src/target/release"
    assets="$tmp/src/assets"
}

# Install the desktop entry and the icons from $assets in the XDG data
# directory. Older versions have no assets.
install_desktop() {
    [ -f "$assets/tuifile.desktop" ] || return 0
    data="${XDG_DATA_HOME:-$HOME/.local/share}"
    for icon in "$assets"/icons/tuifile-*.png; do
        size=${icon##*-}
        size=${size%.png}
        dest="$data/icons/hicolor/${size}x$size/apps"
        mkdir -p "$dest"
        install -m 0644 "$icon" "$dest/.tuifile.png.new"
        mv -f "$dest/.tuifile.png.new" "$dest/tuifile.png"
    done
    # DIR is not always in the PATH of the desktop session.
    mkdir -p "$data/applications"
    entry="$data/applications/tuifile.desktop"
    TUIFILE_BIN="$(cd "$DIR" && pwd)/tuifile" awk '
        /^Exec=/ {
            bin = ENVIRON["TUIFILE_BIN"]
            gsub(/[\\"`$]/, "\\\\&", bin)
            print "Exec=\"" bin "\" %F"
            next
        }
        { print }
    ' "$assets/tuifile.desktop" > "$entry.new"
    chmod 0644 "$entry.new"
    mv -f "$entry.new" "$entry"
    # A new cache can hide icons that other programs install later.
    if [ -f "$data/icons/hicolor/icon-theme.cache" ] &&
        command -v gtk-update-icon-cache >/dev/null; then
        gtk-update-icon-cache -q -t "$data/icons/hicolor" || true
    fi
    if command -v update-desktop-database >/dev/null; then
        update-desktop-database -q "$data/applications" || true
    fi
}

if ! download; then
    build
fi

mkdir -p "$DIR"
for name in tuifile tuifile-view; do
    # Write a temporary file, then rename it. A running program keeps
    # the old file.
    install -m 0755 "$bin/$name" "$DIR/.$name.new"
    mv -f "$DIR/.$name.new" "$DIR/$name"
done
install_desktop

echo "Installed tuifile in $DIR"
"$DIR/tuifile" --version || true
