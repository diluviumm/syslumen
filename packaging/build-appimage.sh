#!/usr/bin/env sh
# Build a portable AppImage. Downloads appimagetool into the cache on first use.
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

cache="${XDG_CACHE_HOME:-$HOME/.cache}/syslumen"
tool="$cache/appimagetool-x86_64.AppImage"
tool_dir="$cache/appimagetool"

if [ ! -x "$tool_dir/AppRun" ]; then
    mkdir -p "$cache"
    if [ ! -f "$tool" ]; then
        echo "downloading appimagetool..."
        curl -fsSL -o "$tool" \
            "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
        chmod +x "$tool"
    fi
    ( cd "$cache" && rm -rf squashfs-root && "$tool" --appimage-extract >/dev/null )
    rm -rf "$tool_dir"
    mv "$cache/squashfs-root" "$tool_dir"
fi

cargo build --release

appdir="$cache/Syslumen.AppDir"
rm -rf "$appdir"
mkdir -p "$appdir"
cp target/release/syslumen assets/syslumen.desktop assets/syslumen.png "$appdir/"
cat > "$appdir/AppRun" <<'EOF'
#!/bin/sh
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/syslumen" "$@"
EOF
chmod +x "$appdir/AppRun"

mkdir -p dist
ARCH=x86_64 "$tool_dir/AppRun" "$appdir" "$PWD/dist/Syslumen-x86_64.AppImage"
echo "dist/Syslumen-x86_64.AppImage"
