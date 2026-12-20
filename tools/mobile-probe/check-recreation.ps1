# Exercise overlapping NativeActivity destruction and launch on an isolated emulator install.
# The QA manifest uses a separate application ID and keeps the original activity class.
param(
    [Parameter(Mandatory)][ValidatePattern('^emulator-[0-9]+$')][string]$Device,
    [ValidateRange(1,10)][int]$Cycles = 3
)
$ErrorActionPreference = 'Stop'
$adb = Join-Path $env:ANDROID_HOME 'platform-tools/adb.exe'
$package = 'org.auris.studio.gpui.brandqa'
$component = "$package/org.auris.studio.gpui.SketchActivity"

function Invoke-ProbeAdb {
    $output = & $adb -s $Device @args
    if ($LASTEXITCODE) { throw "adb failed: $args" }
    $output
}

$processId = Invoke-ProbeAdb shell pidof $package
if (!$processId) { throw 'Launch the isolated QA app first.' }
for ($i = 1; $i -le $Cycles; $i++) {
    # NEW_TASK | CLEAR_TASK recreates the Activity without killing the VM.
    $launch = Invoke-ProbeAdb shell am start -W -f 0x10008000 -n $component
    if (!($launch -match 'Status: ok')) { throw "Launch failed: $launch" }
    Start-Sleep -Seconds 9
    if ((Invoke-ProbeAdb shell pidof $package) -ne $processId) { throw 'Process changed' }
    $activity = Invoke-ProbeAdb shell dumpsys activity activities
    if (!($activity -match "(topResumedActivity|mResumedActivity).*$package/")) {
        throw 'QA activity did not resume'
    }
    $events = Invoke-ProbeAdb logcat -d "--pid=$processId" -s gpui-android
    if ($events -match 'PANIC') { throw 'Rust panic during recreation' }
    if (@($events -match 'run_event_loop: entering main loop').Count -lt ($i + 1) -or
        @($events -match 'run_event_loop: exiting main loop').Count -lt $i) {
        throw 'Did not observe a replacement event loop and retirement of its predecessor'
    }
    "Cycle $i passed in process $processId"
}
