#!/bin/sh
set -eu

repo="zHolyWhite/NetFiler"
version="${NETFILES_VERSION:-latest}"

say() {
    printf '%s\n' "$*"
}

fail() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

need() {
    command -v "$1" >/dev/null 2>&1
}

fetch() {
    if need curl; then
        curl -fsSL "$1" -o "$2"
    elif need wget; then
        wget -q "$1" -O "$2"
    else
        fail "curl or wget is required"
    fi
}

[ "$(uname -s)" = "Linux" ] || fail "this installer is for Linux; on Windows use install.ps1"

case "$(uname -m)" in
    x86_64 | amd64) target="x86_64-unknown-linux-gnu" ;;
    aarch64 | arm64) target="aarch64-unknown-linux-gnu" ;;
    *) fail "no prebuilt binary for $(uname -m); build it with: cargo install --git https://github.com/$repo netfiles --locked" ;;
esac

if [ "$(id -u)" -eq 0 ]; then
    bin_dir="${NETFILES_BIN_DIR:-/usr/local/bin}"
    sudo=""
else
    bin_dir="${NETFILES_BIN_DIR:-$HOME/.local/bin}"
    sudo="sudo"
fi

if [ "$version" = "latest" ]; then
    url="https://github.com/$repo/releases/latest/download/netfiles-$target.tar.gz"
else
    url="https://github.com/$repo/releases/download/$version/netfiles-$target.tar.gz"
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

say "Downloading $url"
fetch "$url" "$work/netfiles.tar.gz" || fail "download failed"
tar -xzf "$work/netfiles.tar.gz" -C "$work"
mkdir -p "$bin_dir"
install -m 0755 "$work/netfiles" "$bin_dir/netfiles"
say "Installed $bin_dir/netfiles"

if ! need fusermount3 && ! need fusermount; then
    if need apt-get; then
        say "Installing fuse3, needed to mount shares"
        $sudo apt-get install -y fuse3 >/dev/null || say "Install fuse3 by hand to mount shares: sudo apt install fuse3"
    else
        say "Install FUSE 3 (package fuse3) to mount shares"
    fi
fi

case ":$PATH:" in
    *":$bin_dir:"*) ;;
    *) say "Add $bin_dir to your PATH, for example: echo 'export PATH=\"$bin_dir:\$PATH\"' >> ~/.profile" ;;
esac

"$bin_dir/netfiles" init
