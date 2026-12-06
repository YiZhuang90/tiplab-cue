[CmdletBinding()]
param(
    [string]$FfmpegPath = $env:LLM_CLIPPER_FFMPEG,
    [string]$Destination = (Join-Path $env:USERPROFILE '.gemini\config\plugins\cue'),
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot

function Invoke-Checked {
    param([string]$Program, [string[]]$Arguments)
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program exited with code $LASTEXITCODE" }
}

if (!$FfmpegPath) {
    $ffmpegCommands = @(Get-Command ffmpeg.exe -CommandType Application -All -ErrorAction SilentlyContinue)
    if ($ffmpegCommands.Count -eq 0) { throw 'Install FFmpeg or pass its executable path with -FfmpegPath.' }
    $FfmpegPath = $ffmpegCommands[0].Source
}
$FfmpegPath = (Resolve-Path -LiteralPath $FfmpegPath).ProviderPath
Invoke-Checked $FfmpegPath @('-version') | Select-Object -First 1 | Write-Host

function Copy-HotFile {
    param([string]$Source, [string]$Target)
    try {
        Copy-Item -LiteralPath $Source -Destination $Target -Force
    } catch [System.IO.IOException] {
        $backup = "$Target.old.$([DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds())"
        Move-Item -LiteralPath $Target -Destination $backup -Force
        Copy-Item -LiteralPath $Source -Destination $Target -Force
    }
}

if (!$SkipBuild) {
    Push-Location (Join-Path $root 'ui')
    try {
        Invoke-Checked 'npm.cmd' @('ci')
        Invoke-Checked 'npm.cmd' @('run', 'build')
    } finally { Pop-Location }

    Push-Location $root
    try { Invoke-Checked 'cargo.exe' @('build', '--release', '--locked', '-p', 'clipper-mcp', '-p', 'clipper-daemon') }
    finally { Pop-Location }
}

$bin = Join-Path $Destination 'bin'
$dist = Join-Path $Destination 'dist'
[void](New-Item -ItemType Directory -Path $bin, $dist -Force)
Get-ChildItem -LiteralPath $bin -Filter '*.old.*' -ErrorAction SilentlyContinue | ForEach-Object {
    Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
}
Stop-Process -Name 'clipper-daemon' -Force -ErrorAction SilentlyContinue
Start-Sleep -Milliseconds 300
foreach ($name in @('clipper-mcp.exe', 'clipper-daemon.exe')) {
    $src = Join-Path $root "target\release\$name"
    if (!(Test-Path -LiteralPath $src -PathType Leaf)) { throw "Missing build artifact: $src" }
    Copy-HotFile -Source $src -Target (Join-Path $bin $name)
}

$staging = Join-Path ([IO.Path]::GetTempPath()) ("llm-clipper-install-" + [Guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $staging)
try {
    $stagedFfmpeg = Join-Path $staging 'ffmpeg.exe'
    Copy-Item -LiteralPath $FfmpegPath -Destination $stagedFfmpeg
    $dpiManifest = Join-Path $PSScriptRoot 'ffmpeg.manifest'
    $manifestTool = Get-Command mt.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1 -ExpandProperty Source
    if (!$manifestTool -and ${env:ProgramFiles(x86)}) {
        $sdkBin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
        $manifestTool = Get-ChildItem -LiteralPath $sdkBin -Directory -ErrorAction SilentlyContinue |
            Sort-Object Name -Descending | ForEach-Object { Join-Path $_.FullName 'x64\mt.exe' } |
            Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
    }
    if ($manifestTool) {
        $existing = Join-Path $staging 'existing.manifest'
        $updated = Join-Path $staging 'updated.manifest'
        & $manifestTool '-nologo' "-inputresource:$stagedFfmpeg;#1" "-out:$existing" *> $null
        if ($LASTEXITCODE -eq 0 -and (Test-Path -LiteralPath $existing)) {
            [xml]$current = Get-Content -LiteralPath $existing -Raw
            [xml]$dpi = Get-Content -LiteralPath $dpiManifest -Raw
            $appNamespace = 'urn:schemas-microsoft-com:asm.v3'
            $application = $current.DocumentElement.SelectSingleNode("*[local-name()='application' and namespace-uri()='$appNamespace']")
            if (!$application) { $application = $current.DocumentElement.AppendChild($current.CreateElement('application', $appNamespace)) }
            $settings = $application.SelectSingleNode("*[local-name()='windowsSettings' and namespace-uri()='$appNamespace']")
            if (!$settings) { $settings = $application.AppendChild($current.CreateElement('windowsSettings', $appNamespace)) }
            foreach ($node in @($settings.SelectNodes("*[local-name()='dpiAware' or local-name()='dpiAwareness']"))) { [void]$settings.RemoveChild($node) }
            foreach ($node in $dpi.SelectNodes("//*[local-name()='dpiAware' or local-name()='dpiAwareness']")) { [void]$settings.AppendChild($current.ImportNode($node, $true)) }
            $current.Save($updated)
        } else {
            Copy-Item -LiteralPath $dpiManifest -Destination $updated
        }
        Invoke-Checked $manifestTool @('-nologo', '-manifest', $updated, "-outputresource:$stagedFfmpeg;#1")
        $verified = Join-Path $staging 'verified.manifest'
        Invoke-Checked $manifestTool @('-nologo', "-inputresource:$stagedFfmpeg;#1", "-out:$verified")
        if ((Get-Content -LiteralPath $verified -Raw) -notmatch 'PerMonitorV2') { throw 'The embedded FFmpeg DPI manifest could not be verified.' }
    }
    Copy-HotFile -Source $stagedFfmpeg -Target (Join-Path $bin 'ffmpeg.exe')
    Copy-Item -LiteralPath $dpiManifest -Destination (Join-Path $bin 'ffmpeg.exe.manifest') -Force
} finally {
    foreach ($file in @('ffmpeg.exe', 'existing.manifest', 'updated.manifest', 'verified.manifest')) {
        $path = Join-Path $staging $file
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path -Force }
    }
    Remove-Item -LiteralPath $staging
}

Copy-Item -LiteralPath (Join-Path $root 'dist\app.html') -Destination $dist -Force
Copy-Item -LiteralPath (Join-Path $root 'plugin.json') -Destination $Destination -Force
Copy-Item -LiteralPath (Join-Path $root 'README.md') -Destination $Destination -Force
Copy-Item -LiteralPath (Join-Path $root 'LICENSE') -Destination $Destination -Force
$destScripts = Join-Path $Destination 'scripts'
[void](New-Item -ItemType Directory -Path $destScripts -Force)
$oldLauncher = Join-Path $destScripts 'mcp-launcher.ps1'
if (Test-Path -LiteralPath $oldLauncher -PathType Leaf) { Remove-Item -LiteralPath $oldLauncher -Force }
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'mcp-launcher.mjs') -Destination (Join-Path $destScripts 'mcp-launcher.mjs') -Force
foreach ($directory in @('assets', 'skills', 'rules')) {
    $srcDir = Join-Path $root $directory
    $targetDir = Join-Path $Destination $directory
    if ($directory -eq 'skills' -and (Test-Path -LiteralPath $targetDir)) {
        Remove-Item -LiteralPath $targetDir -Recurse -Force
    }
    [void](New-Item -ItemType Directory -Path $targetDir -Force)
    Get-ChildItem -LiteralPath $srcDir -File -Recurse | ForEach-Object {
        $relative = $_.FullName.Substring($srcDir.Length).TrimStart('\', '/')
        $destFile = Join-Path $targetDir $relative
        $destParent = Split-Path -Parent $destFile
        if ($destParent) { [void](New-Item -ItemType Directory -Path $destParent -Force) }
        Copy-Item -LiteralPath $_.FullName -Destination $destFile -Force
    }
}
$config = Get-Content -LiteralPath (Join-Path $root 'mcp_config.json') -Raw | ConvertFrom-Json
$config.mcpServers.cue.command = ((Join-Path $bin 'clipper-mcp.exe') -replace '\\', '/')
$config.mcpServers.cue.args = @()
if (!(Test-Path -LiteralPath (Join-Path $bin 'clipper-mcp.exe') -PathType Leaf)) { throw 'Missing Windows MCP executable.' }
$json = $config | ConvertTo-Json -Depth 8
[IO.File]::WriteAllText((Join-Path $Destination 'mcp_config.json'), $json, [Text.UTF8Encoding]::new($false))
Write-Host "Installed Cue to $Destination. Refresh cue_cue in Antigravity."
