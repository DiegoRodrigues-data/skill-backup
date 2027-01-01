# Backup completo da configuração do Claude Code para ESTE repositório.
# Copia ~/.claude -> claude-home/ usando uma allowlist (só o que importa).
# NÃO copia histórico, sessões, cache, telemetria nem credenciais.
# Uso (PowerShell):  .\scripts\backup-claude.ps1
# Se houver erro de execução: Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass
$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoDir   = Split-Path -Parent $ScriptDir
$ClaudeDir = Join-Path $HOME '.claude'
$Dest      = Join-Path $RepoDir 'claude-home'
$Extra     = Join-Path $RepoDir 'claude-extra'
$ClaudeJson = Join-Path $HOME '.claude.json'
# Nome que o Claude Code dá à pasta de um projeto: caminho com não-alfanuméricos -> '-'.
# No repo o prefixo do home vira @HOME, para a memória servir em qualquer máquina.
$HomeEnc   = $HOME -replace '[^A-Za-z0-9]', '-'
$Utf8NoBom = New-Object System.Text.UTF8Encoding $false

Write-Host "==> Origem : $ClaudeDir"
Write-Host "==> Destino: $Dest"
New-Item -ItemType Directory -Force -Path $Dest | Out-Null

function Copy-CfgFile($rel) {
    $src = Join-Path $ClaudeDir $rel
    if (Test-Path -PathType Leaf $src) {
        $dst = Join-Path $Dest $rel
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dst) | Out-Null
        Copy-Item -Force -Path $src -Destination $dst
        Write-Host "    + $rel"
    }
}

function Copy-CfgDir($rel) {
    $src = Join-Path $ClaudeDir $rel
    if (Test-Path -PathType Container $src) {
        $dst = Join-Path $Dest $rel
        if (Test-Path $dst) { Remove-Item -Recurse -Force $dst }
        Copy-Item -Recurse -Force -Path $src -Destination $dst
        # synced\ = skills sincronizadas pela conta (não são do usuário) -> fora do backup
        $synced = Join-Path $dst 'synced'
        if (Test-Path $synced) { Remove-Item -Recurse -Force $synced }
        Write-Host "    + $rel\"
    }
}

Write-Host '==> Arquivos de configuração'
foreach ($f in 'settings.json','settings.local.json','keybindings.json','CLAUDE.md','CLAUDE.local.md','DCR_statusline.sh','DCR_state_hook.sh') {
    Copy-CfgFile $f
}

Write-Host '==> Pastas de personalização'
foreach ($d in 'skills','agents','commands','hooks','output-styles','rules') { Copy-CfgDir $d }

Write-Host '==> Configuração de plugins (sem cache/código)'
Copy-CfgFile 'plugins\installed_plugins.json'
Copy-CfgFile 'plugins\known_marketplaces.json'

Write-Host '==> Memórias por-projeto (projects\*\memory, apenas se tiver conteúdo)'
$projects = Join-Path $ClaudeDir 'projects'
if (Test-Path $projects) {
    Get-ChildItem -Path $projects -Directory -Recurse -Depth 1 -Filter 'memory' | ForEach-Object {
        if ((Get-ChildItem -Force $_.FullName | Measure-Object).Count -gt 0) {
            $proj = $_.Parent.Name
            if ($proj -ceq $HomeEnc) { $proj = '@HOME' }
            elseif ($proj.StartsWith("$HomeEnc-", [StringComparison]::Ordinal)) { $proj = '@HOME' + $proj.Substring($HomeEnc.Length) }
            $rel = "projects\$proj\memory"
            $dst = Join-Path $Dest $rel
            if (Test-Path $dst) { Remove-Item -Recurse -Force $dst }
            New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dst) | Out-Null
            Copy-Item -Recurse -Force -Path $_.FullName -Destination $dst
            Write-Host "    + $rel\"
        }
    }
}

Write-Host '==> Servidores MCP de escopo usuário (~/.claude.json -> claude-extra/)'
# Só o bloco mcpServers: o resto do ~/.claude.json é conta, IDs da máquina e cache.
# Valores de env/headers com nome de segredo são trocados por <REDACTED>.
if (-not (Test-Path -PathType Leaf $ClaudeJson)) {
    Write-Host '    (sem ~/.claude.json)'
} else {
    $servers = (Get-Content -Raw -Encoding UTF8 $ClaudeJson | ConvertFrom-Json).mcpServers
    $count = 0
    if ($null -ne $servers) {
        foreach ($srv in $servers.PSObject.Properties) {
            $count++
            foreach ($block in 'env','headers') {
                $obj = $srv.Value.$block
                if ($obj -is [System.Management.Automation.PSCustomObject]) {
                    foreach ($kv in $obj.PSObject.Properties) {
                        if ($kv.Name -match 'KEY|TOKEN|SECRET|PASSWORD|PASSWD|AUTH|CREDENTIAL') { $kv.Value = '<REDACTED>' }
                    }
                }
            }
        }
    }
    $json = if ($count -gt 0) { $servers | ConvertTo-Json -Depth 50 } else { '{}' }
    New-Item -ItemType Directory -Force -Path $Extra | Out-Null
    [System.IO.File]::WriteAllText((Join-Path $Extra 'mcp-servers.json'), $json + "`n", $Utf8NoBom)
    Write-Host "    + claude-extra\mcp-servers.json ($count servidor(es))"
}

Write-Host ''
Write-Host '==> claude-home/ e claude-extra/ sincronizados.'
Push-Location $RepoDir
try { git add -A claude-home 2>$null | Out-Null } catch {}
if (Test-Path $Extra) { try { git add -A claude-extra 2>$null | Out-Null } catch {} }
Pop-Location
Write-Host 'Revise e finalize:'
Write-Host "    git -C `"$RepoDir`" status"
Write-Host "    git -C `"$RepoDir`" commit -m `"backup: $(Get-Date -Format yyyy-MM-dd)`""
Write-Host "    git -C `"$RepoDir`" push"
