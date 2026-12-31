# Benchmarks e Matriz Experimental — RSend Performance Engine v2

Este documento registra todas as medições obtidas durante a missão `manus/performance-engine-v2`, com classificação explícita da origem de cada dado:
- **Medido no Google Drive real (baseline histórica v0.6.0)**: medições fornecidas pelo proprietário em MacBook Air M2 (8 GB RAM) antes das otimizações.
- **Medido por simulação**: medições executadas no simulador HTTP/1.1 e HTTP/2 local (`src-tauri/src/live/net_sim.rs`) via `rsend-bench --release --suite full`, com modelagem de banda total, teto por fluxo, latência RTT e injeção de falhas (`429`, `503`, queda *mid-body*).
- **Medido em infraestrutura local**: medições executadas sobre o sistema de arquivos local com o binário real `rclone v1.76.0` (sem acesso à conta Google Drive).
- **Ainda não verificado**: validação pós-v2 em MacBook Air M2 real contra o Google Drive real (protocolo descrito em `docs/TESTING.md`).

> **Ambiente de execução da suíte automatizada**: Linux `arm64` (Ubuntu 24.04), Rust `1.97.1`, `rclone v1.76.0`, compilação `--release --locked`. Todos os 33 cenários concluíram com **100% de integridade verificada (SHA-256)** (`ok=true`).

---

## 1. Baseline Histórica do Proprietário — Medido no Google Drive real (v0.6.0)

Referência medida no MacBook Air M2 (8 GB RAM) com `networkQuality`: **Upload 60,26 Mbps** / **Download 57,20 Mbps**.

| Cenário (v0.6.0, Google Drive real) | Velocidade medida | Aproveitamento da banda | Observação |
| :--- | ---: | ---: | :--- |
| Upload 500 MB (retomado, 1 arquivo) | 22,11 Mbps | 36,7% | Limitado por protocolo sequencial + custo de verificação/espera |
| Upload lote 8 arquivos | 25,72 Mbps | 42,7% | Paralelismo moderado entre arquivos |
| Upload lote 64 arquivos | 38,04 Mbps | 63,1% | Melhor aproveitamento histórico de upload |
| Download 500 MB (1 conexão) | 11,36 Mbps | 19,9% | Forte limitação per-stream do Google Drive |
| Download 500 MB (8 conexões) | 17,70 Mbps | 30,9% | Ganho de +55,8% sobre 1 conexão |
| Download 500 MB (16 conexões) | 20,93 Mbps | 36,6% | Melhor ponto individual (+84,2% sobre 1 conexão) |
| Download 500 MB (32 conexões) | 15,94 Mbps | 27,9% | **Regressão** (-23,8% vs 16 conexões) por contenção/overhead |
| Download lote 8 arquivos | 18,92 Mbps | 33,1% | — |
| Download lote 64 arquivos | 28,61 Mbps | 50,0% | Melhor aproveitamento histórico de download |

---

## 2. Matriz Experimental Completa (`rsend-bench --release --suite full`, 33 cenários)

### 2.1 Download Segmentado Nativo Rust — 1 fluxo vs 8 fluxos H1 vs Adaptativo (Medido por simulação)

Todos os testes abaixo foram executados sobre o simulador HTTP local (`127.0.0.1`) com teto de banda por fluxo (modelando o *throttling* per-stream observado no Google Drive), verificação SHA-256 completa pós-download e *dynamic tail splitting*.

| Perfil de rede (Banda / Teto por fluxo / RTT) | Tamanho | 1 fluxo (goodput) | 8 fluxos H1 (goodput / uso) | Ganho 8c vs 1c | Adaptativo v2 (goodput / uso / pico fluxos) | Pico RAM (8c / Adap) | Integridade |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | :---: |
| 50 Mbps / 12 Mbps/fluxo / 50 ms | 16 MiB | 9,37 Mbps (18,7%) | **43,37 Mbps** (86,7%) | **+362,9% (4,63×)** | **38,12 Mbps** (76,2% / 8) | 4,0 / 4,0 MiB | OK |
| 100 Mbps / 20 Mbps/fluxo / 20 ms | 24 MiB | 16,02 Mbps (16,0%) | **80,01 Mbps** (80,0%) | **+399,4% (4,99×)** | **72,58 Mbps** (72,6% / 8) | 4,0 / 4,0 MiB | OK |
| 100 Mbps / 20 Mbps/fluxo / 100 ms | 24 MiB | 15,40 Mbps (15,4%) | **80,04 Mbps** (80,0%) | **+419,7% (5,20×)** | **71,35 Mbps** (71,3% / 8) | 4,0 / 4,0 MiB | OK |
| 300 Mbps / 45 Mbps/fluxo / 50 ms | 32 MiB | 34,48 Mbps (11,5%) | **259,39 Mbps** (86,5%) | **+652,3% (7,52×)** | **149,63 Mbps** (49,9% / 8) | 4,0 / 4,0 MiB | OK |
| 500 Mbps / 75 Mbps/fluxo / 20 ms | 40 MiB | 58,02 Mbps (11,6%) | **333,23 Mbps** (66,6%) | **+474,3% (5,74×)** | **217,08 Mbps** (43,4% / 4) | 4,0 / 2,0 MiB | OK |
| 1000 Mbps / 150 Mbps/fluxo / 5 ms | 48 MiB | 106,64 Mbps (10,7%) | **784,44 Mbps** (78,4%) | **+635,6% (7,36×)** | **398,59 Mbps** (39,9% / 4) | 4,0 / 2,0 MiB | OK |
| 300 Mbps / 40 Mbps/fluxo / 200 ms | 24 MiB | 27,63 Mbps (9,2%) | **133,08 Mbps** (44,4%) | **+381,6% (4,82×)** | **99,98 Mbps** (33,3% / 8) | 4,0 / 4,0 MiB | OK |

