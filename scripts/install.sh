#!/bin/sh
# Installs the latest release of Portreeve.
#
#   curl -fsSL https://raw.githubusercontent.com/mVabo/Portreeve/main/scripts/install.sh | sh
#
# macOS: /Applications/Portreeve.app (or ~/Applications if that is not writable).
# Linux: ~/.local/bin/portreeve, with a menu entry and icon under ~/.local/share.
set -eu
base=https://github.com/mVabo/Portreeve/releases/latest/download
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

# Downloads $1 and checks it against the release's list of checksums.
fetch() {
    echo "Downloading $1..."
    curl -fsSL "$base/$1" -o "$tmp/$1"
    curl -fsSL "$base/SHA256SUMS" -o "$tmp/SHA256SUMS"
    want=$(awk -v f="$1" '$2 == f { print $1 }' "$tmp/SHA256SUMS")
    if command -v sha256sum >/dev/null 2>&1; then
        have=$(sha256sum "$tmp/$1" | awk '{ print $1 }')
    else
        have=$(shasum -a 256 "$tmp/$1" | awk '{ print $1 }')
    fi
    if [ -z "$want" ] || [ "$want" != "$have" ]; then
        echo "The download does not match its checksum; nothing was installed." >&2
        exit 1
    fi
}

case "$(uname -s)" in
Darwin)
    fetch Portreeve-macos.zip
    ditto -x -k "$tmp/Portreeve-macos.zip" "$tmp"
    dest=/Applications
    [ -w "$dest" ] || { dest="$HOME/Applications"; mkdir -p "$dest"; }
    rm -rf "$dest/Portreeve.app"
    mv "$tmp/Portreeve.app" "$dest/Portreeve.app"
    echo "Installed $dest/Portreeve.app"
    ;;
Linux)
    case "$(uname -m)" in
    x86_64 | amd64) arch=x86_64 ;;
    aarch64 | arm64) arch=aarch64 ;;
    *) echo "No download for $(uname -m); build from source instead." >&2; exit 1 ;;
    esac
    name=portreeve-linux-$arch
    fetch "$name.tar.gz"
    tar -xzf "$tmp/$name.tar.gz" -C "$tmp"
    data=${XDG_DATA_HOME:-$HOME/.local/share}
    mkdir -p "$HOME/.local/bin" "$data/applications" "$data/icons/hicolor/256x256/apps"
    install -m 755 "$tmp/$name/portreeve" "$HOME/.local/bin/portreeve"
    install -m 644 "$tmp/$name/portreeve.png" "$data/icons/hicolor/256x256/apps/portreeve.png"
    sed "s|^Exec=.*|Exec=$HOME/.local/bin/portreeve|" "$tmp/$name/portreeve.desktop" \
        > "$data/applications/portreeve.desktop"
    echo "Installed $HOME/.local/bin/portreeve"
    missing=$(ldd "$HOME/.local/bin/portreeve" 2>/dev/null | awk '/not found/ { print $1 }' | tr '\n' ' ')
    if [ -n "$missing" ]; then
        echo "These system libraries are missing; install them from your distribution: $missing"
    fi
    case ":$PATH:" in
    *":$HOME/.local/bin:"*) ;;
    *) echo "Add $HOME/.local/bin to your PATH to start it by name." ;;
    esac
    ;;
*)
    echo "This script installs on macOS and Linux. On Windows, run scripts/install.ps1 in PowerShell." >&2
    exit 1
    ;;
esac
