#!/usr/bin/env bash
set -euo pipefail

VERSION="latest"
REPO="xczl-785/Clew"
INSTALL_DIR="${HOME}/.clew/bin"
ARCHIVE=""

while [[ $# -gt 0 ]]; do
    case "$1" in
        --version)
            VERSION="${2:-}"
            shift 2
            ;;
        --repo)
            REPO="${2:-}"
            shift 2
            ;;
        --install-dir)
            INSTALL_DIR="${2:-}"
            shift 2
            ;;
        --archive)
            ARCHIVE="${2:-}"
            shift 2
            ;;
        -h|--help)
            echo "Usage: install.sh [--version latest|vX.Y.Z] [--repo owner/repo] [--install-dir DIR] [--archive FILE]"
            exit 0
            ;;
        *)
            echo "Unknown option: $1" >&2
            exit 2
            ;;
    esac
done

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
    *)             echo "Unsupported architecture: $ARCH_NAME" >&2; exit 1 ;;
esac

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/clew-install.XXXXXX")"
trap 'rm -rf "$WORK_DIR"' EXIT

ARCHIVE_PATH=""
EXPECTED_HASH=""

if [[ -n "$ARCHIVE" ]]; then
    if [[ ! -f "$ARCHIVE" ]]; then
        echo "Local archive not found: $ARCHIVE" >&2
        exit 1
    fi
    ARCHIVE_PATH="$ARCHIVE"
    if [[ -f "${ARCHIVE}.sha256" ]]; then
        EXPECTED_HASH="$(awk '{print $1}' "${ARCHIVE}.sha256" | head -n 1)"
    fi
    echo "Installing Clew TUI from local archive: $ARCHIVE_PATH"
else
    if [[ "$VERSION" == "latest" ]]; then
        ASSET_NAME="clew-${PLATFORM}-${ARCH}.tar.gz"
        BASE_URL="https://github.com/${REPO}/releases/latest/download"
    else
        CLEAN_VER="${VERSION#v}"
        TAG="v${CLEAN_VER}"
        ASSET_NAME="clew-${CLEAN_VER}-${PLATFORM}-${ARCH}.tar.gz"
        BASE_URL="https://github.com/${REPO}/releases/download/${TAG}"
    fi
    ARCHIVE_URL="${BASE_URL}/${ASSET_NAME}"
    SHA_URL="${ARCHIVE_URL}.sha256"
    ARCHIVE_PATH="${WORK_DIR}/${ASSET_NAME}"

    echo "Downloading ${ARCHIVE_URL} ..."
    curl -fLsS "$ARCHIVE_URL" -o "$ARCHIVE_PATH"
    if curl -fLsS "$SHA_URL" -o "${ARCHIVE_PATH}.sha256" 2>/dev/null; then
        EXPECTED_HASH="$(awk '{print $1}' "${ARCHIVE_PATH}.sha256" | head -n 1)"
    else
        echo "Warning: could not download checksum (${SHA_URL}); skipping SHA256 verification." >&2
    fi
fi

if [[ -n "$EXPECTED_HASH" ]]; then
    if command -v shasum >/dev/null 2>&1; then
        ACTUAL_HASH="$(shasum -a 256 "$ARCHIVE_PATH" | awk '{print $1}')"
    else
        ACTUAL_HASH="$(sha256sum "$ARCHIVE_PATH" | awk '{print $1}')"
    fi
    if [[ "$ACTUAL_HASH" != "$EXPECTED_HASH" ]]; then
        echo "SHA256 mismatch! Expected ${EXPECTED_HASH}, got ${ACTUAL_HASH}." >&2
        exit 1
    fi
    echo "Verified SHA256: ${ACTUAL_HASH}"
fi

EXTRACT_DIR="${WORK_DIR}/extract"
mkdir -p "$EXTRACT_DIR"
tar -xzf "$ARCHIVE_PATH" -C "$EXTRACT_DIR"

if [[ ! -f "${EXTRACT_DIR}/clew" ]]; then
    echo "Archive is missing clew binary." >&2
    exit 1
fi

mkdir -p "$INSTALL_DIR"
if [[ -d "${EXTRACT_DIR}/licenses" ]]; then
    rm -rf "${INSTALL_DIR}/licenses"
    cp -R "${EXTRACT_DIR}/licenses" "${INSTALL_DIR}/licenses"
fi

STAGED_BIN="${INSTALL_DIR}/.clew.tmp.$$"
cp -f "${EXTRACT_DIR}/clew" "$STAGED_BIN"
chmod +x "$STAGED_BIN"
mv -f "$STAGED_BIN" "${INSTALL_DIR}/clew"

echo "Installed Clew TUI to: ${INSTALL_DIR}/clew"
if [[ ":${PATH}:" != *":${INSTALL_DIR}:"* ]]; then
    echo
    echo "Add Clew to your PATH (for example in ~/.zshrc or ~/.bashrc):"
    echo "  export PATH=\"${INSTALL_DIR}:\$PATH\""
fi
