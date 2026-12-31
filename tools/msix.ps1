#Requires -Version 7.4
using namespace System.IO
using namespace System.IO.Compression
using namespace System.Security.Cryptography
using namespace System.Security.Cryptography.X509Certificates

[CmdletBinding()]
param(
    [switch]$TestBuild,
    [switch]$VerifyOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'La construction MSIX nécessite Windows.' }

$root = Split-Path -Parent $PSScriptRoot
$dist = Join-Path $root 'dist'
$manifest = Join-Path $root 'packaging\AppxManifest.xml'
[xml]$xml = Get-Content -LiteralPath $manifest -Encoding utf8 -Raw
$identity = $xml.Package.Identity
$stem = "Fluent-Music-$($identity.Version)-Windows-ARM64"
$work = Join-Path $root $(if ($TestBuild) { 'target\msix\test' } else { 'target\msix\release' })
$output = if ($TestBuild) { $work } else { $dist }

# Une liste explicite exclut les autres fichiers de dist, les clés et les sources locales.
$files = [ordered]@{
    'AppxManifest.xml' = $manifest
    'Fluent-Music.exe' = Join-Path $dist 'Fluent-Music.exe'
    'fluent-bridge.exe' = Join-Path $dist 'fluent-bridge.exe'
    'sndfile.dll' = Join-Path $dist 'sndfile.dll'
    'CODECS.txt' = Join-Path $dist 'CODECS.txt'
    'Assets\StoreLogo.png' = Join-Path $root 'packaging\Assets\StoreLogo.png'
    'Assets\Square44x44Logo.png' = Join-Path $root 'packaging\Assets\Square44x44Logo.png'
    'Assets\Square150x150Logo.png' = Join-Path $root 'packaging\Assets\Square150x150Logo.png'
    'VST3\Fluent Demo.vst3' = Join-Path $dist 'VST3\Fluent Demo.vst3'
    'CLAP\Fluent Demo.clap' = Join-Path $dist 'CLAP\Fluent Demo.clap'
    'LICENSE' = Join-Path $root 'LICENSE'
    'THIRD_PARTY_NOTICES.md' = Join-Path $root 'THIRD_PARTY_NOTICES.md'
}

function Assert-FluentMachine([string]$Path, [int]$Machine) {
    $reader = [BinaryReader]::new([File]::OpenRead($Path))
    try {
        if ($reader.ReadUInt16() -ne 0x5a4d) { throw "En-tête DOS absent dans $Path" }
        $reader.BaseStream.Position = 0x3c
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne $Machine) {
            throw "Architecture PE incorrecte dans $Path"
        }
    } finally { $reader.Dispose() }
}

function Find-FluentSdk {
    $bin = Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'
    $versions = Get-ChildItem -LiteralPath $bin -Directory |
        Where-Object { $_.Name -match '^10\.0\.\d+\.\d+$' } |
        Sort-Object { [version]$_.Name } -Descending
    $hostArch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString().ToLowerInvariant()
    foreach ($arch in @($hostArch, 'x64', 'x86')) {
        foreach ($version in $versions) {
            $dir = Join-Path $version.FullName $arch
            if ([File]::Exists("$dir\makeappx.exe") -and [File]::Exists("$dir\signtool.exe")) {
                return $dir
            }
        }
    }
    throw 'Installer les outils MakeAppx et SignTool du SDK Windows 11.'
}

