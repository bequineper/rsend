# Changelog — RSend

Todas as alterações relevantes do projeto RSend são registradas neste arquivo.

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
