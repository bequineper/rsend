> Correção de compatibilidade. O rclone deste pacote requer macOS 26. Consulte [a revisão 0.9.2](RELEASE_0.9.2.md).

# RSend 0.9.1 — Primeiro Beta Distribuível (macOS Apple Silicon)

Este documento descreve o empacotamento, as decisões técnicas de distribuição, o fluxo de assinatura/notarização e o que depende de validação física em um Mac real.

## 1. Mudanças de distribuição na 0.9.1

- **Identidade e versão padronizadas**: `productName` e título da janela padronizados como `RSend` (`RSend.app`), versão `0.9.1` sincronizada em `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json` e na interface.
- **Identificador preservado**: `com.rive.transfer.beta` foi mantido em `src-tauri/tauri.conf.json` para preservar histórico, fila, preferências e estado do onboarding da versão 0.9 no macOS.
- **Sidecar `rclone` reproduzível**: `scripts/prepare-rclone.sh` baixa o `rclone v1.76.0` diretamente do GitHub Releases oficial (`rclone/rclone`) e a licença MIT (`COPYING` da tag `v1.76.0`), valida ambos por SHA-256 fixado e instala em `src-tauri/binaries/`. Não depende de Homebrew.
- **Resolução do binário sem dependência externa**: `src-tauri/src/live.rs` prioriza `Contents/MacOS/rclone` dentro do `.app` independentemente do nome do executável principal (inclusive em `get_engine_diagnostics`), usando caminhos do sistema apenas como fallback de desenvolvimento.
- **Identificação de builds de desenvolvimento**: builds de desenvolvimento exibem o selo `DEV` na barra superior, na barra lateral e em Configurações → Sobre. Builds de produção (`npm run dmg`) exibem apenas `RSend` e `0.9.1`.
- **Compatibilidade macOS (`minimumSystemVersion: "14.0"`)**: reduzido de `26.0` para `14.0` (macOS Sonoma). Justificativa técnica: Tailwind CSS v4 requer Safari 16.4+ (`color-mix()`, `@container`, `:has()`, `@layer`), o sidecar `rclone v1.76.0` (Go 1.24+) requer macOS 12+ e Tauri 2 com `titleBarStyle: "Overlay"` requer macOS 11+. O corte em macOS `14.0` garante Safari 17+ no `WKWebView` com margem de segurança em Macs Apple Silicon. **Execução em macOS 14 e 15 exige validação física.**

## 2. Investigação da transferência pequena (942 bytes em 22,4 s)

- Não foi encontrada espera artificial na finalização da cópia no backend Rust (`run_copy` verifica o processo a cada 120 ms e encerra `elapsed_seconds` imediatamente ao término; a UI consulta a cada 850 ms).
- O tempo observado em uploads muito pequenos ocorre dentro do fluxo normal de `rclone copy` no modo padrão (`Rclone Puro`): listagem inicial local (`lsjson`), validação de credencial OAuth e varredura da pasta de destino no Google Drive (o modo puro mantém o comportamento padrão sem `--no-traverse`).
- Conforme o escopo desta versão, nenhum parâmetro de desempenho foi alterado. Na interface, as velocidades passaram a usar unidades adaptativas (`B/s`, `KB/s`, `MB/s`, `GB/s`) e ausência de amostra de pico aparece como `Sem amostra` em vez de `0 Mbps`.

## 3. Como compilar e verificar o DMG no Mac (Apple Silicon)

Execute no terminal do Mac na raiz do repositório, na branch `manus/distribution-0.9.1`:

```bash
git fetch origin
git checkout manus/distribution-0.9.1
npm ci
npm run dmg
```

