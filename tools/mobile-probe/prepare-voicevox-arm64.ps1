# Prepare an opt-in ARM64 SDK outside the source tree. No voice data is fetched.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $Destination,
    [string] $ArchiveDirectory
)

$ErrorActionPreference = 'Stop'
if (Test-Path -LiteralPath $Destination) { throw "Choose an unused SDK destination: $Destination" }
$work = Join-Path ([IO.Path]::GetTempPath()) ("auris-core-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $work | Out-Null
function Get-VerifiedVoicevoxArchive([string] $Release, [string] $Name, [string] $Digest) {
    $path = Join-Path $work $Name
    if ($ArchiveDirectory) {
        Copy-Item -LiteralPath (Join-Path $ArchiveDirectory $Name) -Destination $path
    } else {
        Invoke-WebRequest -Uri "https://github.com/VOICEVOX/$Release/$Name" -OutFile $path
    }
    if ((Get-FileHash -LiteralPath $path -Algorithm SHA256).Hash -ne $Digest) {
        throw "VOICEVOX checksum mismatch for $Name"
    }
    $path
}
$core = 'voicevox_core-android-arm64-0.16.4'
$runtime = 'voicevox_onnxruntime-android-arm64-1.23.2'
$zip = Get-VerifiedVoicevoxArchive 'voicevox_core/releases/download/0.16.4' "$core.zip" '51357e6804901129e8684f404f00e107b024739cdd7619b367906f9f6f282271'
$tgz = Get-VerifiedVoicevoxArchive 'onnxruntime-builder/releases/download/voicevox_onnxruntime-1.23.2' "$runtime.tgz" '43e6fc2a89ea6412d4cc20215042a3b34da22fdf05c1bb76256a686f82378d46'
Expand-Archive -LiteralPath $zip -DestinationPath $work
& "$env:windir/System32/tar.exe" -xf $tgz -C $work
if ($LASTEXITCODE) { throw 'Could not extract the VOICEVOX runtime.' }

$notices = @(
    'VOICEVOX CORE 0.16.4'
    (Get-Content -LiteralPath "$work/$core/LICENSE" -Raw -Encoding utf8)
    'VOICEVOX ONNX Runtime 1.23.2'
    (Get-Content -LiteralPath "$work/$runtime/TERMS.txt" -Raw -Encoding utf8)
    (Get-Content -LiteralPath "$work/$runtime/third-party-notices.html" -Raw -Encoding utf8)
)
$abi = Join-Path $Destination 'arm64-v8a'
New-Item -ItemType Directory -Path $abi | Out-Null
Copy-Item -LiteralPath "$work/$core/lib/libvoicevox_core.so","$work/$runtime/lib/libvoicevox_onnxruntime.so" -Destination $abi
$notices | Set-Content -LiteralPath "$Destination/VOICEVOX-NOTICES.txt" -Encoding utf8
(Resolve-Path -LiteralPath $Destination).Path
