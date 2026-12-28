param(
    [Parameter(Mandatory)][ValidateSet('arm64-v8a', 'x86_64')][string] $Abi,
    [switch] $Release,
    [string] $BundletoolJar,
    [string] $VoicevoxCoreRoot = $env:AURIS_VOICEVOX_CORE_ROOT,
    [string] $DictionaryRoot,
    [string] $DebugKeystore
)

$ErrorActionPreference = 'Stop'
if ($PSBoundParameters.ContainsKey('DebugKeystore')) {
    if ($Release) { throw 'A release build must stay unsigned. Omit -DebugKeystore.' }
    if (!$DebugKeystore -or !(Test-Path -LiteralPath $DebugKeystore -PathType Leaf)) {
        throw 'Specify an existing Auris debug.jks file with -DebugKeystore.'
    }
    $DebugKeystore = (Resolve-Path -LiteralPath $DebugKeystore).Path
}
if (!$env:ANDROID_NDK_HOME) { throw 'Set ANDROID_NDK_HOME to the Android NDK directory.' }
if ($BundletoolJar) {
    if (!$Release) { throw 'Bundle generation requires -Release.' }
    $BundletoolJar = (Resolve-Path -LiteralPath $BundletoolJar).Path
}
$target = if ($Abi -eq 'arm64-v8a') { 'aarch64-linux-android' } else { 'x86_64-linux-android' }
$bin = Join-Path $env:ANDROID_NDK_HOME 'toolchains/llvm/prebuilt/windows-x86_64/bin'
$key = $target.Replace('-', '_')
$cargo = $key.ToUpperInvariant()
# CI runs the script in a separate PowerShell process. Restore the caller's flags locally too.
$flags = @{
    "CC_$key" = Join-Path $bin 'clang.exe'
    "CXX_$key" = Join-Path $bin 'clang++.exe'
    "CFLAGS_$key" = "--target=${target}29"
    "CXXFLAGS_$key" = "--target=${target}29"
    "AR_$key" = Join-Path $bin 'llvm-ar.exe'
    "CARGO_TARGET_${cargo}_LINKER" = Join-Path $bin 'clang.exe'
    "CARGO_TARGET_${cargo}_RUSTFLAGS" = "-C link-arg=--target=${target}29"
}
if ($env:RUSTFLAGS -or $env:CARGO_ENCODED_RUSTFLAGS) {
    throw 'Unset RUSTFLAGS and CARGO_ENCODED_RUSTFLAGS so Cargo uses the Android target linker flags.'
}
$previous = @{}
Push-Location "$PSScriptRoot/../.."
try {
    foreach ($name in $flags.Keys) {
        $previous[$name] = [Environment]::GetEnvironmentVariable($name)
        [Environment]::SetEnvironmentVariable($name, $flags[$name])
    }
    if (!$DictionaryRoot -and (Test-Path -LiteralPath 'Dictionary/naist-jdic')) {
        $DictionaryRoot = (Resolve-Path -LiteralPath 'Dictionary').Path
    }
    if (!$DictionaryRoot) {
        Write-Warning 'No NAIST dictionary. Kanji reading and Japanese accent analysis are unavailable. Run tools/fetch-dictionary.ps1 to include it.'
    }
    $profile = if ($Release) { 'release' } else { 'dev' }
    $folder = if ($Release) { 'release' } else { 'debug' }
    $suffix = if ($Release) { '-release-unsigned' } else { '' }
    cargo build --locked -p auris-mobile --features gpui-experiment --target $target --profile $profile
    if ($LASTEXITCODE) { throw "Cargo failed for $target." }
    $base = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
    $library = Join-Path $base "$target/$folder/libauris_mobile.so"
    $signing = @{}
    if ($DebugKeystore) { $signing.DebugKeystore = $DebugKeystore }
    & "$PSScriptRoot/package-android.ps1" @signing -Gpui -Release:$Release -Abi $Abi -NativeLibrary $library -DictionaryRoot $DictionaryRoot -VoicevoxCoreRoot $VoicevoxCoreRoot
    # Building the native library alone does not prove that the app can load its worker or notices.
    $apk = [IO.Compression.ZipFile]::OpenRead((Resolve-Path "target/mobile-probe/apk/AurisGpui-$Abi$suffix.apk").Path)
    try {
        $expected = @('classes.dex', "lib/$Abi/libauris_mobile.so", "lib/$Abi/libauris_drum_probe.so",
            'resources.arsc', 'assets/auris-notices.json', 'assets/ogg-vorbis.txt')
        if ($Abi -eq 'arm64-v8a' -or $VoicevoxCoreRoot) { $expected += "lib/$Abi/libc++_shared.so" }
        if ($DictionaryRoot) {
            $expected += 'assets/naist-jdic_License.md'
            foreach ($file in Get-Content -LiteralPath 'mobile/android-gpui/dictionary-files.txt') {
                $expected += "assets/naist-jdic-$file"
            }
        }
        if ($VoicevoxCoreRoot) {
            $expected += @("lib/$Abi/libvoicevox_core.so", "lib/$Abi/libvoicevox_onnxruntime.so", 'assets/VOICEVOX-NOTICES.txt')
        }
        if ($apk.Entries.FullName -match '(?i)[.]vvm$') { throw 'Unexpected bundled VOICEVOX model.' }
        foreach ($entry in $expected) {
            if (!$apk.GetEntry($entry).Length) { throw "Empty or missing APK entry $entry." }
        }
        if ($apk.Entries.FullName -match '(?i)[.]clap(?:/|$)') { throw 'Unexpected packaged CLAP plugin.' }
    } finally {
        $apk.Dispose()
    }
    if ($BundletoolJar) {
        & "$PSScriptRoot/build-android-bundle.ps1" -Abi $Abi -BundletoolJar $BundletoolJar
    }
} finally {
    foreach ($name in $previous.Keys) {
        [Environment]::SetEnvironmentVariable($name, $previous[$name])
    }
    Pop-Location
}
