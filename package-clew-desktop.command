#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "$0")"
export PATH="$HOME/.cargo/bin:$PATH:/opt/homebrew/bin:/usr/local/bin"
[[ "$(uname -s)" == Darwin ]] || { echo "Run this script on macOS." >&2; exit 1; }
target="$(rustc -vV | sed -n 's/^host: //p')"
case "$target" in
    aarch64-apple-darwin) arch=arm64 ;;
    x86_64-apple-darwin) arch=x64 ;;
    *) echo "Unsupported Rust host: $target" >&2; exit 1 ;;
esac

mkdir -p dist
stage="$(mktemp -d "$PWD/dist/.clew-rune.XXXXXX")"
trap 'rm -rf "$stage"' EXIT
app="$stage/Clew Rune.app"
bin="$app/Contents/MacOS"
resources="$app/Contents/Resources"
mkdir -p "$bin"
bash scripts/package-tui.sh --stage-dir "$resources"
mv "$resources/clew" "$bin/"
cp LICENSE THIRD_PARTY_NOTICES.md "$resources/"

# Resolve the spike's pinned toolchain from its own workspace.
(
    cd desktop-rune
    cargo build --locked --release --bin clew-desktop-rune --target "$target" --target-dir target
    cp "target/$target/release/clew-desktop-rune" "$bin/"
    rune="$(cargo metadata --locked --format-version 1 --filter-platform "$target" | python3 -c '
import json, pathlib, sys
manifest = next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"] == "rune")
print(pathlib.Path(manifest).parents[2])
')"
    mkdir -p "$resources/licenses/rune"
    cp "$rune/LICENSE" "$rune/THIRD_PARTY_NOTICES.md" "$resources/licenses/rune/"
)
version="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' desktop-rune/Cargo.toml | head -1)"
: "${version:?Missing Rune package version}"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
    <key>CFBundleExecutable</key><string>clew-desktop-rune</string>
    <key>CFBundleIdentifier</key><string>local.clew.desktop.rune</string>
    <key>CFBundleName</key><string>Clew Rune</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST

# Local ad-hoc signing only. Sign the nested helper first.
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$bin/clew"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
zip="clew-rune-macos-$arch.zip"
ditto -c -k --keepParent "$app" "$stage/$zip"
mv -f "$stage/$zip" "dist/$zip"
echo "Portable app: $PWD/dist/$zip"
