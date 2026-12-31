# Pesquisa Internacional de Engenharia de Desempenho — Project RSend

**Data da pesquisa:** 30–31 de dezembro de 2026  
**Branch:** `manus/performance-engine-v2`  
**Escopo:** Transferências de alto desempenho (1 GB–200 GB por arquivo; 50 GB–1 TB por projeto; milhares de arquivos) entre computadores desktop (referência: MacBook Air M2, 8 GB RAM) e Google Drive via API v3, rclone e motores nativos em Rust.

> **Critério de rigor:** Cada evidência abaixo é classificada explicitamente como **Documentação oficial**, **Código-fonte verificado**, **Artigo/RFC**, **Relato medido**, **Sondagem ao vivo** ou **Relato anedótico**. Nenhuma métrica simulada ou de terceiros é apresentada como benchmark real do Google Drive.

---

## 1. Resumo Executivo e Decisões Arquiteturais

1. **Upload de um único arquivo no Google Drive é estritamente sequencial por protocolo (Documentação oficial).** A API v3 (`uploadType=resumable`) exige envio contíguo em múltiplos de 256 KiB (exceto o bloco final) guiado pelo header `Range` da resposta `308 Resume Incomplete`. Não existe API pública de upload paralelo de partes de um mesmo arquivo (Issue Tracker `220523936` segue aberta sem implementação). Paralelismo de upload deve ocorrer **entre arquivos independentes**, enquanto para um único arquivo grande o ganho real vem de: **pipeline double-buffered (leitura + envio sobrepostos), cálculo de SHA-256 inline na primeira passagem, reuso de cliente HTTP persistente, blocos maiores (32–128 MiB) ou stream contínuo dentro da sessão retomável, e retry com recuperação via `bytes */TOTAL`**.
2. **Download de um único arquivo suporta paralelismo por intervalos HTTP Range (Documentação oficial + RFC 9110).** `GET /drive/v3/files/{id}?alt=media` aceita `Range: bytes=S-E`. O gargalo crítico no RSend 0.6.0 é que, no modo padrão (`resume: true`), qualquer download individual `>= 64 MiB` chama `rclone cat --offset`, que no código-fonte do rclone (`operations.Cat`) é **serializado em 1 único fluxo** e seguido de leitura completa extra para `/sbin/md5`. Um **motor nativo Rust de download segmentado** com escrita posicional (`pwrite`/`seek_write`), mapa durável de intervalos concluídos e **roubo dinâmico de cauda (dynamic tail splitting)** entrega simultaneamente alta velocidade paralela e retomada real.
3. **HTTP/1.1 vs HTTP/2 vs HTTP/3 (Código-fonte + Sondagem ao vivo + Evidência medida):**
   - Sondagens `curl` realizadas em 31/12/2026 confirmam que `www.googleapis.com` negocia HTTP/1.1 e HTTP/2 nos endpoints de upload e download e anuncia `Alt-Svc: h3=":443"`.
   - O próprio `rclone` (v1.75.2 e v1.76.0) mantém **`--drive-disable-http2=true` por padrão** porque múltiplos fluxos multiplexados em 1 TCP H2 atingiram **160 MB/s** contra **320 MB/s** em 4 conexões HTTP/1.1 no Drive (Issue `#3631`).
   - Em benchmarks oficiais do `curl` em localhost HTTPS (100×500 MB), HTTP/1.1 obteve mediana **3,69 GB/s** vs **2,51 GB/s** em HTTP/2 (HTTP/2 usou menos RSS: 13,9 MB vs 21,2 MB).
   - **Decisão:** Adotar **pool persistente HTTP/1.1 como padrão** para transferências bulk no motor nativo, expondo **HTTP/2 com janelas configuráveis** como variante de comparação A/B no Performance Lab. **Descartar HTTP/3 no caminho padrão** (`reqwest`/`h3` ainda são experimentais/instáveis e estudos acadêmicos indicam maior custo de CPU em downloads >20 MB).