> **Nota sobre o Adaptativo em links de 500 Mbps e 1 Gbps**: os arquivos sintéticos de 40–48 MiB terminaram em apenas `1,15 s–1,66 s` com os 4 fluxos iniciais (antes mesmo da conclusão da primeira sonda completa de `1,2 s`). Em arquivos reais de produção audiovisual (500 MB–50 GB), o controlador dispõe de dezenas de segundos para escalar de 4 → 8 → 12 → 16 fluxos e estacionar no platô de saturação.

### 2.2 Iteração de Engenharia no Controlador Adaptativo — v1 vs v2 (Medido por simulação)

A primeira execução da matriz completa (`rsend-bench-full.csv`, v1) expôs um gargalo real: o controlador iniciava com `2` fluxos e janela de aquecimento de `3,0 s`. Após otimizar a rampa para início em `4` fluxos, janela de sonda de `1,2 s` e passo ágil *slow-start* (`+4` antes da primeira saturação), os ganhos medidos na repetição (`rsend-bench-full-v2.csv`) foram:

| Cenário Adaptativo | v1 (2 fluxos / 3 s) | v2 (4 fluxos / 1,2 s + slow-start) | Ganho real v2 vs v1 |
| :--- | ---: | ---: | ---: |
| 50 Mbps / 50 ms | 24,27 Mbps (48,5%) | **38,12 Mbps** (76,2%) | **+57,1%** |
| 100 Mbps / 20 ms | 41,95 Mbps (42,0%) | **72,58 Mbps** (72,6%) | **+73,0%** |
| 100 Mbps / 100 ms | 39,99 Mbps (40,0%) | **71,35 Mbps** (71,3%) | **+78,4%** |
| 300 Mbps / 50 ms | 71,11 Mbps (23,7%) | **149,63 Mbps** (49,9%) | **+110,4%** |
| 500 Mbps / 20 ms | 111,08 Mbps (22,2%) | **217,08 Mbps** (43,4%) | **+95,4%** |
| 1000 Mbps / 5 ms | 200,06 Mbps (20,0%) | **398,59 Mbps** (39,9%) | **+99,2%** |
| 300 Mbps / 200 ms | 53,34 Mbps (17,8%) | **99,98 Mbps** (33,3%) | **+87,4%** |

### 2.3 Curva de Concorrência (1, 4, 8, 16, 32 fluxos) e Protocolo (HTTP/1.1 vs HTTP/2) em 300 Mbps / 50 ms (Medido por simulação)

| Configuração (32 MiB, 300 Mbps, 45 Mbps/fluxo, RTT 50 ms) | Goodput | Percebido (incl. SHA-256) | Mediana | Pico | Uso da banda | Pico RAM | Integridade |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | :---: |
| 1 fluxo HTTP/1.1 | 34,48 Mbps | 34,08 Mbps | 33,41 Mbps | 50,22 Mbps | 11,5% | 0,5 MiB | OK |
| 4 fluxos HTTP/1.1 | 118,58 Mbps | 114,04 Mbps | 117,14 Mbps | 150,61 Mbps | 39,5% | 2,0 MiB | OK |
| 8 fluxos HTTP/1.1 | 259,39 Mbps | 238,63 Mbps | 300,29 Mbps | 334,03 Mbps | 86,5% | 4,0 MiB | OK |
| **16 fluxos HTTP/1.1** | **261,95 Mbps** | **240,57 Mbps** | **325,15 Mbps** | 334,50 Mbps | **87,3%** | 8,0 MiB | OK |
| 32 fluxos HTTP/1.1 | 241,32 Mbps | 223,25 Mbps | 266,97 Mbps | 534,85 Mbps | 80,4% | 16,0 MiB | OK |
| 8 fluxos HTTP/2 (prior knowledge) | 261,08 Mbps | 240,05 Mbps | 300,22 Mbps | 334,43 Mbps | 87,0% | 4,0 MiB | OK |

