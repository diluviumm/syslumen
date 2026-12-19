#!/usr/bin/env sh
# Build a portable tarball for a GitHub release.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

version="$(grep '^version' Cargo.toml | head -n1 | cut -d'"' -f2)"
name="syslumen-v${version}-x86_64-linux"
out="dist/$name"

cargo build --release
rm -rf "$out"
mkdir -p "$out"
cp target/release/syslumen "$out/"
cp assets/syslumen.desktop assets/syslumen.png "$out/"
cp docs/syslumen.1 "$out/"
cp README.md README.id.md LICENSE CHANGELOG.md "$out/"
cp docs/configuration.md "$out/"

tar -C dist -czf "dist/$name.tar.gz" "$name"
echo "dist/$name.tar.gz"
