# RSend Beta: avaliação de motores

## Política
Auto usa Rclone Puro como linha de base conservadora. A escolha não é ainda um seletor adaptativo treinado. Rclone Puro omite os parâmetros artificiais de tuning, mas conserva --immutable e --checksum e a telemetria necessária: não é byte a byte idêntico a um comando sem flags. Rust permanece experimental. Puro e otimizado não acionam a retomada própria do app: tentativas e reinício seguem o comportamento do rclone. A via legada conserva a retomada própria; Rust usa seu mecanismo experimental. A equivalência de retomada após interrupções ainda requer validação real. Uma rodada não fundamenta promessa de igualdade ou superioridade.

## Pesquisa complementar
- [aria2](https://aria2.github.io/manual/en/html/aria2c.html): paraleliza HTTP por segmentos; o padrão de --max-connection-per-server é 1. É um transportador genérico, não um backend Drive completo; OAuth, limites, retomada, conflitos e integridade precisam de integração. Não foi integrado ou medido.
- [libcurl multi](https://curl.se/libcurl/c/libcurl-multi.html): permite várias transferências simultâneas no mesmo thread e integração orientada a eventos. É uma biblioteca de transporte, não um motor Drive completo. Concorrência por si só não prova ganho.
- [google-drive3 para Rust](https://docs.rs/google-drive3/latest/google_drive3/): cliente gerado da API Drive v3 com operações de arquivos, uploads e downloads. Não há evidência nesta avaliação de que seja mais rápido; exige benchmark de ponta a ponta e política de conflitos.
- [Drive: downloads](https://developers.google.com/workspace/drive/api/guides/manage-downloads) e [uploads resumíveis](https://developers.google.com/workspace/drive/api/guides/manage-uploads): suportam respectivamente range para dados binários e protocolo resumível. Segmentação, retries e concorrência devem respeitar cotas e verificar integridade.
- A pesquisa herdada em PERFORMANCE_RESEARCH.md contém referências adicionais a rclone/Go, reqwest/Rust, Hydra e outras abordagens. Nenhuma alternativa foi demonstrada superior aqui.

## Método inicial
scripts/benchmark_drive.py sem argumentos é dry-run. Com --run usa apenas RSend Testes, sandbox UUID novo, dados aleatórios de 500.000.000 bytes, quatro uploads e quatro downloads em ordem inversa, seguidos por um download direto via rclone para comparação com o terminal, SHA-256 e journal local. Interrompe aproximadamente ao atingir 4,7 GB de bytes observados nas interfaces de rede; tráfego de outros processos pode reduzir a margem. Não apaga o sandbox nem arquivos existentes. Logs não devem conter credenciais. Uma única rodada por variante é exploratória; replicar em condições estáveis antes de escolher automaticamente um vencedor.

## Diferença 183 vs 67 Mbps
Ainda não há causalidade estabelecida. Compilação debug vs release, variação da rede, configuração, paralelismo, HTTP, escrita em disco, hash, retries e medição de tempo são hipóteses a controlar. O número relatado é uma única rodada prévia e não prova que um mecanismo particular seja a causa.

## Outra alternativa
- [DriveSync / dsync](https://github.com/scaleninja/drivesync): cliente Rust focado em uma pasta local e uma pasta Drive. O README relata plano antes de mudanças, sem exclusão por padrão, MD5, transferências paralelas e uploads retomáveis. É uma hipótese para avaliação futura, não prova de superioridade; não foi instalado nem testado nesta etapa.

A etapa inicial é de uso único: o marcador `stage1-started` impede nova execução mesmo após falha ou interrupção, evitando reiniciar o orçamento acumulado silenciosamente. O download direto usa os padrões do rclone em pasta nova; os resultados são exploratórios e não autorizam automaticamente uma nova rodada.

## Baseline de download
A documentação do rclone descreve cutoff padrão de 256 MiB e 4 streams para destinos capazes, incluindo disco local, com escrita direta em offsets: https://rclone.org/docs/#multi-thread-cutoff-sizesuffix e https://rclone.org/docs/#multi-thread-streams-int. Assim, 500 MB para disco local pode usar multithread mesmo sem flags de tuning. Isso não demonstra a causa dos 183 vs 67 Mbps: versão, configuração, rede e tempo de verificação devem ser medidos. O Rust também usa Range e verifica o arquivo após o download; compare tempo de transferência e verifyMs sem interpretar uma rodada como causalidade.

## Upload em blocos
A documentação do rclone fixa os padrões atuais de cutoff e chunk de upload em 8 MiB; chunks maiores podem aumentar o throughput, mas cada bloco é mantido em memória por transferência. Isso não explica por si só a diferença no download. Fonte: https://rclone.org/drive/#drive-chunk-size

## Etapa 1 real — 31 dezembro 2026
Uma rodada exploratória na conexão RSend Testes, com CLI Release arm64 e rclone v1.75.2, arquivo aleatório de 500.000.000 bytes, mesmo disco, sandbox novo e ordem inversa entre upload e download. Valores são tamanho nominal dividido pelo tempo de parede; não são médias nem garantias.

| Motor | Upload Mbps (s) | Download Mbps (s) | SHA-256 do retorno |
|---|---:|---:|---|
| Rclone Puro | 43,58 (91,79) | 193,17 (20,71) | OK |
| Rclone Otimizado | 33,99 (117,67) | 153,14 (26,12) | OK |
| Rust nativo | 32,36 (123,60) | 113,41 (35,27) | OK |
| Rust adaptativo | 39,60 (101,01) | 131,06 (30,52) | OK |

Os quatro uploads e quatro retornos terminaram sem fallback; cada retorno coincidiu com o SHA-256 da origem. Isso verificou os quatro uploads por leitura de volta. Os arquivos sintéticos e o journal local foram preservados. Não foram usados arquivos pessoais nem limpeza remota.
O download direto pelo terminal foi interrompido pelo limite conservador de 4,7 GB de contadores agregados de interface; não há resultado válido nem SHA-256 para esse baseline. O código então registrou motivo genérico "traffic threshold or timeout"; o timeout era de 1.800 s e a interrupção ocorreu em segundos. O total exato no momento da parada não foi registrado. Os contadores incluem overhead e tráfego alheio; são amostrados e não medem só payload.
O binário medido de Puro ainda passava contimeout 12s, timeout 60s e low-level-retries 3. A correção posterior remove esses overrides do caminho Puro/Auto, mas o novo binário não foi medido nesta etapa. A telemetria completedBytes do CLI medido reportou zero incorretamente; o cálculo da tabela usa o tamanho conhecido e wallSeconds, não esse campo. A correção posterior soma os bytes do último grupo.
O SHA-256 externo do script ocorre após o tempo medido; o Rust inclui verificação interna no tempo (1,693 s nativo e 2,336 s adaptativo). A comparação de pontas não é perfeitamente simétrica. Uma rodada, ordem temporal e rede variável impedem atribuir causa ou afirmar paridade com o terminal. O Auto permanece conservador; não é seletor treinado. Alternativas de terceiros não foram medidas.
Para investigar os 183 versus 67 Mbps anteriores, replicar em condições equivalentes e alternar ordens, medindo separadamente transferência e verificação, streams efetivos, versão, protocolo, rede e disco. O padrão multithread documentado do rclone é hipótese, não prova causal.

## API Drive e downloads parciais
A documentação oficial prevê intervalos de bytes com o cabeçalho Range para arquivos blob, mas não para exportação de documentos Google Workspace: https://developers.google.com/workspace/drive/api/guides/manage-downloads. Isso torna segmentação uma possibilidade, não uma garantia de ganho ou prova da causa observada.

## Cliente Go para Drive
O pacote oficial `google.golang.org/api/drive/v3` fornece acesso à API Drive e afirma estar em manutenção, com correções críticas e de segurança, mas sem novos recursos: https://pkg.go.dev/google.golang.org/api/drive/v3. É uma biblioteca de API, não uma demonstração de motor mais rápido; integração, proteção contra conflitos e benchmark permanecem trabalho futuro. Não foi instalada nem medida nesta etapa.

## gdrive CLI
O cliente Go prasmussen/gdrive está arquivado desde 19/04/2023: https://github.com/prasmussen/gdrive. O sucessor glotlabs/gdrive é Rust e seu README declara apenas funcionalidades básicas: https://github.com/glotlabs/gdrive. Nenhum foi instalado ou medido; não há evidência aqui de superioridade ao rclone.

## Cyberduck
A documentação de downloads informa opção de segmentação para arquivos maiores que 100 MB, com múltiplas conexões e mesclagem posterior, que pode demorar: https://docs.cyberduck.io/cyberduck/download/. A página não estabelece superioridade no Drive; não instalamos nem medimos esse cliente.