O comando `npm run dmg` (`scripts/dmg.sh`):
1. Verifica se não há arquivos sensíveis em `src-tauri/binaries/`.
2. Executa `scripts/prepare-rclone.sh --arch arm64` (download oficial + verificação SHA-256 do `rclone v1.76.0` e da licença MIT).
3. Compila o app e gera `src-tauri/target/release/bundle/dmg/RSend_0.9.1_aarch64.dmg`.
4. Executa automaticamente `scripts/verify-dmg.sh` para conferir: integridade do DMG, presença de `RSend.app` (e ausência de `RSend Beta.app`), versão `0.9.1`, `LSMinimumSystemVersion = 14.0`, assinatura, sidecar `rclone v1.76.0` (`arm64`), licença MIT e ausência de `rclone.conf`, tokens, chaves ou caminhos `/Users/`.

Para verificar um DMG já gerado manualmente:

```bash
npm run verify:dmg -- src-tauri/target/release/bundle/dmg/RSend_0.9.1_aarch64.dmg
```

## 4. Assinatura Developer ID e notarização da Apple

Sem certificado Apple Developer, o build padrão usa assinatura local ad-hoc (`"signingIdentity": "-"` em `src-tauri/tauri.dmg.json`). Nesse modo, o Gatekeeper do macOS bloqueia a abertura em computadores de terceiros.

Para distribuição externa sem bloqueio do Gatekeeper (requer conta Apple Developer Program ativa e certificado **Developer ID Application** instalado no Keychain do Mac):

1. Identifique o certificado no Keychain:
   ```bash
   security find-identity -v -p codesigning
   ```
2. Gere o DMG informando sua identidade real:
   ```bash
   APPLE_SIGNING_IDENTITY="Developer ID Application: Seu Nome ou Empresa (TEAMID)" npm run dmg
   ```
3. Crie um perfil do `notarytool` (apenas na primeira vez, usando uma senha específica de app da Apple ID):
   ```bash
   xcrun notarytool store-credentials "rsend-notary" \
     --apple-id "seu-email@dominio.com" \
     --team-id "TEAMID" \
     --password "xxxx-xxxx-xxxx-xxxx"
   ```
4. Envie o DMG para notarização e aguarde o status `Accepted`:
   ```bash
   xcrun notarytool submit src-tauri/target/release/bundle/dmg/RSend_0.9.1_aarch64.dmg \
     --keychain-profile "rsend-notary" \
     --wait
   ```
5. Anexe o ticket de notarização ao DMG e valide com o Gatekeeper:
   ```bash
   xcrun stapler staple src-tauri/target/release/bundle/dmg/RSend_0.9.1_aarch64.dmg
   spctl -a -vv -t open --context context:primary-signature \
     src-tauri/target/release/bundle/dmg/RSend_0.9.1_aarch64.dmg
   ```

**Atenção operacional (Google OAuth)**: o `rclone v1.76.0` informa que o `client_id` compartilhado padrão do rclone para Google Drive está sendo descontinuado ao longo de 2026. Antes de distribuir a versão 1.0 amplamente, recomenda-se registrar um aplicativo OAuth próprio da RIVE no Google Cloud Console.

## 5. Pendências que dependem de validação em Mac real

- Geração efetiva do `RSend_0.9.1_aarch64.dmg` e execução de `scripts/verify-dmg.sh` em macOS Apple Silicon (este ambiente de desenvolvimento é Linux arm64).
- Teste de instalação e abertura em um Mac limpo (sem `rclone`, Homebrew, Node ou Rust instalados) com `rclone.conf` inexistente.
- Fluxo real de OAuth no navegador: conectar conta nova, cancelar no meio, testar sem internet, desconectar/expirar e clicar em **Reconectar** (`rclone config reconnect --auto-confirm`).
- Validação do filtro de volumes com `diskutil info` em Mac real (confirmando ausência de `Recovery`, `Preboot`, `VM` e presença de SSDs externos reais).
- Validação física em macOS 14 (Sonoma) e macOS 15 (Sequoia), caso o beta seja enviado a máquinas nessas versões.
- Assinatura com certificado Developer ID Application real e notarização via `xcrun notarytool` antes de enviar a terceiros externos.
