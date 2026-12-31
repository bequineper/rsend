# Roadmap Técnico — RSend

Este roadmap define a sequência recomendada de evolução após a revisão e integração do PR `manus/performance-engine-v2`.

## Prioridade 1 — Validação em Hardware Real (MacBook Air M2 + Google Drive)
- Executar o protocolo descrito em `docs/TESTING.md` no MacBook Air M2 (8 GB RAM) contra uma pasta sintética isolada no Google Drive real.
- Registrar as medições reais em `docs/BENCHMARKS.md` (download 500 MB / 1 GB / 5 GB, upload 500 MB / 1 GB com blocos de 16/32/64 MiB, lotes de 8 e 64 arquivos, pressão de memória no macOS).
- Calibrar os limiares padrão do `AdaptiveController` (ganho mínimo de 4% e cooldown) e do `EngineSelector` (cutoff de 32 MiB) caso os dados reais em macOS indiquem valores ainda melhores.

## Prioridade 2 — Ativação Direta do Motor Nativo Rust no Fluxo Google Drive Real
- Conectar a extração/renovação do token OAuth2 da configuração do `rclone` (ou fluxo OAuth2 nativo com Client ID próprio da RIVE) diretamente ao `native_download.rs` e `native_upload.rs` quando `engine = auto | native_rust`, preservando fallback transparente para `rclone` otimizado em remotes criptografados, `team_drive` com regras especiais ou falha de token.
- Permitir que o **Performance Lab** ofereça opcionalmente um modo "Google Drive Real (pasta sintética isolada)" com estimativa de consumo de rede/cota e limpeza garantida apenas de arquivos com prefixo `.rsend-lab-`.

## Prioridade 3 — Integração Completa do Daemon Persistente `rclone rcd`
- Reutilizar uma instância persistente local e autenticada de `RcloneDaemon` (`127.0.0.1` + token efêmero) para listagens de explorador (`lsjson`) e consultas de metadados repetitivas, reduzindo a latência de navegação em pastas grandes do Google Drive e reaproveitando o pool TLS/OAuth.
- Avaliar ganho real em lotes de muitos arquivos pequenos (100 e 1.000 arquivos).

## Prioridade 4 — Client ID OAuth Próprio da RIVE & Cotas
- Avaliar e documentar a configuração de um **OAuth Client ID próprio** no Google Cloud Console para a RIVE, reduzindo disputa de cota global do Client ID padrão do `rclone` (especialmente em listagens e lotes de 1.000+ arquivos pequenos).

## Prioridade 5 — Empacotamento macOS / Apple Silicon & Evolução de Protocolos
- Atualizar `scripts/` de empacotamento DMG para suportar `rclone v1.76.0` (mantendo verificação de assinatura e licença) e preparar fluxo de assinatura com **Developer ID Application** + notarização Apple para uso interno da equipe RIVE.
- Reavaliar suporte a **HTTP/3 (QUIC)** quando o stack `reqwest`/`quinn` oferecer suporte estável em produção sem regressão de throughput per-stream no Google Drive.
- Avaliar builds multiplataforma (Windows) conforme demanda da produtora.
