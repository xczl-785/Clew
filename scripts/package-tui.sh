#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
SOURCE_ROOT="$(cd -- "$SCRIPT_DIR/.." && pwd -P)"

VERSION=""
OUTPUT_DIR="$SOURCE_ROOT/dist"
SKIP_BUILD=0
ALSO_LATEST_ALIAS=0
DEBUG=0
STAGE_DIR=""
INSTALL=0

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
        --debug)
            DEBUG=1
            shift
            ;;
        --stage-dir)
            STAGE_DIR="${2:-}"
            if [[ -z "$STAGE_DIR" || "$STAGE_DIR" == --* ]]; then
                echo 'Missing value for --stage-dir.' >&2
                exit 2
            fi
            shift 2
            ;;
        --install)
            INSTALL=1
            shift
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
    esac
done

if [[ -z "$STAGE_DIR" && -z "$VERSION" ]]; then
    VERSION="$(sed -n 's/^version[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' "$SOURCE_ROOT/Cargo.toml" | head -n 1)"
fi
VERSION="${VERSION#v}"
if [[ -z "$STAGE_DIR" && -z "$VERSION" ]]; then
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

# Resolve caller-relative outputs before building from the workspace root.
case "$OUTPUT_DIR" in /*) ;; *) OUTPUT_DIR="$PWD/$OUTPUT_DIR" ;; esac
if [[ -n "$STAGE_DIR" ]]; then
    case "$STAGE_DIR" in /*) ;; *) STAGE_DIR="$PWD/$STAGE_DIR" ;; esac
    BIN_DIR="$STAGE_DIR"
else
    mkdir -p "$OUTPUT_DIR"
    STAGE_ROOT="$(mktemp -d "${TMPDIR:-/tmp}/clew-tui-package.XXXXXX")"
    trap 'rm -rf "$STAGE_ROOT"' EXIT
    BIN_DIR="$STAGE_ROOT/bin"
fi

# Stage in a subshell so the caller's cwd (and archive paths) are unchanged.
(
cd -- "$SOURCE_ROOT"
RUST_VERSION="$(rustc -vV)"
NATIVE_TARGET="$(printf '%s\n' "$RUST_VERSION" | sed -n 's/^host: //p')"
if [[ -z "$NATIVE_TARGET" ]]; then
    echo 'Could not determine native Rust target.' >&2
    exit 1
fi
PROFILE=release
if [[ "$DEBUG" -eq 1 ]]; then PROFILE=debug; fi
TARGET_DIR="$SOURCE_ROOT/target/dev-install"
ARTIFACT="$TARGET_DIR/$NATIVE_TARGET/$PROFILE/clew"
PATCH_ROOT="$SOURCE_ROOT/crates/coding-patch"
PATCH_NOTICES=(LICENSE NOTICE UPSTREAM.md)
SEATBELT_ROOT="$SOURCE_ROOT/crates/restricted-execution-seatbelt"
SEATBELT_NOTICES=(LICENSE NOTICE SOURCES.md)
REQUIRED_SOURCES=("$SOURCE_ROOT/licenses" "$SOURCE_ROOT/third_party/models-dev/LICENSE" "$SOURCE_ROOT/third_party/models-dev/provenance.json")
for DEPENDENCY in rmcp sse-stream notify png user-images google-cloud-auth; do REQUIRED_SOURCES+=("$SOURCE_ROOT/licenses/$DEPENDENCY"); done
for NOTICE in "${PATCH_NOTICES[@]}"; do REQUIRED_SOURCES+=("$PATCH_ROOT/$NOTICE"); done
case "$NATIVE_TARGET" in
    *-apple-darwin)
        for NOTICE in "${SEATBELT_NOTICES[@]}"; do REQUIRED_SOURCES+=("$SEATBELT_ROOT/$NOTICE"); done
        REQUIRED_SOURCES+=("$SEATBELT_ROOT/licenses")
        ;;
esac
for REQUIRED in "${REQUIRED_SOURCES[@]}"; do
    if [[ ! -e "$REQUIRED" ]]; then
        echo "Required staging source not found: $REQUIRED" >&2
        exit 1
    fi
done
if [[ "$SKIP_BUILD" -eq 0 ]]; then
    CARGO_ARGS=(build --locked --package clew --bin clew --target "$NATIVE_TARGET" --target-dir "$TARGET_DIR")
    if [[ "$DEBUG" -eq 0 ]]; then CARGO_ARGS+=(--release); fi
    cargo "${CARGO_ARGS[@]}"
fi
if [[ ! -f "$ARTIFACT" ]]; then
    echo "No $PROFILE artifact found: $ARTIFACT" >&2
    exit 1
fi
mkdir -p "$BIN_DIR/licenses/coding-patch" "$BIN_DIR/licenses/models-dev"
# Preserve nested notice trees, excluding macOS AppleDouble metadata.
while IFS= read -r -d '' LICENSE_PATH; do
    RELATIVE=${LICENSE_PATH#"$SOURCE_ROOT/licenses/"}
    DESTINATION="$BIN_DIR/licenses/$RELATIVE"
    mkdir -p "$(dirname -- "$DESTINATION")"
    cp -- "$LICENSE_PATH" "$DESTINATION"
done < <(find "$SOURCE_ROOT/licenses" -type f ! -name '._*' -print0)
for NOTICE in "${PATCH_NOTICES[@]}"; do cp -- "$PATCH_ROOT/$NOTICE" "$BIN_DIR/licenses/coding-patch/$NOTICE"; done
cp -- "$SOURCE_ROOT/third_party/models-dev/LICENSE" "$SOURCE_ROOT/third_party/models-dev/provenance.json" "$BIN_DIR/licenses/models-dev/"
case "$NATIVE_TARGET" in
    *-apple-darwin)
        DESTINATION="$BIN_DIR/licenses/restricted-execution-seatbelt"
        mkdir -p "$DESTINATION"
        for NOTICE in "${SEATBELT_NOTICES[@]}"; do cp -- "$SEATBELT_ROOT/$NOTICE" "$DESTINATION/$NOTICE"; done
        while IFS= read -r -d '' LICENSE_PATH; do
            RELATIVE=${LICENSE_PATH#"$SEATBELT_ROOT/licenses/"}
            LICENSE_DESTINATION="$DESTINATION/licenses/$RELATIVE"
            mkdir -p "$(dirname -- "$LICENSE_DESTINATION")"
            cp -- "$LICENSE_PATH" "$LICENSE_DESTINATION"
        done < <(find "$SEATBELT_ROOT/licenses" -type f ! -name '._*' -print0)
        ;;
esac
cp -- "$ARTIFACT" "$BIN_DIR/clew"
chmod 755 "$BIN_DIR/clew"
)

if [[ -n "$STAGE_DIR" ]]; then
    echo "Staged Clew TUI to: $BIN_DIR"
    exit 0
fi

ARCHIVE_NAME="clew-${VERSION}-${PLATFORM}-${ARCH}.tar.gz"
ARCHIVE_PATH="$OUTPUT_DIR/$ARCHIVE_NAME"
tar -C "$BIN_DIR" -czf "$ARCHIVE_PATH" .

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

if [[ "$INSTALL" -eq 1 ]]; then
    bash "$SCRIPT_DIR/install.sh" --archive "$ARCHIVE_PATH"
fi
