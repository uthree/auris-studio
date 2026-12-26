# Exercise Android-independent paths on the Windows host without a device or account.
param(
    [string] $Sdk = $env:ANDROID_HOME,
    [string] $Jdk = $env:JAVA_HOME
)

$ErrorActionPreference = 'Stop'
if (!$Sdk -or !$Jdk) { throw 'Set ANDROID_HOME and JAVA_HOME or pass -Sdk and -Jdk.' }
$androidJar = Join-Path $Sdk 'platforms/android-34/android.jar'
if (!(Test-Path -LiteralPath $androidJar)) { throw "Install Android SDK platform 34: $androidJar" }
$classes = Join-Path $PSScriptRoot '../../target/mobile-probe/java-checks'
$source = Join-Path $PSScriptRoot '../../mobile/android-gpui'
$checks = @('CommandSuggestionsCheck', 'BriefActionCheck', 'ProjectArchiveCheck', 'ChatGptOAuthCheck')
$sources = @("$source/CommandSuggestions.java", "$source/BriefAction.java", "$source/ProjectArchive.java", "$source/ShareFiles.java", "$source/ChatGptOAuth.java")
foreach ($check in $checks) { $sources += "$PSScriptRoot/$check.java" }
& "$Jdk/bin/javac.exe" --release 11 -encoding UTF-8 -classpath $androidJar -d $classes @sources
if ($LASTEXITCODE) { throw 'Android host test compilation failed.' }
foreach ($check in $checks) {
    & "$Jdk/bin/java.exe" -cp "$classes;$androidJar" "org.auris.studio.gpui.$check"
    if ($LASTEXITCODE) { throw "$check failed." }
    Write-Host "$check passed."
}
