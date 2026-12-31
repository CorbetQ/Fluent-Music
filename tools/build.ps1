#Requires -Version 5.1
[CmdletBinding()]
param([switch]$Test)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$studioTarget = 'aarch64-pc-windows-msvc'
$bridgeTarget = 'x86_64-pc-windows-msvc'

Push-Location -LiteralPath $root
try {
    foreach ($tool in 'rustup.exe', 'cargo.exe', 'rustc.exe') {
        if (-not (Get-Command -Name $tool -CommandType Application -ErrorAction SilentlyContinue)) {
            throw "$tool introuvable. Installer Rust avec rustup puis rouvrir PowerShell. Voir BUILD.md."
        }
    }

    $installed = @(rustup.exe target list --installed)
    if ($LASTEXITCODE -ne 0) { throw 'Impossible de lire les cibles de la version active de Rust.' }
    foreach ($triple in $studioTarget, $bridgeTarget) {
        if ($installed -notcontains $triple) {
            throw "Cible Rust manquante. Lancer rustup target add $triple"
        }
    }

    Write-Output 'Compilation du studio ARM64...'
    cargo.exe build --release --locked --target $studioTarget --bin fluent-music --target-dir target
    if ($LASTEXITCODE -ne 0) { throw "Compilation ARM64 impossible (code $LASTEXITCODE)." }
    $studio = Join-Path $root "target\$studioTarget\release\fluent-music.exe"

    Write-Output 'Compilation de la passerelle x64...'
    $bridgeDir = Join-Path $root 'target\bridge-x64'
    New-Item -ItemType Directory -Path $bridgeDir -Force | Out-Null
    $bridge = Join-Path $bridgeDir 'fluent-bridge.exe'
    rustc.exe --edition 2021 -O --target $bridgeTarget src/bin/fluent-bridge.rs -o $bridge
    if ($LASTEXITCODE -ne 0) { throw "Compilation x64 impossible (code $LASTEXITCODE)." }
    & (Join-Path $PSScriptRoot 'codecs.ps1') -StageOnly

    foreach ($format in 'clap', 'vst3') {
        rustc.exe --edition 2021 -O --target $bridgeTarget --crate-type cdylib "tools/fixtures/$format.rs" -o "target/test.$format"
        if ($LASTEXITCODE -ne 0) { throw "Compilation du module $format impossible." }
    }
    if ($Test) {
        cargo.exe test --release --locked
        if ($LASTEXITCODE -ne 0) { throw "Tests Rust en erreur (code $LASTEXITCODE)." }
        $previous = $env:FLUENT_TEST_BRIDGE
        try {
            $env:FLUENT_TEST_BRIDGE = $bridge
            cargo.exe test --release --locked --bin fluent-music x64_fixtures -- --ignored
            if ($LASTEXITCODE -ne 0) { throw "Tests des effets x64 en erreur." }
            cargo.exe test --release --locked --bin fluent-music media::tests -- --ignored
            if ($LASTEXITCODE -ne 0) { throw "Échec des essais des formats audio et des pistes séparées." }
        } finally {
            $env:FLUENT_TEST_BRIDGE = $previous
        }
        & $bridge --self-test
        if ($LASTEXITCODE -ne 0) { throw "Autotest x64 en erreur (code $LASTEXITCODE)." }
    }

    $dist = Join-Path $root 'dist'
    New-Item -ItemType Directory -Path $dist -Force | Out-Null
    Copy-Item -LiteralPath $studio -Destination (Join-Path $dist 'Fluent-Music.exe') -Force
    Copy-Item -LiteralPath $bridge -Destination (Join-Path $dist 'fluent-bridge.exe') -Force
    foreach ($name in 'sndfile.dll', 'CODECS.txt') {
        Copy-Item -LiteralPath (Join-Path $bridgeDir $name) -Destination (Join-Path $dist $name) -Force
    }
    foreach ($format in 'CLAP','VST3') {
        $folder = Join-Path $dist $format
        New-Item -ItemType Directory -Force -Path $folder | Out-Null
        $ext = $format.ToLowerInvariant()
        Copy-Item -LiteralPath "target\test.$ext" -Destination (Join-Path $folder "Fluent Demo.$ext") -Force
    }
    Write-Output "Studio et passerelle disponibles dans $dist"
}
finally {
    Pop-Location
}
