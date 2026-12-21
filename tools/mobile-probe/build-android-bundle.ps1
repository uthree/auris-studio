# Convert only the unsigned release output from build-gpui-android.ps1.
param(
    [Parameter(Mandatory)][ValidateSet('arm64-v8a', 'x86_64')][string] $Abi,
    [Parameter(Mandatory)][string] $BundletoolJar
)

$ErrorActionPreference = 'Stop'
$java = "$env:JAVA_HOME/bin/java.exe"
$tools = "$env:ANDROID_HOME/build-tools/35.0.0"
$base = Join-Path $PSScriptRoot "../../target/mobile-probe/apk/AurisGpui-$Abi-release-unsigned"
$apk = (Resolve-Path -LiteralPath "$base.apk").Path
$bundletool = (Resolve-Path -LiteralPath $BundletoolJar).Path
$info = & "$tools/aapt.exe" dump badging $apk
if ($LASTEXITCODE -or ($info -match 'application-debuggable') -or
    !($info -contains "native-code: '$Abi'")) { throw 'Expected a non-debuggable single-ABI APK.' }

# Never mix stale files from another build into the module.
$temp = Join-Path ([IO.Path]::GetTempPath()) ("auris-bundle-" + [guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $temp | Out-Null
try {
    & "$tools/aapt2.exe" convert --output-format proto -o "$temp/proto.apk" $apk
    if ($LASTEXITCODE) { throw 'Resource conversion failed.' }
    $source = [IO.Compression.ZipFile]::OpenRead("$temp/proto.apk")
    try {
        $module = [IO.Compression.ZipFile]::Open("$temp/base.zip", 'Create')
        try {
            foreach ($entry in $source.Entries) {
                $name = switch -Regex -CaseSensitive ($entry.FullName) {
                    '^AndroidManifest\.xml$' { 'manifest/AndroidManifest.xml'; break }
                    '^classes\.dex$' { 'dex/classes.dex'; break }
                    '^(resources\.pb$|assets/|lib/|res/)' { $entry.FullName; break }
                    default { throw "Unexpected APK entry $($entry.FullName)." }
                }
                $reader = $entry.Open()
                try {
                    $writer = $module.CreateEntry($name, 'NoCompression').Open()
                    try { $reader.CopyTo($writer) } finally { $writer.Dispose() }
                } finally { $reader.Dispose() }
            }
        } finally { $module.Dispose() }
    } finally { $source.Dispose() }

    # The drum probe runs as an executable from the extracted native library directory.
    [IO.File]::WriteAllText("$temp/config.json", '{"optimizations":{"uncompressNativeLibraries":{"enabled":false}}}')
    & $java -jar $bundletool build-bundle "--modules=$temp/base.zip" "--config=$temp/config.json" "--output=$temp/app.aab"
    if ($LASTEXITCODE) { throw 'Bundle generation failed.' }
    & $java -jar $bundletool validate "--bundle=$temp/app.aab"
    if ($LASTEXITCODE) { throw 'Bundle validation failed.' }
    Copy-Item -LiteralPath "$temp/app.aab" -Destination "$base.aab" -Force
    (Resolve-Path -LiteralPath "$base.aab").Path
} finally {
    foreach ($file in 'config.json', 'app.aab', 'proto.apk', 'base.zip') {
        $path = Join-Path $temp $file
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path }
    }
    [IO.Directory]::Delete($temp)
}
