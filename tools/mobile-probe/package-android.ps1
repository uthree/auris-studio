param(
    [Parameter(Mandatory)][string] $NativeLibrary,
    [ValidateSet('x86_64', 'arm64-v8a')][string] $Abi = 'x86_64',
    [switch] $Studio,
    [switch] $Gpui,
    [switch] $Release,
    [string] $EmulatorOnnxRuntime,
    [string] $VoicevoxCoreRoot,
    [string] $DictionaryRoot,
    [string[]] $Vst3Plugin = @(),
    [string[]] $Vst3Notice = @(),
    [string] $Sdk = $env:ANDROID_HOME,
    [string] $Ndk = $env:ANDROID_NDK_HOME,
    [string] $Jdk = $env:JAVA_HOME,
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
if ($Studio -and $Gpui) {
    throw 'Choose either -Studio or -Gpui.'
}
if ($PSBoundParameters.ContainsKey('EmulatorOnnxRuntime')) {
    if (!$Gpui -or $Release -or $Abi -ne 'x86_64') {
        throw 'Emulator ONNX Runtime requires an x86_64 GPUI debug APK.'
    }
    if (!$EmulatorOnnxRuntime -or !(Test-Path -LiteralPath $EmulatorOnnxRuntime -PathType Leaf)) {
        throw 'Specify the x86_64 libonnxruntime.so file.'
    }
}
if ($Vst3Plugin.Count -and !$Gpui) {
    throw 'Packaged VST3 libraries require -Gpui.'
}
if ($Vst3Notice.Count -and !$Vst3Plugin.Count) {
    throw 'VST3 notices require a packaged VST3 library.'
}
if (!$Sdk -or !$Ndk -or !$Jdk) {
    throw 'Set ANDROID_HOME, ANDROID_NDK_HOME and JAVA_HOME, or pass their paths as arguments.'
}
$env:JAVA_HOME = (Resolve-Path -LiteralPath $Jdk).Path
$buildTools = Join-Path $Sdk 'build-tools/35.0.0'
$androidJar = Join-Path $Sdk 'platforms/android-34/android.jar'
$toolchain = Join-Path $Ndk 'toolchains/llvm/prebuilt/windows-x86_64'
$output = Join-Path $PSScriptRoot '../../target/mobile-probe/apk'
$source = $PSScriptRoot
$activity = 'MainActivity'
$packagePath = 'org/auris/probe'
$libraryName = 'libmobile_probe_android.so'
$appName = 'AurisMobileProbe'
if ($Studio) {
    $source = Join-Path $PSScriptRoot '../../mobile/android'
    $activity = 'StudioActivity'
    $packagePath = 'org/auris/studio'
    $libraryName = 'libauris_mobile.so'
    $appName = 'AurisStudio'
}
if ($Gpui) {
    $source = Join-Path $PSScriptRoot '../../mobile/android-gpui'
    $activity = 'SketchActivity'
    $packagePath = 'org/auris/studio/gpui'
    $libraryName = 'libauris_mobile.so'
    $appName = 'AurisGpui'
    $drumWorker = Join-Path (Split-Path -Parent (Resolve-Path -LiteralPath $NativeLibrary).Path) 'auris-drum-probe-android'
    if ($Vst3Plugin.Count) {
        $appName += 'Vst3'
    }
}
if ($Release -and !$Gpui) { throw 'Release packaging requires -Gpui.' }
$suffix = if ($Release) { '-release-unsigned' } else { '' }
$stage = Join-Path $output "$appName-$Abi$suffix"
$classes = Join-Path $stage 'classes'
$dex = Join-Path $stage 'dex'
$lib = Join-Path $stage "lib/$Abi"
New-Item -ItemType Directory -Force $output, $stage, $classes, $dex, $lib | Out-Null

function Invoke-Checked([string] $Program, [string[]] $Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE) {
        throw "$Program exited with code $LASTEXITCODE."
    }
}

