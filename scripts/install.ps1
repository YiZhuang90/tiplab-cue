[CmdletBinding()]
param(
    [string]$Version = '',
    [string]$Destination = (Join-Path $env:USERPROFILE '.gemini\config\plugins\llm-clipper')
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

$repo = 'YiZhuang90/visual-cue'
$bundleName = 'visual-cue-plugin-windows-x64.zip'
$baseUrl = if ($Version) {
    $tag = if ($Version.StartsWith('v')) { $Version } else { "v$Version" }
    "https://github.com/$repo/releases/download/$tag"
} else {
    "https://github.com/$repo/releases/latest/download"
}

function Get-ExpectedHash {
    param([string]$SumsText, [string]$FileName)
    foreach ($line in ($SumsText -split "`r?`n")) {
        if ($line -match '^\s*([a-fA-F0-9]{64})\s+\*?(.+?)\s*$') {
            if ($Matches[2].Trim() -eq $FileName) {
                return $Matches[1].ToLowerInvariant()
            }
        }
    }
    return $null
}

$staging = Join-Path ([IO.Path]::GetTempPath()) ("visual-cue-setup-" + [Guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $staging -Force)
try {
    $zipPath = Join-Path $staging $bundleName
    $sumsPath = Join-Path $staging 'SHA256SUMS.txt'
    Write-Host "Downloading Visual Cue release bundle from $baseUrl ..."
    Invoke-WebRequest -Uri "$baseUrl/SHA256SUMS.txt" -OutFile $sumsPath -UseBasicParsing
    Invoke-WebRequest -Uri "$baseUrl/$bundleName" -OutFile $zipPath -UseBasicParsing

    $sumsText = Get-Content -LiteralPath $sumsPath -Raw
    $expected = Get-ExpectedHash -SumsText $sumsText -FileName $bundleName
    if (!$expected) { throw "SHA256SUMS.txt is missing entry for $bundleName." }
    $actual = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actual -ne $expected) {
        throw "Checksum mismatch for ${bundleName}: expected $expected, got $actual."
    }

    $extracted = Join-Path $staging 'plugin'
    [void](New-Item -ItemType Directory -Path $extracted -Force)
    Expand-Archive -LiteralPath $zipPath -DestinationPath $extracted -Force

    Stop-Process -Name 'clipper-daemon' -Force -ErrorAction SilentlyContinue
    Stop-Process -Name 'clipper-mcp' -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 300

    [void](New-Item -ItemType Directory -Path $Destination -Force)
    Copy-Item -Path (Join-Path $extracted '*') -Destination $Destination -Recurse -Force

    $binMcp = (Join-Path $Destination 'bin\clipper-mcp.exe') -replace '\\', '/'
    $mcpConfigPath = Join-Path $Destination 'mcp_config.json'
    $config = Get-Content -LiteralPath $mcpConfigPath -Raw | ConvertFrom-Json
    $config.mcpServers.llm_clipper.command = $binMcp
    $config.mcpServers.llm_clipper.args = @()
    $json = $config | ConvertTo-Json -Depth 8
    [IO.File]::WriteAllText($mcpConfigPath, $json, [Text.UTF8Encoding]::new($false))

    Write-Host ''
    Write-Host "Visual Cue installed to: $Destination" -ForegroundColor Green
    Write-Host 'Next steps:'
    Write-Host '  1. Restart Antigravity (or toggle Visual Cue Disable -> Enable under Customizations > Installed).'
    Write-Host '  2. Press Ctrl+Shift+Y to capture screen, audio, keyboard/mouse, and hold Alt for live laser!'
} finally {
    if (Test-Path -LiteralPath $staging) {
        Remove-Item -LiteralPath $staging -Recurse -Force -ErrorAction SilentlyContinue
    }
}
