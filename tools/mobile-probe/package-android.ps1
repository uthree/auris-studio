param(
    [Parameter(Mandatory)][string] $NativeLibrary,
    [ValidateSet('x86_64', 'arm64-v8a')][string] $Abi = 'x86_64',
    [switch] $Studio,
    [switch] $Gpui,
    [string] $DictionaryRoot,
    [string[]] $Vst3Plugin = @(),
    [string[]] $Vst3Notice = @(),
    [string] $Sdk = $env:ANDROID_HOME,
    [string] $Ndk = $env:ANDROID_NDK_HOME,
    [string] $Jdk = $env:JAVA_HOME
)

$ErrorActionPreference = 'Stop'
if ($Studio -and $Gpui) {
    throw 'Choose either -Studio or -Gpui.'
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
$stage = Join-Path $output "$appName-$Abi"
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
    $javaSources += @("$source/ProjectArchive.java", "$source/ShareFiles.java", "$source/AgentCredentials.java")
    $classFilter = '*.class'
}
Invoke-Checked "$env:JAVA_HOME/bin/javac.exe" (
    @('--release', '11', '-encoding', 'UTF-8', '-classpath', $androidJar, '-d', $classes) + $javaSources
)
$javaClasses = Get-ChildItem -LiteralPath "$classes/$packagePath" -Filter $classFilter
Invoke-Checked "$buildTools/d8.bat" (
    @('--min-api', '29', '--lib', $androidJar, '--output', $dex) + $javaClasses.FullName
)

$library = Join-Path $lib $libraryName
Copy-Item -LiteralPath $NativeLibrary -Destination $library
Invoke-Checked "$toolchain/bin/llvm-strip.exe" @('--strip-debug', $library)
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
if ($Gpui) {
    # Android extracts lib*.so from the installed APK into its executable library directory.
    $workerName = 'libauris_drum_probe.so'
    $workerFile = Join-Path $lib $workerName
    Copy-Item -LiteralPath $drumWorker -Destination $workerFile
    Invoke-Checked "$toolchain/bin/llvm-strip.exe" @('--strip-debug', $workerFile)
    $nativeNames += $workerName
}
if ($Abi -eq 'arm64-v8a') {
    $sharedCpp = 'sysroot/usr/lib/aarch64-linux-android/libc++_shared.so'
    Copy-Item -LiteralPath (Join-Path $toolchain $sharedCpp) -Destination $lib
    $nativeNames += 'libc++_shared.so'
}

$unsigned = Join-Path $stage 'base.apk'
$aligned = Join-Path $stage 'aligned.apk'
$apk = Join-Path $output "$appName-$Abi.apk"
$key = Join-Path $output 'debug.jks'
$assets = Join-Path $stage 'assets'
New-Item -ItemType Directory -Force $assets | Out-Null
foreach ($oldNotice in Get-ChildItem -LiteralPath $assets -File) {
    Remove-Item -LiteralPath $oldNotice.FullName
}
Copy-Item -Path "$PSScriptRoot/../../licenses/*" -Destination $assets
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
}
Invoke-Checked "$buildTools/aapt2.exe" @(
    'link', '-I', $androidJar, '--debug-mode',
    '-A', $assets,
    '--manifest', "$source/AndroidManifest.xml", '-o', $unsigned
)
$archiveMembers = @('-C', $dex, 'classes.dex')
foreach ($name in $nativeNames) {
    $archiveMembers += @('-C', $stage, "lib/$Abi/$name")
}
Invoke-Checked "$env:JAVA_HOME/bin/jar.exe" (
    @('--update', '--file', $unsigned) + $archiveMembers
)
Invoke-Checked "$buildTools/zipalign.exe" @('-f', '-P', '16', '4', $unsigned, $aligned)
if (!(Test-Path -LiteralPath $key)) {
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
