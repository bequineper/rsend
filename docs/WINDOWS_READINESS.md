# Prontidão para Windows x64 — RSend

Análise técnica objetiva do código atual para portar o RSend para **Windows 10/11 (x64)** em uma missão futura. Nenhuma alteração de suporte completo a Windows foi feita na versão 0.9.1.

## 1. O que já é portável

- **Stack principal**: Tauri 2, React 19, TypeScript, Vite, Zustand, `tauri-plugin-dialog`, `tauri-plugin-opener`, `reqwest`, `tokio`, `serde`, `sha2` e `md-5` suportam Windows x64 nativamente.
- **Sidecar `rclone`**: existe build oficial Windows x64 (`rclone-v1.76.0-windows-amd64.zip`, SHA-256 verificado: `8b4fd2737ade4e70c057ef4a49deb7cffe94b0fb9d7587c189d149823f21a1dc`).
- **Resolução do executável**: `resolve_rclone_binary()` em `src-tauri/src/live.rs` já prevê `rclone.exe` adjacente ao executável quando `cfg!(target_os = "windows")`.
- **Fluxo OAuth**: `rclone config create` / `rclone config reconnect --auto-confirm` com servidor local `127.0.0.1:53682` funciona no Windows abrindo o navegador padrão.

## 2. Bloqueios reais no código atual

### A. Compilação Rust (impedem `cargo build` no Windows)
1. **`src-tauri/src/live/upload.rs`**: importa `std::os::unix::fs::{DirBuilderExt, OpenOptionsExt}` e usa `libc::O_NOFOLLOW` + `.mode(0o700)` sem `#[cfg(unix)]`. Também grava sessões em `HOME/Library/Application Support/com.rive.transfer/upload-sessions`.
2. **`src-tauri/src/live/resume.rs`**: embora o módulo esteja atrás de `#[cfg(target_os = "macos")]` em `live.rs`, o recurso de retomada por byte de downloads hoje só compila no macOS (`libc::renamex_np`, `O_NOFOLLOW | O_NONBLOCK`).
3. **`src-tauri/src/live/resource.rs`**: detecção de RAM só cobre `target_os = "linux"` (`/proc/meminfo`) e `target_os = "macos"` (`libc::sysctl`). No Windows cairá no fallback estático até usar `GlobalMemoryStatusEx` (`windows-sys`).
4. **`src-tauri/src/live/native_download.rs`**: usa `std::os::unix::fs::FileExt::write_all_at` protegido por `#[cfg(unix)]`; no Windows precisará de `std::os::windows::fs::FileExt::seek_write` para download multi-stream nativo.

### B. Comportamento em runtime no Windows
5. **Cancelamento de cópia (`src-tauri/src/live.rs:stop_copy`)**: o envio gracioso de sinal usa `#[cfg(unix)]` (`/bin/kill -INT`); no Windows cairá direto em `child.kill()` (terminação abrupta, podendo deixar arquivos temporários do rclone sem limpeza graciosa).
6. **Janelas de console piscando**: cada `Command::new(rclone)` no Windows abre uma janela `cmd` piscando se não aplicar `.creation_flags(0x0800_0000)` (`CREATE_NO_WINDOW`) via `std::os::windows::process::CommandExt`.
7. **Listagem de volumes locais (`src-tauri/src/live.rs:mount_points` / `volumes_for`)**: usa `/`, `/media`, `/mnt` e o comando POSIX `df -kP`. No Windows é necessário enumerar unidades de letra (`C:\`, `D:\`, etc.) via Win32 (`GetLogicalDriveStringsW`, `GetDriveTypeW`, `GetDiskFreeSpaceExW`) para distinguir disco do sistema, HD/SSD externo removível e espaço livre.
8. **Caminhos Windows e `canonicalize()`**:
   - `std::fs::canonicalize()` no Windows devolve o prefixo estendido `\\?\C:\...`, que quebra comparações de string, exibição na UI e argumentos passados ao `rclone` se não for normalizado.
   - `src/live/Transfers.tsx` (`const isLocal = (p?: string) => !!p && p.startsWith("/")`) e `src/live/Panel.tsx` (`p.base.split("/")`) assumem separador `/` e raiz `/`; caminhos Windows (`C:\Pasta`) não reconheceriam o botão "Abrir no Explorador de Arquivos" e quebrariam o breadcrumb da raiz.
9. **Diretório de perfis adaptativos (`src-tauri/src/live/adaptive.rs`)**: usa `XDG_CONFIG_HOME` / `HOME/.config` fora do macOS; no Windows deve usar `%LOCALAPPDATA%\RSend` (ou `app.path().app_data_dir()` do Tauri).
10. **Janela e textos específicos de macOS**:
    - `src-tauri/tauri.conf.json` define `"titleBarStyle": "Overlay"` e `"hiddenTitle": true` (específico de macOS; revisar decoração/arraste no Windows).
    - Textos da interface citam "Neste Mac", "Pasta do Mac" e "Abrir no Finder" (precisam ser neutros ou adaptados por SO: "Neste computador" / "Abrir no Explorador de Arquivos").

### C. Empacotamento e distribuição Windows
11. **Bundler e sidecar**: criar `src-tauri/tauri.windows.json` (com `externalBin: ["binaries/rclone"]`, `resources` da licença MIT e alvo `nsis` ou `msi`) e estender `scripts/prepare-rclone.sh` (ou criar `scripts/prepare-rclone.ps1`) para baixar `rclone-v1.76.0-windows-amd64.zip` com SHA-256 fixado em `src-tauri/binaries/rclone-x86_64-pc-windows-msvc.exe`.
12. **Assinatura Authenticode / SmartScreen**: sem certificado Code Signing (EV ou Trusted Signing), o Windows SmartScreen bloqueará o instalador `.exe`/`.msi` em computadores de terceiros.

## 3. Plano objetivo de implementação (próxima missão Windows)

1. **Etapa 1 — Portabilidade Rust (1–2 dias)**: isolar `upload.rs` sob `#[cfg(unix)]` + implementar variante Windows com `app_data_dir`/`LOCALAPPDATA`, adicionar `CREATE_NO_WINDOW` em `Tool::command_with_defaults`, implementar detecção de RAM (`GlobalMemoryStatusEx`) e enumeração de volumes (`C:\`, `D:\`) via `windows-sys` (já presente no `Cargo.lock`), e normalizar o prefixo `\\?\` após `canonicalize()`.
2. **Etapa 2 — UI multiplataforma (0,5 dia)**: ajustar detecção de caminho local (`isLocal`) e split de breadcrumbs para `/` e `\`, e adaptar rótulos ("Finder" → "Explorador de Arquivos", "Mac" → "Computador" no Windows).
3. **Etapa 3 — Empacotamento NSIS/MSI (1 dia)**: script PowerShell reproduzível de preparação do sidecar `rclone-x86_64-pc-windows-msvc.exe` + `tauri.windows.json` + workflow CI opcional em `windows-latest` para validar compilação e testes.
4. **Etapa 4 — Validação física Windows 10/11 (1 dia)**: instalar `.exe` (NSIS) em máquina Windows limpa sem `rclone`, testar OAuth Google Drive, SSD USB externo, caminhos longos e com acentos, upload/download real e cancelamento.
