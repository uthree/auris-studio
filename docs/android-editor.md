# Auris Studio on Android

For the current GPUI app, start with [Android setup on Windows](android-setup.md).
The first section below describes the earlier sketch app. For the full editor,
see [GPUI Mobile experiment](#gpui-mobile-experiment).

## Sketch app

The Android editor opens a local sketch with the built-in piano. Tap a cell
to place or remove a sixteenth note, and use the beat buttons to switch
between the two halves of a bar. **+ Bar** appends a bar, up to 32, and
**Prev** and **Next** switch between bars. Tap the BPM display to change
the tempo. Play loops the sketch and highlights the current step in the
visible part of the piano roll. Undo and Redo cover notes, bar creation,
tempo changes, and track and sound changes.

The track button lists the sketch's tracks. Pick one to edit it, add an
instrument or drum track, up to eight, or delete the selected track. A
melodic track shows one octave from C4; a drum track shows its kit's lanes,
such as Kick and Snare, instead. The sound button chooses a built-in synth
for a melodic track or a built-in kit for a drum track. Every track plays
together and shares the sketch's length, so **+ Bar** lengthens them all.

**Mix** sets the selected track's volume, from -60 to +12 dB, and its pan,
and mutes or solos it. Its **Effects** button lists the track's effect
chain: add any built-in effect at its default settings, up to eight, and
bypass or remove one. Effect parameters cannot be edited on Android yet.

Save writes the sketch to the app's private storage. The app reopens it on
launch and also saves edits when it moves to the background. Export opens
Android's document picker to write a stereo WAV or an Auris project to the
chosen folder. [Android document picker](https://developer.android.com/training/data-storage/shared/documents-files)

The editor works in 4/4, and samplers are not offered because the sketch
cannot choose their files yet. WAV export includes all bars of every track
at the sketch's tempo.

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

## GPUI Mobile experiment

In a wide landscape window, choose **Split with arrangement** on the Roll
or Mixer tab. Select a clip on the left to edit its notes in Roll or adjust
its track in Mixer. Selecting a track or clip switches Mixer from the master
output to that track. Switch between Roll and Mixer to keep the arrangement
visible while changing the controls on the right.
Both panes share the song, selection and undo history. Opening the event
list temporarily replaces the arrangement. Close the list or tap the split
button to bring it back. Narrow windows show the selected panel alone and restore
the split when space allows.

Choose **Back to start** in the editor toolbar to show the project chooser
without closing the current song. **Resume editing** or the Android Back
gesture returns to the same editor and undo history. On a fresh launch,
Back still leaves the app. Finish recording or a file transfer and close
the Workshop before returning to the chooser.

The **Auris GPUI** APK keeps its projects in private storage. An existing
sketch remains available as **Sketch**. Open **Projects** to create a new
project, open an existing one, rename it, or use **Save As** to save a
separate copy with the session's project-folder and asset rules. Switching
projects saves the previous project. The app reopens the last open
project on launch. **Delete** moves a project and its folder to
**Recently Deleted**, where **Restore** returns it to the list.

Use **Import Folder** in **Projects** and select the desktop project folder
that contains the `*.auris` file and its `Audio/` subfolder. If the music
references audio outside that folder, use **Save As** on desktop first
to collect it. The picker copies that folder to Android's project library.
**Export Folder** writes a
separate folder with the current project and its collected audio to the
location you choose. Open the exported `*.auris` file on desktop with its
`Audio/` directory beside it. The original project stays open when exporting.

Projects with audio tracks open in **Arrangement**, where audio clips use
the desktop waveform renderer. Playback uses the session's tempo and
placement. A missing audio file is reported and its clips are marked in
the arrangement. The rest of the project can still play.

Select an audio clip in **Arrangement** to edit it. Drag its body to move
it, the light handles at the bottom to trim it, or the teal handles below
the title to shape the fades. Trim snaps to beats. Fade drags follow the
waveform. Tap the ruler inside the clip's first pass and choose **Split at
Playhead** to make two clips. **Clip Gain** changes the selected clip's
level in dB before track effects. Each edit is one Undo step and keeps
the imported source file available.

With an audio clip selected, open **Clip** to choose **Straight** or
**Equal Power** for either fade, remove fades, or **Crossfade** an overlap
on the same track. Dragging a clip over another creates a crossfade when
the meeting edges have no fades. That join is undone with the move.
**Follow Tempo** stretches the clip from its recorded tempo. Tap the
recorded tempo to edit it or clear the field to forget it and turn off
tempo following.

Use **New Bus** on the Tracks page or in the mixer to add a return.
Select a source track and open its mixer, then tap **Out**. Check each
destination the track should feed. Each output has its own level and can
be taken before the source fader, automated, or removed individually.
The master is the default destination for new tracks and buses.

Open a compatible effect such as **Compressor** from the mixer's
**Effects** list to choose a **Sidechain** source. The selector lists
tracks the effect can receive without a feedback loop.

Use **Import Audio** in **Arrangement** to put an audio file on a new track
at the playhead. The project gets its own copy in `Audio/`, and undo
removes the placement. In **Projects**, **Import MIDI** creates a separate
project with the file's tracks, tempo changes, and meter. **Export MIDI**
writes the current score with the desktop MIDI encoder. Choose the
destination in the [Android document picker](https://developer.android.com/training/data-storage/shared/documents-files#create-file).

**Export Audio** and **Share Audio** use the desktop export choices for WAV, FLAC, MP3 and
Ogg Vorbis. Select Ogg Vorbis to choose the sample rate and a variable-bitrate quality of Q3,
Q5, or Q8. Q5 is the default.

**Export Cycle** uses those choices to save one pass through the marked
range, with its tempo changes and no extra tail. Playback can have cycling
turned off. **Export Stems** uses the same form and renderer as desktop.
Android creates a separate stems folder inside the directory selected in
the system picker. Each file carries the track's routing and effects as
they sound with that track soloed. Muted tracks and buses do not get files.
The render can be cancelled before the app opens the destination picker.

The piano roll opens with one bar in view. Tap an empty grid cell to add a note or tap an existing
note to select it. Tap a piano key or drum lane label to hear that sound,
or tap a grid cell to hear the note you add or select. Audition uses the
selected track's instrument and mixer, and works with playback stopped.
Drag a note's body to move it or its right edge to resize
it. With **Velocity** active, drag up or down on a note to change how hard
it is played. **Delete** removes the selected note. Tap the ruler to set
the playhead or drag across it to cycle through the selected beats. **+ Bar** extends the
sketch, and **Prev** and **Next** change the visible bar.
Use the buttons beside **Octave** to reach any MIDI pitch from C-1 to G9
on a melodic track. This changes which notes are visible.
**Grid** changes the spacing and duration used when you add, move or resize
a note. It offers eighth, sixteenth and thirty-second notes and their triplets.
Select a note and open **Quantize** to align its start, length or both to
the visible grid. You can undo the quantization as one edit.
Pinch inside the roll to zoom around your fingers. Swipe horizontally from
empty grid space to scroll, or pan with two fingers. Hold your finger still
and then drag a rectangle to select several notes. Drag one selected note
to move the selection, or use **Delete** or **Quantize** to edit it together.
Open **Edit** to copy or duplicate selected notes. For **Paste** under
**Notes**, tap the grid at the desired start position. **Bar** acts on the
labeled measure within the open MIDI clip. Its paste inserts the copied
measure and shifts the following material. A paste or duplicate into a
different meter scales the copied note and curve timings to fit.
**Insert** adds a silent measure and **Delete** closes the gap.

With a hardware keyboard, use these desktop shortcuts while the piano roll
has focus. For note edits, switch to the source score and finish any drag first.

| Keys | Action |
| --- | --- |
| Space | Start or stop playback |
| Ctrl+S | Save the project, choosing a name on the first save |
| Ctrl+Z / Ctrl+Shift+Z | Undo / redo |
| Ctrl+A | Select every note in the active clip, including notes outside the view |
| Ctrl+C / Ctrl+X | Copy / cut the selected notes |
| Ctrl+V | Start paste placement, then tap the destination in the grid |
| Esc | Cancel pending paste placement |
| Alt+Left / Alt+Right | Move notes one piano roll grid step |
| Alt+Up / Alt+Down | Transpose by one semitone |
| Alt+Shift+Up / Alt+Shift+Down | Transpose by one octave |
| Q | Quantize note starts to the project grid |
| Ctrl+D | Duplicate the selection and select the copies |
| Delete / Backspace | Remove the selected notes |

In **Arrangement**, the same selection, copy, cut, paste, duplicate and
delete keys act on clips. Ctrl+A selects clips across all tracks and Esc
cancels a pending group selection. Ctrl+V uses the position shown on the
clip paste button. Space, save, undo and redo also work here.

Use Alt+Left or Alt+Right to move clips by one project grid step. Alt+X
splits clips at the playhead and L toggles clip looping. With one clip
active, Ctrl+J opens a selection with its neighbor. Check the selection,
then press Ctrl+J again to join or Esc to cancel. If multiple clips are
already selected, Ctrl+J attempts to join that selection directly.

When the arrangement and piano roll are side by side, tap the pane you
want to edit first. The teal outline marks the keyboard target. Check it
before deleting a selection, especially after switching between panes.

Open **Arrangement** from the piano roll to see each track's MIDI clips
on the timeline. Choose **Draw Clip**, then drag over an empty part of a
lane to set its start and end. Tap an empty part while drawing to add
one bar. Drag an existing clip to move it by beats, including onto
another compatible track. Select a clip and open **Roll** to edit its
notes. **+ Bar** extends the selected clip.

Tap the arrangement ruler to seek or drag across it for a loop spanning
several bars. **Overview** shows at least 32 bars and expands with the song.
**4 bars** returns to the detailed view, where **Next** advances to more
bars. Clip positions and loop ranges are part of the saved
project and can be undone and redone. The arrangement shares the desktop
MIDI thumbnail, clip title strip and loop shading.

Select a track in **Arrangement** and tap **Automation** to open a lane
under the track. Choose volume, pan, or a writable instrument or effect
parameter. Tap the lane to add a point, or drag a point to change its time
and value. **Snap** follows the project's grid. Use **Linear** or **Hold**
to set how the parameter changes between points. **Delete Point** removes
the selected point and **Clear Automation** erases the selected parameter's
automation. **Hide Lane** closes the lane and keeps its points.
One drag takes one **Undo** or **Redo**. The arrangement on both platforms
uses the same curve and point drawing code and the same session edits.

Tap the bar-and-beat readout next to **Play** to open the transport controls.
**Cycle** switches the saved loop on or off. **Rewind** returns the playhead
to the start, and **Go to** accepts the desktop position format, such as
**2.3.000**. **Play** starts from the playhead and **Stop** leaves it where
it is. Turn on **Metronome** for a click during playback. **Count-in** plays
the selected number of bars before the playhead starts moving. It takes the
tempo and felt beat at the cue from the same calculation as desktop recording.

Open **Timing** from **Arrangement** to edit the tempo and time signature.
**+ Tempo** takes a bar and beat, such as "2.3", followed by the BPM.
**+ Meter** takes a bar number followed by a time signature such as "7/8".
Tap an existing value to edit it. **Hold** or **Glide** determines whether
the tempo stays constant or changes gradually up to the next point. Use
**Remove** to delete a change, or **Undo** and **Redo** to review edits.
The arrangement and piano roll follow the saved signature map, including
for beat snapping, loop selection, and **+ Bar**.

Open **Harmony** beside **Draw Clip** to edit the song's keys and chords.
Tap an existing value in the list or in the arrangement's harmony lanes.
Use **+ Key** or **+ Chord** to enter a bar and beat for a new change.
Keys use names such as `F# minor`. Chords accept Roman numerals such as
`V7` and chord symbols such as `G7`. **Stamp progression** accepts a
chart such as `| I | IV V |` or a catalogue name such as `@axis`. Use
**Move** to change the position of a chord and **Undo** to revert an edit.
In the piano roll, an amber outline marks notes outside the scale in
force at each note's start. The marking follows the song's key changes.

In **Arrangement**, choose **Write Part**, tap an empty position on a
track, then choose a preset. Pitched presets follow the song's chords.
Drum presets use the kit's assigned sounds and also work without chords.
A generated clip opens in **Part**, where you can change its preset,
phrasing, rhythm, and take number. You can reopen **Part** from the
arrangement or the piano roll after selecting a generated clip.

**Write It Again** uses the current take and harmony. **Another Take**
chooses the next seed. **Keep This One** keeps the notes as a regular
MIDI clip. These actions are undoable. The two interfaces share recipe
settings, slider rendering, and the session commands that write and
store the notes.

The desktop application and the sketch share the note body, velocity bar,
resize hit area, and velocity gesture calculations. The sketch routes
Android touch drags and desktop mouse drags to the same interaction code.
Note edits use the desktop session commands and can be undone and redone.
The Android backend is pinned to a GPUI Mobile revision and brings its own
version of GPUI alongside the desktop frontend's version.

**Tracks** adds and selects melodic and drum tracks and shows their colors.
Use **Move up** or **Move down** to reorder the selected track. On Android,
**Rename** opens a system text dialog. Choose **Colour** to apply one of the
eight track palette slots shared with desktop. The selected slot is shown
in the picker and the track's clips inherit it. Use **Undo** or **Redo** to
review the change. **Lanes** on a drum track opens the
lane list, where you can add a MIDI note from 0 to 127 or rename a lane.
With MIDI listening enabled, choose **MIDI Learn** above the list and strike
a pad to find its lane or add it. Inside an expanded lane, **MIDI Learn**
changes that lane without moving hits. Cancel or leave the panel to stop waiting.
Lane changes and MIDI Learn update the device library for identifiable
drum sources. **Saved Map** applies a stored layout or the GM template
without copying notes. Undo restores the previous layout. The drum sampler
has no shared source identity and keeps its assignments in the project.
In the drum roll, **Map** lists assigned lanes followed by unmapped hits.
**Used** includes pitches from all clips on the track. **All 128** lets
you enter any MIDI note without adding a permanent lane.
New lanes open on their own page. Tap a lane name to expand its controls.
Choose **Edit in Piano Roll** to show the page containing that lane. **MIDI Note** changes the assignment
and leaves existing hits on their original pitch. **MIDI Note + Move Hits**
also moves those hits. Use the move buttons to reorder lanes. Selecting a
generation role transfers it from its previous lane. Tap a checked role to
clear it. Removing a lane leaves its recorded hits in the clip. The drum roll and lane list provide page controls for larger kits.
Undo and Redo on these screens cover the edits. **Sound** switches
the selected track's built-in instrument. **Parameters** uses Auris's
parameter descriptors to show switches, choices, and value bars. Tap a
choice field to open a scrollable menu at the current selection. Cancel or
use Android Back to dismiss the menu without editing. Tap the bar to set a
continuous value. The same parameter curves, stepped values,
and formatting are used on desktop. **Save** writes the track, instrument,
and parameter changes together with the notes.

Open **Sound** → **SoundFonts** → **Import SoundFont** and choose an
`.sf2` file in the Android file picker. Expand the font and bank, then
tap a preset to apply it to the selected track. The piano keys and drum
lanes can audition it from **Roll**. The app keeps one copy on its
SoundFonts shelf. A sketch stores the font reference, bank and patch
using the desktop project format. It can reopen after the original
download or document is removed. If a font on the shelf is unavailable,
the sketch opens and its affected track stays silent until the font is
imported again or a different sound is chosen. SoundFonts are installed
separately from the APK. [Android file selection](https://developer.android.com/training/data-storage/shared/documents-files#open-file)

**Mixer** on the Tracks tab adjusts the selected track's volume, pan, mute,
and solo. **Master** switches to the master bus. Open **Effects** on
either strip to add, bypass, reorder or remove a built-in effect. Select
an effect to open its parameters. The desktop and sketch share the control
type, slider face, parameter ranges, and value formatting. Drag a slider
to preview the value and release to apply it as one undoable edit.
The track and master meters use the same dBFS scale and audio engine
readings as the desktop. A clip indicator stays lit until you tap
**Clear clip indicators**.

The Android **Agent** panel runs the same background model worker as the
desktop. Choose a provider and a model, then enter a message in the composer.
For Ollama, enter a server URL reachable from the device. The OpenAI-compatible
relay has a separate endpoint and credential. The current permission policy
applies to project inspection, note reads and edits across providers.

### Copy credits for section exports

Choose section export and the output format, then select **Copy draft credits by file**
in the export review. Desktop and Android use the same filenames, including suffixes
for repeated labels. The list omits files without recorded credits or review flags.
A voice change after synthesis does not change the attribution of an existing take.
A take can include leading silence, and effects can extend beyond a clip. Listen to
each file and check its source terms before publishing.

### Save an original audio attachment

Open an audio attachment in the agent composer, conversation history or
AI Workshop. In the player, choose **Save original audio…** and pick a
destination in Android's file picker. This copies the original bytes,
including the original channels, sample rate and metadata. Preview volume,
mute and playback position do not change the saved file. Cancel the picker
to leave without saving.

This local action does not send audio to a provider or give a model a file
path. Generated auditions and analysis previews have no original attachment
to save. The desktop Python and Node.js script runner is not bundled on Android.

Open the agent settings and select **Show configured rules only** to review
explicit grants and denials. The filter does not change the active policy.
For `export_audio_attachment`, choose **Deny** to block requests or **Ask every
time** to restore one-time approval. Android rejects a persistent grant for
this operation even when entered with `/allow`.

An agent can separately request `export_audio_attachment` for an existing
attachment ID. Android asks each time, even with automatic approval enabled.
Read-only and plan modes refuse the copy. The app chooses a temporary name
inside the current project workspace and returns a relative path, byte count
and SHA-256 digest. This step does not upload the recording or transcribe it.

Re-exporting the same attachment, expiry or conversation shutdown removes the
temporary file. Save As and folder copies can retain it.

### Review the workspace before sharing a ZIP

Android excludes the workspace by default from both ZIP export and ZIP sharing.
If the workspace contains files, tap **Workspace · Excluded** to switch to **Workspace · Included** and send its contents
at export time, including any temporary copies and notes. The choice applies to
one ZIP only. Review the files first, especially after a crash. Audio imported
into the song and saved singer takes are still collected as project assets.
Voice banks and VOICEVOX connections have separate controls.

### Generation notifications

Allow notifications in Android to follow a composition while another app is
open. Agent progress shows its current phase and number of completed tool
calls. Workshop progress uses the same stage labels as the candidate cards
and includes active candidates in other conversations. Counts describe live
work and can fall as candidates finish.

A failed generation posts a separate notification that opens Auris. Return
to the relevant conversation for the error and any retry options. A stopped
turn, recovered history or a tool error that the model can recover from does
not generate this alert. The notification contains no prompt or raw provider
error. Android can still end the process under memory pressure.

### ChatGPT plan usage (preview)

In **Agent**, choose **Provider** > **ChatGPT** > **Continue with ChatGPT**.
Complete consent in the system browser on the same device, return to Auris,
then choose a model from the account's catalog. Open **ChatGPT account** to
refresh the catalog, choose a saved registration, add another account or sign
out. The browser returns to a temporary loopback listener on this device.
Keep Auris running during sign-in. The notification keeps track of the
browser callback, token exchange, account verification and model lookup.
Use the return link on the callback page or reopen Auris manually. The link
only brings the activity forward. OAuth data stays on the loopback channel.
If the browser is still on the provider page and Auris is waiting for a
callback, authorization has not reached the app. Cancel before trying again.
If Android ends the process, start again. Never share the callback URL.

Eligible requests use the selected account's [ChatGPT plan allowance](https://chatgpt.com/settings/usage).
They send conversation context and authorized tool results directly to
OpenAI. No PC, relay or API key is required for this provider. The account
must grant plan usage. A denied or expired grant cannot fall back to another
provider. Android Keystore protects the saved credentials. The project and
agent profiles contain no OAuth tokens.

The [OpenAI preview](https://developers.openai.com/siwc/token-sharing-open-source/preview-limitations)
requires streamed Responses requests with storage disabled. Audio input and
the listening tool are unavailable on this route. For a first test, open a
disposable sketch, enable manual approvals, ask for one note and verify both
denial and Undo before using an existing song.

Opening the agent or AI Workshop restores the selected ChatGPT account in
the background. The model picker waits for the current account's catalog
and keeps its search text across refreshes. If the account is signed out,
open **ChatGPT account** to sign in. The picker uses the provider's display
name while requests still use the model identifier.

Use **Reasoning effort** or `/effort` to set the model's reasoning level.
**Auto** leaves this choice to the model. The picker uses the levels in the
selected catalog entry when available. Without that information, the picker
offers the known levels and the model may reject an unsupported choice.
Re-selecting a model with a reported list resets an unsupported level to Auto.
The same preference applies to the agent and AI Workshop.

If model selection succeeds but generation fails, check the failed turn for
the stage, HTTP status and any code, parameter or request ID. The support
log records the stage and HTTP status only. When reporting a failure, omit
the prompt, provider response body, credentials and browser callback URL.

Workshop stops automatic candidate recovery for rejected requests such as
unsupported tools, invalid grants and exhausted plan allowances. A temporary
outage or an ordinary rate limit can still use bounded recovery. Check
[ChatGPT usage](https://chatgpt.com/settings/usage) for a plan limit.
For unsupported capabilities, note the rejected parameter before retrying.
See [OpenAI's recovery guidance](https://developers.openai.com/siwc/token-sharing-open-source/errors-and-recovery).

On the Android 14 x86-64 emulator, a local Ollama-compatible fixture asked
to inspect the project, read its notes, and insert a note. The sketch stayed
unchanged after denial. After approval, the note was saved and then removed
with Undo. The emulator also saved and reopened volume, pan, mute, and solo
changes made in the mixer.

The desktop probe uses the same piano-roll view and editor with Auris's
vendored GPUI 0.2.2 on Windows and macOS. It opens a separate sketch and
defaults to `target/mobile-probe/shared-desktop` for storage.

```powershell
cargo run --locked -p auris-mobile --features gpui-desktop-probe --example gpui_desktop_probe
```

Pass `-- --verify` to open the sketch, draw the initial view, and exit.

For the GPUI build on Windows, set the three SDK, NDK and JDK environment
variables above and install the Rust target with `rustup target add aarch64-linux-android`.
Run `./tools/mobile-probe/build-gpui-android.ps1 -Abi arm64-v8a` in a fresh
PowerShell session. This is the same build and APK verification used by
`.github/workflows/android.yml`. The emulator target is `x86_64-linux-android`
with `-Abi x86_64`. The workflow also runs the host editor and GPUI preview tests.

For Japanese kanji readings and pitch
accent analysis, run `./tools/fetch-dictionary.ps1` once before packaging.
The GPUI packager includes the desktop NAIST dictionary and its license
when `Dictionary/naist-jdic` exists. Pass `-DictionaryRoot` to use another
fetch destination containing the same pinned dictionary and notice.
The first launch needs about 80 MB of private storage to extract it.
Without these assets the editor still accepts explicit kana readings.

**Projects → About Auris Studio** shows the build, audio status and app files
directory. The notice list comes from the packaged files under `licenses/`,
the optional dictionary license and any supplied VST3 notices. Supply plain
UTF-8 text. Select a filename to read it offline. Back returns to the list.

To run the two build steps separately, set the target-specific compiler
and linker variables above first. Also point `CXX_$ccKey` at `clang++.exe`
and set `CXXFLAGS_$ccKey` to the same target flag as `CFLAGS_$ccKey`.

```powershell
cargo build --locked -p auris-mobile --features gpui-experiment --target $target
./tools/mobile-probe/package-android.ps1 -Gpui -Abi $abi -NativeLibrary "target/$target/debug/libauris_mobile.so"
adb install -r "target/mobile-probe/apk/AurisGpui-$abi.apk"
```

Build ARM64 with downloads enabled for the pinned ONNX Runtime archive.
An offline first build can compile but fail to link the drum worker. On x86
Android hosts translating ARM64, ONNX Runtime 1.31 can crash in its ARM CPU
topology probe before the activity starts. The editor and worker report that
probe as unavailable on these hosts. Native ARM64 devices still run the probe.
Recheck this workaround when updating the runtime.

The GPUI packager takes the numeric release version from `[workspace.package]` in
the root Cargo manifest. It uses `major * 1_000_000 + minor * 1_000 + patch` for
Android's version code, with three digits each for minor and patch. It converts
the desktop small icon's Au path into an Android vector at packaging time. The
launcher and the system splash screen share that adaptive icon. Packaging
strips unneeded symbols from the staged editor and worker. Keep the matching
Cargo outputs for symbolication.

The Android 14 emulator passed piano-roll editing, AAudio playback,
backgrounding, and reopening a saved sketch with native x86-64 and translated
ARM64, using Vulkan on the host GPU (`-gpu host`). The x86-64 build also
added melodic and drum tracks, switched to Synth Lead, and saved its waveform
and detune. The translated ARM64 build reopened those values, changed them,
and reopened the resulting sketch. With this emulator's
SwiftShader, Vulkan aborted during shader initialization and OpenGL ES
reported no compute workgroups. Physical-device GPU compatibility and audio
latency still need testing.

### Checking and normalizing a mix

Open **Tracks → Problems** to check the score and sound. Both GPUI editors
wait four seconds after an edit before checking an idle mix automatically.
Android remembers the switch across launches and suspends automatic checks
when the app loses focus. Use **Check the sound** for hosted plugins.

**Fix all obvious** skips normalization. Choose **Fix** on a mix warning
to request it explicitly. Both GPUI editors measure the mix on a worker,
including a pass with the master limiter bypassed when applicable. They
render the proposed changes before committing the fader and limiter settings
as one undo step. An edit, a different session or an interrupted render
invalidates the result. Android's **Cancel** button stops the pending fix.

### Note-roll video

**Projects → Export Video** previews the note roll at the current playhead and
saves an MP4 through the Android document picker. The desktop and Android
use the same score, frame renderer, preview, size and frame-rate choices,
colouring modes and presets, overlay switches, and numeric style controls.
The preview stays on screen as the settings scroll on Android. The colour
picker offers hue, saturation, brightness and hexadecimal entry through the
system keyboard. **Choose Image** imports a PNG, JPEG or WebP into app storage
so the background can still be used after the source file moves. Android uses
the system's AVC and AAC encoders and MP4 muxer. The mix is encoded as 48 kHz
stereo audio. Encoder limits depend on the device and the selected size
and frame rate. Cancelling a render leaves previously saved files intact.

The Android 14 emulator running the ARM64 build exported 1280 × 720
landscape and 1080 × 1920 portrait MP4s at 24 fps with chords, tempo and a
Japanese subtitle. The decoded soundtracks were silent before and after the
mix. A 44.1 kHz project rendered to a 48 kHz soundtrack in both sizes.
An imported PNG remained available after removing its source and restarting
the editor. A second export retained the darkened image and a Japanese
subtitle set to a custom hexadecimal colour.

### Import CLAP plugins

Open **Sound** or **Effects → Add Effect** and choose **Import CLAP…**.
Use the Android document picker to select a `.clap` or `.so` library built
for Android and the app's ABI. The GPUI APK contains the host. The file you
choose supplies native code that runs inside Auris.

Auris keeps a private copy for future sessions. **Sound** lists its
instruments and **Add Effect** lists its effects, with the same controls as
other hosted plugins. Import leaves the current instrument and effects in
place, and makes a previously unavailable matching plugin usable. Two
libraries with the same CLAP ID cannot be installed together.

An import belongs to the app. New and reopened projects can use it, and each
new AI Workshop candidate picks up the installed libraries when it starts.
Ask for an instrument by its plugin name. The agent can search by name or
filter by the `clap` source and assign the returned sound to a track.
Effects stay in the effects list. Importing a plugin does not change an
existing arrangement or force the composer to choose it.

Project files keep their saved CLAP references and state. Android can resolve
an existing desktop reference through the CLAP ID of an imported library.
On desktop, Auris can match the same ID and kind in the configured plugin
folders. A project or ZIP contains the reference and state so the receiving
installation can use its own copy of the plugin.

### Packaged VST3 plugins

Use `-Vst3Plugin` to supply a VST3 module compiled for the Android NDK and
the APK's ABI. Pass the native shared library itself. The packager verifies
the required module entry, exit and factory exports. Include redistribution
notices using `-Vst3Notice`.

VST3 instruments and effects use the existing **Sound**, **Effects** and
**Parameters** panels on Android. A matching package class ID lets an imported
desktop project use the Android module while retaining its saved desktop
library reference and VST3 state. The available controls come from the
plugin's parameter interface. Native plugin windows are currently desktop-only.

When a desktop opens a project that names a VST3 module from the Android APK,
it looks for the same VST3 class ID and plugin kind in its standard VST3
locations and in the folders configured in Auris. It tries the corresponding
library filename first and can also use a uniquely matching renamed library.
The project retains the Android library reference and its saved VST3 state.
Missing or ambiguous matches leave the track silent or the insert bypassed.

In the ARM64 build running through Android 14 emulator translation, a test
tone instrument and gain insert produced the same 48 kHz WAV as Windows.
The gain's initial setting was stored exclusively in the VST3 state payload.
After edits to both plugins on Android, the ZIP reopened on Windows with
the original library paths and rendered the same edited WAV as Android.

For the reverse check, both VST3 plugins were selected and edited on Android.
Windows rendered the exported project with both the original and renamed
libraries. Both 48 kHz WAVs matched the Android export byte for byte. Saving
on Windows kept the Android library references and both plugins' VST3 state.

## Session ownership

A single executor thread owns the native session. The Android view sends
edits to it and paints the resulting note and transport state. The engine
drives audio through AAudio. Playback and recording run in the foreground only.
The GPUI editor keeps the screen awake while the transport runs, including
during a recording count-in. Monitoring an input or auditioning a note alone
leaves the screen timeout unchanged. Leaving the foreground stops transport,
releases audio focus and suspends output. Returning to the editor leaves
playback stopped until the user starts it again. [Android audio focus](https://developer.android.com/media/optimize/audio-focus)

The native editor tests exercise note bounds, add/remove, undo/redo, project
round-tripping, and WAV output across bars after a tempo change. They also
open a sketch saved with the earlier one-bar layout, and add, switch,
revoice, undo and delete drum and synth tracks, and measure how volume,
pan, mute, solo and a bypassed effect change the rendered WAV.

On an Android 14 emulator in airplane mode, touch input, undo and redo,
AAudio playback, background save, and both document-picker exports passed.
For the one-bar editor, the x86-64 build and the ARM64 build running through
the emulator's translation produced byte-identical WAVs with 96,000 stereo
frames at 48 kHz and 24 bits. The Windows CLI opened the exported project.
The multi-bar editor reopened a sketch from the one-bar version, added a
note in bar two, and saved the result at 90 BPM. Playback reached the
second bar and WAV export included both bars, totaling 256,000 frames at
48 kHz.

Physical-device audio latency remains unmeasured.

## Offline singing probe

In the GPUI editor, open **Tracks → New Singer Track**. Its **Sound** tab
offers the voice, speaker and take controls. Use **Choose Voice → Import
Voice Folder** to copy a complete DiffSinger or LeapSinger bank from
Android's files. For DiffSinger, select the folder containing `dsconfig.yaml`
and its model files. Imported banks live in the app's private voice library.

Use **Import Voice Folder into Project** in the voice menu when a song needs
to travel with its voice. It selects the imported bank for the track and
copies its complete folder under the project. Save As, Export Folder and
Export ZIP carry that copy, including the vocoder and any separate model
data. The desktop voice menu offers the same command and can open the
unpacked project on another computer.

Add notes in **Roll**, then select one to edit its lyric, or select a phrase
to write lyrics across its notes. Kana uses the built-in pronunciation
table. Voices that accept hand-written phonemes also offer **Edit Phonemes**.
Return to **Sound → Sing** to render the take. Rendering runs in the
background. Cancellation waits for the current inference step to return
and keeps the preceding take.

The Android session probe also runs the same singer commands as the desktop.
It makes a three-note singer track, chooses a locally staged DiffSinger voice,
renders a take on the CPU, saves and reopens it, and checks that the resulting
WAV contains finite, audible samples. The report includes model load and
render times and the process's peak resident memory.

Build the ARM64 probe with the toolchain variables from above and provide a
complete DiffSinger voicebank including its vocoder. The
[OpenCpop deployment at revision 3d85f7f](https://huggingface.co/spaces/SJTU/diffsinger-webui/tree/3d85f7ff2964a75cf79a25c2109dab93b4b84739/models/OpenCpop)
contains the files used in the reference check.

```powershell
$syslib = Join-Path $env:ANDROID_NDK_HOME 'toolchains/llvm/prebuilt/windows-x86_64/sysroot/usr/lib/aarch64-linux-android/29'
cargo rustc --locked -p auris-session --example mobile_probe_android --target aarch64-linux-android -- -L $syslib
./tools/mobile-probe/package-android.ps1 -Abi arm64-v8a -NativeLibrary 'target/aarch64-linux-android/debug/examples/libmobile_probe_android.so'
adb install -r 'target/mobile-probe/apk/AurisMobileProbe-arm64-v8a.apk'

$voiceFolder = 'C:/path/to/complete/voicebank'
adb shell mkdir -p /data/local/tmp/auris-voice-test
adb push $voiceFolder /data/local/tmp/auris-voice-test/TestVoice
adb shell run-as org.auris.probe mkdir -p files/Voices
adb shell 'tar -C /data/local/tmp/auris-voice-test -cf - TestVoice | run-as org.auris.probe tar -C files/Voices -xf -'
adb shell am start -n org.auris.probe/.MainActivity --ez sing true --ez run true
adb logcat -s AurisMobileProbe
```

The model is separate from the APK. Turn off the device's data and Wi-Fi
connections before starting the probe to reproduce the offline check.

The 498 MiB OpenCpop deployment completed the opt-in trained-model test on
an Android 14 x86-64 emulator with no active network. With ONNX Runtime 1.31.0,
the CPU generated 87,040 mono samples at 44.1 kHz. The three notes were each
within half a cent of the written pitch. The process took 86.65 seconds to
load the model and synthesize the phrase, with a peak RSS of about 539 MiB.

The ARM64 probe APK on the same emulator, using ARM instruction translation,
saved and reopened a singer take with 61,440 mono samples at 44.1 kHz. The
saved WAV matched the SHA-256 written in the project. Model load took 94.245
seconds, the render and take landing took 1,143.111 seconds, and peak RSS was
about 744 MiB.