$javaSources = @("$source/$activity.java")
$classFilter = "$activity*.class"
if ($Gpui) {
    $javaSources += @("$source/CommandSuggestions.java", "$source/BriefAction.java", "$source/ProjectArchive.java", "$source/ShareFiles.java", "$source/AgentCredentials.java", "$source/ChatGptAuth.java", "$source/ChatGptOAuth.java", "$source/GenerationService.java")
    $classFilter = '*.class'
}
Invoke-Checked "$env:JAVA_HOME/bin/javac.exe" (
    @('--release', '11', '-encoding', 'UTF-8', '-classpath', $androidJar, '-d', $classes) + $javaSources
)
$javaClasses = Get-ChildItem -LiteralPath "$classes/$packagePath" -Filter $classFilter
$dexMode = if ($Release) { '--release' } else { '--debug' }
Invoke-Checked "$buildTools/d8.bat" (
    @($dexMode, '--min-api', '29', '--lib', $androidJar, '--output', $dex) + $javaClasses.FullName
)

$library = Join-Path $lib $libraryName
Copy-Item -LiteralPath $NativeLibrary -Destination $library
# Keep Cargo's original libraries for symbolication. Only strip the APK staging copies.
$stripMode = if ($Gpui) { '--strip-unneeded' } else { '--strip-debug' }
Invoke-Checked "$toolchain/bin/llvm-strip.exe" @($stripMode, $library)
function Copy-PackagedVst3([string[]] $Plugins) {
    $names = @{}
    foreach ($plugin in $Plugins) {
        $path = (Resolve-Path -LiteralPath $plugin).Path
        $name = [IO.Path]::GetFileNameWithoutExtension($path).ToLowerInvariant() -replace '[^a-z0-9_]', '_'
        if ($names.ContainsKey($name)) {
            throw "Two packaged VST3 libraries have the same name: $name"
        }
        $names[$name] = $true
        $elf = & "$toolchain/bin/llvm-readelf.exe" --file-header --dyn-syms --wide $path
        $machine = if ($Abi -eq 'arm64-v8a') { 'AArch64' } else { 'Advanced Micro Devices X86-64' }
        if ($LASTEXITCODE -or !($elf -match "Machine:\s+$machine\s*$")) {
            throw "The library $path is not a shared library for $Abi."
        }
        foreach ($export in @('ModuleEntry', 'ModuleExit', 'GetPluginFactory')) {
            if (!($elf -cmatch "GLOBAL\s+DEFAULT\s+\d+\s+$export\s*$")) {
                throw "The VST3 library $path does not export $export."
            }
        }
        $name = "libauris_vst3_$name.so"
        $target = Join-Path $lib $name
        Copy-Item -LiteralPath $path -Destination $target
        Invoke-Checked "$toolchain/bin/llvm-strip.exe" @('--strip-debug', $target) | Out-Host
        $name
    }
}
$nativeNames = @($libraryName) + @(Copy-PackagedVst3 $Vst3Plugin)
if ($EmulatorOnnxRuntime) {
    Copy-Item -LiteralPath $EmulatorOnnxRuntime -Destination (Join-Path $lib 'libonnxruntime.so')
    $nativeNames += 'libonnxruntime.so'
}
if ($VoicevoxCoreRoot) {
    if (!$Gpui) { throw 'VOICEVOX CORE requires -Gpui.' }
    foreach ($name in 'libvoicevox_core.so','libvoicevox_onnxruntime.so') {
        $voicevoxLibrary = Join-Path $VoicevoxCoreRoot "$Abi/$name"
        Copy-Item -LiteralPath $voicevoxLibrary -Destination $lib
        $nativeNames += $name
    }
}
if ($Gpui) {
    # Android extracts lib*.so from the installed APK into its executable library directory.
    $workerName = 'libauris_drum_probe.so'
    $workerFile = Join-Path $lib $workerName
    Copy-Item -LiteralPath $drumWorker -Destination $workerFile
    Invoke-Checked "$toolchain/bin/llvm-strip.exe" @($stripMode, $workerFile)
    $nativeNames += $workerName
}
if ($Abi -eq 'arm64-v8a' -or $VoicevoxCoreRoot) {
    $triple = if ($Abi -eq 'arm64-v8a') { 'aarch64-linux-android' } else { 'x86_64-linux-android' }
    $sharedCpp = "sysroot/usr/lib/$triple/libc++_shared.so"
    Copy-Item -LiteralPath (Join-Path $toolchain $sharedCpp) -Destination $lib
    $nativeNames += 'libc++_shared.so'
}

