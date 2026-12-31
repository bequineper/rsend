# Status do Projeto — RSend Performance Engine v2

Este documento existe para que qualquer engenheiro ou agente de IA continue o trabalho imediatamente sem precisar ler o histórico da conversa anterior.

## Confiabilidade 0.9.4 em desenvolvimento

- Downloads verificam espaço livre no destino local. Em pastas parciais, contam os arquivos ausentes. O espaço pode mudar durante a cópia.
- Cópias diretas Mac ↔ Drive ficam registradas para recuperação manual após interrupção. “Interromper e guardar” aguarda confirmação do motor. Ao reprocessar com rclone, arquivos completos iguais são ignorados e um arquivo incompleto pode reiniciar do início.
- Teste manual pendente no Mac com Drive real. Usar uma pasta de teste com vários arquivos, interromper e guardar, reabrir o app, conferir a fila e reprocessar. Conferir integridade, conflitos e comportamento com pouco espaço.

## Explorador 0.9.3 em desenvolvimento

Branch `codex/explorador-093`, baseada em `codex/beta-qa` (952bd64). Interface real em `src/live/`. Busca por termos sem acentos, foco por painel, seleção de intervalo por teclado, navegação entre páginas e guia de atalhos. O pacote anterior continua em 0.9.2 até a próxima compilação nativa.

Teste manual pendente no WebView do Mac. Em ambos os painéis, clique em uma linha, use ⌘F, busque uma palavra sem acentos, pressione ↓, marque com Espaço e estenda a seleção com Shift e as setas. Confira Enter e ⌘↑ em pastas, ⌥← e ⌥→ no histórico de navegação e ⇧⌘N seguido de Esc. Confirme que a seleção do outro painel não muda e que nenhum atalho inicia cópia sem confirmação.

## 0.1. Missão 0.9.1 — Primeiro Beta Distribuível (`manus/distribution-0.9.1`)
- **Branch**: `manus/distribution-0.9.1`, criada de `manus/product-experience-0.9` (`093c692`). PR aberto contra `manus/product-experience-0.9`; nenhum merge feito.
- **Distribuição**: `productName: "RSend"`, versão `0.9.1` sincronizada em todos os manifests/locks, `identifier: "com.rive.transfer.beta"` preservado, `minimumSystemVersion: "14.0"`, sidecar reproduzível `rclone v1.76.0` + licença MIT via `scripts/prepare-rclone.sh` com SHA-256 fixado, `scripts/dmg.sh` e `scripts/verify-dmg.sh` atualizados.
- **Correções reais**: `reconnect_drive` corrigido para `rclone v1.76.0` (`--auto-confirm`), `auth.rs` com classificação sanitizada de erros de rede/login, `local_volumes` filtrando `Recovery`/auxiliares APFS, Explorador ocultando `.DS_Store`/`.localized` por padrão com toggle visual, taxas adaptativas (`B/s`–`GB/s`) + `Sem amostra`, `drive_account_info` em `spawn_blocking` com timeout curto e retry individual por conta, textos técnicos simplificados, selo `DEV` apenas em builds de desenvolvimento, `failure()` reforçado para confiabilidade.
- **Docs**: `docs/RELEASE_0.9.1.md`, `docs/BETA_TESTING.md`, `docs/WINDOWS_READINESS.md`.
- **Limitação ambiental**: validado em Linux arm64 (`tsc`, `vitest` 9/9 56 testes, `npm run build`, `cargo test` 56 passed + 1 ignored, `cargo clippy`, `bash -n`, `scripts/prepare-rclone.sh`). Geração do DMG e validação macOS real dependem de Mac Apple Silicon.