4. **Cotas atuais do Google Drive (Dezembro de 2026 — Documentação oficial):** O modelo oficial usa **unidades ponderadas**: `1.000.000 units/min/projeto` e `325.000 units/min/usuário/projeto`. `files.get?alt=media` custa **200 units** (~27,08 requisições/s teóricas por usuário/projeto), `files.list` custa **100 units**, `files.create`/`update` custa **50 units**, `files.get` (metadados) custa **5 units**. Limite Workspace de upload/cópia: **750 GB / 24h** (arquivo máximo: 5 TB). Limite de egress de `1 TiB/dia/projeto` publicado como **ainda não aplicado**. Consequência direta: segmentos de download minúsculos desperdiçam cota rapidamente; preferir segmentos de **8–32 MiB** (ou adaptativos).
5. **Mudança crítica no `rclone` entre v1.75.2 e v1.76.0 (Código-fonte verificado):** Na `v1.75.2` (empacotada no DMG do RSend), chunks de upload do Drive são alocados diretamente na heap Go (`make([]byte, ChunkSize)`), fora do semáforo de `--max-buffer-memory`. Na `v1.76.0`, migraram para o pool global (`pool.Global()`), exigindo orçamento de memória ciente da versão para evitar starvation/bloqueio em `max-buffer-memory` apertado.
6. **Controle Adaptativo (Artigos/RFCs + Engenharia de Produção):** Combinar **EWMA com decaimento temporal**, **Hill Climbing orientado a goodput** (com histerese, threshold de ganho marginal >= 4% e preferência pela menor concorrência equivalente), **backoff multiplicativo AIMD** em 429/5xx/inflação de latência, **dimensionamento dinâmico de chunks** e **orçamento global de memória** seguro para máquinas de 8 GB RAM. Descartar otimização bayesiana como controlador online primário (alto custo de exploração em transferências não estacionárias).

---

## 2. Google Drive API v3 — Protocolo, Transporte e Cotas

| Aspecto | Fato verificado | Fonte e classificação | Aplicabilidade ao RSend |
|---|---|---|---|
| Upload resumível de 1 arquivo | Sequencial, guiado pelo header `Range` da resposta `308 Resume Incomplete`; chunks múltiplos de 256 KiB (262.144 bytes) exceto o final | Google Drive API `manage-uploads` (Doc. oficial) [G1] | Motor nativo de upload deve ser máquina de estados ordenada com offset confirmado pelo servidor |
| Upload paralelo de partes do mesmo arquivo | Não existe na API v3; feature request `220523936` (2022) segue `Assigned` sem entrega; relatos de `503` em `PUT` paralelo | Google Issue Tracker [G5][G6], Stack Overflow (Relato pessoal) [G7] | **Descartado** paralelismo intra-arquivo no upload; paralelizar apenas entre arquivos distintos |
| Stream contínuo em 1 `PUT` resumível | Oficialmente suportado e recomendado pelo Google por reduzir fronteiras de requisição; recuperável via `bytes */TOTAL` | Google Drive API `manage-uploads` (Doc. oficial) [G1] | Avaliar no Performance Lab junto com blocos de 4–256 MiB |
| Modelo analítico de overhead de bloco (1 Gbps, L=100 ms) | 4 MiB: 25,1% efic. (~30 MiB/s); 16 MiB: 57,3% (~68 MiB/s); 64 MiB: 84,3% (~100 MiB/s); 128 MiB: 91,5% (~109 MiB/s) | Cálculo analítico `C / (C + B*L)` | Explica por que blocos de 16 MiB subutilizam links rápidos de maior latência; usar chunks maiores/adaptativos |
| Download HTTP Range paralelo | `files.get?alt=media` suporta `Range: bytes=S-E`; validar `206`, `Content-Range`, `size`, `headRevisionId`/`version` e `md5Checksum`/`sha256Checksum`; enviar `Accept-Encoding: identity` | Google `manage-downloads` [G3], `files` ref [G4], RFC 9110 [G9] | Base do Motor Nativo Rust de Download Segmentado com validação rigorosa |
| Cotas ponderadas (Dez/2026) | 1.000.000 units/min/projeto; 325.000 units/min/usuário/projeto; `alt=media`=200, `list`=100, `create`=50, `get`=5; upload/cópia 750 GB/24h | Google Drive `quotas` (atual. 12/12/2026) [G2], Workspace limits [G16] | Evitar explosão de pequenas requisições Range; respeitar 429/403 com backoff exponencial + jitter (0–1000 ms, teto 32–64s) |
| Cliente OAuth próprio | Isola cota do projeto e permite monitoramento/escalonamento (Standard/Scaled em 2027); **não** aumenta cota por usuário de 750 GB/24h nem promete banda extra por si só | Google `quotas` [G2], `quota-usage-tiers` [G17], rclone Drive docs [G18] | Manter suporte e orientação clara para OAuth próprio (rclone retira client ID compartilhado em 2026) |
| Listagem e metadados | `pageSize=1000`, `fields` mínimo, `corpora=user`/`drive` (evitar `allDrives`), evitar ordenar por `createdTime`; batch até 100 chamadas (não suporta mídia nem reduz custo de cota) | Google `files.list` [G19], `performance` [G20] | Reduzir chamadas redundantes de `lsjson` e aproveitar `--fast-list` em árvores grandes |

