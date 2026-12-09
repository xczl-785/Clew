#!/usr/bin/env bash
set -uo pipefail

for p in "$HOME/.cargo/bin" "/opt/homebrew/bin" "/usr/local/bin"; do
    if [[ -d "$p" && ":$PATH:" != *":$p:"* ]]; then
        export PATH="$p:$PATH"
    fi
done

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd -P)"
bash "$SCRIPT_DIR/scripts/package-tui.sh" --also-latest-alias --install "$@"
package_result=$?

if [[ "$package_result" -eq 0 ]]; then
    echo "Clew TUI packaging and local installation completed. Default archives: \"$SCRIPT_DIR/dist\"."
else
    echo "Clew TUI packaging or local installation failed. Any completed archives are retained. See above." >&2
fi

echo
read -r -p "Press Enter to close..." _
exit "$package_result"
