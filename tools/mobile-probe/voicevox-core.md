# Android local singing (experimental)

Run `prepare-voicevox-arm64.ps1 -Destination <sdk>` with PowerShell on Windows
to fetch the pinned ARM64 releases and verify their SHA-256 hashes. Choose a
new directory outside the checkout. For an offline build, use
`-ArchiveDirectory <folder>` with both original release archives.
The script preserves the runtime terms and third-party notices.

Build with `build-gpui-android.ps1 -Abi arm64-v8a -VoicevoxCoreRoot <sdk>`.
Use the official VOICEVOX CORE 0.16.4 C library and compatible VOICEVOX
ONNX Runtime for that ABI. The optional SDK directory must contain:

- `arm64-v8a/libvoicevox_core.so`
- `arm64-v8a/libvoicevox_onnxruntime.so`
- `VOICEVOX-NOTICES.txt` with applicable library notices

The default build ships neither library. Check distribution terms before
sharing builds. Never package model files in the APK.

Use the singer's library folder import (not project import) to select a folder
containing the user's .vvm files directly and an `open_jtalk_dic` subdirectory
with the unpacked dictionary. Include both melody and decoding styles, or
one dual-role sing style. Import loads the models on a worker before moving
the staged copy to private storage. Only one model set can be installed.
Open VOICEVOX CORE in the singer voice list to select, replace or remove it.
Replacement validates the new folder before atomically swapping the sets.
Removal requires confirmation. Neither operation changes previously rendered
audio or the original user files. Replacement needs room for both sets during
validation.

The normal VOICEVOX setup opens with `voicevox://local`. Select styles and
save the connection. Use that address to select the installed set again.
The address is Android-specific. Project transfers do not install the models.
Optionally include the Engine resource layout
`character_info/<speaker UUID>/policy.md` in the imported folder. The style
picker reads this local UTF-8 file as plain text without contacting an Engine.
Consult each voice's terms and attribution requirements separately.

For device verification disable networking, import and synthesize a short
Japanese phrase, save and reopen the project, then play the take. Check
cancellation between prediction and decoding, and measure peak memory.
Native inference calls themselves cannot be interrupted mid-call.

## Android offline smoke test

Build `cargo build -p auris-singer --example voicevox_probe --target x86_64-linux-android`
with the same target-specific linker variables as the app. On a disposable
Android emulator copy the probe, matching CORE and runtime libraries, and
the NDK shared C++ runtime into a private test directory under /data/local/tmp.
Use a separate models directory containing the unpacked Open JTalk 1.11
dictionary as `open_jtalk_dic` and a VVM. The upstream CORE 0.16.4 test
fixture is the files inside `model/sample.vvm` zipped at the archive root.
It uses teacher 6000 and decoder 3000. Keep fixtures outside the APK.

With airplane mode enabled, run from the test directory in the device shell:

```sh
LD_LIBRARY_PATH="$PWD" AURIS_VOICEVOX_CORE_DIR="$PWD/models" ./probe offline 3000 240
LD_LIBRARY_PATH="$PWD" AURIS_VOICEVOX_CORE_DIR="$PWD/models" AURIS_CORE_TEST_INSTALL=1 ./probe lifecycle 3000 240
```

The first command times synthesis including lazy model loading. The second
stages disposable model copies under the output directory, loads before
timing, rejects an empty replacement, exchanges sets, renders again, removes
the installed copy and checks that the saved WAV survives and cached audio
cannot serve a later render. VmHWM covers the whole probe process, including
both sets during replacement. This exercises the singer backend independently
of the Android picker, UI and session save/reopen workflow.
