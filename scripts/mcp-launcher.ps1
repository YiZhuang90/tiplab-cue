$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$repo = 'YiZhuang90/visual-cue'
$zipName = 'visual-cue-windows-x64.zip'
$pluginRoot = Split-Path -Parent $PSScriptRoot

function Log-Stderr {
    param([string]$Message)
    [Console]::Error.WriteLine("[visual-cue-launcher] $Message")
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

$version = '0.2.0'
$manifestPath = Join-Path $pluginRoot 'plugin.json'
if (Test-Path -LiteralPath $manifestPath -PathType Leaf) {
    try {
        $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
        if ($manifest.version) { $version = ([string]$manifest.version).Trim() }
    } catch {
        Log-Stderr "Warning: failed to read plugin.json version, falling back to $version"
    }
}

$localBin = Join-Path $pluginRoot 'bin\clipper-mcp.exe'
$cacheRoot = if ($env:PLUGIN_DATA) { $env:PLUGIN_DATA } else { Join-Path $env:LOCALAPPDATA 'llm-clipper' }
$cachedDir = Join-Path $cacheRoot "bin\v$version"
$cachedBin = Join-Path $cachedDir 'clipper-mcp.exe'

$mcpExe = $null
if (Test-Path -LiteralPath $localBin -PathType Leaf) {
    $mcpExe = $localBin
} elseif (Test-Path -LiteralPath $cachedBin -PathType Leaf) {
    $mcpExe = $cachedBin
} else {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    $tagBase = "https://github.com/$repo/releases/download/v$version"
    $latestBase = "https://github.com/$repo/releases/latest/download"
    $staging = Join-Path ([IO.Path]::GetTempPath()) ("visual-cue-bin-" + [Guid]::NewGuid().ToString('N'))
    [void](New-Item -ItemType Directory -Path $staging -Force)
    try {
        $zipPath = Join-Path $staging $zipName
        $sumsPath = Join-Path $staging 'SHA256SUMS.txt'
        $downloaded = $false
        foreach ($base in @($tagBase, $latestBase)) {
            try {
                Log-Stderr "Downloading prebuilt Visual Cue binaries from $base/$zipName ..."
                Invoke-WebRequest -Uri "$base/SHA256SUMS.txt" -OutFile $sumsPath -UseBasicParsing
                Invoke-WebRequest -Uri "$base/$zipName" -OutFile $zipPath -UseBasicParsing
                $downloaded = $true
                break
            } catch {
                Log-Stderr "Download from $base failed: $($_.Exception.Message)"
            }
        }
        if (!$downloaded) {
            throw "Unable to download $zipName from GitHub Releases ($repo)."
        }
        $sumsText = Get-Content -LiteralPath $sumsPath -Raw
        $expected = Get-ExpectedHash -SumsText $sumsText -FileName $zipName
        if (!$expected) {
            throw "SHA256SUMS.txt does not contain an entry for $zipName."
        }
        $actual = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actual -ne $expected) {
            throw "Checksum mismatch for ${zipName}: expected $expected, got $actual."
        }
        $extractDir = Join-Path $staging 'extracted'
        [void](New-Item -ItemType Directory -Path $extractDir -Force)
        Expand-Archive -LiteralPath $zipPath -DestinationPath $extractDir -Force
        if (!(Test-Path -LiteralPath (Join-Path $extractDir 'clipper-mcp.exe') -PathType Leaf)) {
            throw "Archive $zipName did not contain clipper-mcp.exe."
        }
        $parentBin = Split-Path -Parent $cachedDir
        [void](New-Item -ItemType Directory -Path $parentBin -Force)
        $tempTarget = "$cachedDir.tmp.$([Guid]::NewGuid().ToString('N'))"
        [void](New-Item -ItemType Directory -Path $tempTarget -Force)
        Copy-Item -Path (Join-Path $extractDir '*') -Destination $tempTarget -Recurse -Force
        if (Test-Path -LiteralPath $cachedDir) {
            Remove-Item -LiteralPath $cachedDir -Recurse -Force -ErrorAction SilentlyContinue
        }
        Move-Item -LiteralPath $tempTarget -Destination $cachedDir -Force
        $mcpExe = $cachedBin
        Log-Stderr "Installed prebuilt binaries to $cachedDir"
    } finally {
        if (Test-Path -LiteralPath $staging) {
            Remove-Item -LiteralPath $staging -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

$psi = [System.Diagnostics.ProcessStartInfo]::new($mcpExe)
$psi.UseShellExecute = $false
$psi.RedirectStandardInput = $false
$psi.RedirectStandardOutput = $false
$psi.RedirectStandardError = $false
$proc = [System.Diagnostics.Process]::Start($psi)
$proc.WaitForExit()
exit $proc.ExitCode
