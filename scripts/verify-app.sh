#!/bin/bash
set -euo pipefail

EXPECTED_APP_VERSION="0.9.2"
EXPECTED_MIN_MACOS="26.0"
EXPECTED_RCLONE_VERSION="rclone v1.76.0"
EXPECTED_ARCH="arm64"

app="${1:?Informe o caminho do RSend.app}"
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

# Verifique o alvo real dos dois executáveis. O Info.plist sozinho não basta.
for binary in "$app/Contents/MacOS/rsend" "$tool"; do
  [[ "$(lipo -archs "$binary")" == "$EXPECTED_ARCH" ]] || {
    echo "Arquitetura incompatível: $binary" >&2; exit 1
  }
  required="$(xcrun vtool -show-build "$binary" | awk '$1 == "minos" {print $2}')"
  if ! awk -v req="$required" -v allowed="$min_macos" 'BEGIN {
      if (req !~ /^[0-9]+([.][0-9]+){0,2}$/) exit 1
      split(req,a,"[.]"); split(allowed,b,"[.]")
      for(i=1;i<=3;i++) if(a[i]+0 != b[i]+0) exit(a[i]+0 > b[i]+0)
    }'; then
    echo "Mínimo do executável $binary (${required:-desconhecido}) incompatível com macOS $min_macos" >&2
    exit 1
  fi
done
archs="$EXPECTED_ARCH"
version="$("$tool" version --config /dev/null | sed -n '1p')"
[[ "$version" == "$EXPECTED_RCLONE_VERSION" ]] || {
  echo "Erro: versão inesperada do sidecar: esperado '${EXPECTED_RCLONE_VERSION}', obtido '${version}'." >&2
  exit 1
}

echo "OK: RSend ${app_version} (macOS ${min_macos}+) • ${version} • ${archs}"
