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

### Updating a debug build from another checkout

To keep the same signing identity across worktrees, point the build at
the original Auris debug key. The path is relative to the calling shell.
This example assumes the original checkout is a sibling directory.

```powershell
$originalKey = '../original-checkout/target/mobile-probe/apk/debug.jks'
./tools/mobile-probe/build-gpui-android.ps1 -Abi $abi -DebugKeystore $originalKey
if ($LASTEXITCODE) { throw 'Android build failed.' }
$apk = (Resolve-Path "target/mobile-probe/apk/AurisGpui-$abi.apk").Path
& "$env:ANDROID_HOME/build-tools/35.0.0/apksigner.bat" verify --print-certs $apk
if ($LASTEXITCODE) { throw 'Signature verification failed.' }
```

Compare the signer certificate SHA-256 digest with the same command on
the previously installed APK. If the digests differ, locate the original
debug key before updating. Uninstalling can erase private projects.
The option requires an existing debug keystore generated by the packager.
A missing path stops the build. The packager leaves the current checkout's
default key alone. Release builds reject this option.

### Optional unsigned release build

Use the same environment and ABI as above. This selects the Cargo release
profile and D8 release mode. The packager omits the Android debug flag,
strips only the staged native libraries, checks ZIP alignment and stops
before signing. It uses a separate staging directory and leaves the debug
APK and its key alone.

```powershell
./tools/mobile-probe/build-gpui-android.ps1 -Abi $abi -Release
if ($LASTEXITCODE) { throw 'Android release build failed.' }
$unsigned = (Resolve-Path "target/mobile-probe/apk/AurisGpui-$abi-release-unsigned.apk").Path
$tools = "$env:ANDROID_HOME/build-tools/35.0.0"
& "$tools/zipalign.exe" -c -P 16 4 $unsigned
if ($LASTEXITCODE) { throw 'APK alignment failed.' }
& "$tools/aapt.exe" dump badging $unsigned | Select-String 'package:|native-code:|application-debuggable'
```

Check the package name, version and ABI. There should be no
`application-debuggable` line. This APK cannot be installed until signed.
Keep the signing keystore outside the checkout and back it up securely.
Set `AURIS_KEYSTORE` to its path and `AURIS_KEY_ALIAS` to the signing alias
in the signing environment. Let apksigner prompt for passwords.

```powershell
$signed = $unsigned.Replace('-unsigned.apk', '-signed.apk')
& "$tools/apksigner.bat" sign --ks $env:AURIS_KEYSTORE --ks-key-alias $env:AURIS_KEY_ALIAS --out $signed $unsigned
if ($LASTEXITCODE) { throw 'Signing failed.' }
& "$tools/apksigner.bat" verify --verbose --print-certs $signed
if ($LASTEXITCODE) { throw 'Signature verification failed.' }
```

Compare the certificate fingerprint with the intended signing identity.
An installation signed with another key, including the local debug key,
cannot be upgraded in place with this APK. Use a separate test device
or emulator to preserve existing projects. This workflow produces a
single-ABI APK.

### Optional Android App Bundle

