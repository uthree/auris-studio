# Build and run Auris GPUI on Android

This guide builds a debug APK from a Windows x64 checkout and installs it on
an ARM64 phone or tablet. The editor runs its Rust session on the device.
For an x86-64 emulator, use the alternate ABI below. The packaging script
calls the Android SDK tools directly. No Gradle project or cargo-ndk is required.

Use the repository root as the working directory throughout. Check that
[the build script](../tools/mobile-probe/build-gpui-android.ps1) is present
on your branch. For the older sketch app and feature notes, see
[the Android editor guide](android-editor.md).

## 1. Prepare the Windows host

- Install Git, PowerShell 7, Rust via rustup with the Windows MSVC host, and
  Visual Studio Build Tools with **Desktop development with C++** and a Windows SDK.
- Install Android Studio with its bundled JDK. In **SDK Manager**, note the
  Android SDK Location. Use **Show Package Details** to select exact versions.
- Open a Visual Studio Developer PowerShell with the x64 tools. Run `pwsh`
  there if the terminal uses Windows PowerShell 5.1. Use that same session
  for the following commands. Adjust both paths for custom installations.

```powershell
$env:ANDROID_HOME = Join-Path $env:LOCALAPPDATA 'Android\Sdk'
$env:JAVA_HOME = Join-Path $env:ProgramFiles 'Android\Android Studio\jbr'
$env:ANDROID_NDK_HOME = Join-Path $env:ANDROID_HOME 'ndk\30.0.16248370'
$env:Path = "$env:JAVA_HOME\bin;$env:ANDROID_HOME\platform-tools;$env:Path"
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:CARGO_INCREMENTAL = '0'
```

Install the following packages in SDK Manager. These versions match the
[Android CI workflow](../.github/workflows/android.yml) and
[APK packager](../tools/mobile-probe/package-android.ps1).

| SDK Manager tab | Package | Version |
| --- | --- | --- |
| SDK Platforms | Android SDK Platform | Android 14, API 34 |
| SDK Tools | Android SDK Build-Tools | 35.0.0 |
| SDK Tools | NDK (Side by side) | 30.0.16248370 |
| SDK Tools | Android SDK Platform-Tools | Includes adb |

Alternatively, install **Android SDK Command-line Tools (latest)** under
SDK Tools, then use this command to install those four packages. Review
the license prompts. Skip this block if the packages are already installed.

```powershell
$manager = Join-Path $env:ANDROID_HOME 'cmdline-tools\latest\bin\sdkmanager.bat'
& $manager "--sdk_root=$env:ANDROID_HOME" 'platform-tools' 'platforms;android-34' 'build-tools;35.0.0' 'ndk;30.0.16248370'
if ($LASTEXITCODE) { throw 'Android SDK package installation failed.' }
```

## 2. Choose one ABI and check the toolchain

The [manifest](../mobile/android-gpui/AndroidManifest.xml) requires Android
10 (API 29) or newer. For a phone, choose a device that reports `arm64-v8a`.
For an emulator, create an x86_64 virtual device in Android Studio Device
Manager with an x86_64 system image and hardware graphics.

| Target | PowerShell variable | Rust target |
| --- | --- | --- |
| ARM64 device | `$abi = 'arm64-v8a'` | `aarch64-linux-android` |
| x86-64 emulator | `$abi = 'x86_64'` | `x86_64-linux-android` |

Change the first line for the emulator. Rustup reads the pinned toolchain
from [rust-toolchain.toml](../rust-toolchain.toml).

```powershell
$abi = 'arm64-v8a'
$target = if ($abi -eq 'arm64-v8a') { 'aarch64-linux-android' } else { 'x86_64-linux-android' }
rustup toolchain install
if ($LASTEXITCODE) { throw 'Rust toolchain installation failed.' }
rustup target add $target
if ($LASTEXITCODE) { throw 'Rust target installation failed.' }
Get-Command cl.exe, cargo.exe, adb.exe -ErrorAction Stop
@(
    "$env:JAVA_HOME/bin/javac.exe"
    "$env:JAVA_HOME/bin/keytool.exe"
    "$env:ANDROID_HOME/platforms/android-34/android.jar"
    "$env:ANDROID_HOME/build-tools/35.0.0/apksigner.bat"
    "$env:ANDROID_NDK_HOME/toolchains/llvm/prebuilt/windows-x86_64/bin/clang.exe"
) | ForEach-Object {
    if (!(Test-Path -LiteralPath $_)) { throw "Missing file: $_" }
}
```

