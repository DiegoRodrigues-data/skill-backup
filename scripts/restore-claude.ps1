# Restaura a configuração do Claude Code a partir DESTE repositório.
# Copia claude-home\ -> ~/.claude preservando a estrutura.
# Antes de sobrescrever, salva uma cópia de segurança do estado atual.
# Uso (PowerShell):  .\scripts\restore-claude.ps1
# Se houver erro de execução: Set-ExecutionPolicy -Scope Process -ExecutionPolicy Bypass
$ErrorActionPreference = 'Stop'

$ScriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
$RepoDir   = Split-Path -Parent $ScriptDir
$Src       = Join-Path $RepoDir 'claude-home'
$ClaudeDir = Join-Path $HOME '.claude'
$McpSrc    = Join-Path $RepoDir 'claude-extra\mcp-servers.json'
$ClaudeJson = Join-Path $HOME '.claude.json'
# Nome que o Claude Code dá à pasta de um projeto: caminho com não-alfanuméricos -> '-'.
# No repo o prefixo do home está como @HOME; aqui ele vira o home DESTA máquina.
$HomeEnc   = $HOME -replace '[^A-Za-z0-9]', '-'
$Utf8NoBom = New-Object System.Text.UTF8Encoding $false

if (-not (Test-Path $Src)) { throw "$Src não existe. Rode o backup primeiro." }
New-Item -ItemType Directory -Force -Path $ClaudeDir | Out-Null

$Stamp  = Get-Date -Format 'yyyyMMdd-HHmmss'
$Safety = Join-Path $ClaudeDir "backups\pre-restore-$Stamp"
Write-Host "==> Cópia de segurança do que for sobrescrito: $Safety"

Write-Host "==> Restaurando claude-home\  ->  $ClaudeDir"
Get-ChildItem -Path $Src -Recurse -File | ForEach-Object {
    $rel = $_.FullName.Substring($Src.Length + 1)
    if ($rel -match '^projects[\\/]@HOME(?=[-\\/])') { $rel = "projects\$HomeEnc" + $rel.Substring('projects\@HOME'.Length) }
    $dst = Join-Path $ClaudeDir $rel
    if (Test-Path $dst) {
        $bkp = Join-Path $Safety $rel
        New-Item -ItemType Directory -Force -Path (Split-Path -Parent $bkp) | Out-Null
        Copy-Item -Force -Path $dst -Destination $bkp
    }
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $dst) | Out-Null
    Copy-Item -Force -Path $_.FullName -Destination $dst
    Write-Host "    -> $rel"
}

# Servidores MCP de escopo usuário: mescla em ~/.claude.json (os do backup prevalecem;
# os que só existem nesta máquina são mantidos). <REDACTED> preserva o valor local.
$McpPending = @()
if (Test-Path -PathType Leaf $McpSrc) {
    $bkp = Get-Content -Raw -Encoding UTF8 $McpSrc | ConvertFrom-Json
    $bkpServers = @($bkp.PSObject.Properties)
    if ($bkpServers.Count -gt 0) {
        Write-Host "==> Mesclando servidores MCP em $ClaudeJson"
        if (Test-Path -PathType Leaf $ClaudeJson) {
            New-Item -ItemType Directory -Force -Path $Safety | Out-Null
            Copy-Item -Force -Path $ClaudeJson -Destination (Join-Path $Safety 'claude.json')
            $cfg = Get-Content -Raw -Encoding UTF8 $ClaudeJson | ConvertFrom-Json
        } else {
            $cfg = New-Object PSObject
        }
        if ($null -eq $cfg.mcpServers) {
            $cfg | Add-Member -Force -NotePropertyName mcpServers -NotePropertyValue (New-Object PSObject)
        }
        foreach ($srv in $bkpServers) {
            $old = $cfg.mcpServers.($srv.Name)
            foreach ($block in 'env','headers') {
                $obj = $srv.Value.$block
                if ($obj -is [System.Management.Automation.PSCustomObject]) {
                    foreach ($kv in $obj.PSObject.Properties) {
                        if ($kv.Value -ne '<REDACTED>') { continue }
                        $prev = if ($null -ne $old -and $null -ne $old.$block) { $old.$block.($kv.Name) } else { $null }
                        if ($null -ne $prev) { $kv.Value = $prev }
                        elseif ($McpPending -notcontains $srv.Name) { $McpPending += $srv.Name }
                    }
                }
            }
            $cfg.mcpServers | Add-Member -Force -NotePropertyName $srv.Name -NotePropertyValue $srv.Value
            Write-Host "    -> mcp: $($srv.Name)"
        }
        [System.IO.File]::WriteAllText($ClaudeJson, ($cfg | ConvertTo-Json -Depth 100) + "`n", $Utf8NoBom)
    }
}

Write-Host ''
Write-Host '============================================================'
Write-Host 'Restauração concluída.'
if (Test-Path $Safety) { Write-Host "Estado anterior salvo em: $Safety" }
Write-Host '============================================================'
Write-Host 'Plugins: o código dos plugins NÃO é versionado (só a config).'
Write-Host '  Reinstale rodando  /plugin  dentro do Claude Code.'

# Dependências dos scripts restaurados
$missing = @('bash','jq') | Where-Object { -not (Get-Command $_ -ErrorAction SilentlyContinue) }
if ($missing) {
    Write-Host ''
    Write-Host "AVISO: não encontrado(s) no PATH: $($missing -join ', ')."
    Write-Host '  A statusline e os hooks do settings.json (DCR_state_hook.sh) são scripts bash'
    Write-Host '  que usam jq. Instale o Git for Windows (bash) e: winget install jqlang.jq'
}
if ($McpPending.Count -gt 0) {
    Write-Host ''
    Write-Host "AVISO: servidores MCP com segredo a preencher (<REDACTED>) em ${ClaudeJson}:"
    $McpPending | ForEach-Object { Write-Host "    $_" }
}