**Achados importantes**:
- **Ponto ótimo e retorno decrescente**: de 8 para 16 fluxos o ganho marginal foi de apenas `+1,0%` dobrando a RAM (4 → 8 MiB); em **32 fluxos houve regressão real de `-7,9%`** (261,95 → 241,32 Mbps) consumindo `4×` mais RAM que 8 fluxos, confirmando o mesmo comportamento medido pelo proprietário no Google Drive real. Isso valida a regra do `AdaptiveController` de exigir ganho `>= 4%` e preferir menor concorrência em empate.
- **HTTP/1.1 vs HTTP/2**: no simulador loopback (sem perda de pacotes TCP real), HTTP/2 empatou com HTTP/1.1 (261,08 vs 259,39 Mbps). Em redes reais com perda de pacotes e balanceadores Google Front End, HTTP/2 multiplexado sobre 1 conexão TCP sofre *head-of-line blocking* e janela de fluxo compartilhada — por isso **HTTP/1.1 permanece como padrão** e HTTP/2 fica disponível para comparação A/B no Performance Lab.

### 2.4 Upload Nativo em Pipeline (Double-Buffering + SHA-256 Inline de 1 Passagem) (Medido por simulação)

| Cenário de Upload (Resumable PUT, 1 arquivo) | Tamanho | Bloco | Goodput | Percebido | Tempo de hash pós-envio (`verify_ms`) | Pico RAM | Integridade |
| :--- | ---: | ---: | ---: | ---: | ---: | ---: | :---: |
| 100 Mbps / 50 ms (teto 48 Mbps/fluxo) | 32 MiB | 4 MiB | 43,81 Mbps | 43,44 Mbps | **0 ms** (inline) | 8,0 MiB | OK |
| 100 Mbps / 50 ms | 32 MiB | 8 MiB | 45,40 Mbps | 45,01 Mbps | **0 ms** (inline) | 16,0 MiB | OK |
| 100 Mbps / 50 ms | 32 MiB | 16 MiB | 46,17 Mbps | 45,76 Mbps | **0 ms** (inline) | 32,0 MiB | OK |
| 100 Mbps / 50 ms | 32 MiB | 32 MiB | **46,55 Mbps** | **46,14 Mbps** | **0 ms** (inline) | 32,0 MiB | OK |
| 500 Mbps / 20 ms | 64 MiB | 64 MiB | **190,64 Mbps** | **189,24 Mbps** | **0 ms** (inline) | 64,0 MiB | OK |

**Achados importantes**:
- Aumentar o bloco de 4 MiB → 32 MiB reduziu o impacto do RTT por confirmação `308`/`200` (+6,3% em 100 Mbps / 50 ms), enquanto o cálculo **SHA-256 inline de 1 passagem** eliminou `100%` da leitura extra pós-envio (`verify_ms = 0 ms`).
- Acima de 32–64 MiB, o ganho marginal por arquivo cai rapidamente enquanto o custo de RAM dobra (2 × tamanho do bloco no double-buffering). Para 8 GB de RAM, **16–32 MiB** (Automático) e **64 MiB** (Desempenho Máximo) representam o ponto de maior eficiência por MiB de RAM.
- Como a Google Drive API v3 **não permite upload paralelo de partes independentes do mesmo arquivo**, o ganho principal em lotes continua sendo o paralelismo controlado entre arquivos simultâneos.

### 2.5 Resiliência sob Falhas e Comparação `rclone` Local

| Cenário | Origem da medição | Goodput | Percebido | Retentativas / 429 | Pico RAM | Integridade |
| :--- | :--- | ---: | ---: | ---: | ---: | :---: |
| Download 100 Mbps / 40 ms + injeção `429` + `503` + queda *mid-body* (16 MiB) | Medido por simulação | **59,27 Mbps** | 58,11 Mbps | 3 / 1 | 2,5 MiB | OK |
| `rclone` padrão (lote `64 × 1 MiB`, 8 transfers, 16 MiB chunk) | Medido em infraestrutura local | 5.093,36 Mbps | 5.093,36 Mbps | 0 / 0 | — (proc. externo) | OK |
| `rclone` otimizado (`--use-mmap`, 16 transfers, 32 MiB chunk) | Medido em infraestrutura local | 4.853,48 Mbps | 4.853,48 Mbps | 0 / 0 | — (proc. externo) | OK |

**Decisão negativa / transparência**: no benchmark local sobre disco SSD/NVMe (`105 ms` vs `110 ms`), não há rede nem API Google Drive, portanto `--use-mmap`, `--disable-http2` e `--drive-pacer-min-sleep` não têm gargalo de rede para eliminar e apresentam empate técnico dentro da variância de ~4% de inicialização do processo. A validação comparativa real de `rclone` padrão vs otimizado sobre o Google Drive permanece classificada como **Ainda não verificado** até execução no MacBook Air M2.

---

## 3. Como Reproduzir

```bash
cargo run --release --locked --manifest-path src-tauri/Cargo.toml --bin rsend-bench -- \
  --suite full \
  --json /tmp/rsend-bench-full.json \
  --csv /tmp/rsend-bench-full.csv
```