Download the standalone JAR from the [Google bundletool releases](https://github.com/google/bundletool/releases).
The example uses version 1.18.3. Keep the JAR outside the checkout.

```powershell
$bundletool = "$HOME/Downloads/bundletool-all-1.18.3.jar"
if ((Get-FileHash -Algorithm SHA256 $bundletool).Hash -ne 'a099cfa1543f55593bc2ed16a70a7c67fe54b1747bb7301f37fdfd6d91028e29') {
    throw 'Unexpected bundletool JAR.'
}
./tools/mobile-probe/build-gpui-android.ps1 -Abi $abi -Release -BundletoolJar $bundletool
if ($LASTEXITCODE) { throw 'Bundle build failed.' }
$aab = (Resolve-Path "target/mobile-probe/apk/AurisGpui-$abi-release-unsigned.aab").Path
```

This also produces the unsigned APK. The bundle contains only the selected
ABI. Native libraries remain extractable so the drum probe can run from
the installed library directory. The script runs `bundletool validate`
before publishing the local output. To repeat just the conversion after
a successful release build, run
`./tools/mobile-probe/build-android-bundle.ps1 -Abi $abi -BundletoolJar $bundletool`.

For a local split APK test, use the existing debug key from the same checkout.
Use a fresh output path for each APK set.

```powershell
$set = Join-Path $env:TEMP ("auris-" + [guid]::NewGuid() + ".apks")
& "$env:JAVA_HOME/bin/java.exe" -jar $bundletool build-apks "--bundle=$aab" "--output=$set" `
    "--aapt2=$tools/aapt2.exe" --ks=target/mobile-probe/apk/debug.jks `
    --ks-key-alias=aurisprobe --ks-pass=pass:android --key-pass=pass:android
if ($LASTEXITCODE) { throw 'Split APK generation failed.' }
```

The AAB itself stays unsigned. Keep these test APKs local. For distribution,
sign a separate AAB with the upload key using JDK `jarsigner`. The
`apksigner` example above applies only to APKs. Bundle validation does
not establish store eligibility or verify the target device at runtime.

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

### Test LeapSinger on an x86_64 emulator

ARM64 links ONNX Runtime directly. The x86_64 build loads it on demand.
For local debugging only, extract `jni/x86_64/libonnxruntime.so` from the
Microsoft `com.microsoft.onnxruntime:onnxruntime-android:1.31.1` AAR into
`target/libonnxruntime.so`. Use a trusted runtime matching the API level
in the locked Rust bindings. Keep the library and test APK local.

After building the x86_64 debug APK above, repackage the same native build
from the repository root in PowerShell. This replaces the debug APK.
Pass the same dictionary directory if needed.

```powershell
$base = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { 'target' }
./tools/mobile-probe/package-android.ps1 -Gpui -Abi x86_64 `
    -NativeLibrary "$base/x86_64-linux-android/debug/libauris_mobile.so" `
    -EmulatorOnnxRuntime target/libonnxruntime.so
```

Install the resulting APK on a disposable emulator. Copy only `full.onnx`,
`vocoder.onnx` and `ja.phonemes` from
`crates/auris-singer/tests/fixtures/leapsinger` into one new folder
under Downloads. Open LeapSinger setup from a singing track, select the
folder, keep Full and hop 256, then run Test synthesis. Expect one speaker
at 44100 Hz. Register voice writes the manifest into the private library.
These graphs exercise inference without trained weights. They cannot
evaluate singing quality. Omit the runtime option to restore normal packaging.

## Host tests

Run the same editor and preview tests as the x86_64 CI job without a
connected device. These tests do not exercise Android audio or GPU drivers.

```powershell
cargo test --locked -p auris-mobile --lib
cargo test --locked -p auris-mobile --features gpui-desktop-probe --example gpui_desktop_probe
```

Run the Java checks from the repository root with the same SDK and JDK
settings. The archive test uses temporary ZIPs to exercise Japanese filenames,
invalid paths, malformed input and damaged files. The login test uses an IPv4
loopback socket on the host. It needs no OpenAI account or Android device.

```powershell
./tools/mobile-probe/test-android-java.ps1
```

## VOICEVOX in shared settings

Open the gear on the project chooser or in the editor and choose Singing
Synthesis. For an external Engine, enter a reachable URL (loopback refers to
the Android device), check the connection, select singing styles and save.
Tap a registered connection to edit it. Saving here does not change a track.
Choose the registered voice on a singing track.

For offline singing, prepare the [ARM64 CORE SDK](../tools/mobile-probe/voicevox-core.md).
Pass `-VoicevoxCoreRoot <sdk>` to the GPUI build script or set
`AURIS_VOICEVOX_CORE_ROOT` to the matching SDK directory in the build shell.
The SDK supplies the two native libraries and notices. Without it only the
external Engine path is usable for VOICEVOX.

Under VOICEVOX CORE, download the official singing pack with the dictionary
(about 154 MB on first use). The app fetches [s0.vvm 0.16.4](https://github.com/VOICEVOX/voicevox_vvm/releases/tag/0.16.4)
and the [Open JTalk dictionary](https://github.com/r9y9/open_jtalk/releases/tag/v1.11.1)
over HTTPS and checks the size and SHA-256 of both downloads before use.
The editor and AI Workshop share the app's private Voices folder. Installing
singing models registers their styles automatically. On startup, the app
also registers previously installed models if the automatic entry is missing.
Saving a separate connection is optional. Registration leaves existing track
assignments and manual connections unchanged. Review the linked terms for
each voice and include the required credits when using the audio.

The Android workshop checks for a voice available to the agent before
sending recognized vocal requests or resuming an unfinished singer without
a voice. This checks the catalogue only. It does not test synthesis.

To bring your own compatible models, download the dictionary separately
or select an unpacked Open JTalk dictionary folder. Add up to 16 VVM files
per selection. Alternatively, import a folder containing singing VVM files
and an unpacked `open_jtalk_dic/` directory side by side. Include
`character_info/<speaker UUID>/policy.md` when available. Only use trusted
sources. Additions preserve the existing models and dictionary. Duplicate
model filenames are rejected. Allow temporary space for a second copy of the library during validation. A combined set must load and support both
singing roles before it becomes active. Removal works by file, so removing
a pack affects all its singers across projects. Removing the last model
also removes its dictionary. Saved takes and source files are unchanged.
The APK and project exports do not carry these models.
