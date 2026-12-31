# RSend 0.9.1

O instalador DMG para macOS Apple Silicon inclui o motor de transferência (`rclone v1.76.0`) e sua licença MIT, permitindo instalar e usar o RSend sem Terminal, Homebrew ou instalação manual de dependências. A prévia em navegador e o botão **Abrir demonstração** (exibido apenas em builds de desenvolvimento) usam dados simulados.

## Primeiro uso no Mac

1. Em um Mac Apple Silicon com macOS 14 (Sonoma) ou superior, abra o DMG e arraste **RSend** para **Aplicativos**. Builds locais sem certificado Developer ID usam assinatura ad-hoc e não são notarizados pela Apple; para distribuição externa, consulte `docs/RELEASE_0.9.1.md`.
2. Abra **Contas**. Se já houver uma conexão, escolha **Abrir no explorador**. Para criar outra, clique em **Conectar Google Drive**, dê um nome à conexão e confirme **Continuar com Google**. Confira a conta e as permissões no navegador. Volte ao RSend depois de autorizar. O rclone salva a autorização no arquivo de configuração do usuário. Não compartilhe esse arquivo. O acesso solicitado é amplo, incluindo leitura, edição, criação e exclusão. A autorização pode ser cancelada e expira após cinco minutos se não for concluída. Para configurações avançadas, use `rclone config` ou `/Applications/RSend.app/Contents/MacOS/rclone config` e atualize a lista. Não há diálogo para senha de configuração criptografada.
3. Clique em **Escolher pasta** no painel esquerdo e selecione uma pasta de trabalho. Clique no nome de uma pasta para entrar e use a caixa de seleção para marcá-la. A pasta marcada é copiada com seu próprio nome.
4. Comece com uma pasta pequena e sem nomes duplicados no Drive. Escolha uma pasta vazia no Mac, marque a pasta do Drive, clique em **Baixar** e confira os dois caminhos antes de confirmar. Você pode iniciar a cópia diretamente (**Confirmar download** / **Confirmar envio**) ou escolher **Adicionar à fila** para montar uma fila sequencial. Confira os arquivos e subpastas na chegada. Para testar **Enviar**, escolha uma pasta de teste separada no Drive.
5. Em **Transferências**, acompanhe o grupo atual, o total de bytes transferidos pelo lote e a **Fila sequencial**. A estimativa só aparece quando o rclone informa valores. Se cancelar, os arquivos já copiados permanecem no destino.

## Clonar entre Google Drives

No Explorador, selecione **Drive → Drive**. Abra a origem à esquerda e o destino à direita em duas conexões diferentes. Marque arquivos ou pastas na origem e clique em **Clonar**. Confira os dois caminhos e a seleção antes de confirmar. A conta de destino precisa conseguir ler e copiar os itens de origem e gravar no destino. O RSend não compartilha arquivos nem muda permissões.