---

## 3. Rclone — Internals, Parâmetros e Benchmarks de Alta Velocidade

### 3.1 Comportamento real verificado no código-fonte (`v1.75.2` e `v1.76.0`)

| Flag / Recurso | Padrão | Comportamento real no código-fonte | Implicação para o RSend |
|---|---|---|---|
| `--transfers` | `4` | Arquivos simultâneos em `copy`/`sync`; **não** paraleliza chunks de 1 upload Drive | Aumentar apenas em lotes multi-arquivo |
| `--checkers` | `8` | Comparações paralelas e concorrência de `ListR` | Manter 8–16 em pastas grandes; reduzir em 1 arquivo |
| `--buffer-size` | `16 MiB` | Read-ahead assíncrono (`asyncreader`) separado do chunk de upload Drive | Não confundir com `--drive-chunk-size` |
| `--max-buffer-memory` | `-1` (off) | Semáforo no `pool.Global()` (**não** limita RSS total); cobre chunks Drive só na `v1.76.0+` | Na `v1.76.0+`, nunca definir menor que o working set ativo de chunks + read-ahead (risco de bloqueio) |
| `--drive-chunk-size` | `8 MiB` | Bloco sequencial de upload resumível (potência de 2 >= 256 KiB); **sem efeito em download** | Testar 32, 64, 128 MiB dentro do orçamento de RAM |
| `--drive-upload-cutoff` | `8 MiB` | Arquivos `< cutoff` usam upload direto (`CallNoRetry`) | Manter padrão ou ajustar conforme perfil de pequenos arquivos |
| `--multi-thread-streams` | `4` | Streams Range paralelos em `copy` para destino local (`OpenWriterAt`); **ignorado em `cat` e upload Drive** | Para download local via rclone, usar `copy` (nunca `cat`) |
| `--multi-thread-cutoff` / `--multi-thread-chunk-size` | `256 MiB` / `64 MiB` | Ativa multithread quando `size >= cutoff`; escreve com buffer de 128 KiB (`--multi-thread-write-buffer-size`), não 64 MiB em RAM | RSend 0.6.0 superestimava memória de download local e usava `cat` single-stream quando `resume=true` |
| `--fast-list` | `false` | `ListR` agrupa até 50 parents/req; oficial: 10.600 pastas/39k arquivos caiu de 22m05s para 58s | Ativar em pastas grandes; dispensável em 1 arquivo |
| `--drive-pacer-min-sleep` / `--drive-pacer-burst` | `100ms` / `100` | Token bucket de chamadas bem-sucedidas (10/s padrão -> 100/s com `10ms`); **não desativa backoff exponencial** em erro | Testar `10ms` / burst `200` em lotes com muitos arquivos; respeitar 429 |
| `--tpslimit` / `--tpslimit-burst` | `0` / `1` | Limitador HTTP global adicional ao pacer do Drive | Manter `0` salvo modo Econômico ou contenção explícita |
| `--max-connections` | `0` | Tokens do pacer para abertura de chamada (não limita sockets ativos de body); risco de deadlock se baixo | Não usar como limitador principal de conexões |
| `--use-mmap` | `false` | Alocador mmap anônimo fora da heap Go (retorna páginas ao OS ao liberar) | Útil em `v1.76.0+` e lotes grandes em 8 GB RAM |
| `--drive-disable-http2` | `true` | Backend Drive já desabilita HTTP/2 por padrão | Manter HTTP/1.1 como baseline no Drive |
| `--low-level-retries` / `--retries` | `10` / `3` | Tentativas de chunk/chamada vs comando CLI; **RC `sync/copy` não passa pelo loop `--retries` da CLI** | RSend 0.6.0 reduzia `--low-level-retries` para `3` (muito baixo para redes instáveis!); subir para `10` |

