#!/bin/bash
# Teste offline com perfil vazio, sem acessar a configuração do usuário.
set -euo pipefail
app="${1:?Informe o caminho do RSend.app}"
tool="$app/Contents/MacOS/rclone"
[[ -x "$tool" ]] || { echo "rclone embutido ausente" >&2; exit 1; }
codesign --verify --deep --strict "$app"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/home" "$tmp/origem/Câmera 01" "$tmp/volta" "$tmp/espelho"
run() {
  env -i HOME="$tmp/home" PATH=/usr/bin:/bin TMPDIR="$tmp" "$tool" \
    --config "$tmp/home/rclone.conf" --ask-password=false --retries=1 "$@"
}
copy() {
  run copy "$1" "$2" --immutable --checksum --no-update-dir-modtime \
    --no-update-modtime --drive-skip-shortcuts --drive-skip-gdocs
}
[[ "$(run listremotes --json | tr -d '[:space:]')" == '[]' ]]
run config reconnect --auto-confirm --help >/dev/null
run help flags | grep -- '--auto-confirm' >/dev/null
printf 'RIVE teste 01\n' > "$tmp/origem/Câmera 01/cena 01.txt"
: > "$tmp/origem/vazio"
dd if=/dev/urandom of="$tmp/origem/amostra.bin" bs=1024 count=64 2>/dev/null
copy "$tmp/origem" "$tmp/espelho"
copy "$tmp/origem" "$tmp/espelho"
copy "$tmp/espelho" "$tmp/volta"
diff -r "$tmp/origem" "$tmp/volta"
printf 'RIVE teste 02\n' > "$tmp/espelho/Câmera 01/cena 01.txt"
if copy "$tmp/origem" "$tmp/espelho" 2>"$tmp/conflito.log"; then
  echo "Conflito de conteúdo não sinalizado" >&2
  exit 1
fi
grep -qi 'immutable' "$tmp/conflito.log"
[[ "$(cat "$tmp/espelho/Câmera 01/cena 01.txt")" == "RIVE teste 02" ]]
diff -r "$tmp/origem" "$tmp/volta"
echo "OK: perfil vazio, opções de reconexão, ida e volta local, repetição e conflito sem sobrescrita."
