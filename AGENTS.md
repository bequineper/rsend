# RSend • RIVE

App desktop para transferir mídia entre Mac e Google Drive sem ZIP e clonar entre contas. Interface em português. Tauri 2, React, TypeScript, Rust e rclone. Veja o README para limites e empacotamento.

## Comece aqui

- Confira `git status -sb` e `git log -3 --oneline`. Preserve mudanças pendentes. Uma tarefa por branch a partir da main atualizada. Use worktrees separadas se houver edições simultâneas.
- Leia `docs/STATUS.md` antes de continuar o trabalho de outra IA. Veja também `docs/PERFORMANCE_ENGINE.md`, `docs/BENCHMARKS.md`, `docs/PERFORMANCE_RESEARCH.md`, `docs/TESTING.md` e `docs/ROADMAP.md`.
- Abra só os arquivos da tarefa. `src/App.tsx` alterna entre a demonstração em navegador (só em desenvolvimento) e o modo real em `src/live/Live.tsx` (orquestrador). Telas reais: `src/live/{Panel,Transfers,Accounts,Settings,Onboarding}.tsx`; fila, histórico, preferências, gráfico e Performance Lab em `src/live/{queue,history,tuning}.ts` e `src/live/{Performance,PerformanceLab,SpeedChart}.tsx`. Testes da interface real: `src/test/{live,queue,tuning,performance-lab,product-experience}.test.tsx` (marcam `rsend.onboarding.v1` no `beforeEach`).
- Comandos reais em `src-tauri/src/live.rs` e módulos em `src-tauri/src/live/`: `metrics.rs` (telemetria), `resource.rs` (orçamento 8 GB RAM), `adaptive.rs` (EWMA/Hill Climbing/AIMD), `native_download.rs` (download segmentado Rust), `native_upload.rs` (upload double-buffered + SHA-256 inline), `rclone_opt.rs` (flags otimizadas + daemon `rcd`), `selector.rs` (seleção híbrida), `net_sim.rs` (simulador HTTP local) e `perf_lab.rs` (Performance Lab + CLI `src-tauri/src/bin/rsend-bench.rs`).
- Preserve confirmação de caminhos, proteção contra sobrescrita e retomada manual. Use dados sintéticos nos testes. Não registre tokens, configurações pessoais do rclone ou sessões de upload.
- Instalação inicial com `npm ci`. Use `npm run tauri dev` para o app nativo. Antes de integrar, valide com `npx tsc --noEmit`, `npx vitest run`, `npm run build`, `cargo test --locked --manifest-path src-tauri/Cargo.toml` e `cargo clippy --manifest-path src-tauri/Cargo.toml`. Para benchmarks locais reproduzíveis, execute `cargo run --release --locked --manifest-path src-tauri/Cargo.toml --bin rsend-bench -- --suite quick`.
- Ao trocar de IA, deixe na descrição do PR ou no resumo da tarefa a branch, último commit, mudanças, testes e próximo passo. Envie a branch ao GitHub antes de trocar de máquina. Evite copiar a conversa inteira.