### 3.2 Evidências externas de alta velocidade (100 Mbps – 10 Gbps)

| Faixa | Relato / Fonte | Velocidade alcançada | Configuração / Observação | Classificação |
|---|---|---|---|---|
| 100 Mbps | Fórum rclone (Durval, 2017) [R29] | Saturação de 100 Mbps em arquivos grandes | Padrões do rclone | Anedótico |
| 500 Mbps | Fórum rclone (mattj, Jan/2022) [R30] | **57,6 MiB/s (~483 Mbps)** 1 arquivo 27 GB; **58,7 MiB/s (~492 Mbps)** multi-arquivo | `rclone copy` direto (HTTP/1.1 padrão); descobriu que mount lento era roteamento VPN | Relato medido com log |
| 1 Gbps | Fórum rclone (JamesDTL, Abr/2025) [R32] | **40–41 MB/s (~328 Mbps)** 1 arquivo; **~1 Gbps** com múltiplos arquivos simultâneos | Fibra 1G simétrica, Win10, rclone 1.69.1, OAuth próprio, chunks 8M–1024M | Relato medido detalhado |
| 1 Gbps | Issue `#397` (Mar/2016) [R35] | 1 arquivo ~1 GB: 26,6 MB/s (16M) → 40,4 MB/s (64M) → **54,2 MB/s (256M)** | Impacto claro de `--drive-chunk-size` em arquivo único | Experimento medido histórico |
| Multi-Gbps | Issue `#3631` (darthShadow, Set/2020) [R18] | **320 MB/s** (4 conexões HTTP/1.1) vs **160 MB/s** (1 conexão HTTP/2), 4 uploads | Comparação direta H1 vs H2 com contagem `netstat` | Relato medido comparativo |
| 10 Gbps | Fórum rclone (antigravity/random404, 2020) [R33] | 1 arquivo: 50 MB/s (32M) → 70 MB/s (256M); saturação 10G apenas multi-arquivo | Servidor colocation NVMe, OAuth próprio, `--drive-chunk-size=256M` | Medido (1 arq.) / Anedótico (10G) |
| Pequenos arq. | Benchmark HPC (Will Paik, Fev/2026) [R36] | 1.000×1 MB upload: 1.293s (`--transfers=1`) → **199s (`--transfers=8`, 6,5×)**; download: 307s → **93s (`--transfers=4`)** | Nó 4 cores 1 Gbps, 3 execuções por ponto; platô em 16/32 | Benchmark técnico medido |

