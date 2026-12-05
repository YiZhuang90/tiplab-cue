[CmdletBinding()]
param(
    [string]$FfmpegPath = $env:LLM_CLIPPER_FFMPEG,
    [string]$Destination = (Join-Path $env:USERPROFILE '.gemini\config\plugins\llm-clipper'),
    [string]$ServerName = 'llm-clipper_llm_clipper',
    [switch]$Build
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

$artifacts = @(
    @{ Source = (Join-Path $root 'target\release\clipper-mcp.exe'); Dest = (Join-Path $Destination 'bin\clipper-mcp.exe') },
    @{ Source = (Join-Path $root 'target\release\clipper-daemon.exe'); Dest = (Join-Path $Destination 'bin\clipper-daemon.exe') },
    @{ Source = (Join-Path $root 'dist\app.html'); Dest = (Join-Path $Destination 'dist\app.html') }
)

if (-not $Build) {
    foreach ($item in $artifacts) {
        if (-not (Test-Path -LiteralPath $item.Source -PathType Leaf)) {
            throw "Missing prebuilt artifact: $($item.Source). Run build first or pass -Build."
        }
    }
}

$installScript = Join-Path $PSScriptRoot 'install_plugin.ps1'
$installArgs = @{ Destination = $Destination }
if (-not $Build) { $installArgs['SkipBuild'] = $true }
if (-not [string]::IsNullOrWhiteSpace($FfmpegPath)) { $installArgs['FfmpegPath'] = $FfmpegPath }
& $installScript @installArgs
if ($LASTEXITCODE -ne 0) {
    throw "install_plugin.ps1 failed with exit code $LASTEXITCODE"
}

$hashMatch = $true
foreach ($item in $artifacts) {
    if (-not (Test-Path -LiteralPath $item.Dest -PathType Leaf)) {
        throw "Installed artifact missing: $($item.Dest)"
    }
    $srcHash = (Get-FileHash -LiteralPath $item.Source -Algorithm SHA256).Hash
    $dstHash = (Get-FileHash -LiteralPath $item.Dest -Algorithm SHA256).Hash
    if ($srcHash -ne $dstHash) {
        $hashMatch = $false
        throw "SHA256 mismatch for $($item.Dest): source=$srcHash dest=$dstHash"
    }
}

$mcpStatus = 'SKIPPED_NO_LS_ENV'
$mcpToolCount = 0
if (-not [string]::IsNullOrWhiteSpace($env:ANTIGRAVITY_LS_ADDRESS) -and -not [string]::IsNullOrWhiteSpace($env:ANTIGRAVITY_CSRF_TOKEN)) {
    $ls = $env:ANTIGRAVITY_LS_ADDRESS.Trim()
    $base = if ($ls -match '^https?://') { $ls } else { "http://$ls" }
    $headers = @{
        'x-codeium-csrf-token' = $env:ANTIGRAVITY_CSRF_TOKEN
        'Content-Type'         = 'application/json'
    }
    $refreshBody = @{ serverName = $ServerName } | ConvertTo-Json -Compress
    [void](Invoke-RestMethod -Method Post -Uri "$base/exa.language_server_pb.LanguageServerService/RefreshMcpServers" -Headers $headers -Body $refreshBody)

    $readyState = $null
    $lastStatus = 'UNKNOWN'
    $lastError = ''
    for ($i = 0; $i -lt 10; $i++) {
        Start-Sleep -Seconds 1
        $statesResp = Invoke-RestMethod -Method Post -Uri "$base/exa.language_server_pb.LanguageServerService/GetMcpServerStates" -Headers $headers -Body '{}'
        $entry = $statesResp.states | Where-Object { $_.spec.serverName -eq $ServerName } | Select-Object -First 1
        if ($entry) {
            $lastStatus = [string]$entry.status
            $errList = @()
            if ($entry.PSObject.Properties['error'] -and $entry.error) { $errList += [string]$entry.error }
            if ($entry.toolErrors) { $errList += @($entry.toolErrors | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }) }
            $lastError = ($errList -join '; ')
            $toolCount = @($entry.tools).Count
            if ($lastStatus -eq 'MCP_SERVER_STATUS_READY' -and $toolCount -ge 8 -and [string]::IsNullOrWhiteSpace($lastError)) {
                $readyState = $entry
                break
            }
        }
    }

    if (-not $readyState) {
        throw "MCP server '$ServerName' did not become READY with >= 8 tools. Last status=$lastStatus error='$lastError'"
    }
    $mcpStatus = [string]$readyState.status
    $mcpToolCount = @($readyState.tools).Count
} else {
    Write-Warning 'ANTIGRAVITY_LS_ADDRESS or ANTIGRAVITY_CSRF_TOKEN is unset; skipped RefreshMcpServers and GetMcpServerStates.'
}

$daemonExe = (Resolve-Path -LiteralPath (Join-Path $Destination 'bin\clipper-daemon.exe')).ProviderPath
$daemonProc = $null
for ($i = 0; $i -lt 6; $i++) {
    $daemonProc = Get-Process -Name 'clipper-daemon' -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and ([string]::Equals($_.Path, $daemonExe, [StringComparison]::OrdinalIgnoreCase)) } |
        Select-Object -First 1
    if ($daemonProc) { break }
    Start-Sleep -Milliseconds 500
}

if (-not $daemonProc) {
    Start-Process -FilePath $daemonExe -WorkingDirectory $Destination -WindowStyle Hidden
    Start-Sleep -Milliseconds 1500
    $daemonProc = Get-Process -Name 'clipper-daemon' -ErrorAction SilentlyContinue |
        Where-Object { $_.Path -and ([string]::Equals($_.Path, $daemonExe, [StringComparison]::OrdinalIgnoreCase)) } |
        Select-Object -First 1
}

if (-not $daemonProc) {
    throw "clipper-daemon is not running from $daemonExe"
}

$skillsRoot = (Resolve-Path -LiteralPath (Join-Path $Destination 'skills')).ProviderPath
$skillsInstalled = @(
    Get-ChildItem -LiteralPath $skillsRoot -Filter 'SKILL.md' -File -Recurse |
        ForEach-Object { ($_.FullName.Substring($skillsRoot.Length).TrimStart('\', '/')) -replace '\\', '/' } |
        Sort-Object
)
if ($skillsInstalled.Count -eq 0) {
    throw "No SKILL.md files found under $skillsRoot"
}
foreach ($rel in $skillsInstalled) {
    $segments = $rel -split '/'
    if ($segments.Count -ne 2 -or $segments[1] -ne 'SKILL.md') {
        throw "Unexpected or nested skill path detected under ${skillsRoot}: $rel"
    }
}

$summary = [ordered]@{
    installed_to        = $Destination
    hash_match          = $hashMatch
    mcp_status          = $mcpStatus
    mcp_tool_count      = $mcpToolCount
    daemon_pid          = $daemonProc.Id
    daemon_path         = $daemonProc.Path
    skills_installed    = $skillsInstalled
    customization_url   = 'customization://llm-clipper'
    disable_enable_mode = 'manual_ui_link_only'
}
$summary | ConvertTo-Json -Depth 4
