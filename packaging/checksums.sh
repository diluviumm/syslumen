#!/usr/bin/env sh
# Print SHA256SUMS for the release assets, using bare file names so the file
# verifies with `sha256sum -c SHA256SUMS` in the download directory.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

version="$(grep '^version' Cargo.toml | head -n1 | cut -d'"' -f2)"
( cd dist && sha256sum "syslumen-v${version}-x86_64-linux.tar.gz" "Syslumen-x86_64.AppImage" )
( cd docs && sha256sum tour.mp4 )
