#!/bin/bash
set -euo pipefail

export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}"
cd "$(dirname "$0")/.."

[[ "$(uname -s)" == "Darwin" ]] || { echo "Este script deve ser executado em macOS." >&2; exit 1; }
[[ "$(uname -m)" == "arm64" ]] || { echo "Build para Mac Apple Silicon (arm64)." >&2; exit 1; }

# Garante que nenhum arquivo sensível exista na pasta de sidecars.
if [[ -d src-tauri/binaries ]]; then
  if [[ -n "$(find src-tauri/binaries \( -iname 'rclone.conf*' -o -iname '*.token' -o -iname '.env*' -o -iname '*.key' -o -iname '*.pem' \) -print -quit)" ]]; then
    echo "Erro: arquivo sensível encontrado em src-tauri/binaries. Remova antes de empacotar." >&2
    exit 1
  fi
fi

bash scripts/prepare-rclone.sh --arch arm64

build_args=(--config src-tauri/tauri.dmg.json --bundles app,dmg --ci)
if [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
  echo "Usando identidade de assinatura Developer ID informada em APPLE_SIGNING_IDENTITY."
  tmp_dir="$(mktemp -d)"
  tmp_cfg="$tmp_dir/sign.json"
  trap 'rm -f "$tmp_cfg"; rmdir "$tmp_dir"' EXIT
  node -e '
    const fs = require("fs");
    const cfg = JSON.parse(fs.readFileSync("src-tauri/tauri.dmg.json", "utf8"));
    cfg.bundle.macOS.signingIdentity = process.env.APPLE_SIGNING_IDENTITY;
    fs.writeFileSync(process.argv[1], JSON.stringify(cfg, null, 2));
  ' "$tmp_cfg"
  build_args=(--config "$tmp_cfg" --bundles app,dmg --ci)
fi

npm run tauri -- build "${build_args[@]}"

dmg_dir="src-tauri/target/release/bundle/dmg"
version="$(node -p 'require("./package.json").version')"
dmg_path="$dmg_dir/RSend_${version}_aarch64.dmg"
if [[ ! -f "$dmg_path" ]]; then
  echo "Erro: DMG do RSend não encontrado em ${dmg_dir}." >&2
  exit 1
fi

echo "DMG gerado: ${dmg_path}"
bash scripts/verify-dmg.sh "$dmg_path"
