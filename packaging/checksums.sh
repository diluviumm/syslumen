#!/usr/bin/env sh
# Print SHA256SUMS for the release assets in dist/.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

version="$(grep '^version' Cargo.toml | head -n1 | cut -d'"' -f2)"
sha256sum \
    "dist/syslumen-v${version}-x86_64-linux.tar.gz" \
    "dist/Syslumen-x86_64.AppImage" \
    docs/tour.mp4
