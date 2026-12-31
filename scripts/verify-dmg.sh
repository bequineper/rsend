#!/bin/bash
set -euo pipefail

EXPECTED_APP_VERSION="0.9.1"
EXPECTED_MIN_MACOS="14.0"
EXPECTED_RCLONE_VERSION="rclone v1.76.0"
EXPECTED_ARCH="arm64"

dmg="${1:?Informe o caminho do DMG}"
[[ -f "$dmg" ]] || { echo "Arquivo DMG não encontrado: $dmg" >&2; exit 1; }
[[ "$(uname -s)" == "Darwin" ]] || { echo "A verificação de DMG deve ser executada em macOS." >&2; exit 1; }

hdiutil verify "$dmg" -quiet

mount="$(mktemp -d)"
cleanup() {
  hdiutil detach "$mount" -quiet || return 1
  rmdir "$mount"
}
hdiutil attach -readonly -nobrowse -noautoopen -mountpoint "$mount" "$dmg" -quiet
trap cleanup EXIT

app="$mount/RSend.app"
[[ -d "$app" ]] || { echo "Erro: RSend.app não encontrado na raiz do DMG." >&2; exit 1; }
[[ ! -e "$mount/RSend Beta.app" ]] || { echo "Erro: bundle legado 'RSend Beta.app' encontrado no DMG." >&2; exit 1; }
[[ -L "$mount/Applications" ]] || { echo "Erro: atalho /Applications ausente no DMG." >&2; exit 1; }

plist="$app/Contents/Info.plist"
app_version="$(plutil -extract CFBundleShortVersionString raw "$plist")"
app_name="$(plutil -extract CFBundleName raw "$plist")"
min_macos="$(plutil -extract LSMinimumSystemVersion raw "$plist")"

[[ "$app_version" == "$EXPECTED_APP_VERSION" ]] || {
  echo "Erro: versão inesperada no Info.plist: esperado ${EXPECTED_APP_VERSION}, obtido ${app_version}." >&2
  exit 1
}
[[ "$app_name" == "RSend" ]] || {
  echo "Erro: CFBundleName inesperado: esperado RSend, obtido ${app_name}." >&2
  exit 1
}
[[ "$min_macos" == "$EXPECTED_MIN_MACOS" ]] || {
  echo "Erro: LSMinimumSystemVersion inesperado: esperado ${EXPECTED_MIN_MACOS}, obtido ${min_macos}." >&2
  exit 1
}

codesign --verify --deep --strict --verbose=2 "$app"

license="$app/Contents/Resources/rclone-LICENSE.txt"
[[ -s "$license" ]] || { echo "Erro: licença do rclone ausente em Contents/Resources/rclone-LICENSE.txt." >&2; exit 1; }

# Garante que nenhum dado pessoal, credencial ou configuração local tenha entrado no app.
sensitive="$(find "$app" \( \
  -iname 'rclone.conf*' -o \
  -iname '*.token' -o \
  -iname '.env*' -o \
  -iname 'adaptive-profiles.json' -o \
  -iname 'upload-sessions' -o \
  -iname '*.key' -o \
  -iname '*.pem' \
\) -print -quit)"
[[ -z "$sensitive" ]] || { echo "Erro: arquivo sensível encontrado no bundle: $sensitive" >&2; exit 1; }

if grep -RIl '/Users/' "$app/Contents/Info.plist" "$app/Contents/Resources" >/dev/null 2>&1; then
  echo "Erro: caminho pessoal '/Users/' encontrado em arquivos de recursos/plist do bundle." >&2
  exit 1
fi

tool="$app/Contents/MacOS/rclone"
[[ -x "$tool" ]] || { echo "Erro: sidecar rclone ausente ou sem permissão de execução." >&2; exit 1; }

archs="$(lipo -archs "$tool")"
[[ "$archs" == "$EXPECTED_ARCH" ]] || {
  echo "Erro: arquitetura inesperada no sidecar: esperado ${EXPECTED_ARCH}, obtido ${archs}." >&2
  exit 1
}

version="$("$tool" version --config /dev/null | head -n 1)"
[[ "$version" == "$EXPECTED_RCLONE_VERSION" ]] || {
  echo "Erro: versão inesperada do sidecar: esperado '${EXPECTED_RCLONE_VERSION}', obtido '${version}'." >&2
  exit 1
}

echo "OK: RSend ${app_version} (macOS ${min_macos}+) • ${version} • ${archs}"
