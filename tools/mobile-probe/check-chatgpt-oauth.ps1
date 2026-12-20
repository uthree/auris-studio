param(
    [string] $Sdk = $env:ANDROID_HOME,
    [string] $Jdk = $env:JAVA_HOME
)

$ErrorActionPreference = 'Stop'
if (!$Sdk -or !$Jdk) {
    throw 'Set ANDROID_HOME and JAVA_HOME, or pass their paths as arguments.'
}

$androidJar = Join-Path $Sdk 'platforms/android-34/android.jar'
$androidSources = Join-Path $PSScriptRoot '../../mobile/android-gpui'
$classes = Join-Path $PSScriptRoot '../../target/mobile-probe/chatgpt-oauth-check'
New-Item -ItemType Directory -Path $classes -Force | Out-Null

$javacArgs = @('--release', '11', '-encoding', 'UTF-8', '-classpath', $androidJar, '-d', $classes,
    "$androidSources/ChatGptOAuth.java", "$PSScriptRoot/ChatGptOAuthCheck.java")
& "$Jdk/bin/javac.exe" @javacArgs
if ($LASTEXITCODE) {
    throw "javac exited with code $LASTEXITCODE."
}

& "$Jdk/bin/java.exe" -classpath "$classes;$androidJar" org.auris.studio.gpui.ChatGptOAuthCheck
if ($LASTEXITCODE) {
    throw "The OAuth callback check exited with code $LASTEXITCODE."
}
