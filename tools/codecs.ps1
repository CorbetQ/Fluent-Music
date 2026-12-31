#Requires -Version 5.1
[CmdletBinding()]
param([switch]$StageOnly)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$target = Join-Path $root 'target'
$bridge = Join-Path $target 'bridge-x64'
$dist = Join-Path $root 'dist'
$notice = Join-Path $root 'CODECS.txt'
$name = 'libsndfile-1.2.2-win64.zip'
$uri = "https://github.com/libsndfile/libsndfile/releases/download/1.2.2/$name"
$archive = Join-Path $target $name
$archiveHash = '2173935c0c1ed13cf627951d34483f9d405ead2eb473190461c42ba220643a3f'
$dllHash = '4e3bd2de8e1485110eaebef8e1239471f73d608773831c323bf528e05645655e'
$dll = Join-Path $target 'sndfile.dll'

function Assert-FluentCodecHash([string]$Path, [string]$Expected) {
    if ((Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Expected) {
        throw "SHA-256 incorrect pour $Path. Verifier le fichier officiel sur $uri."
    }
}

function Assert-FluentCodecDll([string]$Path) {
    Assert-FluentCodecHash $Path $dllHash
    $reader = [System.IO.BinaryReader]::new([System.IO.File]::OpenRead($Path))
    try {
        if ($reader.ReadUInt16() -ne 0x5a4d) { throw "En-tete DOS absent dans $Path" }
        $reader.BaseStream.Position = 0x3c
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne 0x8664) {
            throw "Une DLL Windows x64 est requise dans $Path."
        }
    } finally { $reader.Dispose() }
}

if (-not [System.IO.File]::Exists($notice)) { throw "Notice absente : $notice" }
New-Item -ItemType Directory -Force -Path $target, $bridge | Out-Null
if (-not [System.IO.File]::Exists($archive)) {
    $download = Join-Path $target ('.libsndfile-' + [guid]::NewGuid().ToString('N') + '.part')
    try {
        Invoke-WebRequest -UseBasicParsing -Uri $uri -OutFile $download -TimeoutSec 120
        Assert-FluentCodecHash $download $archiveHash
        Move-Item -LiteralPath $download -Destination $archive
    } finally {
        if ([System.IO.File]::Exists($download)) { Remove-Item -LiteralPath $download -Force }
    }
}

# Read only the pinned DLL entry. Never unpack tools, headers or relative paths.
Assert-FluentCodecHash $archive $archiveHash
Add-Type -AssemblyName System.IO.Compression.FileSystem
$candidate = Join-Path $target ('.sndfile-' + [guid]::NewGuid().ToString('N') + '.tmp')
try {
    $zip = [System.IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $entry = $zip.GetEntry('libsndfile-1.2.2-win64/bin/sndfile.dll')
        if (-not $entry -or $entry.Length -ne 2603520) {
            throw "sndfile.dll absente ou taille inattendue dans $archive."
        }
        [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $candidate, $false)
    } finally { $zip.Dispose() }
    Assert-FluentCodecDll $candidate
    Copy-Item -LiteralPath $candidate -Destination $dll -Force
} finally {
    if ([System.IO.File]::Exists($candidate)) { Remove-Item -LiteralPath $candidate -Force }
}

# Keep test builds self-contained and leave the previous distribution alone
# until the build script has run its optional tests.
$destinations = @($bridge)
if (-not $StageOnly) {
    New-Item -ItemType Directory -Force -Path $dist | Out-Null
    $destinations += $dist
}
foreach ($directory in $destinations) {
    $installed = Join-Path $directory 'sndfile.dll'
    Copy-Item -LiteralPath $dll -Destination $installed -Force
    Assert-FluentCodecDll $installed
    Copy-Item -LiteralPath $notice -Destination (Join-Path $directory 'CODECS.txt') -Force
}
Write-Output "libsndfile 1.2.2 x64 et notices disponibles dans $($destinations -join ', ')."
