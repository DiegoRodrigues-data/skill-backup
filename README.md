<img src="packaging/icone.png" alt="Ícone do Skill Backup" width="128">

# Skill Backup

Backup e restauração das configurações de ferramentas de IA: skills, agents, commands,
hooks, memórias por projeto, settings e servidores MCP. É um app leve, escrito em Rust, com
janela e linha de comando.

- **Claude Code:** suporte completo.
- **Codex CLI:** `AGENTS.md`, `skills/` e `prompts/`.
- **Outras ferramentas:** adicionadas com um arquivo TOML, sem recompilar.

> **Este repositório tem só o código.** Seus dados ficam numa pasta à parte, que pode ser
> ligada a um repositório git **privado** ou a uma pasta na nuvem. Não os publique:
> memórias e configurações são pessoais.

![Modo Simples: o que mudou e um botão de backup](docs/img/simples.png)

**Situação:** versão 0.1.1, usada no macOS. Em Windows e Linux, compila e passa nos testes
automáticos, mas ainda não foi testado em uso
([detalhes](#o-que-já-foi-verificado)).

## Instalação

**macOS:** baixe o `.dmg` em
[Releases](https://github.com/DiegoRodrigues-data/skill-backup/releases/latest), abra e
arraste o **Skill Backup** para Aplicativos. Serve para Apple Silicon e Intel, é assinado e
notarizado pela Apple.

**Windows e Linux:** ainda não há pacote pronto. Veja [Como compilar](#como-compilar).

Opcionais: `git`, para enviar a um servidor, e o [GitHub CLI](https://cli.github.com) (`gh`),
para entrar no GitHub pela janela.

## Primeiros passos

1. Abra o `skill-backup-gui` e clique em **Começar do zero**. Os dados vão para
   `~/Skill Backup`.
2. Clique em **Fazer backup agora**.
3. Em **Conectar GitHub ou nuvem**, escolha onde guardar outras cópias.

**Numa máquina nova:** clique em **Já tenho um backup**, baixe do servidor git ou escolha a
pasta da nuvem, e depois use **Trazer do backup**. Faltará só reinstalar os plugins
(`/plugin` no Claude Code) e fazer login, porque código de plugin e credenciais não entram
no backup.

## A janela

Há dois modos, trocados no canto superior direito:

- **Simples** (padrão): se está tudo salvo, o que mudou, onde há cópias, um botão de backup
  e a restauração com confirmação.
- **Dev**: inventário com filtros e busca, revisão de cada arquivo com a diferença linha a
  linha, escolha do que entra, totais e log.

| Inventário | Revisão linha a linha |
|---|---|
| ![Modo Dev: inventário com a situação de cada item](docs/img/dev-inventario.png) | ![Modo Dev: diferenças de um arquivo antes do backup](docs/img/dev-backup.png) |

### Destinos

![Tela de destinos: pasta local, servidor git e pastas na nuvem](docs/img/destinos.png)

| Destino | Como funciona |
|---|---|
| Pasta local | A cópia principal. As outras saem dela. |
| GitHub | **Conectar GitHub** entra na conta e liga o repositório; se não existir, cria um privado. |
| GitLab, Gitea e outros | Pelo endereço, com o login que o seu git já usa. |
| Dropbox, Google Drive, OneDrive, iCloud | Detectados automaticamente. A cópia fica em `Skill Backup/`, e o app do serviço a envia. |
| Disco externo ou rede | Adicione o caminho da pasta. |

O commit e o push só acontecem quando você clica em **Enviar agora**, liga **Enviar sozinho**
ou roda `skill-backup send`. O commit leva só as pastas de backup, o push nunca é forçado e
repositório público no GitHub é recusado. O app não guarda senha nem token.

## Linha de comando

```bash
skill-backup status      # o que mudou desde o último backup
skill-backup backup      # copia para a pasta de dados (e faz git add)
skill-backup restore     # aplica o backup nesta máquina
skill-backup send        # envia aos destinos escolhidos na janela
skill-backup doctor      # ferramentas suportadas e o que foi encontrado
```

| Opção | Efeito |
|---|---|
| `-n`, `--dry-run` | mostra o que seria feito, sem alterar nada |
| `-v`, `--verbose` | lista todos os arquivos |
| `--tool <id>` | só uma ferramenta, por exemplo `claude` |
| `--repo <pasta>` | usa outra pasta de dados (ou a variável `SKILL_BACKUP_REPO`) |
| `--no-git` | não roda `git add` nem envia ao servidor git |

Sem `--repo`, vale uma pasta de dados encontrada a partir da pasta atual ou do executável;
depois, a escolhida na janela.

## O que entra no backup

| Ferramenta | Incluído |
|---|---|
| Claude Code (`~/.claude`) | `skills/`, `agents/`, `commands/`, `hooks/`, `output-styles/`, `rules/`, `settings*.json`, `keybindings.json`, `CLAUDE*.md`, a lista de plugins e as memórias dos projetos |
| Claude Code (`~/.claude.json`) | só os servidores MCP de escopo usuário |
| Codex CLI (`~/.codex`) | `AGENTS.md`, `skills/`, `prompts/` |

**Fica de fora:** conversas, histórico, sessões, cache, telemetria, credenciais, código dos
plugins, skills sincronizadas pela conta e memórias de projetos em `~/Downloads`.

**Segredos:** nos servidores MCP, valores de `env` e `headers` com nome de segredo (`KEY`,
`TOKEN`, `SECRET`, `AUTH`…) são trocados por `<REDACTED>`. Em `args` o app só avisa. Skills,
memórias e settings são copiados como estão, então revise antes de enviar.

## Como a restauração funciona

- Antes de sobrescrever, guarda o arquivo atual em
  `~/.claude/backups/pre-restore-<data>/`.
- Nunca apaga: o que existe só na máquina continua lá.
- Servidores MCP são mesclados, e um valor `<REDACTED>` mantém o que já existe na máquina.
- Memórias funcionam com outro usuário ou sistema, desde que o projeto esteja no mesmo
  caminho a partir da pasta do usuário.

O app não sabe qual lado é mais novo. Um arquivo editado e ainda não salvo aparece também
em Restaurar, e restaurá-lo desfaz a edição: **faça o backup antes de restaurar**.

## Estrutura da pasta de dados

```
claude-home/                       espelho de ~/.claude
  skills/ agents/ commands/ …
  projects/@HOME-<projeto>/memory/ memórias (@HOME substitui a pasta do usuário)
claude-extra/mcp-servers.json      servidores MCP
codex-home/                        espelho de ~/.codex
adapters/*.toml                    opcional: suas ferramentas
```

### Adicionar uma ferramenta

Crie `adapters/<id>.toml` na pasta de dados. Um adaptador com o mesmo `id` de um embutido
o substitui.

```toml
id = "minha-ia"
name = "Minha IA"
home = "~/.minha-ia"
mirror = "minha-ia-home"
files = ["config.json"]
dirs = ["prompts"]
exclude = ["*.log"]
```

Veja [`adapters/claude.toml`](adapters/claude.toml) para memórias, blocos de JSON e
dependências.

## Scripts

Os scripts em `scripts/` são a versão anterior do app, sem janela nem destinos. Eles gravam
na pasta acima deles: copie `scripts/` para dentro da sua pasta de dados privada e rode de lá.

```bash
./scripts/backup-claude.sh         # Windows: .\scripts\backup-claude.ps1
./scripts/restore-claude.sh        # Windows: .\scripts\restore-claude.ps1
```

As versões `.sh` usam `jq` e `rsync`. As `.ps1` ainda não foram testadas.

## Como compilar

É preciso o [Rust](https://rustup.rs) 1.95 ou mais novo e o `git`. Depois de preparar o
sistema, o comando é o mesmo em todos:

```bash
git clone https://github.com/DiegoRodrigues-data/skill-backup.git
cd skill-backup
cargo build --release --workspace
```

O resultado fica em `target/release/`: `skill-backup-gui` (janela) e `skill-backup` (linha de
comando), com `.exe` no Windows. São executáveis independentes: copie-os para onde quiser.
Para compilar só a linha de comando, que não precisa de bibliotecas gráficas, use
`cargo build --release -p skill-backup`.

### macOS (11 ou mais novo)

```bash
xcode-select --install                                            # compilador da Apple
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh    # Rust
cargo build --release --workspace
```

Para gerar o `.app` universal (Apple Silicon e Intel) e o `.dmg` em `dist/`:

```bash
./packaging/macos/build.sh
```

Sem a variável `ASSINATURA`, o app recebe só uma assinatura local, e outros Macs o bloqueiam.
As variáveis de assinatura e notarização estão no início do script.

### Windows (10 ou 11)

No PowerShell, instale o compilador C++ da Microsoft e o Rust. Feche e abra o terminal antes
de compilar.

```powershell
winget install Microsoft.VisualStudio.2022.BuildTools --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install Rustlang.Rustup
cargo build --release --workspace
.\target\release\skill-backup-gui.exe
```

Ainda não há instalador para Windows. Como o executável não é assinado, o SmartScreen pode
mostrar um aviso se ele for levado a outro computador.

### Linux

Instale as ferramentas de compilação e as bibliotecas da janela.

```bash
# Debian / Ubuntu
sudo apt-get install -y build-essential pkg-config curl git libfontconfig1-dev \
  libxkbcommon-dev libwayland-dev libx11-dev libxcb1-dev

# Fedora
sudo dnf install -y gcc gcc-c++ pkgconf-pkg-config curl git fontconfig-devel \
  libxkbcommon-devel wayland-devel libX11-devel libxcb-devel

# Arch
sudo pacman -S --needed base-devel curl git fontconfig libxkbcommon wayland libx11 libxcb
```

Depois, o Rust e o app:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
cargo build --release --workspace
./target/release/skill-backup-gui
```

Ainda não há pacote `.deb`, `.rpm` ou AppImage.

### O que já foi verificado

| Sistema | Núcleo e linha de comando | Janela |
|---|---|---|
| macOS | testes automáticos e uso real | em uso |
| Windows | testes automáticos | só compilada |
| Linux | testes automáticos | só compilada |

O fluxo em [`.github/workflows/ci.yml`](.github/workflows/ci.yml) compila e testa nos três
sistemas a cada envio ao GitHub e guarda os executáveis como artefatos.

## Desenvolvimento

```bash
cargo test      # testes do núcleo, em pastas temporárias
```

| Pasta | Conteúdo |
|---|---|
| `src/` | núcleo e linha de comando |
| `gui/` | janela, em [Slint](https://slint.dev) |
| `adapters/` | o que copiar de cada ferramenta |
| `packaging/` | empacotamento do macOS |
| `tests/` | testes de ponta a ponta |
| `docs/img/` | imagens deste README, feitas com dados fictícios |

## Autoria

**Diego Rodrigues** · Inteligência Artificial e Dados

Doutor em Ciência da Computação pela UFG, pós-doutor pela USP e professor permanente do
mestrado e doutorado em Governança e Transformação Digital da UFT.

[Site](https://www.diegorodrigues.com.br/) ·
[GitHub](https://github.com/DiegoRodrigues-data) ·
[LinkedIn](https://www.linkedin.com/in/diego-rodrigues-ph-d-914a395a/) ·
[YouTube](https://www.youtube.com/@DiegoRodrigues-Phd)

## Licença

[MIT](LICENSE). A janela usa o [Slint](https://slint.dev) sob a licença Royalty-free 2.0.

[![Made with Slint](docs/img/MadeWithSlint.png)](https://slint.dev)