## 3. Build and verify the APK

For Japanese kanji readings and accent analysis, run
`./tools/fetch-dictionary.ps1` once before building. This matches the
ARM64 CI job. It builds the host CLI to read the dictionary manifest.
If you skip it, explicit kana readings still work. The packager detects
`Dictionary/naist-jdic` automatically. Leave about 80 MB of additional
device storage for extraction on first launch.

Allow downloads on the first build, including the ARM64 ONNX Runtime
archive. Use a shell without `RUSTFLAGS` or `CARGO_ENCODED_RUSTFLAGS`.
The wrapper sets the target compiler and linker flags, builds the Rust
library with `gpui-experiment`, packages Java and native code, signs the
APK and checks its signature and contents.

```powershell
./tools/mobile-probe/build-gpui-android.ps1 -Abi $abi
if ($LASTEXITCODE) { throw 'Android build failed.' }
$apk = (Resolve-Path "target/mobile-probe/apk/AurisGpui-$abi.apk").Path
Get-Item -LiteralPath $apk
```

Even with `CARGO_TARGET_DIR` set elsewhere, the APK and local debug key
are under `target/mobile-probe/apk/` in the checkout. Keep `debug.jks`
private and preserve it across clean builds if you need to update an
installed debug build. Do not use this key for distribution. The default
build excludes CLAP plugins and VOICEVOX voice models.

## 4. Install and check a device

Enable USB debugging for a physical device, connect it and approve the
computer on the device. For an emulator, start the virtual device.
Run `adb devices -l` and replace the placeholder below with a serial whose
state is `device`. Check the ABI list and API level before installing.

```powershell
$serial = 'REPLACE_WITH_DEVICE_SERIAL'
adb -s $serial shell getprop ro.product.cpu.abilist
adb -s $serial shell getprop ro.build.version.sdk
```

Save open projects first. Updating can interrupt playback or generation.
Export a backup of important projects before changing builds.

```powershell
adb -s $serial install -r $apk
if ($LASTEXITCODE) { throw 'Installation failed. Check the error before proceeding.' }
adb -s $serial shell am start -W -n org.auris.studio.gpui/.SketchActivity
```

Open **Auris GPUI**, create an empty project, add a note with a built-in
instrument and play it. Save the project and reopen it. Check **Projects →
About Auris Studio** for the build and audio status. This check needs no
agent account, external plugin or voice model.

## Troubleshooting

| Symptom | Check |
| --- | --- |
| Missing `cl.exe` or Windows linker | Start in the x64 Visual Studio developer shell before opening PowerShell 7. |
| SDK or JDK file missing | Check the paths from step 1. The NDK variable points to the version directory. The JDK must include `javac`, `jar` and `keytool`. |
| Cargo rejects global flags | Open a clean shell or clear the two flags in this session with `$env:RUSTFLAGS = $null` and `$env:CARGO_ENCODED_RUSTFLAGS = $null`. |
| ARM64 drum worker fails to link | Check the initial ONNX Runtime download and rebuild with network access. |
| `INSTALL_FAILED_NO_MATCHING_ABIS` | Compare the device ABI list with the APK name, then repeat steps 2 and 3 for the correct ABI. |
| `INSTALL_FAILED_UPDATE_INCOMPATIBLE` | Use the original signing key. Different checkouts and CI builds can have different keys. Uninstalling can erase app-private projects and credentials. |
| `INSTALL_FAILED_VERSION_DOWNGRADE` | Check the installed version and use an equal or newer build signed with the same key. |

For a running app, capture only its current process. Reproduce the problem,
then stop capture with Ctrl+C. Review logs locally and redact private paths,
prompts, tokens and authentication URLs before sharing.

```powershell
$appPid = adb -s $serial shell pidof -s org.auris.studio.gpui
if (!$appPid) { throw 'Start Auris GPUI before capturing logs.' }
adb -s $serial logcat "--pid=$appPid" -v threadtime
```

## Host tests

Run the same editor and preview tests as the x86_64 CI job without a
connected device. These tests do not exercise Android audio or GPU drivers.

```powershell
cargo test --locked -p auris-mobile --lib
cargo test --locked -p auris-mobile --features gpui-desktop-probe --example gpui_desktop_probe
```
