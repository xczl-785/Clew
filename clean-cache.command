#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
TARGET_DIR="$SCRIPT_DIR/CodebaseAgent/target"
DEV_INSTALL_DIR="$TARGET_DIR/dev-install"
NON_INTERACTIVE=0
MODE=""

case "${1:-}" in
    "")
        ;;
    --status)
        NON_INTERACTIVE=1
        MODE="status"
        ;;
    --keep-packaging)
        NON_INTERACTIVE=1
        MODE="1"
        ;;
    --all)
        NON_INTERACTIVE=1
        MODE="2"
        ;;
    *)
        echo "Usage: $(basename "$0") [--status | --keep-packaging | --all]" >&2
        exit 2
        ;;
esac

dir_size_kb() {
    local dir="$1"
    if [[ -d "$dir" ]]; then
        du -sk "$dir" 2>/dev/null | awk '{print $1}'
    else
        echo 0
    fi
}

kb_to_gb() {
    awk -v kb="$1" 'BEGIN { printf "%.3f", kb / 1048576 }'
}

show_usage() {
    local total_kb pkg_kb other_kb
    total_kb="$(dir_size_kb "$TARGET_DIR")"
    pkg_kb="$(dir_size_kb "$DEV_INSTALL_DIR")"
    if (( total_kb > pkg_kb )); then
        other_kb=$(( total_kb - pkg_kb ))
    else
        other_kb=0
    fi
    echo "  target total       : $(kb_to_gb "$total_kb") GB"
    echo "  target/dev-install : $(kb_to_gb "$pkg_kb") GB (used by package-codebaseagent.command)"
    echo "  other caches       : $(kb_to_gb "$other_kb") GB (debug/tests/temp)"
}

finish() {
    if [[ "$NON_INTERACTIVE" -eq 0 ]]; then
        echo
        read -r -p "Press Enter to close..." _
    fi
}

echo "========================================================"
echo " CodebaseAgent Build Cache Cleaner"
echo "========================================================"
show_usage

if [[ "$MODE" == "status" ]]; then
    exit 0
fi

if [[ ! -d "$TARGET_DIR" ]]; then
    echo "Nothing to clean. \"$TARGET_DIR\" does not exist."
    finish
    exit 0
fi

if [[ "$NON_INTERACTIVE" -eq 0 ]]; then
    echo
    echo "Choose cleanup mode:"
    echo "  [1] Clean debug/test/temp caches ONLY (keep target/dev-install for fast packaging)"
    echo "  [2] Clean ENTIRE CodebaseAgent/target (including dev-install; next package rebuilds release)"
    echo "  [3] Cancel"
    echo
    read -r -p "Enter choice (1/2/3): " choice
    case "$choice" in
        1) MODE="1" ;;
        2) MODE="2" ;;
        *)
            echo "Cancelled."
            finish
            exit 0
            ;;
    esac
fi

echo
if [[ "$MODE" == "1" ]]; then
    echo "Cleaning non-packaging caches in \"$TARGET_DIR\"..."
    shopt -s dotglob nullglob
    for entry in "$TARGET_DIR"/*; do
        name="$(basename "$entry")"
        if [[ "$name" != "dev-install" ]]; then
            echo "  Removing: $name"
            rm -rf -- "$entry"
        fi
    done
    shopt -u dotglob nullglob
elif [[ "$MODE" == "2" ]]; then
    echo "Cleaning ENTIRE \"$TARGET_DIR\"..."
    rm -rf -- "$TARGET_DIR"
fi

echo
echo "Cleanup finished. Current usage:"
show_usage
finish
