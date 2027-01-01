#!/usr/bin/env bash
# Restaura a configuração do Claude Code a partir DESTE repositório.
# Copia claude-home/  ->  ~/.claude  preservando a estrutura.
# Antes de sobrescrever, salva uma cópia de segurança do estado atual.
#
# Uso:  ./scripts/restore-claude.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
SRC="$REPO_DIR/claude-home"
CLAUDE_DIR="$HOME/.claude"
MCP_SRC="$REPO_DIR/claude-extra/mcp-servers.json"
CLAUDE_JSON="$HOME/.claude.json"
# Nome que o Claude Code dá à pasta de um projeto: caminho com não-alfanuméricos -> '-'.
# No repo o prefixo do home está como @HOME; aqui ele vira o home DESTA máquina.
HOME_ENC="$(printf '%s' "$HOME" | sed 's/[^A-Za-z0-9]/-/g')"

[ -d "$SRC" ] || { echo "ERRO: $SRC não existe. Rode o backup primeiro."; exit 1; }
mkdir -p "$CLAUDE_DIR"

STAMP="$(date +%Y%m%d-%H%M%S)"
SAFETY="$CLAUDE_DIR/backups/pre-restore-$STAMP"
echo "==> Cópia de segurança do que for sobrescrito: $SAFETY"

echo "==> Restaurando claude-home/  ->  $CLAUDE_DIR"
( cd "$SRC" && find . -type f -print0 ) | while IFS= read -r -d '' f; do
  src_rel="${f#./}"
  rel="$src_rel"
  case "$rel" in
    projects/@HOME/*|projects/@HOME-*) rel="projects/$HOME_ENC${rel#projects/@HOME}" ;;
  esac
  if [ -e "$CLAUDE_DIR/$rel" ]; then
    mkdir -p "$SAFETY/$(dirname "$rel")"
    cp -a "$CLAUDE_DIR/$rel" "$SAFETY/$rel"
  fi
  mkdir -p "$CLAUDE_DIR/$(dirname "$rel")"
  cp -p "$SRC/$src_rel" "$CLAUDE_DIR/$rel"
  echo "    -> $rel"
done

# A statusline e quaisquer .sh na raiz precisam ser executáveis
find "$CLAUDE_DIR" -maxdepth 1 -name '*.sh' -exec chmod +x {} \;

# Servidores MCP de escopo usuário: mescla em ~/.claude.json (os do backup prevalecem;
# os que só existem nesta máquina são mantidos). <REDACTED> preserva o valor local.
MCP_PENDING=""
if [ -f "$MCP_SRC" ] && command -v jq >/dev/null 2>&1 && [ "$(jq 'length' "$MCP_SRC")" -gt 0 ]; then
  echo "==> Mesclando servidores MCP em $CLAUDE_JSON"
  if [ -f "$CLAUDE_JSON" ]; then
    mkdir -p "$SAFETY"
    cp -p "$CLAUDE_JSON" "$SAFETY/claude.json"
  else
    ( umask 077; echo '{}' > "$CLAUDE_JSON" )
  fi
  MCP_TMP="$(mktemp "$CLAUDE_JSON.XXXXXX")"
  jq --slurpfile b "$MCP_SRC" '
    def fill($old): with_entries(.key as $k |
      if .value == "<REDACTED>" and ($old[$k] != null) then .value = $old[$k] else . end);
    (.mcpServers // {}) as $cur
    | .mcpServers = ($cur + ($b[0] | with_entries(.key as $n | .value |= (
        (if (.env | type) == "object" then .env |= fill($cur[$n].env // {}) else . end)
        | (if (.headers | type) == "object" then .headers |= fill($cur[$n].headers // {}) else . end)))))
  ' "$CLAUDE_JSON" > "$MCP_TMP"
  chmod 600 "$MCP_TMP"
  mv "$MCP_TMP" "$CLAUDE_JSON"
  jq -r 'keys[] | "    -> mcp: " + .' "$MCP_SRC"
  MCP_PENDING="$(jq -r '.mcpServers // {} | to_entries[]
    | select([.value.env[]?, .value.headers[]?] | index("<REDACTED>")) | .key' "$CLAUDE_JSON")"
fi

echo
echo "============================================================"
echo "Restauração concluída."
[ -d "$SAFETY" ] && echo "Estado anterior salvo em: $SAFETY"
echo "============================================================"
echo "Plugins: o código dos plugins NÃO é versionado (só a config)."
echo "  Reinstale rodando  /plugin  dentro do Claude Code."

# Dependências dos scripts restaurados
if ! command -v jq >/dev/null 2>&1; then
  echo
  echo "AVISO: jq não está instalado."
  echo "  A statusline e os hooks do settings.json (DCR_state_hook.sh) dependem dele,"
  echo "  e os servidores MCP do backup não foram mesclados."
  echo "  Instale (brew install jq | sudo apt install jq) e rode o restore de novo."
fi
if [ "$(uname -s)" != "Darwin" ] && grep -q 'date -r "\$' "$CLAUDE_DIR/DCR_statusline.sh" 2>/dev/null; then
  echo
  echo "AVISO: DCR_statusline.sh usa 'date -r <epoch>' (sintaxe do macOS);"
  echo "  fora do macOS a hora de reset do limite não aparece."
fi
if [ -n "$MCP_PENDING" ]; then
  echo
  echo "AVISO: servidores MCP com segredo a preencher (<REDACTED>) em $CLAUDE_JSON:"
  printf '    %s\n' $MCP_PENDING
fi