function Set-FluentTestSignature([string]$Path, [string]$Cer, [string]$Sdk) {
    # La clé RSA n'est jamais ajoutée aux magasins de certificats. Seul SignTool
    # reçoit un PFX temporaire chiffré, dans le répertoire temporaire de Windows.
    $temp = [Path]::GetFullPath([Path]::GetTempPath())
    foreach ($excluded in @($root, $env:OneDrive, $env:OneDriveConsumer, $env:OneDriveCommercial)) {
        if ($excluded -and $temp.StartsWith(([Path]::GetFullPath($excluded).TrimEnd('\') + '\'), [StringComparison]::OrdinalIgnoreCase)) {
            throw 'Choisir un dossier TEMP local hors du projet et de OneDrive.'
        }
    }
    $pfx = Join-Path $temp ("fluent-" + [guid]::NewGuid().ToString('N') + '.pfx')
    $password = [Convert]::ToHexString([RandomNumberGenerator]::GetBytes(32))
    $rsa = [RSA]::Create(3072)
    $certificate = $null
    $created = $false
    try {
        $request = [CertificateRequest]::new([string]$identity.Publisher, $rsa,
            [HashAlgorithmName]::SHA256, [RSASignaturePadding]::Pkcs1)
        $usage = [OidCollection]::new()
        [void]$usage.Add([Oid]::new('1.3.6.1.5.5.7.3.3'))
        $request.CertificateExtensions.Add([X509EnhancedKeyUsageExtension]::new($usage, $true))
        $request.CertificateExtensions.Add([X509KeyUsageExtension]::new([X509KeyUsageFlags]::DigitalSignature, $true))
        $request.CertificateExtensions.Add([X509BasicConstraintsExtension]::new($false, $false, 0, $true))
        $now = [DateTimeOffset]::UtcNow
        $certificate = $request.CreateSelfSigned($now.AddMinutes(-5), $now.AddMonths(6))
        [File]::WriteAllBytes($Cer, $certificate.Export([X509ContentType]::Cert))
        $stream = [File]::Open($pfx, [FileMode]::CreateNew, [FileAccess]::Write, [FileShare]::None)
        $created = $true
        try {
            $bytes = $certificate.Export([X509ContentType]::Pfx, $password)
            $stream.Write($bytes, 0, $bytes.Length)
        } finally { $stream.Dispose() }
        & "$Sdk\signtool.exe" sign /fd SHA256 /f $pfx /p $password $Path
        if ($LASTEXITCODE -ne 0) { throw "Échec de SignTool (code $LASTEXITCODE)." }
    } finally {
        if ($certificate) { $certificate.Dispose() }
        $rsa.Dispose()
        if ($created) { [File]::Delete($pfx) }
    }
}

function Read-FluentEntry([ZipArchive]$Archive, [string]$Name) {
    # MakeAppx escapes spaces in ZIP entry names but not in the signed block map.
    $entry = $Archive.GetEntry($Name.Replace('\', '/').Replace(' ', '%20'))
    if (-not $entry -or $entry.Length -gt 64MB) { throw "Entrée MSIX absente ou trop volumineuse : $Name" }
    $inputStream = $entry.Open()
    try {
        $buffer = [byte[]]::new($entry.Length)
        $inputStream.ReadExactly($buffer, 0, $buffer.Length)
        return ,$buffer
    } finally { $inputStream.Dispose() }
}

function Test-FluentPackage([string]$Path, [string]$Cer) {
    $archive = [ZipFile]::OpenRead($Path)
    try {
        # Vérifier la signature CMS et le certificat fourni sans approuver le signataire.
        $p7 = Read-FluentEntry $archive 'AppxSignature.p7x'
        if ([Text.Encoding]::ASCII.GetString($p7, 0, 4) -ne 'PKCX') { throw 'Signature MSIX absente.' }
        $cms = [System.Security.Cryptography.Pkcs.SignedCms]::new()
        $cms.Decode([byte[]]$p7[4..($p7.Length-1)])
        $cms.CheckSignature($true)
        $signer = $cms.SignerInfos[0].Certificate
        if ($cms.SignerInfos.Count -ne 1 -or $signer.Subject -ne $identity.Publisher -or
            [Convert]::ToHexString($signer.RawData) -ne [Convert]::ToHexString([File]::ReadAllBytes($Cer))) {
            throw 'Le signataire du MSIX ne correspond pas au manifeste et au certificat public.'
        }
        if ($signer.NotAfter -lt [DateTime]::Now -or $signer.NotBefore -gt [DateTime]::Now) {
            throw 'La date du certificat de développement est invalide.'
        }
        $blockMap = Read-FluentEntry $archive 'AppxBlockMap.xml'
        $signed = [Convert]::ToHexString($cms.ContentInfo.Content)
        $metadata = @{
            'AXBM' = $blockMap
            'AXCT' = Read-FluentEntry $archive '[Content_Types].xml'
            'AXCI' = Read-FluentEntry $archive 'AppxMetadata/CodeIntegrity.cat'
        }
        foreach ($tag in $metadata.Keys) {
            $marker = [Convert]::ToHexString([Text.Encoding]::ASCII.GetBytes($tag))
            $digest = [Convert]::ToHexString([SHA256]::HashData($metadata[$tag]))
            if (-not $signed.Contains($marker + $digest)) {
                throw "Les métadonnées MSIX $tag ne correspondent pas à la signature."
            }
        }
        [xml]$map = [Text.Encoding]::UTF8.GetString($blockMap).TrimStart([char]0xfeff)
        if ($map.BlockMap.File.Count -ne $files.Count -or $archive.Entries.Count -ne ($files.Count + 4)) {
            throw 'Nombre de fichiers MSIX inattendu.'
        }
        foreach ($name in $files.Keys) {
            $record = @($map.BlockMap.File | Where-Object { $_.Name -ceq $name })
            $data = Read-FluentEntry $archive $name
            if ($record.Count -ne 1 -or $record[0].Size -ne $data.Length -or
                [Convert]::ToHexString([SHA256]::HashData($data)) -ne (Get-FileHash -LiteralPath $files[$name]).Hash) {
                throw "Le contenu diffère du fichier attendu : $name"
            }
            $offset = 0
            foreach ($block in $record[0].Block) {
                $length = [Math]::Min(65536, $data.Length - $offset)
                $hash = [SHA256]::Create()
                try { $actual = [Convert]::ToBase64String($hash.ComputeHash($data, $offset, $length)) }
                finally { $hash.Dispose() }
                if ($length -le 0 -or $block.Hash -cne $actual) { throw "Bloc incorrect : $name" }
                $offset += $length
            }
            if ($offset -ne $data.Length) { throw "Liste de blocs incomplète : $name" }
        }
        Write-Output "Signature, certificat et $($files.Count) fichiers vérifiés. Confiance système inchangée."
    } finally { $archive.Dispose() }
}

Assert-FluentMachine $files['Fluent-Music.exe'] 0xaa64
Assert-FluentMachine $files['fluent-bridge.exe'] 0x8664
Assert-FluentMachine $files['sndfile.dll'] 0x8664
if ((Get-FileHash -LiteralPath $files['CODECS.txt']).Hash -ne (Get-FileHash -LiteralPath (Join-Path $root 'CODECS.txt')).Hash) {
    throw 'La notice des codecs dans dist est obsolète. Relancer tools\codecs.ps1.'
}
Assert-FluentMachine $files['VST3\Fluent Demo.vst3'] 0x8664
Assert-FluentMachine $files['CLAP\Fluent Demo.clap'] 0x8664
$package = Join-Path $output "$stem.msix"
$public = Join-Path $output "$stem.cer"
if ($VerifyOnly) {
    Test-FluentPackage $package $public
} else {
    $sdk = Find-FluentSdk
    New-Item -ItemType Directory -Force -Path $work | Out-Null
    $mapping = Join-Path $work 'files.txt'
    $rows = foreach ($name in $files.Keys) { '"{0}" "{1}"' -f $files[$name], $name }
    Set-Content -LiteralPath $mapping -Encoding utf8BOM -Value (@('[Files]') + $rows)
    $built = Join-Path $work "$stem.msix"
    $cer = Join-Path $work "$stem.cer"
    & "$sdk\makeappx.exe" pack /o /h SHA256 /f $mapping /p $built
    if ($LASTEXITCODE -ne 0) { throw "Échec de MakeAppx (code $LASTEXITCODE)." }
    Set-FluentTestSignature $built $cer $sdk
    Test-FluentPackage $built $cer
    if (-not $TestBuild) {
        Copy-Item -LiteralPath $built -Destination $package -Force
        Copy-Item -LiteralPath $cer -Destination $public -Force
    }
}
Get-FileHash -LiteralPath $package, $public -Algorithm SHA256 |
    ForEach-Object { Write-Output "$($_.Hash)  $($_.Path)" }
