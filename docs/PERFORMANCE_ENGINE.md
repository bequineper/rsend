# RSend Performance Engine v2 — Arquitetura e Decisões Técnicas

Este documento descreve a arquitetura de alto desempenho implementada na branch `manus/performance-engine-v2` do **Project RSend** (Tauri 2 + Rust + React), com foco em velocidade sustentada real, proteção estrita de memória em máquinas com **8 GB de RAM** (referência: MacBook Air M2) e integridade verificável de ponta a ponta.

## 1. Visão Geral da Arquitetura Híbrida

O RSend adota uma **arquitetura híbrida de motores intercambiáveis** em `src-tauri/src/live/`, eliminando o acoplamento exclusivo ao `rclone` onde o motor nativo em Rust entrega controle superior, mas mantendo o `rclone` otimizado como primeira escolha para lotes de diretórios, clonagem *server-side* e *fallback* estável:

```text
live.rs (Transfer Manager + IPC + Telemetria)
 ├── live/resource.rs        → Global Memory & Resource Governor (8 GB RAM)
 ├── live/adaptive.rs        → Adaptive Performance Engine (EWMA + Hill Climbing + AIMD + Learning)
 ├── live/metrics.rs         → Metrics Collector (goodput, mediana, pico, TTFB, amostras 1 Hz)
 ├── live/selector.rs        → Hybrid Engine Selector + Safe Fallback
 │    ├── live/native_download.rs → Motor Nativo Rust de Download Segmentado (Range + Tail Splitting + Resume)
 │    ├── live/native_upload.rs   → Motor Nativo Rust de Upload Resumível (Double-Buffering + SHA-256 Inline)
 │    ├── live/rclone_opt.rs      → Perfilamento Otimizado rclone + Daemon Local Autenticado (`rclone rcd`)
 │    └── live/clone.rs           → Clonagem Server-Side Drive → Drive (v1.75.2 e v1.76.0)
 ├── live/net_sim.rs         → Simulador HTTP/1.1 & HTTP/2 Local (Banda, Teto/Fluxo, RTT, 429/503, Drops)
 └── live/perf_lab.rs        → Performance Lab (UI + CLI rsend-bench + Exportação Sanitizada JSON/CSV)
```

## 2. Gerenciamento Global de Recursos (`live/resource.rs`)

Em computadores com **8 GB de RAM** (onde macOS + WebView/Tauri + processos do sistema já consomem parte relevante da memória), combinações agressivas de blocos e concorrência degradam rapidamente o desempenho via *swap* (ex.: 64 uploads × 64 MiB = 4 GiB apenas em buffers).

O `MemoryGovernor` aplica:
1. **Detecção real de memória do sistema** (`sysctl hw.memsize` / `vm_stat` no macOS; `/proc/meminfo` no Linux; estimativa conservadora de 8 GiB quando indisponível).
2. **Orçamentos por perfil**:
   - **Automático**: até 25% da RAM total (limitado a 256 MiB em 8 GiB e teto global de 1 GiB).
   - **Desempenho Máximo**: até 35% da RAM total (limitado a 384 MiB em 8 GiB e teto global de 2 GiB).
   - **Econômico (8 GB RAM)**: até 15% da RAM total (limitado a 128 MiB em 8 GiB e teto global de 512 MiB).
3. **Semáforo estrito com *backpressure*** (`MemoryPermit` em blocos de 1 MiB) e rastreamento de pico de memória real (`peak_bytes()`), reduzindo automaticamente concorrência e tamanho de bloco sob pressão de memória (`pressure_ratio >= 0.80`).
4. **Limites de buffers por direção**:
   - **Download nativo**: cada stream utiliza streaming de 256 KiB por escrita (`write_at` / `pwrite`), evitando segurar segmentos inteiros de 8–64 MiB em RAM.
   - **Upload nativo**: cada arquivo mantém apenas 2 buffers (double-buffering: bloco em envio + próximo bloco em preparação), respeitando o `MemoryGovernor`.

## 3. Motor Nativo Rust de Download Segmentado (`live/native_download.rs`)

Projetado para resolver o gargalo central medido no Google Drive (cada fluxo HTTP/TCP individual sofre *throttling* per-stream muito abaixo da banda total do link):

- **Suporte a protocolos HTTP/1.1 e HTTP/2**: configurável via `HttpProtocol::{Http1Only, Http2PriorKnowledge, Auto}`. Mantém **HTTP/1.1 como padrão** para o Google Drive (evitando *head-of-line blocking* de TCP único e janela de fluxo compartilhada do HTTP/2), preservando HTTP/2 selecionável para comparação A/B no Performance Lab.
- **Escalonamento Dinâmico + *Dynamic Tail Splitting***: quando um worker termina um segmento e a fila de segmentos pendentes já está vazia, o escalonador localiza o worker ativo com maior volume restante (`>= 2 MiB`) e divide sua cauda ao meio de forma atômica (`AtomicU64`), eliminando o efeito *straggler* no final do arquivo.
- **Escrita paralela segura e atômica**: pré-alocação do arquivo `.rsend-native.<hash>.part` e escrita direta em deslocamento (`FileExt::write_all_at` em Unix / `seek_write` em Windows) sem bloqueios entre threads, seguida de publicação segura com `hard_link` / `rename` sem sobrescrever arquivos existentes.
- **Retomada multi-stream por mapa de intervalos**: diferentemente do legado (que forçava 1 conexão para manter retomada), o motor nativo salva o mapa de intervalos concluídos (`IntervalSet`) em arquivo auxiliar `.intervals.json` durante a transferência e em caso de cancelamento, permitindo retomar exatamente os intervalos faltantes com múltiplas conexões.
- **Fallback e proteção de integridade**:
  - Se o servidor responder `HTTP 200` ignorando `Range`, entra automaticamente em *fallback* seguro para fluxo único.
  - Valida `Content-Range` e `ETag` entre segmentos, abortando com erro claro se o arquivo remoto for alterado durante a transferência.
  - Verifica SHA-256 ou MD5 completo no arquivo parcial antes da publicação final.
  - Trata `HTTP 429` (`Retry-After`), `503` e quedas no meio do corpo com *backoff* exponencial + *jitter* e re-enfileiramento apenas do subintervalo faltante.

