#!/bin/bash
set -euo pipefail
dmg="${1:?Informe o caminho do DMG}"
hdiutil verify "$dmg" -quiet
mount="$(mktemp -d)"
cleanup() {
  hdiutil detach "$mount" -quiet || return 1
  rmdir "$mount"
}
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" "$dmg" -quiet
trap cleanup EXIT
app="$mount/RSend.app"
codesign --verify --deep --strict --verbose=2 "$app"
[[ -L "$mount/Applications" && -s "$app/Contents/Resources/rclone-LICENSE.txt" ]]
[[ -z "$(find "$app" -iname 'rclone.conf*' -print -quit)" ]]
tool="$app/Contents/MacOS/rclone"
[[ -x "$tool" ]]
version="$("$tool" version --config /dev/null)"
[[ "$version" == 'rclone v1.75.2'* ]]
echo "RSend $(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist") • ${version%%$'\n'*} • $(lipo -archs "$tool")"
