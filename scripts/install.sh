#!/bin/sh
# Download the latest release of tuifile and install it.
#
# Usage: scripts/install.sh [DIR]
# DIR is the install directory. The default is ~/.local/bin.
set -eu

REPO="https://git.hemmalab.se/api/v1/repos/scuttle/tuifile"
DIR="${1:-$HOME/.local/bin}"

for tool in curl tar sha256sum python3; do
    command -v "$tool" >/dev/null || { echo "error: $tool is necessary" >&2; exit 1; }
done

tag=$(curl -fsSL "$REPO/releases/latest" |
    python3 -c 'import json,sys; print(json.load(sys.stdin)["tag_name"])')
version=${tag#v}
archive="tuifile-$version-x86_64-linux.tar.gz"
url="https://git.hemmalab.se/scuttle/tuifile/releases/download/$tag/$archive"

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "Download $tag"
curl -fsSL -o "$tmp/$archive" "$url"
curl -fsSL -o "$tmp/$archive.sha256" "$url.sha256"
(cd "$tmp" && sha256sum -c --quiet "$archive.sha256")
tar -xzf "$tmp/$archive" -C "$tmp"

mkdir -p "$DIR"
for bin in tuifile tuifile-view; do
    # Write a temporary file, then rename it. A running program keeps
    # the old file.
    install -m 0755 "$tmp/tuifile-$version/$bin" "$DIR/.$bin.new"
    mv -f "$DIR/.$bin.new" "$DIR/$bin"
done

echo "Installed $tag in $DIR"
"$DIR/tuifile" --version || true
