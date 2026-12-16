# Mobile feasibility

The mobile probe drives the same `Session` API as the desktop. It creates a
piano clip, edits its notes, checks undo and redo, saves and reopens a
`.auris` project, and renders two seconds of 48 kHz stereo WAV. With
`--play` it also opens the default device, releases and reacquires the
stream, and checks the transport and live master meter. Each run writes to a
new directory.

## Observed results

| Target | Result |
| --- | --- |
| Windows x86-64 | Edit, reopen, WAV export, and WASAPI stream restart passed. |
| Android 14 x86-64 | The debug APK ran the full probe, including AAudio stream restart and a nonzero live master meter. |
| Android 14 ARM64 | The ARM64 debug APK passed the same probe through the emulator's ARM translation. |
| iOS ARM64 | Core, DSP, built-in synth, composition, file I/O and the engine passed `cargo check`. The engine also passed the ARM64 simulator target. |

Both Android builds produced byte-identical 24-bit stereo WAVs with 96,000
frames at 48 kHz. The render peak was −9.76 dBFS. The Windows CLI built from
the same checkout opened the Android project and reported its piano clip.
The iOS full-session check stopped at the `ring` build script when it tried
to find the Apple SDK with `xcrun` on Windows. iOS app linking and
physical-device testing remain open.

## Run the probe

On a desktop with an output device, run:

```sh
cargo run --locked -p auris-session --example mobile_probe -- target/mobile-probe/output --play
```

Omit `--play` to exercise editing, project files and offline rendering without
an audio device.

## Android app

The probe Activity calls the same Rust check through JNI. It supplies the
application context CPAL uses during stream creation and directs temporary
files to the app cache. Tap **Run edit, export and playback checks** to see
the result.

On Windows, set `ANDROID_HOME`, `ANDROID_NDK_HOME`, and
`JAVA_HOME` to the SDK, NDK, and JDK directories. The packaging script uses
SDK platform 34, build tools 35.0.0, and JDK 11 or newer. Use Android API 29
or newer for AMidi, which the engine's MIDI dependency links.

```powershell
$abi = 'x86_64'
$target = 'x86_64-linux-android'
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
cargo build --locked -p auris-session --example mobile_probe_android --target $target
./tools/mobile-probe/package-android.ps1 -Abi $abi -NativeLibrary "target/$target/debug/examples/libmobile_probe_android.so"
adb install -r "target/mobile-probe/apk/AurisMobileProbe-$abi.apk"
adb shell am start -W -n org.auris.probe/.MainActivity --ez run true
adb logcat -d -s AurisMobileProbe
```

For ARM64, use `$abi = 'arm64-v8a'` and `$target = 'aarch64-linux-android'`.
Permit network access on its first build so the ONNX Runtime script can
fetch its archive.

The pinned x86-64 ONNX archive used an AVX instruction during process
initialization and crashed on an emulator CPU without AVX. The x86-64
Android build now loads ONNX Runtime when a voice model is opened. To test
singing on that target, package a compatible `libonnxruntime.so` with the
app or supply its path through `ORT_DYLIB_PATH`.

## Frontend boundary

The vendored GPUI selects a platform implementation for macOS, Windows, Linux
and FreeBSD in `platform.rs`. An Android cross-check reached GPUI itself and
failed at `current_platform` and `PlatformScreenCaptureFrame`. A GPUI port
would need mobile window creation, touch and text input, rendering surfaces
and application lifecycle support.

An Android Activity and an iOS SwiftUI view can instead call the same Rust
session from a dedicated owner thread. The first editing view can focus on a
touch piano roll, transport and project open/save. The frontend should import
documents from the system picker into an app-managed project folder because
Auris needs normal filesystem access to the document and sibling assets.

For native audio, CPAL 0.18.2 exposes AAudio and CoreAudio. The iOS app needs to
activate its audio session and handle interruptions and route changes.
Session stream suspension is available to both frontends. Microphone
permission, Bluetooth, real-device latency and background behavior need
device tests.

Initial mobile support can use the built-in instruments and effects. Plugin
windows, separately installed plugins, singer models and ffmpeg-based video
export have their own deployment requirements. Documents with those assets
still need their original references preserved through an edit and save.
