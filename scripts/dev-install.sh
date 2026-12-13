#!/bin/bash
# Builds exitguardd (release) and installs it as a launchd daemon.
# Run as: ./scripts/dev-install.sh   (uses sudo where needed)
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LABEL="com.exitguard.daemon"
BIN_DST="/Library/PrivilegedHelperTools/$LABEL"
PLIST_SRC="$ROOT/crates/daemon/launchd/$LABEL.plist"
PLIST_DST="/Library/LaunchDaemons/$LABEL.plist"

cd "$ROOT"
cargo build --release -p exitguardd

sudo install -d -o root -g wheel -m 0755 "/Library/PrivilegedHelperTools"
sudo cp "$ROOT/target/release/exitguardd" "$BIN_DST"
sudo chown root:wheel "$BIN_DST"
sudo chmod 0755 "$BIN_DST"
sudo cp "$PLIST_SRC" "$PLIST_DST"
sudo chown root:wheel "$PLIST_DST"
sudo chmod 0644 "$PLIST_DST"

sudo launchctl bootout "system/$LABEL" 2>/dev/null || true
sudo launchctl bootstrap system "$PLIST_DST"
echo "Installed. Check: sudo launchctl print system/$LABEL | grep state"
