#!/bin/bash
set -euo pipefail
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
cd "$(dirname "$0")/.."
[[ "$(uname -m)" == arm64 ]] || { echo "Build para Mac Apple Silicon." >&2; exit 1; }
base=/opt/homebrew/Cellar/rclone/1.75.2
[[ -x "$base/bin/rclone" && -f "$base/COPYING" ]] || { echo "Instale rclone 1.75.2 com Homebrew." >&2; exit 1; }
mkdir -p src-tauri/binaries
install -m 755 "$base/bin/rclone" src-tauri/binaries/rclone-aarch64-apple-darwin
install -m 644 "$base/COPYING" src-tauri/binaries/rclone-LICENSE.txt
npm run tauri -- build --config src-tauri/tauri.dmg.json --bundles app,dmg --ci
