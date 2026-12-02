# Auris Studio on Android

The Android editor opens a local sketch with one bar and the built-in piano.
Tap a cell to place or remove a sixteenth note. The two beat buttons switch
between the first and second half of the bar. Play loops the bar and
highlights the current step. Undo and Redo use the session's edit history.

Save writes the sketch to the app's private storage. The app reopens it on
launch and also saves edits when it moves to the background. Export opens
Android's document picker to write a stereo WAV or an Auris project to the
chosen folder. [Android document picker](https://developer.android.com/training/data-storage/shared/documents-files)

The editor is limited to one piano track and a sixteen-step grid.

## Build a debug APK on Windows

Set `ANDROID_HOME`, `ANDROID_NDK_HOME`, and `JAVA_HOME` to the SDK, NDK, and
JDK directories. The packaging script uses SDK platform 34, build tools
35.0.0, and JDK 11 or newer. Android API 29 is the minimum supported by the
APK. The ARM64 build may fetch its ONNX Runtime archive on the first build.

```powershell
$abi = 'arm64-v8a'
$target = 'aarch64-linux-android'
rustup target add $target
$bin = Join-Path $env:ANDROID_NDK_HOME 'toolchains/llvm/prebuilt/windows-x86_64/bin'
$ccKey = $target.Replace('-', '_')
$cargoKey = $ccKey.ToUpperInvariant()
$clang = Join-Path $bin 'clang.exe'
Set-Item "Env:CC_$ccKey" $clang
Set-Item "Env:CFLAGS_$ccKey" "--target=${target}29"
Set-Item "Env:AR_$ccKey" (Join-Path $bin 'llvm-ar.exe')
Set-Item "Env:CARGO_TARGET_${cargoKey}_LINKER" $clang
Set-Item "Env:CARGO_TARGET_${cargoKey}_RUSTFLAGS" "-C link-arg=--target=${target}29"
cargo build --locked -p auris-mobile --target $target
./tools/mobile-probe/package-android.ps1 -Studio -Abi $abi -NativeLibrary "target/$target/debug/libauris_mobile.so"
adb install -r "target/mobile-probe/apk/AurisStudio-$abi.apk"
```

For an x86-64 emulator, use `$abi = 'x86_64'` and
`$target = 'x86_64-linux-android'`. The launcher entry is **Auris Studio**.
The separate [feasibility probe](mobile-feasibility.md) remains available
for checking session and audio behavior.

## Session ownership

A single executor thread owns the native session. The Android view sends
edits to it and paints the resulting note and transport state. The engine
drives audio through AAudio. When the activity leaves the foreground, it
releases audio focus and suspends the output stream. [Android audio focus](https://developer.android.com/media/optimize/audio-focus)

The native editor test exercises note bounds, add/remove, undo/redo, project
round-tripping, and a non-silent full-bar WAV.

On an Android 14 emulator in airplane mode, touch input, undo and redo,
AAudio playback, background save, and both document-picker exports passed.
The x86-64 build and the ARM64 build running through the emulator's
translation produced byte-identical WAVs with 96,000 stereo frames at
48 kHz and 24 bits. The Windows CLI opened the exported project.
Physical-device audio latency remains unmeasured.
