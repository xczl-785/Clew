#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
SOURCE_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd -P)"

VERSION=""
OUTPUT_DIR="$SOURCE_ROOT/dist"
SKIP_BUILD=0
ALSO_LATEST_ALIAS=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --version)
            VERSION="${2:-}"
            shift 2
            ;;
        --output-dir)
            OUTPUT_DIR="${2:-}"
            shift 2
            ;;
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        --also-latest-alias)
            ALSO_LATEST_ALIAS=1
            shift
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
    esac
done

if [[ -z "$VERSION" ]]; then
    VERSION="$(sed -n 's/^version[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$SOURCE_ROOT/Cargo.toml" | head -n 1)"
fi
VERSION="${VERSION#v}"
if [[ -z "$VERSION" ]]; then
    echo "Could not determine version from Cargo.toml." >&2
    exit 1
fi

OS_NAME="$(uname -s)"
ARCH_NAME="$(uname -m)"
case "$OS_NAME" in
    Darwin) PLATFORM="macos" ;;
    Linux)  PLATFORM="linux" ;;
    *)      echo "Unsupported OS: $OS_NAME" >&2; exit 1 ;;
esac
case "$ARCH_NAME" in
    arm64|aarch64) ARCH="arm64" ;;
    x86_64|amd64)  ARCH="x64" ;;
    *)             echo "Unsupported arch: $ARCH_NAME" >&2; exit 1 ;;
esac

mkdir -p "$OUTPUT_DIR"
STAGE_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/clew-tui-package.XXXXXX")"
trap 'rm -rf "$STAGE_ROOT"' EXIT

INSTALL_ARGS=(--release --install-root "$STAGE_ROOT")
if [[ "$SKIP_BUILD" -eq 1 ]]; then
    INSTALL_ARGS+=(--skip-build)
fi
bash "$SCRIPT_DIR/dev-install.sh" "${INSTALL_ARGS[@]}"

if [[ ! -x "$STAGE_ROOT/bin/clew" ]]; then
    echo "Staged clew binary not found." >&2
    exit 1
fi

ARCHIVE_NAME="clew-${VERSION}-${PLATFORM}-${ARCH}.tar.gz"
ARCHIVE_PATH="$OUTPUT_DIR/$ARCHIVE_NAME"
tar -C "$STAGE_ROOT/bin" -czf "$ARCHIVE_PATH" .

if command -v shasum >/dev/null 2>&1; then
    HASH="$(shasum -a 256 "$ARCHIVE_PATH" | awk '{print $1}')"
else
    HASH="$(sha256sum "$ARCHIVE_PATH" | awk '{print $1}')"
fi
printf '%s  %s\n' "$HASH" "$ARCHIVE_NAME" > "${ARCHIVE_PATH}.sha256"

echo "Packaged TUI archive: $ARCHIVE_PATH"
echo "SHA256: $HASH"

if [[ "$ALSO_LATEST_ALIAS" -eq 1 ]]; then
    ALIAS_NAME="clew-${PLATFORM}-${ARCH}.tar.gz"
    ALIAS_PATH="$OUTPUT_DIR/$ALIAS_NAME"
    cp -f "$ARCHIVE_PATH" "$ALIAS_PATH"
    printf '%s  %s\n' "$HASH" "$ALIAS_NAME" > "${ALIAS_PATH}.sha256"
    echo "Updated latest alias: $ALIAS_PATH"
fi