## 4. Motor Nativo Rust de Upload Resumível em Pipeline (`live/native_upload.rs`)

Respeita integralmente a especificação da Google Drive API v3 (sessões resumíveis sequenciais, sem fragmentar arquivos do usuário nem usar servidores intermediários):

- **Double-buffering + Read-ahead + SHA-256 Inline (1 passagem)**: uma tarefa dedicada lê o arquivo sequencialmente em blocos alinhados a múltiplos de 256 KiB (padrão 16–64 MiB conforme o `MemoryGovernor`), alimenta o digestor `Sha256` em paralelo durante a própria leitura do disco (eliminando a passagem extra de hash antes do envio) e envia o bloco pronto por um canal limitado (`mpsc::channel(1)`), mantendo o disco e a rede ocupados simultaneamente.
- **Conformidade com protocolo resumível Google Drive**:
  - Inicia sessão (`POST` com `X-Upload-Content-Length`), suportando arquivo de `0 bytes`.
  - Envia blocos via `PUT` com `Content-Range: bytes start-end/total`.
  - Trata `HTTP 308 Resume Incomplete` (incluindo confirmações parciais `Range: bytes=0-X`, recuando e reenviando a partir de `X + 1`), consulta offset confirmado (`Content-Range: bytes */total`) após erro de rede, trata `429`/`503` com backoff + jitter e detecta expiração de sessão `404`/`410`.
  - Compara o SHA-256 retornado pelo servidor na resposta final `200`/`201` com o SHA-256 calculado em 1 passagem.

## 5. Controlador Adaptativo (`live/adaptive.rs`)

Implementa controle fechado puramente local e determinístico (sem APIs externas de IA):

- **Sinais observados**: velocidade instantânea, EWMA (`alpha = 0.35`), mediana recente, número de conexões ativas, erros `429`/`5xx`, retentativas e razão de pressão de memória.
- **Algoritmo**:
  1. **Inicialização**: escolhe ponto de partida conservador ou carrega o melhor perfil aprendido localmente para o par `(direção, classe de tamanho)` (com validade/expiração por idade).
  2. **Hill Climbing com evidência de ganho**: após período de aquecimento (`cooldown`), aumenta conexões gradualmente apenas se o ganho sustentado de goodput for `>= 4%` em relação ao nível anterior.
  3. **Detecção de saturação e reversão de regressão**: se aumentar conexões reduzir ou estagnar o goodput (ou repetir estagnação em 2 ciclos), marca `saturated = true`, reverte para o melhor nível medido (preferindo menor número de conexões para boa eficiência energética/RAM) e entra em modo estável.
  4. **AIMD defensivo**: qualquer pico de `HTTP 429`, `5xx` ou pressão de memória acima de 80% aplica redução multiplicativa imediata (`* 0.65`, mínimo 1), evitando tempestades de retentativas e exaustão de RAM.
- **Aprendizado local**: persiste perfis aprendidos em arquivo JSON privado no diretório de estado do RSend, sem credenciais ou nomes de arquivos do usuário.

## 6. Otimização do `rclone` e Daemon Local (`live/rclone_opt.rs`)

- **Flags otimizadas verificadas em `rclone v1.75.2` e `v1.76.0`**:
  - `--disable-http2` para evitar multiplexação de fluxos Google Drive em uma única conexão TCP;
  - `--use-mmap` para devolver buffers ociosos ao SO em máquinas de 8 GB RAM;
  - `--drive-pacer-min-sleep=10ms` e `--drive-pacer-burst=200` (melhorando a cadência de criação/listagem em lotes de arquivos pequenos);
  - `--multi-thread-streams` / `--multi-thread-chunk-size` / `--drive-chunk-size` / `--max-buffer-memory` coerentes com o `MemoryGovernor`.
- **Daemon persistente local (`RcloneDaemon`)**: implementa suporte a `rclone rcd` restrito a `127.0.0.1` com porta efêmera e autenticação básica com token aleatório efêmero por execução + desligamento automático no `Drop`, reduzindo o custo de inicialização de processo e re-leitura de tokens OAuth entre operações repetitivas.

## 7. Seleção Híbrida de Motores e Fallback Seguro (`live/selector.rs`)

Regras de seleção no modo `Automático`:
- **Clonagem Drive → Drive**: sempre motor de cópia *server-side* (`rclone`, suportando `v1.75.2` e `v1.76.0`).
- **Arquivo grande individual (`>= 32 MiB`) com acesso direto ao endpoint/token**: elegível para **Motor Nativo Rust** (download multi-stream com retomada por intervalos ou upload double-buffered com SHA-256 inline), com fallback automático para `rclone` otimizado caso o token direto não esteja disponível ou o ambiente exija recursos específicos do remote `rclone` (ex.: remotes crypt/custom).
- **Pastas, seleções múltiplas e lotes de arquivos pequenos**: **rclone otimizado** (aproveitando paralelismo entre arquivos, `--fast-list`, `--checkers`, `--immutable --checksum` e comparação de diretório).
- **Compatibilidade e comparação**: o usuário pode selecionar explicitamente `Automático (Híbrido)`, `Motor Nativo Rust`, `rclone otimizado` ou `rclone legado (comparação)` no modo Avançado.