A clonagem usa o rclone v1.75.2 e exige suporte a cópia no servidor. Outras versões ficam bloqueadas nesse modo até revisão. A lista de nomes passa pelo Mac. A operação usa a [cópia entre conexões](https://rclone.org/docs/#server-side-across-configs) do [Google Drive](https://rclone.org/drive/). Atalhos e documentos nativos ficam de fora. O limite local de Mbps não se aplica. A clonagem usa o paralelismo escolhido e fica fora da fila persistente.

Use uma pasta de destino separada da árvore de origem. Nomes já presentes na raiz de destino bloqueiam o lote. O aplicativo lista as subpastas antes de copiar. Cada consulta tem limite de 90 segundos e 64 MiB de metadados. Divida seleções grandes se necessário. Uma falha ou cancelamento pode deixar itens já clonados. Confira o destino antes de repetir.

## Comportamento da cópia

- Um lote por vez. O padrão é de oito arquivos simultâneos por grupo. Arquivos avulsos formam um grupo e cada pasta selecionada forma outro. As pastas são processadas em sequência. Não há promessa de velocidade mínima.
- Usa rclone copy com --immutable e --checksum. Itens iguais podem ser ignorados. Quando não há hash comum, a comparação pode depender apenas do tamanho. Conflitos podem deixar um lote parcial. Use uma pasta vazia para garantir uma cópia independente.
- Documentos nativos Google, atalhos e links simbólicos não fazem parte da cópia. Evite nomes repetidos ou que só mudam em maiúsculas e minúsculas, especialmente no Mac. A seleção é limitada a 5.000 itens diretos por lote. Uma pasta selecionada pode conter mais itens.
- **Fila sequencial persistente**: lotes adicionados à fila são validados e salvos em `localStorage`, permitindo reordenar e remover itens. A execução sequencial só começa após confirmação explícita de caminhos e nomes, exige a mesma raiz Mac aprovada e o mesmo remote original, permite programar pausa após cada lote e para automaticamente em erro ou cancelamento. Ao reabrir o aplicativo, a fila é recuperada sem autoexecutar e itens interrompidos, com erro ou cancelados exigem retomada manual por reprocessamento (`rclone copy --checksum --immutable`). Não desconecte o SSD nem encerre o processo à força durante a cópia.

## Ajuste de desempenho

Acesse **Configurações → Desempenho**. O modo automático inicia com oito arquivos por grupo. Cada seleção de arquivos avulsos usa no máximo tantos processos de transferência quanto arquivos selecionados. Em uma pasta, o limite vale para o conteúdo. O modo avançado guarda as preferências neste Mac e cada lote na fila conserva a configuração usada ao adicioná-lo.

- Escolha **Vídeos grandes** para priorizar a velocidade de downloads individuais em uma rede estável. O perfil usa até 16 conexões por download e dois arquivos simultâneos, com blocos de download de 8 MiB e envio de 64 MiB. **Muitos arquivos** distribui o trabalho entre até 64 arquivos diferentes com uma conexão por arquivo, buffers de 2 MiB e blocos de envio de 4 MiB. **Rede instável** prioriza retomada e mais tentativas. Os perfis removem limites de banda anteriores.
- Ajuste envio e download separadamente de 1 a 128 arquivos e de 0 a 10.000 Mbps. Zero deixa a banda livre. A clonagem entre Drives usa até 16 arquivos simultâneos e não aplica os demais controles locais.
- Escolha de 1 a 32 conexões por download paralelo e defina o tamanho mínimo do arquivo e o tamanho do bloco. Para alcançar várias conexões num único arquivo, o arquivo precisa conter vários blocos. Os uploads do Drive usam blocos sequenciais por arquivo.
- O RSend reduz as conexões por arquivo e os buffers diante de limites de memória e do máximo de 128 fluxos por grupo. O orçamento de 128 a 8.192 MiB cobre buffers de dados. O consumo total do processo inclui outras alocações. A listagem rápida é opcional para pastas e pode consumir mais memória. O limite de verificações controla comparações concorrentes e o número de tentativas inclui a primeira execução de cada grupo do rclone copy.
- A média inclui preparação e verificação. O pico é a maior amostra comunicada ao app. O volume já presente em um parcial não entra no cálculo da média da nova tentativa. O Google pode limitar a velocidade e a quantidade de chamadas. Reduza a concorrência se surgirem erros de cota.

## Retomada de downloads no Mac

No modo automático ou com a opção de retomada ativa, ao repetir um download individual de pelo menos 64 MiB com MD5 disponível e destino livre, o RSend usa o parcial oculto `.rsend-<md5>.part` na pasta de destino. O rclone lê a partir do tamanho já salvo. O RSend verifica o MD5 completo antes de renomear o arquivo sem substituir outro. A verificação exige uma leitura local adicional. O arquivo recebe a data de gravação local. O parcial ocupa espaço até a conclusão. Se estiver corrompido, mova o parcial para fora da pasta antes de repetir. Esse padrão de nomes é reservado e excluído dos envios de pastas.

A retomada por byte utiliza um fluxo e o limite de banda de download. O cancelamento de um download paralelo não cria um novo parcial reutilizável. Pastas, seleções múltiplas e demais downloads usam a comparação por arquivo. A fila local guarda nomes e caminhos de até 100 lotes. Remova os concluídos para liberar espaço.

## Retomada de uploads no Mac

Para um arquivo avulso a partir de 64 MiB, use banda livre, destino sem conflito e retomada ativa. O RSend calcula o SHA-256 local e guarda a sessão do Google em uma pasta privada no Mac. Após cancelar, use **Reprocessar** na fila. O Drive informa o último byte recebido. Se a sessão tiver expirado, o envio começa de novo. O Drive confirma o SHA-256 ao concluir. Configurações especiais do rclone, nomes com caracteres que exigem codificação e lotes com vários arquivos usam a comparação por arquivo.

## Empacotamento para teste interno

Execute `npm run dmg` em um Mac Apple Silicon. O script chama `scripts/prepare-rclone.sh` (que baixa o `rclone v1.76.0` oficial do GitHub Releases e sua licença MIT verificando os hashes SHA-256, sem depender de Homebrew), compila o pacote `RSend.app` + DMG em `src-tauri/target/release/bundle/dmg/` e executa automaticamente `scripts/verify-dmg.sh`. O instalador nunca inclui `rclone.conf`, tokens ou credenciais pessoais. Para assinatura Developer ID, notarização Apple e roteiro de testes beta, consulte `docs/RELEASE_0.9.1.md` e `docs/BETA_TESTING.md`.

## Desenvolvimento

Em desenvolvimento, use o rclone instalado no Mac em `/opt/homebrew/bin` ou `/usr/local/bin`.

Use `npm ci` na primeira instalação e `npm run tauri dev` para iniciar. Valide com `npx tsc --noEmit`, `npx vitest run`, `npm run build` e `cargo test --locked --manifest-path src-tauri/Cargo.toml`. Os testes Rust usam o executável real com configuração temporária e uma pasta local que representa o Drive. Não conectam uma conta Google. Os testes de interface usam uma ponte Tauri simulada.
