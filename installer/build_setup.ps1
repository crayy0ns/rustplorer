<#
.SYNOPSIS
    Builds the Rustplorer Windows x64 Setup installer and generates SHA256SUMS.txt.

.DESCRIPTION
    Reproducible Windows PowerShell 5.1 script that:
      1. Verifies dist\Rustplorer-Windows-x64\Rustplorer.exe and WebView2Loader.dll exist.
      2. Locates ISCC.exe (Inno Setup 6), installing via winget if not present.
      3. Compiles installer\rustplorer.iss into dist\Rustplorer-Setup-x64.exe.
      4. Copies dist\Rustplorer-Setup-x64.exe to Rustplorer-Setup-x64.exe at the repository root.
      5. Generates dist\SHA256SUMS.txt for Rustplorer-Setup-x64.exe, Rustplorer-Windows-x64.zip, and Rustplorer.exe.
#>

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

function Find-IsccExecutable {
    $cmd = Get-Command 'iscc' -ErrorAction SilentlyContinue
    if ($null -ne $cmd -and (Test-Path $cmd.Source)) {
        return $cmd.Source
    }

    $candidates = @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:LocalAppData\Programs\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    )
    foreach ($candidate in $candidates) {
        if (-not [string]::IsNullOrWhiteSpace($candidate) -and (Test-Path $candidate)) {
            return $candidate
        }
    }
    return $null
}

$repoRoot = Split-Path -Parent $PSScriptRoot
$distDir = Join-Path $repoRoot 'dist'
$stageDir = Join-Path $distDir 'Rustplorer-Windows-x64'
$exePath = Join-Path $stageDir 'Rustplorer.exe'
$wv2Path = Join-Path $stageDir 'WebView2Loader.dll'
$stageReadmePath = Join-Path $stageDir 'README.md'
$rootReadmePath = Join-Path $repoRoot 'README.md'
$zipPath = Join-Path $distDir 'Rustplorer-Windows-x64.zip'
$issPath = Join-Path $PSScriptRoot 'rustplorer.iss'
$setupDistPath = Join-Path $distDir 'Rustplorer-Setup-x64.exe'
$setupRootPath = Join-Path $repoRoot 'Rustplorer-Setup-x64.exe'
$shaSumsPath = Join-Path $distDir 'SHA256SUMS.txt'

if (-not (Test-Path $exePath)) {
    throw "Missing required binary: $exePath"
}
if (-not (Test-Path $wv2Path)) {
    throw "Missing required WebView2 loader DLL: $wv2Path"
}
if (-not (Test-Path $stageReadmePath)) {
    if (Test-Path $rootReadmePath) {
        Copy-Item -Path $rootReadmePath -Destination $stageReadmePath -Force
    } else {
        throw "Missing required README.md in $stageDir and $repoRoot"
    }
}
if (-not (Test-Path $issPath)) {
    throw "Missing Inno Setup script: $issPath"
}

$isccPath = Find-IsccExecutable
if ($null -eq $isccPath) {
    $wingetCmd = Get-Command 'winget' -ErrorAction SilentlyContinue
    if ($null -eq $wingetCmd) {
        throw 'ISCC.exe (Inno Setup 6) not found and winget is unavailable.'
    }
    Write-Host 'ISCC.exe not found; installing Inno Setup 6 via winget...'
    & winget install --id JRSoftware.InnoSetup --accept-package-agreements --accept-source-agreements --silent
    if ($LASTEXITCODE -ne 0) {
        throw "winget install JRSoftware.InnoSetup failed with exit code $LASTEXITCODE"
    }
    $isccPath = Find-IsccExecutable
    if ($null -eq $isccPath) {
        throw 'Inno Setup 6 installation completed, but ISCC.exe was still not found.'
    }
}

Write-Host "Using ISCC: $isccPath"
& $isccPath $issPath
if ($LASTEXITCODE -ne 0) {
    throw "ISCC.exe failed with exit code $LASTEXITCODE"
}

if (-not (Test-Path $setupDistPath)) {
    throw "Expected installer was not produced: $setupDistPath"
}

Copy-Item -Path $setupDistPath -Destination $setupRootPath -Force

if (-not (Test-Path $zipPath)) {
    Write-Host "Creating missing portable archive: $zipPath"
    Compress-Archive -Path (Join-Path $stageDir '*') -DestinationPath $zipPath -Force
}

$hashTargets = @(
    @{ Path = $setupDistPath; Label = 'Rustplorer-Setup-x64.exe' },
    @{ Path = $zipPath;       Label = 'Rustplorer-Windows-x64.zip' },
    @{ Path = $exePath;       Label = 'Rustplorer-Windows-x64/Rustplorer.exe' }
)

$lines = New-Object System.Collections.Generic.List[string]
foreach ($target in $hashTargets) {
    $hash = (Get-FileHash -Path $target.Path -Algorithm SHA256).Hash.ToLowerInvariant()
    $lines.Add("$hash  $($target.Label)")
}

$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($shaSumsPath, (($lines -join "`n") + "`n"), $utf8NoBom)

Write-Host "Built installer: $setupDistPath ($((Get-Item $setupDistPath).Length) bytes)"
Write-Host "Copied to root:  $setupRootPath"
Write-Host "Generated sums:  $shaSumsPath"
Get-Content $shaSumsPath
