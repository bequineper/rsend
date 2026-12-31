#!/bin/bash
set -euo pipefail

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

bash "$(dirname "$0")/verify-app.sh" "$app"
