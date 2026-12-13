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

# Stage the files in a private temp dir first: root can't read files under
# TCC-protected folders (~/Desktop, ~/Documents, ~/Downloads).
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
cp "$ROOT/target/release/exitguardd" "$STAGE/exitguardd"
cp "$PLIST_SRC" "$STAGE/$LABEL.plist"

# Stop the old job first and wait for it to go away: overwriting a running
# signed binary in place breaks its cached code signature (SIGKILL on exec),
# and bootstrapping right after bootout races.
sudo launchctl bootout "system/$LABEL" 2>/dev/null || true
for _ in $(seq 1 50); do
  sudo launchctl print "system/$LABEL" >/dev/null 2>&1 || break
  sleep 0.1
done

sudo install -d -o root -g wheel -m 0755 "/Library/PrivilegedHelperTools"
sudo install -m 0755 -o root -g wheel "$STAGE/exitguardd" "$BIN_DST"
sudo install -m 0644 -o root -g wheel "$STAGE/$LABEL.plist" "$PLIST_DST"

sudo launchctl bootstrap system "$PLIST_DST"
echo "Installed. Check: sudo launchctl print system/$LABEL | grep state"
