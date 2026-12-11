#!/bin/bash
# Builds Island and installs it to /Applications (replacing any older copy),
# then starts it. Safe to run again any time.
set -euo pipefail
cd "$(dirname "$0")/../.."
APP=/Applications/Island.app

./scripts/mac/make-cert.sh
npm install --no-audit --no-fund --loglevel=error
npm run tauri build -- --bundles app
BUILT=src-tauri/target/release/bundle/macos/Island.app

# Quit the running copy (it stops its Now Playing helper on the way out).
if pgrep -f "$APP/Contents/MacOS/" >/dev/null; then
  osascript -e 'tell application "Island" to quit' >/dev/null 2>&1 || true
  for _ in 1 2 3 4 5 6 7 8 9 10; do pgrep -f "$APP/Contents/MacOS/" >/dev/null || break; sleep 0.5; done
  pkill -f "$APP/Contents/MacOS/" 2>/dev/null || true
fi

rm -rf "$APP"
ditto "$BUILT" "$APP"
open "$APP"
echo "Island installed to $APP and started."