$unsigned = Join-Path $stage 'base.apk'
$aligned = Join-Path $stage 'aligned.apk'
$apk = Join-Path $output "$appName-$Abi$suffix.apk"
$key = if ($DebugKeystore) { $DebugKeystore } else { Join-Path $output 'debug.jks' }
$assets = Join-Path $stage 'assets'
New-Item -ItemType Directory -Force $assets | Out-Null
foreach ($oldNotice in Get-ChildItem -LiteralPath $assets -File) {
    Remove-Item -LiteralPath $oldNotice.FullName
}
Copy-Item -Path "$PSScriptRoot/../../licenses/*" -Destination $assets
if ($VoicevoxCoreRoot) {
    Copy-Item -LiteralPath (Join-Path $VoicevoxCoreRoot 'VOICEVOX-NOTICES.txt') -Destination $assets
}
$notices = @(Get-ChildItem -LiteralPath $assets -File | Sort-Object Name | ForEach-Object { $_.Name })
# Stage only the compiled dictionary files. Keep the assets flat so the
# existing notice cleanup also removes a previous build's dictionary.
if ($DictionaryRoot -and !$Gpui) { throw 'The Japanese dictionary requires -Gpui.' }
if ($Gpui) {
    $defaultDictionary = Join-Path $PSScriptRoot '../../Dictionary'
    if (!$DictionaryRoot -and (Test-Path -LiteralPath (Join-Path $defaultDictionary 'naist-jdic'))) {
        $DictionaryRoot = $defaultDictionary
    }
    if ($DictionaryRoot) {
        $license = Join-Path $DictionaryRoot 'naist-jdic_License.md'
        if (!(Test-Path -LiteralPath $license -PathType Leaf) -or !(Get-Item -LiteralPath $license).Length) {
            throw 'The NAIST dictionary requires its license. Run tools/fetch-dictionary.ps1.'
        }
        Copy-Item -LiteralPath $license -Destination $assets
        $notices += 'naist-jdic_License.md'
        foreach ($file in Get-Content -LiteralPath "$source/dictionary-files.txt") {
            if ($file -notmatch '^[a-z_]+[.][a-z]+$') { throw "Invalid dictionary filename $file" }
            $compiled = Join-Path $DictionaryRoot "naist-jdic/$file"
            if (!(Test-Path -LiteralPath $compiled -PathType Leaf) -or !(Get-Item -LiteralPath $compiled).Length) {
                throw "Missing dictionary component $file"
            }
            Copy-Item -LiteralPath $compiled -Destination (Join-Path $assets "naist-jdic-$file")
        }
    }
}
foreach ($notice in $Vst3Notice) {
    $path = (Resolve-Path -LiteralPath $notice).Path
    $target = Join-Path $assets ([IO.Path]::GetFileName($path))
    if (Test-Path -LiteralPath $target) {
        throw "Two notice files have the same name: $target"
    }
    Copy-Item -LiteralPath $path -Destination $target
    $notices += [IO.Path]::GetFileName($path)
}
$resourceArgs = @()
if ($Gpui) {
    $index = Join-Path $assets 'auris-notices.json'
    if (Test-Path -LiteralPath $index) { throw 'Reserved notice filename auris-notices.json' }
    [IO.File]::WriteAllText($index, (ConvertTo-Json -InputObject $notices -Compress))
    $root = Join-Path $PSScriptRoot '../..'
    $manifest = Get-Content -Raw -LiteralPath "$root/Cargo.toml"
    $section = [regex]::Match($manifest, '(?ms)^\[workspace\.package\]\s*(.*?)(?=^\[|\z)').Groups[1].Value
    if ($section -notmatch '(?m)^version\s*=\s*"((\d+)\.(\d+)\.(\d+))"') {
        throw 'Expected a numeric major.minor.patch in workspace.package.version.'
    }
    $versionName = $Matches[1]
    $major, $minor, $patch = [long]$Matches[2], [long]$Matches[3], [long]$Matches[4]
    # Reserve three decimal places each for minor and patch.
    $code = $major * 1000000 + $minor * 1000 + $patch
    if ($minor -gt 999 -or $patch -gt 999 -or $code -le 1 -or $code -gt 2100000000) {
        throw "Cannot encode Android version $versionName."
    }
    # The desktop small icon has one translated Au glyph and no release number.
    # Let the launcher mask the background, keeping the glyph inside the safe area.
    [xml]$logo = Get-Content -Raw -LiteralPath "$root/crates/auris-gpui/assets/auris-studio-small.svg"
    $glyph = @($logo.SelectNodes("//*[local-name()='path' and @transform]"))
    if ($logo.svg.viewBox -ne '0 0 1024 1024' -or $glyph.Count -ne 1 -or
        $glyph[0].transform -notmatch '^translate\(([\d.]+) ([\d.]+)\)$') {
        throw 'Unexpected desktop small icon geometry.'
    }
    $iconDir = Join-Path $stage 'icon-res/drawable'
    New-Item -ItemType Directory -Force $iconDir | Out-Null
    @"
<vector xmlns:android="http://schemas.android.com/apk/res/android"
    android:width="108dp" android:height="108dp"
    android:viewportWidth="1024" android:viewportHeight="1024">
    <group android:translateX="$($Matches[1])" android:translateY="$($Matches[2])">
        <path android:fillColor="$($glyph[0].fill)" android:pathData="$($glyph[0].d)" />
    </group>
</vector>
"@ | Set-Content -LiteralPath "$iconDir/desktop_icon.xml" -Encoding utf8
    Invoke-Checked "$buildTools/aapt2.exe" @('compile', '--dir', "$source/res", '-o', "$stage/resources.zip")
    Invoke-Checked "$buildTools/aapt2.exe" @('compile', '--dir', "$stage/icon-res", '-o', "$stage/icon.zip")
    $resourceArgs = @('--version-code', "$code", '--version-name', $versionName,
        "$stage/resources.zip", "$stage/icon.zip")
}
if (!$Release) { $resourceArgs += @('--debug-mode') }
Invoke-Checked "$buildTools/aapt2.exe" (@(
    'link', '-I', $androidJar,
    '-A', $assets,
    '--manifest', "$source/AndroidManifest.xml", '-o', $unsigned
) + $resourceArgs)
$archiveMembers = @('-C', $dex, 'classes.dex')
foreach ($name in $nativeNames) {
    $archiveMembers += @('-C', $stage, "lib/$Abi/$name")
}
Invoke-Checked "$env:JAVA_HOME/bin/jar.exe" (
    @('--update', '--file', $unsigned) + $archiveMembers
)
Invoke-Checked "$buildTools/zipalign.exe" @('-f', '-P', '16', '4', $unsigned, $aligned)
if ($Release) {
    # Keep signing credentials outside the build process.
    Invoke-Checked "$buildTools/zipalign.exe" @('-c', '-P', '16', '4', $aligned)
    Copy-Item -LiteralPath $aligned -Destination $apk -Force
    (Resolve-Path -LiteralPath $apk).Path
    return
}
if (!$DebugKeystore -and !(Test-Path -LiteralPath $key)) {
    Invoke-Checked "$env:JAVA_HOME/bin/keytool.exe" @(
        '-genkeypair', '-keystore', $key, '-storepass', 'android', '-keypass', 'android',
        '-alias', 'aurisprobe', '-dname', 'CN=Auris Mobile Probe', '-keyalg', 'RSA',
        '-keysize', '2048', '-validity', '3650'
    )
}
Invoke-Checked "$buildTools/apksigner.bat" @(
    'sign', '--ks', $key, '--ks-pass', 'pass:android', '--out', $apk, $aligned
)
Invoke-Checked "$buildTools/apksigner.bat" @('verify', $apk)
(Resolve-Path -LiteralPath $apk).Path
