# RSend • RIVE

App desktop para transferir mídia entre Mac e Google Drive sem ZIP e clonar entre contas. Interface em português. Tauri 2, React, TypeScript, Rust e rclone. Veja o README para limites e empacotamento.

## Comece aqui

- Confira `git status -sb` e `git log -3 --oneline`. Preserve mudanças pendentes. Uma tarefa por branch a partir da main atualizada. Use worktrees separadas se houver edições simultâneas.
- Abra só os arquivos da tarefa. `src/App.tsx` alterna entre a demonstração em navegador e o modo real em `src/live/Live.tsx`. A fila e os ajustes ficam em `src/live/queue.ts` e `src/live/tuning.ts`. Comandos reais em `src-tauri/src/live.rs` e módulos em `src-tauri/src/live/`.
- Preserve confirmação de caminhos, proteção contra sobrescrita e retomada manual. Use dados fictícios nos testes. Não registre tokens, configurações pessoais do rclone ou sessões de upload.
- Instalação inicial com `npm ci`. Use `npm run tauri dev` para o app nativo. Antes de integrar, valide as áreas alteradas com `npx tsc --noEmit`, `npx vitest run` e/ou `cargo test --locked --manifest-path src-tauri/Cargo.toml`.
- Ao trocar de IA, deixe na descrição do PR ou no resumo da tarefa a branch, último commit, mudanças, testes e próximo passo. Envie a branch ao GitHub antes de trocar de máquina. Evite copiar a conversa inteira.