### 3.3 Daemon persistente `rclone rcd` vs processos CLI

- `rclone rcd` reutiliza cache de backend (`fs/cache`, expiração 300s), token OAuth em memória, pacer e pool HTTP keep-alive (timeout 60s), evitando cold-start por grupo.
- **Segurança obrigatória:** Vincular estritamente em `127.0.0.1:<porta>`, com usuário e senha aleatórios por sessão (documentação oficial classifica acesso RC como equivalente a acesso shell do usuário).
- **Atenção:** Endpoints RC (`sync/copy`, `operations/copyfile`) não usam o wrapper `--retries` da CLI e precisam de retry externo controlado pelo RSend.

---

## 4. Motores Nativos em Rust e Comparação de Clientes Alternativos

### 4.1 Pilha HTTP e I/O em Rust (Verificado para `reqwest 0.13.6` + `tokio 1`)

- **Transporte:** Manter `reqwest 0.13.6` (MIT/Apache-2.0, já presente no projeto!) com `Client` de longa duração compartilhado (separando cliente de download e cliente de upload resumível com `redirect::Policy::none()` e `retry::never()` para controle explícito de `308`). `reqwest 0.13.6` introduz `no_decompression()` (essencial para integridade byte-a-byte em downloads Range) e corrige `read_timeout` durante backpressure.
- **Download segmentado em Rust:**
  - Separar **unidade de agendamento** (segmento de 8–32 MiB) do **buffer de I/O** (slabs de 256 KiB–1 MiB) para suportar arquivos de 200 GB com < 128 MiB de RAM.
  - **Escrita posicional:** `std::os::unix::fs::FileExt::write_all_at` (Unix, sem `O_APPEND`!) e loop sobre `std::os::windows::fs::FileExt::seek_write` (Windows), executada em thread bloqueante dedicada via canal `tokio::sync::mpsc` limitado (mantendo o runtime Tokio 100% responsivo).
  - **Roubo dinâmico de cauda (Dynamic Tail Splitting):** Inspirado em `Sensifai-BV/hydra` (bibliotecas MIT/Apache-2.0) e na documentação pública do IDM: quando um worker fica ocioso e não há segmentos pendentes, reduz o `end` exclusivo do maior segmento ativo com cauda suficiente via limite atômico + geração de lease, evitando tráfego duplicado e escritas sobrepostas.
- **Upload retomável em pipeline (Rust):**
  - **2 buffers pré-alocados reutilizáveis** (double-buffering real): thread dedicada lê do SSD para o slot livre e atualiza `Sha256` incrementalmente na 1ª passagem enquanto a task assíncrona envia o slot anterior por HTTP `PUT`.
  - **Três cursores independentes** (`read_offset`, `hash_offset`, `acked_offset`): garante que retentativas nunca dupliquem bytes no digest SHA-256.
  - Recuperação completa de `308` parcial (reconstruindo próximo chunk múltiplo de 256 KiB) e sondagem `Content-Range: bytes */TOTAL` após falha ambígua.

### 4.2 Clientes e bibliotecas open-source avaliados