## 0. Missão 0.9 — Product Experience (`manus/product-experience-0.9`)
- **Branch**: `manus/product-experience-0.9`, criada de `skydive/rsend-beta-engine` (PR #2). PR aberto contra `skydive/rsend-beta-engine`; nenhum merge feito.
- **Escopo**: interface real (`src/live/`). Não toca motores, parâmetros de desempenho, benchmarks nem a demonstração (`src/screens/`). O modo `Auto` continua `RclonePure` (política do Skydive).
- **Comandos novos**: `create_folder`, `drive_account_info`, `local_volumes`, `reconnect_drive`.
- **Componentes novos**: `Transfers.tsx` (+ `history.ts`), `Accounts.tsx`, `Settings.tsx` (categorias), `Onboarding.tsx`.
- **Explorador**: histórico de navegação, breadcrumbs, seleção Shift/Cmd/Ctrl+A/Esc, ordenação, menu de contexto, DnD entre painéis, nova pasta, memória da última pasta (`rsend.live.pane.<id>.v1`).
- **Persistência local**: `rsend.live.history.v1` (até 100), `rsend.onboarding.v1`.
- **Validação**: `tsc` limpo; `vitest` 8 arquivos / 49 testes; `cargo test` 50 passaram + 1 ignorado; `clippy` sem novos avisos (resta `Tuning::buffer` sem uso, herdado do Skydive); `npm run build` OK.
- **Pendente/limitações**: notificações do sistema não implementadas (WebView do macOS não suporta a API Web; exige plugin de notificação) — a categoria mostra apenas o contador real da barra lateral. Validação visual em macOS real não executada neste ambiente Linux. Espaço da conta depende de `rclone about`; algumas contas não informam.

## 1. Identificação do Repositório e Branch
- **Repositório**: `https://github.com/bequineper/rsend`
- **Branch de trabalho**: `manus/performance-engine-v2` (baseada em `main` @ `0192fe1`, RSend `0.6.0`)
- **Política de Git**: nunca alterar diretamente `main`, nunca fazer merge automático, nunca usar `force push`.

## 2. Estado Geral das Fases
| Fase | Escopo | Estado |
| :--- | :--- | :--- |
| Fase I | Pesquisa internacional (Google Drive API, HTTP/1.1 vs HTTP/2/3, rclone interno, motores Rust/Go/C++) | **Concluída** (`docs/PERFORMANCE_RESEARCH.md`) |
| Fase II | Auditoria, instrumentação (`metrics.rs`), orçamento global 8 GB RAM (`resource.rs`) e revisão `rclone` | **Concluída** |
| Fase III | Motor nativo Rust de download segmentado com *dynamic tail splitting* e retomada por intervalos (`native_download.rs`) | **Concluída e testada (simulação)** |
| Fase IV | Motor nativo Rust de upload resumível com double-buffering + SHA-256 inline (`native_upload.rs`) | **Concluída e testada (simulação)** |
| Fase V | Adaptive Performance Engine (`adaptive.rs`: EWMA + Hill Climbing + AIMD + aprendizado local) + `rclone_opt.rs` + `selector.rs` | **Concluída e testada** |
| Fase VI | Simulador HTTP local (`net_sim.rs`), Performance Lab (`perf_lab.rs` + UI `PerformanceLab.tsx`) e CLI `rsend-bench` + matriz 33 cenários | **Concluída e executada** |
| Fase VII | Perfis claros na UI, gráfico de velocidade SVG em tempo real (`SpeedChart.tsx`), telemetria real, docs e PR | **Concluída** |

## 3. Funcionalidades Concluídas e Validadas
- **Backend Rust (`src-tauri/src/live/`)**:
  - `metrics.rs`: medição separada de goodput, perceived throughput, mediana, pico, TTFB, tempo de verificação e amostras a 1 Hz (`SpeedSample`).
  - `resource.rs`: detecção real de RAM do SO e `MemoryGovernor` com semáforo de backpressure calibrado para máquinas de 8 GB RAM (Automático 256 MiB, Máximo 384 MiB, Econômico 128 MiB).
  - `adaptive.rs`: controlador determinístico EWMA (`tau=4s/20s`) + Hill Climbing (ganho `>= 4%`, slow-start inicial em `1,2 s` de janela de sonda) + AIMD defensivo em `429`/`5xx`/pressão de memória + persistência local sanitizada.
  - `native_download.rs`: download multi-stream HTTP/1.1 e HTTP/2 com *dynamic tail splitting*, pré-alocação + `write_all_at`, retomada multi-stream via `IntervalSet`, fallback seguro em `HTTP 200`, detecção de mutação remota (`ETag`/Content-Range) e validação SHA-256/MD5 antes de publicar sem sobrescrita.
  - `native_upload.rs`: upload resumível compatível com Google Drive API v3 com double-buffering, SHA-256 inline de 1 passagem (`verify_ms = 0`), recuperação de `308` parcial, `429`/`503` e expiração `410`.
  - `rclone_opt.rs`: perfis otimizados (`--disable-http2`, `--use-mmap`, `--drive-pacer-min-sleep`, `--drive-pacer-burst`, proteção de memória em `v1.76.0`) e `RcloneDaemon` autenticado local em `127.0.0.1` com desligamento seguro no `Drop`.
  - `selector.rs`: seleção híbrida de motores com fallback seguro.
  - `net_sim.rs` e `perf_lab.rs` + `src-tauri/src/bin/rsend-bench.rs`: simulador HTTP local e Performance Lab com exportação sanitizada JSON/CSV.
  - `clone.rs` e `Live.tsx`: suporte revisado para `rclone v1.75.2` e `v1.76.0`.
- **Frontend React/TypeScript (`src/live/`)**:
  - `Performance.tsx`: seletor de perfis (`Automático`, `Desempenho Máximo`, `Econômico`), banner de diagnóstico real de RAM (`get_engine_diagnostics`), e controles avançados de Motor, Protocolo HTTP e Controlador Adaptativo.
  - `PerformanceLab.tsx`: suítes Rápida/Completa/Personalizada com consentimento explícito obrigatório, cancelamento, tabela com classificação de medição e exportação JSON/CSV.
  - `SpeedChart.tsx` e `Live.tsx`: gráfico SVG leve de velocidade (EWMA + instantânea) e cartões de telemetria real (motor, protocolo, conexões ativas, buffers/pico de RAM, retries/429, saturação).

## 4. Funcionalidades Experimentais ou Pendentes de Validação Real
- **Integração direta de OAuth2 do motor nativo com conta Google Drive real**: os motores `native_download.rs` e `native_upload.rs` estão 100% implementados e testados contra o protocolo real da Google Drive API v3 simulado em `net_sim.rs`, mas a transferência ativa do `live.rs` contra contas reais ainda utiliza `rclone` otimizado como caminho principal estável (com telemetria enriquecida e fallback seguro), aguardando validação em MacBook Air M2 real para ativação por padrão do motor nativo sobre o token OAuth do usuário.
- **Execução em macOS / Apple Silicon (MacBook Air M2, 8 GB RAM) e Google Drive real**: **Ainda não verificado** (este ambiente de desenvolvimento é Linux `arm64` isolado, sem acesso à conta Google do proprietário).

## 5. Testes Executados (Última Validação)
- `npx tsc --noEmit`: **OK (0 erros)**.
- `npx vitest run`: **7/7 arquivos, 34/34 testes passando**.
- `npm run build`: **OK (build de produção em 379 ms)**.
- `cargo test --locked --manifest-path src-tauri/Cargo.toml`: **47 passed, 0 failed, 1 ignored** (`real_upload_resume`, que exige benchmark real autorizado).
- `cargo clippy --manifest-path src-tauri/Cargo.toml`: **OK (0 erros, 0 warnings)**.
- `rsend-bench --release --suite full`: **33/33 cenários concluídos com `integrity_ok=true`**.

## 6. Decisões Negativas e Experimentos Sem Ganho (Não Repetir!)
1. **Concorrência excessiva (32 fluxos em 1 arquivo)**: causou regressão de `-7,9%` em goodput na simulação (241,32 vs 261,95 Mbps em 16 fluxos) consumindo `4×` mais RAM que 8 fluxos — reproduzindo a regressão de `-23,8%` medida pelo proprietário no Google Drive real. Manter teto padrão `<= 16` no modo Automático.
2. **Upload paralelo de partes do mesmo arquivo no Google Drive**: impossível pela API v3 sem fragmentar o arquivo em múltiplos objetos (proibido pelos requisitos) ou introduzir servidor intermediário (proibido). O ganho em upload deve vir de double-buffering + SHA-256 inline + blocos de 16–64 MiB + paralelismo entre arquivos.
3. **Rampa adaptativa lenta (`initial = 2`, `probe_window = 3 s`)**: desperdiçou 40–60% da banda em arquivos de 16–48 MiB na execução v1; substituída na v2 por `initial = 4`, `probe_window = 1,2 s` e passo *slow-start* (`+4`), gerando ganhos de `+57%` a `+110%`.
4. **Otimizações de `rclone` em benchmark de disco local puro**: sem rede/API, `--use-mmap` e mais workers empatam com o `rclone` padrão (~4% de variância em 105–110 ms). Não usar cópia local em disco para calibrar flags HTTP do Google Drive.

## 7. Próximas Ações Recomendadas
1. Revisar e aprovar o Pull Request da branch `manus/performance-engine-v2` após testes no MacBook Air M2.
2. Executar o protocolo de validação em Google Drive real (`docs/TESTING.md` §4) e preencher a tabela real em `docs/BENCHMARKS.md`.
3. Conectar a renovação de token OAuth2 para habilitar o motor nativo Rust diretamente em arquivos grandes individuais do Google Drive real (preservando fallback para `rclone` otimizado).
4. Integrar `RcloneDaemon` (`rclone rcd`) nas listagens do Explorador para reduzir latência de navegação em pastas extensas.
