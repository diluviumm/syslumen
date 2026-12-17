#!/usr/bin/env sh
# Install Syslumen for the current user (or PREFIX=/usr/local with sudo).
set -eu

prefix="${PREFIX:-$HOME/.local}"
root="$(cd "$(dirname "$0")/.." && pwd)"

cd "$root"
cargo build --release

install -Dm755 target/release/syslumen "$prefix/bin/syslumen"
install -Dm644 assets/syslumen.png "$prefix/share/icons/hicolor/256x256/apps/syslumen.png"
install -Dm644 assets/syslumen.desktop "$prefix/share/applications/syslumen.desktop"
install -Dm644 docs/syslumen.1 "$prefix/share/man/man1/syslumen.1"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$prefix/share/applications" || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "$prefix/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Installed Syslumen to $prefix"
