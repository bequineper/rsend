# Changelog — RSend

Todas as alterações relevantes do projeto RSend são registradas neste arquivo.

## [0.9.1 — `manus/distribution-0.9.1`]

Missão **0.9.1 — Primeiro Beta Distribuível**: empacotamento autônomo para macOS Apple Silicon, primeira experiência sem dependências externas, correções observadas no Mac real, confiabilidade e análise de prontidão para Windows x64. Base: `manus/product-experience-0.9` (`093c692`).

### Distribuição e Empacotamento
- Padronizados `productName` e título da janela como `RSend` (`RSend.app`), versão `0.9.1` sincronizada em `package.json`, `package-lock.json`, `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `src-tauri/tauri.conf.json` e na interface; preservado `identifier: com.rive.transfer.beta` para manter configurações e histórico da 0.9.
- Criado `scripts/prepare-rclone.sh` para preparação reproduzível do sidecar `rclone v1.76.0` e licença MIT (`COPYING`) a partir do GitHub Releases oficial com verificação SHA-256 (sem dependência de Homebrew).
- Atualizados `scripts/dmg.sh` (com suporte opcional a `APPLE_SIGNING_IDENTITY`) e `scripts/verify-dmg.sh` (valida `RSend.app`, versão `0.9.1`, `LSMinimumSystemVersion = 14.0`, sidecar `arm64` `v1.76.0`, licença e ausência de `rclone.conf`/tokens/caminhos pessoais).
- Reduzido `minimumSystemVersion` de `26.0` para `14.0` (macOS Sonoma) com justificativa técnica documentada em `docs/RELEASE_0.9.1.md`.
- Resolução do sidecar em `src-tauri/src/live.rs` desacoplada do nome do executável principal dentro de `Contents/MacOS` e aplicada também em `get_engine_diagnostics`.

### Primeira Experiência, Correções do Mac Real e Confiabilidade
- Corrigido `reconnect_drive` em `src-tauri/src/live/auth.rs` (removida flag inválida `--no-output` e adicionado `--auto-confirm` compatível com `rclone v1.76.0`); classificação sanitizada de erros de login (sem internet, porta ocupada, acesso negado) sem nunca expor tokens.
- Validado funcionamento com `rclone.conf` inexistente ou vazio; `Onboarding.tsx` atualizado para permitir escolher conta existente ou conectar uma nova diretamente na etapa 2.
- `local_volumes`: filtrados `Recovery`, `Preboot`, `VM`, `Update`, `Macintosh HD - Data`, snapshots `com.apple.*` e roles auxiliares APFS via `diskutil info` no macOS.
- Explorador (`browser.ts`, `Panel.tsx`, `Settings.tsx`): arquivos ocultos/sistema (`.DS_Store`, `.localized`, etc.) ocultos por padrão apenas na visualização, com alternância no rodapé, menu de contexto e Configurações → Geral, sem alterar o conteúdo de cópias.
- Velocidades adaptativas (`B/s`, `KB/s`, `MB/s`, `GB/s` e `bps`/`Kbps`/`Mbps`/`Gbps`) em `format.ts`, `Transfers.tsx`, `Live.tsx` e `SpeedChart.tsx`, diferenciando ausência de amostra (`Sem amostra`) de velocidade medida.
- Tela de Contas (`live.rs`, `Accounts.tsx`): consultas movidas para `spawn_blocking` com timeouts curtos (15s/10s + failsafe 25s no frontend), atualização independente por conta e botão `Tentar novamente` individual.
- Simplificação de textos técnicos (removido `EWMA` do gráfico e reduzidos jargões na UI principal) e identificação clara de builds de desenvolvimento (`DEV`) na barra superior, barra lateral e Sobre.
- `failure()` ampliado para disco cheio, SSD desconectado/erro de I/O, cota do Google Drive esgotada, limite de taxa, rede interrompida, permissão negada e item indisponível.

### Documentação e Testes
- Adicionados `docs/RELEASE_0.9.1.md`, `docs/BETA_TESTING.md` e `docs/WINDOWS_READINESS.md`.
- Adicionados testes Rust (56 passing) e `src/test/distribution-091.test.tsx` (Vitest: 9 arquivos, 56 testes passando).

## [Unreleased — `manus/product-experience-0.9`]

Missão **0.9 Product Experience**: acabamento e uso da interface real (Tauri), sem novos motores, sem benchmarks e sem alterar parâmetros de desempenho. Base: `skydive/rsend-beta-engine` (PR #2), que mantém o rclone padrão como motor recomendado.

### Backend Rust (`src-tauri/src/live.rs`, `live/auth.rs`)
- `create_folder`: cria pasta no Mac (raiz aprovada, sem symlink, sem criar pais) ou no Google Drive (`rclone mkdir`); recusa nomes inválidos e itens existentes sem sobrescrever.
- `drive_account_info`: e-mail/nome (`rclone config userinfo`), espaço total/usado/livre (`rclone about --json`) e estado (`connected` / `reauth` / `unavailable`). Nunca devolve tokens nem conteúdo do config.
- `local_volumes`: volumes do Mac (`/Volumes` + `/`) e do Linux com espaço livre via `df -kP`.
- `reconnect_drive`: renova a autorização de uma conexão existente (`rclone config reconnect`) sem recriar nem apagar a configuração.
- `query` refatorado em `run_query` (sucesso + stdout + stderr) para diagnosticar o estado da conta.
- Capability `opener:allow-open-path` para abrir pastas no Finder.
- Testes: `parses_account_and_volume_outputs`, `creates_folders_without_overwriting`.

### Explorador (`src/live/browser.ts`, `Panel.tsx`)
- Breadcrumbs clicáveis, Voltar/Avançar (⌥← / ⌥→) e memória da última pasta válida por painel (volta à raiz se ela deixar de existir).
- Ordenação por Nome, Tamanho e Modificado (pastas primeiro, datas por valor real).
- Seleção com Shift (intervalo), Cmd/Ctrl (alternar), Cmd/Ctrl+A, Esc, Limpar, e indicador de quantidade e tamanho selecionados.
- Menu de contexto (abrir, selecionar, enviar/baixar, nova pasta, atualizar, selecionar todos), sem opção de exclusão.
- Arrastar e soltar entre os painéis abre a confirmação de cópia existente (proteção contra sobrescrita mantida).
- Nova pasta com confirmação; estados de carregamento e erro amigáveis com "Voltar à raiz" e "Tentar de novo".

### Transferências (`Transfers.tsx`, `history.ts`)
- Layout responsivo (2 colunas em ≥1280 px, largura máxima em ultrawide); lote atual com progresso, MB/s e Mbps, tempo, média, máxima e ETA.
- "Abrir destino/origem no Finder" quando o caminho é local; detalhes técnicos recolhidos.
- Histórico persistente (até 100 registros, `rsend.live.history.v1`) com filtros Todas/Concluídas/Com erro/Canceladas, "Refazer lote" (reabre a confirmação) e "Limpar histórico" sem apagar arquivos.
- Retomada por byte exibida apenas para motores que a suportam (Legado/Rust).

### Contas, Configurações e Introdução
- `Accounts.tsx`: cartões por conta com e-mail, barra de espaço, estado, Reconectar (reautentica sem apagar) e Abrir no explorador; volumes locais/externos com espaço livre.
- `Settings.tsx`: categorias Geral, Transferências (padrão, com o painel de desempenho existente), Contas, Notificações (contador na barra lateral), Avançado (Performance Lab, motor experimental, notas técnicas) e Sobre.
- `Onboarding.tsx`: 4 etapas (Boas-vindas, Google Drive, Pasta do Mac, Transferir), com "Pular introdução" e "Ver introdução novamente" em Configurações → Geral (`rsend.onboarding.v1`).
- Botão "Abrir demonstração" restrito ao modo de desenvolvimento (`import.meta.env.DEV`), também no retorno da demonstração.
- Textos técnicos removidos da UI principal (ZIP/atalhos/symlinks movidos para Avançado/Sobre).

### Testes
- `src/test/product-experience.test.tsx`: 15 testes (explorador, menu, DnD, erros, memória de pasta, introdução, categorias, contas, reconexão, transferências e histórico).
- `live.test.tsx`/`queue.test.tsx` ajustados: introdução marcada como concluída e mock de `revealItemInDir`.

## [Unreleased — `manus/performance-engine-v2`]

### Pesquisa e Documentação
- Adicionado `docs/PERFORMANCE_RESEARCH.md` consolidando a pesquisa internacional sobre Google Drive API v3, HTTP/1.1 vs HTTP/2/3, arquitetura interna do `rclone` (`v1.75.2` / `v1.76.0`), motores de transferência em Rust/Go/C++ e técnicas de alto desempenho.
- Adicionados `docs/PERFORMANCE_ENGINE.md`, `docs/BENCHMARKS.md`, `docs/TESTING.md`, `docs/ROADMAP.md` e `docs/STATUS.md` para continuidade técnica.
- Atualizado `AGENTS.md` com o mapa dos novos módulos do Performance Engine v2 e comandos de benchmark/validação.

### Backend Rust (`src-tauri/src/live/`)
- **Instrumentação e Telemetria (`metrics.rs`)**: separação entre goodput, velocidade percebida, mediana, pico, TTFB, tempo de verificação, retentativas, hits `429` e séries temporais `SpeedSample` (1 Hz) expostas no `Job`.
- **Gerenciamento Global de Recursos (`resource.rs`)**: detecção de RAM do sistema e `MemoryGovernor` com semáforo de backpressure calibrado para computadores de referência com 8 GB de RAM (Automático 256 MiB, Desempenho Máximo 384 MiB, Econômico 128 MiB).
- **Motor Nativo Rust de Download Segmentado (`native_download.rs`)**: multi-stream HTTP/1.1 e HTTP/2 com *dynamic tail splitting*, pré-alocação + `write_all_at`, retomada multi-stream por mapa de intervalos (`IntervalSet`), fallback automático em `HTTP 200`, proteção contra mutação remota (`ETag`/`Content-Range`) e verificação SHA-256/MD5 antes de publicar sem sobrescrita.
- **Motor Nativo Rust de Upload Resumível (`native_upload.rs`)**: pipeline *double-buffered* com cálculo de SHA-256 inline em 1 passagem (`verify_ms = 0`), tratamento de `HTTP 308` parcial, backoff em `429`/`503`, detecção de sessão expirada `410` e retomada por offset confirmado.
- **Adaptive Performance Engine (`adaptive.rs`)**: controlador automático determinístico (EWMA + Hill Climbing com *slow-start* inicial e exigência de ganho `>= 4%` + AIMD defensivo + aprendizado local sanitizado).
- **Otimizações `rclone` e Seleção Híbrida (`rclone_opt.rs`, `selector.rs`, `clone.rs`)**: suporte a `--disable-http2`, `--use-mmap`, `--drive-pacer-min-sleep`, `--drive-pacer-burst`, daemon autenticado local `rclone rcd` (`127.0.0.1`), seleção híbrida de motores com fallback seguro e suporte revisado a `rclone v1.76.0` na clonagem Drive → Drive.
- **Simulador HTTP Local e Performance Lab (`net_sim.rs`, `perf_lab.rs`, `bin/rsend-bench.rs`)**: servidor local HTTP/1.1 & HTTP/2 com shaping de banda/per-stream/RTT e injeção de falhas, comandos Tauri (`get_engine_diagnostics`, `start_perf_lab`, `perf_lab_status`, `cancel_perf_lab`, `export_perf_lab`) e binário CLI `rsend-bench` com exportação sanitizada em JSON e CSV.

### Frontend (`src/live/`)
- Adicionados perfis claros de desempenho (**Automático**, **Desempenho Máximo**, **Econômico (8 GB RAM)** e **Avançado/Personalizado**) com banner de diagnóstico de memória real e seletores avançados de Motor, Protocolo HTTP e Controlador Adaptativo em `Performance.tsx`.
- Adicionado cartão **Performance Lab** (`PerformanceLab.tsx`) em Configurações com consentimento explícito obrigatório, suítes Rápida/Completa/Personalizada, cancelamento, classificação explícita da origem de cada medição e exportação sanitizada JSON/CSV.
- Adicionados gráfico SVG em tempo real (`SpeedChart.tsx`) e painel de telemetria detalhada na tela de Transferências (`Live.tsx`), preservando o tema escuro + verde-limão e os fluxos de confirmação/fila existentes.

### Qualidade e Testes
- Expandida a suíte Rust para **47 testes** (`cargo test --locked`) e `cargo clippy` com **0 warnings**.
- Expandida a suíte frontend para **34 testes** (`npx vitest run`) com `npx tsc --noEmit` e `npm run build` limpos.
- Executada matriz completa de **33 cenários** via `rsend-bench --release --suite full` com 100% de integridade verificada.

## [0.6.0] — Baseline (`main` @ `0192fe1`)
- Aplicativo desktop Tauri 2 + Rust + React com explorador dois painéis, transferências Mac ↔ Google Drive, clonagem Drive → Drive (`rclone v1.75.2`), fila sequencial persistente, retomada manual de downloads/uploads e painel de ajustes de desempenho.
