#!/bin/bash
set -euo pipefail

# Prepara o sidecar oficial do rclone e sua licença MIT de forma reproduzível,
# com versão fixada, download direto do GitHub Releases oficial e verificação SHA-256.
# Não depende de Homebrew nem usa qualquer arquivo rclone.conf pessoal.

RCLONE_VERSION="1.76.0"
LICENSE_URL="https://raw.githubusercontent.com/rclone/rclone/v${RCLONE_VERSION}/COPYING"
LICENSE_SHA256="8cd2e9e750b90a04b7d82dbbca3930c696ae0309d7c10464f90a44f45754cd04"

ARCH="arm64"
FORCE=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --arch)
      ARCH="${2:?Informe arm64 ou amd64 após --arch}"
      shift 2
      ;;
    --force)
      FORCE=1
      shift
      ;;
    -h|--help)
      echo "Uso: bash scripts/prepare-rclone.sh [--arch arm64|amd64] [--force]"
      exit 0
      ;;
    *)
      echo "Opção desconhecida: $1" >&2
      exit 1
      ;;
  esac
done

case "$ARCH" in
  arm64)
    TARGET_TRIPLE="aarch64-apple-darwin"
    ARCHIVE_NAME="rclone-v${RCLONE_VERSION}-osx-arm64.zip"
    ARCHIVE_SHA256="e72dc90b70f4947a7b72b61bde4a4fbba5777b2874fb448951ffdde67ebd0ab7"
    EXPECTED_LIPO_ARCH="arm64"
    ;;
  amd64)
    TARGET_TRIPLE="x86_64-apple-darwin"
    ARCHIVE_NAME="rclone-v${RCLONE_VERSION}-osx-amd64.zip"
    ARCHIVE_SHA256="4f5835733d52b818340f97b1fc0348a70461534d123363a183ca2b660219595a"
    EXPECTED_LIPO_ARCH="x86_64"
    ;;
  *)
    echo "Arquitetura não suportada: $ARCH (use arm64 ou amd64)." >&2
    exit 1
    ;;
esac

ARCHIVE_URL="https://github.com/rclone/rclone/releases/download/v${RCLONE_VERSION}/${ARCHIVE_NAME}"

cd "$(dirname "$0")/.."
BIN_DIR="src-tauri/binaries"
TARGET_BIN="${BIN_DIR}/rclone-${TARGET_TRIPLE}"
TARGET_LICENSE="${BIN_DIR}/rclone-LICENSE.txt"

sha256_file() {
  if command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  elif command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  else
    echo "Nenhuma ferramenta de SHA-256 (shasum ou sha256sum) encontrada." >&2
    exit 1
  fi
}

verify_sha256() {
  local file="$1"
  local expected="$2"
  local actual
  actual="$(sha256_file "$file")"
  if [[ "$actual" != "$expected" ]]; then
    echo "Falha de integridade SHA-256 em $file" >&2
    echo "  Esperado: $expected" >&2
    echo "  Obtido:   $actual" >&2
    exit 1
  fi
}

mkdir -p "$BIN_DIR"

if [[ "$FORCE" -eq 0 && -x "$TARGET_BIN" && -f "$TARGET_LICENSE" ]]; then
  if [[ "$(sha256_file "$TARGET_LICENSE")" == "$LICENSE_SHA256" ]]; then
    if [[ "$(uname -s)" == "Darwin" ]]; then
      if [[ "$(lipo -archs "$TARGET_BIN" 2>/dev/null || true)" == "$EXPECTED_LIPO_ARCH" ]]; then
        current_ver="$("$TARGET_BIN" version --config /dev/null 2>/dev/null | head -n 1 || true)"
        if [[ "$current_ver" == "rclone v${RCLONE_VERSION}" ]]; then
          echo "Sidecar já preparado: ${current_ver} (${EXPECTED_LIPO_ARCH})"
          exit 0
        fi
      fi
    fi
  fi
fi

tmp="$(mktemp -d)"
cleanup() {
  rm -rf "$tmp"
}
trap cleanup EXIT

echo "Baixando rclone v${RCLONE_VERSION} (${ARCH}) de origem oficial..."
curl -fsSL --retry 3 --retry-delay 2 "$ARCHIVE_URL" -o "$tmp/$ARCHIVE_NAME"
verify_sha256 "$tmp/$ARCHIVE_NAME" "$ARCHIVE_SHA256"

echo "Baixando licença MIT oficial (COPYING v${RCLONE_VERSION})..."
curl -fsSL --retry 3 --retry-delay 2 "$LICENSE_URL" -o "$tmp/COPYING"
verify_sha256 "$tmp/COPYING" "$LICENSE_SHA256"

unzip -q "$tmp/$ARCHIVE_NAME" -d "$tmp/extracted"
extracted_bin="$tmp/extracted/rclone-v${RCLONE_VERSION}-osx-${ARCH}/rclone"
[[ -f "$extracted_bin" ]] || { echo "Binário rclone não encontrado no arquivo oficial." >&2; exit 1; }

install -m 755 "$extracted_bin" "$TARGET_BIN"
install -m 644 "$tmp/COPYING" "$TARGET_LICENSE"

if [[ "$(uname -s)" == "Darwin" ]]; then
  archs="$(lipo -archs "$TARGET_BIN")"
  if [[ "$archs" != "$EXPECTED_LIPO_ARCH" ]]; then
    echo "Arquitetura inesperada no sidecar: esperado ${EXPECTED_LIPO_ARCH}, obtido ${archs}." >&2
    exit 1
  fi
  if [[ "$(uname -m)" == "$EXPECTED_LIPO_ARCH" ]]; then
    installed_ver="$("$TARGET_BIN" version --config /dev/null | head -n 1)"
    if [[ "$installed_ver" != "rclone v${RCLONE_VERSION}" ]]; then
      echo "Versão inesperada no sidecar: ${installed_ver}." >&2
      exit 1
    fi
    echo "Sidecar verificado: ${installed_ver} (${archs})"
  else
    echo "Sidecar instalado: rclone v${RCLONE_VERSION} (${archs})"
  fi
else
  echo "Sidecar instalado em ${TARGET_BIN} (SHA-256 verificado; validação de execução macOS requer macOS)."
fi
