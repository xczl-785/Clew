#!/usr/bin/env bash
set -uo pipefail

# Ensure common macOS tool paths are available when double-clicked from Finder.
for p in "$HOME/.cargo/bin" "/opt/homebrew/bin" "/usr/local/bin"; do
    if [[ -d "$p" && ":$PATH:" != *":$p:"* ]]; then
        export PATH="$p:$PATH"
    fi
done

# Keep explicit proxies; otherwise use the local proxy normally used for packaging.
if [[ -z "${HTTP_PROXY:-}" && -n "${HTTPS_PROXY:-}" ]]; then
    export HTTP_PROXY="$HTTPS_PROXY"
fi
if [[ -z "${HTTP_PROXY:-}" && -n "${http_proxy:-}" ]]; then
    export HTTP_PROXY="$http_proxy"
fi
if [[ -z "${HTTP_PROXY:-}" ]]; then
    export HTTP_PROXY="http://127.0.0.1:7890"
fi
if [[ -z "${HTTPS_PROXY:-}" ]]; then
    export HTTPS_PROXY="${https_proxy:-$HTTP_PROXY}"
fi
export ELECTRON_GET_USE_PROXY=1

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
DESKTOP_DIR="$SCRIPT_DIR/CodebaseAgent/desktop"

if ! cd -- "$DESKTOP_DIR"; then
    echo "Could not open the CodebaseAgent desktop directory." >&2
    read -r -p "Press Enter to close..." _
    exit 1
fi

package_result=0
if ! npm ci; then
    package_result=$?
elif ! npm run package:dir; then
    package_result=$?
fi

if [[ "$package_result" -eq 0 ]]; then
    echo "The macOS app bundle is in \"$PWD/release\"."
else
    echo "Packaging failed. See the output above." >&2
fi

echo
read -r -p "Press Enter to close..." _
exit "$package_result"