| Projeto | Licença | Técnicas aproveitadas no RSend | Motivo de não adoção direta / Descarte |
|---|---|---|---|
| **rclone** | MIT | Baseline de produção, sincronização de pastas, `--fast-list`, server-side copy, `rcd` | Mantido como motor híbrido para lotes, pastas e fallback |
| **Hydra** (`hya-core`/`hya-net`) | MIT/Apache-2.0 (libs) | Máquina de estados de `Shrink` / roubo de cauda com geração de lease e escrita posicional | Projeto recente (Ago/2026); adotamos o padrão arquitetural diretamente no núcleo nativo |
| **Apache `object_store` / AWS `aws-s3-transfer`** | MIT/Apache-2.0 | Admissão global de memória por ownership, separação erro-de-header vs erro-de-body, rename atômico de staging | Focados em S3/GCS (GCS não é Google Drive) |
| **IDM (doc. pública)** | Proprietária | Divisão dinâmica pela metade do maior segmento restante + reuso de conexões | Apenas conceito arquitetural público |
| **aria2 / wget2 / Cyberduck** | GPL/LGPL | Separação de limites (arquivo vs host vs split), `Accept-Encoding: identity`; aviso de custo de merge do Cyberduck (evitado com escrita posicional) | Licença GPL/LGPL incompatível com link estático proprietário e sem backend Drive nativo (aria2/wget2) |
| **glotlabs/gdrive** | MIT | Chunks de 32 MiB, staging `.incomplete` + rename | Serializa diretórios e faz I/O síncrono; prova que "ser em Rust" não basta sem arquitetura |
| **google-resumable-media / Go API client** | Apache-2.0 / BSD-3 | Máquina de estados `recover()` com `bytes */*`, dreno de body para reuso TCP, backoff exponencial + jitter | Apenas referência de protocolo; sem escalonador de concorrência |
| **donwa/gclone** | Apache-2.0 | **Nenhuma — REJEITADO** | Rotação de service accounts para contornar cotas viola política do projeto e limites do Google |
| **NyaMisty/fclone / graball-rs** | MIT | **Descartados** | `fclone` inativo desde 2023; `graball-rs` protótipo de 2 commits focado em share-links |

---

## 5. Teoria de Controle Adaptativo, BDP e Orçamento Global (8 GB RAM)

- **Produto Banda-Atraso (BDP = Banda × RTT / 8):**
  - 50 Mbps @ 50 ms = `0,30 MiB`; 100 Mbps @ 200 ms = `2,38 MiB`; 1 Gbps @ 50 ms = `5,96 MiB`; 1 Gbps @ 200 ms = `23,84 MiB`.
  - Pela equação de Mathis (`T ≈ C × MSS / (RTT × sqrt(p))`), fluxos TCP individuais sob perda leve ou limite de janela do peer ficam subutilizados (ex.: `p=0,001`, 100 ms → ~4,5 Mbps/fluxo), explicando por que múltiplos fluxos aumentam o throughput agregado até o gargalo — e por que **fluxos em excesso (ex.: 32 vs 16 na baseline histórica)** degradam desempenho por enfileiramento, perda, contenção de CPU/TLS, throttling ou escrita fora de ordem em disco (precedente: estudo GridFTP 2005 e documentação GCS).
- **Controlador escolhido para o RSend (`adaptive.rs`):**
  1. **EWMA sensível ao tempo:** `alpha(dt, tau) = 1 - exp(-dt / tau)` (rápida `tau = 4s`, lenta `tau = 20s`) sobre **goodput único confirmado** (nunca bytes de retry!).
  2. **Hill Climbing com detecção de saturação:** Sobe concorrência em passos conservadores (`1 -> 2 -> 4` no arranque se ocioso, depois `+1` ou `+2`), aceita somente se `gain >= 4%` sem inflação de latência/erros; em empate, mantém o menor `N` e entra em cooldown.
  3. **AIMD + guarda de latência:** Em `429`/rate-limit reduz `N = max(1, floor(0.6 * N))` com backoff + jitter; em `5xx` ou inflação de TTFB > 1,8× sem ganho, reduz `N = max(1, floor(0.75 * N))`. Reduções param novas admissões em vez de cancelar segmentos saudáveis.
  4. **Chunk dinâmico:** Alvo de ~2,5–4s por chunk (`S = align_256k(rate_per_worker * D_target)`), limitado pelo orçamento global de RAM.
  5. **Orçamento global de memória (`resource.rs`):** Teto explícito e compartilhado entre downloads, uploads, fila de disco e retries (`M_payload <= M_budget`, padrão seguro de 256–384 MiB em máquinas de 8 GB RAM), nunca multiplicando buffers por arquivo de forma descontrolada.
