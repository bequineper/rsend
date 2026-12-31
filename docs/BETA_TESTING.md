# Guia de Testes Beta — RSend 0.9.1

Este roteiro serve tanto para quem vai testar o RSend pela primeira vez (sem conhecimento técnico) quanto para validar o instalador antes de distribuir para terceiros.

## Parte 1 — Guia rápido para testadores (Mac Apple Silicon)

### Requisitos
- Mac com chip Apple Silicon (M1, M2, M3 ou M4) e macOS 14 (Sonoma) ou superior.
- Conta Google com acesso ao Google Drive.
- Não é necessário instalar Terminal, Homebrew, rclone ou qualquer outro programa.

### Instalação
1. Baixe o arquivo `RSend_0.9.1_aarch64.dmg` enviado pela equipe RIVE.
2. Abra o arquivo `.dmg` com clique duplo.
3. Arraste o ícone **RSend** para a pasta **Aplicativos** (`Applications`).
4. Abra o **RSend** pela pasta Aplicativos.
   - *Nota para builds internos ainda não notarizados*: o macOS pode exibir um aviso de desenvolvedor não identificado. Apenas distribua externamente a versão assinada com Developer ID e notarizada.

### Primeiro uso
1. Na tela de introdução, avance até **Conecte o Google Drive** e clique em **Conectar Google Drive**.
2. Dê um nome simples para identificar sua conta (ex.: `Meu Drive` ou `RIVE Produção`) e clique em **Continuar com Google**.
3. O navegador será aberto na página oficial do Google. Escolha sua conta, confira as permissões e autorize o acesso.
4. Volte para o RSend. A conta conectada ficará selecionada automaticamente.
5. Na etapa **Escolha a pasta do Mac**, selecione a pasta de trabalho no computador ou em um SSD externo.
6. Conclua a introdução clicando em **Começar**.

### Primeiro teste seguro (recomendado)
1. Crie uma pasta vazia de teste no Google Drive (botão **Nova pasta** no painel direito).
2. No painel esquerdo (Mac), marque 1 ou 2 arquivos pequenos e clique em **Enviar**.
3. Confira origem, destino e itens no resumo e clique em **Confirmar envio**.
4. Acompanhe o progresso na aba **Transferências**. O RSend nunca apaga arquivos originais nem substitui arquivos existentes com o mesmo nome.
5. Teste o caminho inverso: selecione o arquivo enviado no painel direito e clique em **Baixar** para uma pasta vazia no Mac.

### O que reportar durante o beta
- Qual modelo do Mac e versão do macOS (menu Apple → Sobre Este Mac).
- Se algum aviso ou tela demorou ou travou (ex.: tela **Contas** ou abertura de pasta).
- Se algum arquivo esperado não apareceu (lembre que arquivos ocultos como `.DS_Store` ficam ocultos por padrão; clique em `Mostrar` no rodapé do painel se precisar vê-los).
- Mensagem exata exibida em caso de erro. Nunca envie capturas com senhas ou arquivos de configuração.

---

## Parte 2 — Checklist de validação em Mac real (antes de distribuir)

Execute este checklist no Mac após rodar `npm run dmg`:

- [ ] `scripts/verify-dmg.sh` passou com `OK: RSend 0.9.1 (macOS 14.0+) • rclone v1.76.0 • arm64`.
- [ ] Instalado a partir do DMG em conta de usuário ou Mac **sem `rclone` no Homebrew/PATH** e **sem `~/.config/rclone/rclone.conf`**.
- [ ] Abertura do app exibe `RSend` e `v0.9.1` **sem** selo `DEV` e **sem** botão `Abrir demonstração`.
- [ ] Onboarding com configuração vazia: botão **Conectar Google Drive** abre o navegador, conclui OAuth e retorna ao app com a conta selecionada.
- [ ] Cancelar login durante OAuth retorna erro claro sem travar o app.
- [ ] Tentar conectar sem internet exibe mensagem clara de falta de conexão.
- [ ] Fechar e reabrir o RSend mantém a conta conectada, histórico e preferências.
- [ ] Tela **Contas**: e-mail/espaço carregam em poucos segundos sem travar em `Verificando…`; com múltiplas contas, falha em uma não bloqueia as demais; botão **Reconectar** renova a autorização sem apagar a conta.
- [ ] Tela **Contas → Mac e SSD externo**: volume `Recovery` (e `Preboot`/`VM`) **não** aparece; SSD externo conectado aparece como `Externo`.
- [ ] **Explorador**: `.DS_Store` e `.localized` ficam ocultos por padrão; o botão no rodapé e o ajuste em Configurações → Geral permitem exibi-los.
- [ ] **Transferências**: arquivo pequeno (< 10 KB) exibe velocidade em `B/s` ou `KB/s` (nunca `0 Mbps`) e pico sem amostra aparece como `Sem amostra`.
- [ ] Cancelar uma transferência em andamento mantém os arquivos já copiados e não permite fechar a janela durante cópia ativa sem aviso.
- [ ] Se houver distribuição externa: DMG assinado com Developer ID Application e notarizado (`spctl` aprovado).
