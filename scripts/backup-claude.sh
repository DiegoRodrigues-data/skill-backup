#!/usr/bin/env bash
# Backup completo da configuração do Claude Code para ESTE repositório.
# Copia ~/.claude  ->  claude-home/  usando uma allowlist (só o que importa).
# NÃO copia histórico, sessões, cache, telemetria nem credenciais.
# Depois revise com `git status` e faça commit/push.
#
# Uso:  ./scripts/backup-claude.sh
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
CLAUDE_DIR="$HOME/.claude"
DEST="$REPO_DIR/claude-home"
EXTRA="$REPO_DIR/claude-extra"
CLAUDE_JSON="$HOME/.claude.json"
# Nome que o Claude Code dá à pasta de um projeto: caminho com não-alfanuméricos -> '-'.
# No repo o prefixo do home vira @HOME, para a memória servir em qualquer máquina.
HOME_ENC="$(printf '%s' "$HOME" | sed 's/[^A-Za-z0-9]/-/g')"

echo "==> Origem : $CLAUDE_DIR"
echo "==> Destino: $DEST"
mkdir -p "$DEST"

copy_file() {
  local rel="$1"
  if [ -f "$CLAUDE_DIR/$rel" ]; then
    mkdir -p "$DEST/$(dirname "$rel")"
    cp -p "$CLAUDE_DIR/$rel" "$DEST/$rel"
    echo "    + $rel"
  fi
}

copy_dir() {
  local rel="$1"
  if [ -d "$CLAUDE_DIR/$rel" ]; then
    mkdir -p "$DEST/$rel"
    # synced/ = skills sincronizadas pela conta (não são do usuário) -> fora do backup
    rsync -a --delete --exclude='/synced/' --exclude='.DS_Store' "$CLAUDE_DIR/$rel/" "$DEST/$rel/"
    echo "    + $rel/"
  fi
}

echo "==> Arquivos de configuração"
for f in settings.json settings.local.json keybindings.json CLAUDE.md CLAUDE.local.md DCR_statusline.sh DCR_state_hook.sh; do
  copy_file "$f"
done

echo "==> Pastas de personalização"
for d in skills agents commands hooks output-styles rules; do
  copy_dir "$d"
done

echo "==> Configuração de plugins (sem cache/código)"
copy_file "plugins/installed_plugins.json"
copy_file "plugins/known_marketplaces.json"

echo "==> Memórias por-projeto (projects/*/memory, apenas se tiver conteúdo)"
if [ -d "$CLAUDE_DIR/projects" ]; then
  while IFS= read -r mem; do
    [ -n "$(ls -A "$mem" 2>/dev/null)" ] || continue
    proj="$(basename "$(dirname "$mem")")"
    case "$proj" in
      "$HOME_ENC")    proj="@HOME" ;;
      "$HOME_ENC"-*)  proj="@HOME${proj#"$HOME_ENC"}" ;;
    esac
    rel="projects/$proj/memory"
    mkdir -p "$DEST/$rel"
    rsync -a --delete --exclude='.DS_Store' "$mem/" "$DEST/$rel/"
    echo "    + $rel/"
  done < <(find "$CLAUDE_DIR/projects" -maxdepth 2 -type d -name memory)
fi

echo "==> Servidores MCP de escopo usuário (~/.claude.json -> claude-extra/)"
# Só o bloco mcpServers: o resto do ~/.claude.json é conta, IDs da máquina e cache.
# Valores de env/headers com nome de segredo são trocados por <REDACTED>.
if [ ! -f "$CLAUDE_JSON" ]; then
  echo "    (sem ~/.claude.json)"
elif ! command -v jq >/dev/null 2>&1; then
  echo "    AVISO: jq não encontrado — servidores MCP NÃO foram copiados."
else
  mkdir -p "$EXTRA"
  jq -S '
    def redact: with_entries(
      if (.key | test("KEY|TOKEN|SECRET|PASSWORD|PASSWD|AUTH|CREDENTIAL"; "i"))
      then .value = "<REDACTED>" else . end);
    (.mcpServers // {}) | with_entries(.value |= (
      (if (.env | type) == "object" then .env |= redact else . end)
      | (if (.headers | type) == "object" then .headers |= redact else . end)))
  ' "$CLAUDE_JSON" > "$EXTRA/mcp-servers.json.tmp"
  mv "$EXTRA/mcp-servers.json.tmp" "$EXTRA/mcp-servers.json"
  echo "    + claude-extra/mcp-servers.json ($(jq 'length' "$EXTRA/mcp-servers.json") servidor(es))"
fi

echo
echo "==> claude-home/ e claude-extra/ sincronizados."
cd "$REPO_DIR"
git add -A claude-home >/dev/null 2>&1 || true
[ -d claude-extra ] && git add -A claude-extra >/dev/null 2>&1 || true
echo "Revise e finalize:"
echo "    git -C \"$REPO_DIR\" status"
echo "    git -C \"$REPO_DIR\" commit -m \"backup: \$(date +%F)\""
echo "    git -C \"$REPO_DIR\" push"