- **Alternativas descartadas:** Otimização bayesiana online (estudo *Adapt* 2025 mostrou BO comum em apenas 65% do ótimo após 5 iterações, cara demais para transferências curtas/não estacionárias); controle puramente baseado em duração total de chunk (confunde tamanho de bloco com latência de rede).

---

## 6. Referências Verificadas (Seleção Principal)

- **[G1]** Google Drive API — Upload file data (atual. 2026-09-03): https://developers.google.com/workspace/drive/api/guides/manage-uploads
- **[G2]** Google Drive API & MCP Quotas (atual. 2026-12-12): https://developers.google.com/workspace/drive/api/guides/quotas
- **[G3]** Google Drive API — Download and export files: https://developers.google.com/workspace/drive/api/guides/manage-downloads
- **[G4]** Google Drive API v3 REST Resource `files`: https://developers.google.com/workspace/drive/api/reference/rest/v3/files
- **[G5]** Google Issue Tracker #220523936 (Parallel resumable chunks): https://issuetracker.google.com/issues/220523936
- **[G6]** Google Issue Tracker #132489107: https://issuetracker.google.com/issues/132489107
- **[G7]** Stack Overflow — Parallel Drive resumable chunks 503: https://stackoverflow.com/questions/71472726/using-google-drives-resumable-upload-rest-api-to-upload-file-into-parallel-chun
- **[G8]** Google Drive — Resolve errors: https://developers.google.com/workspace/drive/api/guides/handle-errors
- **[G9]** RFC 9110 — HTTP Semantics: https://www.rfc-editor.org/rfc/rfc9110.html
- **[G11]** RFC 9114 — HTTP/3: https://www.rfc-editor.org/rfc/rfc9114.html
- **[G12]** RFC 9113 — HTTP/2: https://www.rfc-editor.org/rfc/rfc9113.html
- **[G13]** Cloudflare — HTTP/2 upload speed improvements: https://blog.cloudflare.com/delivering-http-2-upload-speed-improvements/
- **[G14]** IEEE TNSM 2022 — Evaluating QUIC Performance: https://vaibhavbajpai.com/documents/papers/proceedings/quic-tnsm-2022.pdf
- **[G16]** Google Workspace — Storage and upload limits: https://knowledge.workspace.google.com/admin/drive/storage-and-upload-limits-for-google-workspace
- **[G17]** Google Workspace — API usage tiers and quotas: https://developers.google.com/workspace/guides/quota-usage-tiers
- **[G18]** rclone Google Drive documentation: https://rclone.org/drive/
- **[G19]** Google Drive API `files.list` reference: https://developers.google.com/workspace/drive/api/reference/rest/v3/files/list
- **[G20]** Google Drive API — Improve performance: https://developers.google.com/workspace/drive/api/guides/performance
- **[R1]** rclone v1.76.0 `fs/config.go`: https://github.com/rclone/rclone/blob/v1.76.0/fs/config.go
- **[R2]** rclone v1.76.0 `backend/drive/drive.go`: https://github.com/rclone/rclone/blob/v1.76.0/backend/drive/drive.go
- **[R3]** rclone v1.76.0 `backend/drive/upload.go`: https://github.com/rclone/rclone/blob/v1.76.0/backend/drive/upload.go
- **[R4]** rclone v1.76.0 `fs/operations/multithread.go`: https://github.com/rclone/rclone/blob/v1.76.0/fs/operations/multithread.go
- **[R5]** rclone v1.75.2 `backend/drive/upload.go`: https://github.com/rclone/rclone/blob/v1.75.2/backend/drive/upload.go
- **[R6]** rclone v1.76.0 release notes: https://forum.rclone.org/t/rclone-release-v1-76-0/54456
- **[R9]** rclone `lib/pacer/pacers.go`: https://github.com/rclone/rclone/blob/v1.76.0/lib/pacer/pacers.go
- **[R12]** rclone `lib/pool/pool.go`: https://github.com/rclone/rclone/blob/v1.76.0/lib/pool/pool.go
- **[R17]** rclone `fs/operations/operations.go` (`Cat`): https://github.com/rclone/rclone/blob/v1.76.0/fs/operations/operations.go
- **[R18]** rclone GitHub Issue #3631 (Drive HTTP/2 vs HTTP/1.1): https://github.com/rclone/rclone/issues/3631
- **[R20]** Go Issue #37373 (HTTP/2 connection utilization): https://github.com/golang/go/issues/37373
- **[R21]** Go Issue #47840 (HTTP/2 throughput): https://github.com/golang/go/issues/47840
- **[R23]** rclone Remote Control API docs: https://rclone.org/rc/
- **[R29]** rclone Forum — Optimal drive-chunk-size: https://forum.rclone.org/t/google-drive-and-optimal-drive-chunk-size/1186
- **[R30]** rclone Forum — 500 Mbps direct copy vs VPN mount: https://forum.rclone.org/t/poor-read-speed-from-google-drive/28847
- **[R32]** rclone Forum — 1 Gbps single vs concurrent upload (2025): https://forum.rclone.org/t/google-drive-upload-speed-api-limits/50752
- **[R33]** rclone Forum — Fastest Google Drive upload (10G): https://forum.rclone.org/t/fastest-google-drive-upload/17612
- **[R35]** rclone Issue #397 — Chunk size experiment: https://github.com/rclone/rclone/issues/397
- **[R36]** HPC Google Drive Benchmark (Fev/2026): https://theloginnode.com/posts/hpc-special-topics-01/
- **[RS1]** Reqwest 0.13.6 ClientBuilder docs: https://docs.rs/reqwest/0.13.6/reqwest/struct.ClientBuilder.html
- **[RS2]** Hydra live range-shrinking scheduler: https://github.com/Sensifai-BV/hydra/blob/main/crates/hydra-core/src/sched.rs
- **[RS3]** Hydra positioned write sink: https://github.com/Sensifai-BV/hydra/blob/main/crates/hydra-net/src/sink.rs
- **[RS4]** AWS S3 Transfer Manager Rust memory design: https://github.com/awslabs/aws-s3-transfer-manager-rs/blob/main/docs/design/memory.md
- **[RS5]** Apache `object_store` docs: https://docs.rs/object_store/latest/object_store/
- **[RS6]** Hugging Face Xet storage budgets: https://huggingface.co/docs/hub/en/xet/using-xet-storage
- **[RS7]** curl official performance dashboard: https://curl.se/perf/
- **[RS8]** IDM dynamic segmentation docs: https://www.internetdownloadmanager.com/support/segmentation.html
- **[AC1]** RFC 7323 (TCP High Performance): https://www.rfc-editor.org/rfc/rfc7323
- **[AC2]** RFC 5681 (TCP Congestion Control): https://www.rfc-editor.org/rfc/rfc5681
- **[AC3]** Mathis et al. (1997): https://www.land.ufrj.br/~classes/coppe-redes-2015/biblio/p67-mathis.pdf
- **[AC4]** GridFTP SC 2005: https://www.globus.org/sites/default/files/gridftp_final.pdf
- **[AC5]** Netflix `concurrency-limits` / `Gradient2Limit`: https://github.com/Netflix/concurrency-limits
- **[AC6]** Cardwell et al. — BBR (2017): https://cacm.acm.org/practice/bbr-congestion-based-congestion-control/
- **[AC7]** *Learning to Accelerate* (Adapt vs BO, 2025): https://mboehm7.github.io/resources/aidb2025.pdf
- **[AC8]** Jin et al. — Small files in networked environments (2022): https://www.osti.gov/servlets/purl/2320227
