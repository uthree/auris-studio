param(
    [Parameter(Mandatory)][string] $NativeLibrary,
    [ValidateSet('x86_64', 'arm64-v8a')][string] $Abi = 'x86_64',
    [switch] $Studio,
    [switch] $Gpui,
    [string[]] $ClapPlugin = @(),
    [string[]] $ClapNotice = @(),
    [string] $Sdk = $env:ANDROID_HOME,
    [string] $Ndk = $env:ANDROID_NDK_HOME,
    [string] $Jdk = $env:JAVA_HOME
)

$ErrorActionPreference = 'Stop'
if ($Studio -and $Gpui) {
    throw 'Choose either -Studio or -Gpui.'
}
if ($ClapPlugin.Count -and !$Gpui) {
    throw 'Packaged CLAP libraries require -Gpui.'
}
if ($ClapNotice.Count -and !$ClapPlugin.Count) {
    throw 'CLAP notices require a packaged CLAP library.'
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
    if ($ClapPlugin.Count) {
        $appName += 'Clap'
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
    $javaSources += @("$source/ProjectArchive.java", "$source/ShareFiles.java")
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
foreach ($oldPlugin in Get-ChildItem -LiteralPath $lib -Filter 'libauris_clap_*.so' -File) {
    Remove-Item -LiteralPath $oldPlugin.FullName
}
$clapNames = @{}
foreach ($plugin in $ClapPlugin) {
    $path = (Resolve-Path -LiteralPath $plugin).Path
    $name = [IO.Path]::GetFileNameWithoutExtension($path).ToLowerInvariant() -replace '[^a-z0-9_]', '_'
    if ($clapNames.ContainsKey($name)) {
        throw "Two packaged CLAP libraries have the same name: $name"
    }
    $clapNames[$name] = $true
    $elf = & "$toolchain/bin/llvm-readelf.exe" --file-header --dyn-syms --wide $path
    $machine = if ($Abi -eq 'arm64-v8a') { 'AArch64' } else { 'Advanced Micro Devices X86-64' }
    if ($LASTEXITCODE -or !($elf -match "Machine:\s+$machine\s*$") -or !($elf -match 'GLOBAL\s+DEFAULT\s+\d+\s+clap_entry\s*$')) {
        throw "The library $path is not a CLAP shared library for $Abi."
    }
    $target = Join-Path $lib "libauris_clap_$name.so"
    Copy-Item -LiteralPath $path -Destination $target
    Invoke-Checked "$toolchain/bin/llvm-strip.exe" @('--strip-debug', $target)
}
if ($Abi -eq 'arm64-v8a') {
    $sharedCpp = 'sysroot/usr/lib/aarch64-linux-android/libc++_shared.so'
    Copy-Item -LiteralPath (Join-Path $toolchain $sharedCpp) -Destination $lib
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
foreach ($notice in $ClapNotice) {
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
Invoke-Checked "$env:JAVA_HOME/bin/jar.exe" @(
    '--update', '--file', $unsigned, '-C', $dex, 'classes.dex', '-C', $stage, 'lib'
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
