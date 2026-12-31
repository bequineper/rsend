# Guia de Testes e Validação — RSend Performance Engine v2

Este documento descreve como executar toda a bateria de validação automatizada e os experimentos manuais em hardware real (MacBook Air M2 + Google Drive).

## 1. Validação Automatizada (Linux / macOS)

### Frontend (TypeScript, Vitest, Vite)
```bash
npm ci
npx tsc --noEmit
npx vitest run
npm run build
```

Cobertura de testes de interface (`src/test/`):
- `src/test/tuning.test.tsx`: limites de tuning, presets, modo automático/avançado e validação de payload.
- `src/test/performance-lab.test.tsx`: consentimento obrigatório do Performance Lab, gráfico `SpeedChart`, alternância entre perfis (`Automático`, `Desempenho Máximo`, `Econômico`) e validação dos novos campos `mode`, `engine`, `protocol`, `adaptive`.
- `src/test/queue.test.tsx`: fila sequencial persistente, pausa após lote, parada em erro/cancelamento e retomada manual.
- `src/test/live.test.tsx`: confirmação de caminhos, download/upload/clonagem e cancelamento.
- `src/test/rive-regressao.test.tsx` e `src/test/app.test.tsx`: regressões de navegação e preservação de subpastas.

### Backend Rust (`src-tauri`)
```bash
cargo test --locked --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml
```

Principais cenários testados em `cargo test` (**47 testes unitários e de integração**):
- **Download nativo segmentado (`native_download.rs`)**: download multi-stream 1/8 conexões com *dynamic tail splitting*, arquivo de `0 bytes`, tamanho não-múltiplo do bloco, HTTP/2 prior knowledge, falhas injetadas (`HTTP 429` com `Retry-After`, `HTTP 503`, queda de conexão no meio do corpo), fallback seguro quando o servidor responde `HTTP 200` sem suporte a `Range`, detecção de mutação remota (`ETag`/tamanho alterado), e retomada real de download multi-stream via arquivo de intervalos.
- **Upload nativo em pipeline (`native_upload.rs`)**: double-buffering + SHA-256 inline de 1 passagem, arquivo de `0 bytes`, confirmação parcial `HTTP 308` com recuo de offset, recuperação de `HTTP 429`/`503` tanto na inicialização quanto no `PUT`, tratamento de expiração de sessão `HTTP 410` e retomada a partir de offset confirmado pelo servidor.
- **Controlador adaptativo (`adaptive.rs`)**: aquecimento, ganho real via Hill Climbing, detecção de saturação, reversão de regressão, redução multiplicativa AIMD em `429`/pressão de memória e persistência local de perfis aprendidos.
- **Gerenciador de recursos (`resource.rs`)**: detecção de RAM, orçamento estrito para 8 GB de RAM nos perfis Automático/Máximo/Econômico, semáforo com backpressure e rejeição segura sob pressão.
- **Otimizações rclone (`rclone_opt.rs`)**: construção de flags otimizadas vs legado e ciclo de vida do daemon autenticado local `rclone rcd` em `127.0.0.1`.
- **Performance Lab (`perf_lab.rs`)**: exigência de consentimento, execução da suíte rápida em servidor local simulado e sanitização da exportação JSON/CSV (sem tokens, credenciais ou caminhos sensíveis).

## 2. Benchmark Reproduzível via CLI (`rsend-bench`)

O binário `rsend-bench` executa testes sintéticos locais em `127.0.0.1` sem acessar contas reais nem arquivos pessoais:

```bash
# Suíte rápida (~20–30 s)
cargo run --release --locked --manifest-path src-tauri/Cargo.toml --bin rsend-bench -- --suite quick

# Suíte completa (perfis 50 Mbps, 100 Mbps, 300 Mbps e 1 Gbps + HTTP/1.1 vs HTTP/2 + Adaptativo + rclone legado vs otimizado)
cargo run --release --locked --manifest-path src-tauri/Cargo.toml --bin rsend-bench -- \
  --suite full \
  --json /tmp/rsend-bench-full.json \
  --csv /tmp/rsend-bench-full.csv
```

> **Classificação de evidências**: todos os resultados do `rsend-bench` e do Performance Lab são rotulados explicitamente como **Medido por simulação** (quando passam pelo simulador de rede `net_sim.rs`) ou **Medido em infraestrutura local** (quando executados sobre filesystem/loopback com `rclone` local sem simulação de gargalo).

## 3. Performance Lab na Interface do Aplicativo

1. Abra o RSend (`npm run tauri dev`) e acesse **Configurações**.
2. Role até o cartão **Performance Lab**.
3. Leia o aviso e marque a caixa de **consentimento explícito** para criação/remoção de arquivos sintéticos temporários.
4. Execute **Teste Rápido**, **Teste Completo** ou **Teste Personalizado** (configurando banda simulada, teto por fluxo, RTT, tamanho, conexões, bloco, protocolo e direção).
5. Acompanhe o progresso em tempo real (com botão **Cancelar** disponível a qualquer momento) e exporte os relatórios sanitizados em **JSON** ou **CSV**.

## 4. Protocolo de Validação em Hardware Real (MacBook Air M2 + Google Drive)

Os testes neste sandbox Linux arm64 **não executam em macOS nem contra a conta Google Drive real do proprietário**. Ao testar no MacBook Air M2 (8 GB RAM):

1. Medir a banda de referência imediatamente antes com `networkQuality -v` (anotar download, upload e responsividade/RTT).
2. Usar **apenas uma pasta sintética dedicada** (ex.: `RSend-Bench-Tmp`) no SSD local e no Google Drive, com arquivos gerados por `dd if=/dev/urandom` (100 MB, 500 MB, 1 GB e lote de 100 arquivos pequenos).
3. Comparar na mesma janela de horário:
   - Modo **Automático (Híbrido)** vs **rclone legado** vs **rclone otimizado** vs **Motor Nativo Rust**.
   - Protocolo **HTTP/1.1** vs **HTTP/2** em um arquivo de 500 MB / 1 GB.
   - Monitorar `Activity Monitor` (Memory Pressure / Swap Used) durante lotes de 8 e 64 arquivos para confirmar ausência de swap excessivo nos 8 GB de RAM.
4. Registrar os resultados na tabela "Medido no Google Drive real" em `docs/BENCHMARKS.md`.
