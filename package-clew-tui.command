#!/usr/bin/env bash
set -uo pipefail

for p in "$HOME/.cargo/bin" "/opt/homebrew/bin" "/usr/local/bin"; do
    if [[ -d "$p" && ":$PATH:" != *":$p:"* ]]; then
        export PATH="$p:$PATH"
    fi
done

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
bash "$SCRIPT_DIR/scripts/package-tui.sh" --also-latest-alias "$@"
package_result=$?

if [[ "$package_result" -eq 0 ]]; then
    echo "The Clew TUI archive is in \"$SCRIPT_DIR/dist\"."
else
    echo "Packaging Clew TUI failed. See the output above." >&2
fi

echo
read -r -p "Press Enter to close..." _
exit "$package_result"
