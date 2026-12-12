# Auris Studio — working notes

A digital audio workstation written in Rust, with a [gpui](https://crates.io/crates/gpui) UI.

## Build environment

GPUI enables **`runtime_shaders`**, which compiles the Metal shaders
through the Metal framework at start-up instead of at build time. The build-time path shells
out to `xcrun metal`, which lives inside Xcode
(`Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/bin/metal`) and is
therefore unreachable when `xcode-select -p` points at `/Library/Developer/CommandLineTools`.

Keep the feature even on a machine where Xcode *is* selected. It costs a one-off shader
compile at start-up and in exchange the project builds with nothing but the Command Line
Tools, which is worth far more than those milliseconds.

## Platforms

macOS and Windows both run the desktop application, and CI builds the whole workspace on both.
A pull request only lints Windows; its tests run on main, so dispatch CI on the branch before
merging Windows-specific work (`docs/build-performance.md` has the split).
Development happens on macOS, so the Windows-only paths are the ones that rot; the rules that
keep them alive:

* **Never name a platform key.** gpui's `Modifiers::platform` is ⌘ on macOS and the *Windows
  key* on Windows, which the shell claims first. Read `Modifiers::secondary()`, and write
  `secondary-` in a keystroke, never `cmd-`.
* **Decide with `cfg!`, not `#[cfg]`,** wherever it is a choice rather than an API that only
  exists on one platform. Both arms then compile and their tests run everywhere, which is the
  only reason the Windows menu bar can be checked from a Mac.
* **The keystroke a user sees is not the keystroke that is stored.** `secondary-s` is stored;
  `actions::normalise_keystroke` turns it into what the keyboard reports, for comparing, and
  `actions::menu_keystroke` into ⌘S or Ctrl+S, for reading.
* **Windows sets no locale variables, and neither does Finder.** `Language::from_system`
  is what makes a Japanese Windows install, and the Mac application opened from Finder rather
  than a terminal, come up in Japanese.

The plugin hosts use Windows 0.62 bindings. Windows runs `auris-gpu` on Vulkan.

## The vendored synthesiser

`rustysynth` is a **fork**, kept in `vendor/rustysynth` and excluded from the workspace so that
`--workspace` does not hold somebody else's code to this project's lints and doc rules. The
published crate discards a SoundFont's modulator lists, which left the shipped font's pianos
playing through a filter nothing ever opened — twenty decibels down, and *falling* as the note was
struck harder. `vendor/rustysynth/README.md` is the account: what was added, what was deliberately
left out, and the measurement.

Its own tests run from its own directory, and CI runs them there too, on both platforms — the
fork's changes are not reachable from `--workspace`, so nothing else would. Two of the upstream
ones are `#[ignore]`d: they want SoundFont files the published crate does not ship, and a suite
with two permanent failures cannot gate anything.

The same holds for `vendor/vst3-host`, whose single-owner realtime path is the reason that fork
exists and is covered by its own tests rather than by anything in `crates/`.

## Layout

The rules below are the short form, kept here because they are needed on every task and a page
that has to be opened is a page that gets guessed at instead. The *account* — why each boundary is
where it is, the two threads, the realtime contract — is `auris_session::guide`, and that is where
it gets edited first: when the two disagree, the guide is right and this is stale.

```
Cargo.toml               virtual manifest; `default-members` points at the desktop app
vendor/rustysynth        somebody else's crate, forked — see its README; excluded from the workspace
vendor/vst3-host         VST3 host bindings, forked for a single-owner realtime path — see README-AURIS.md
vendor/gpui              GPUI 0.2.2 without its examples, patched in for how text is measured at
                         widths narrower than a character — see README-AURIS.md
                         and for a `core-foundation` pin MIDI input could not share
vendor/gpui_media        gpui_media 0.2.2 with that same pin loosened — see README-AURIS.md
crates/auris-core        types, music theory, plugin traits, project model — no local dependencies
crates/auris-dsp         effects and DSP primitives
crates/auris-synth       built-in chiptune instruments; depends on auris-dsp
crates/auris-sampler     sample playback: one sampler that plays a SoundFont or the project's
                         own recordings, its font and sample banks, and the drum sampler;
                         depends on auris-dsp
crates/auris-singer      singing-voice synthesis: DiffSinger, LeapSinger and VOICEVOX offline;
                         depends on auris-core and auris-vocal
crates/auris-clap        hosting of third-party CLAP plugins; depends on auris-core only
crates/auris-vst3        hosting of third-party VST3 plugins; depends on auris-core only
crates/auris-engine      render graph, transport, cpal in and out, offline renderer
crates/auris-io          audio file import/export, project save/load
crates/auris-video       note-roll videos: frames drawn in software, encoded by an installed
                         ffmpeg (never bundled); depends on auris-core only
crates/auris-gpu         optional wgpu compute for offline analysis
crates/auris-onnx        the one ONNX Runtime environment the process may build, used by
                         auris-singer; depends on ort only
crates/auris-analysis    offline music recognition: written chords and sung melodies, by DSP
crates/auris-compose     phrase-level automatic composition: one clip over the document's
                         harmony; depends on auris-core only
crates/auris-vocal       singing: lyrics to IPA phonemes, notes to voice-model frames;
                         depends on auris-core only
crates/auris-i18n        interface text in every language: `locales/<tag>.toml`, compiled in by
                         atelier-i18n's generator; no local dependencies
crates/auris-session     headless session: the document, the engine, every command
crates/auris-toolbox     the session's commands as tools for a language model;
                         shared by auris-mcp and auris-agent
crates/auris-agent       the model client (Ollama, OpenAI-compatible, Claude Code, Codex) as a
                         library the desktop runs on a background worker; not a binary
crates/auris-gpui        desktop frontend (binary `auris-studio`)
crates/auris-cli         command line frontend (binary `auris`)
crates/auris-mcp         Model Context Protocol frontend (binary `auris-mcp`)
crates/auris-update-helper  the small process that replaces the installed binary once the
                         application has exited (binary `auris-update-helper`); not a frontend,
                         and not in `default-members`
```

Dependency direction is strictly downhill and the frontend boundary matters:

* Nothing at or below `auris-session` may name a UI toolkit.
* `auris-engine` may not name `auris-dsp`, `auris-synth` or `auris-sampler`; it drives plugins
  through the `auris-core` traits only.
* Music theory (`auris_core::theory` — keys, scales, chords, roman numerals) lives in `auris-core`
  because the document holds a key and a chord progression, and the document model may not name a
  crate above it. `auris-compose` re-exports the module, so `crate::theory::…` still resolves there.
  It is the composer's vocabulary, not the composer's property.
* Both instrument crates take their primitives from `auris-dsp`, not their effects. `auris_dsp::Adsr`
  is the one that matters: the built-in voices and the sampler's per-note fade are the same
  generator, so an attack of five milliseconds means the same thing on both.
* A hosted CLAP plugin is **two objects**, because CLAP's main-thread/audio-thread split is the
  same one Auris already has. `auris_clap::ClapPlugin` is not `Send` and answers questions; the
  `ClapEffect` it hands out is `Send`, implements `auris_core::Effect`, and is the only half the
  graph ever sees. `auris-engine` therefore needs no CLAP dependency and does not have one. A
  hosted plugin cannot go through `PluginRegistry`, whose factory is `Fn() -> Box<dyn Effect>`
  and so cannot produce the main-thread half as well: the session places it instead.
* Sample data cannot travel through a `PluginState`, which is a map of `f32`. `auris-sampler`
  therefore keeps a `SoundFontBank` and a `SampleBank` that the session owns and the registry's
  factory closure captures; a track names a sound by font id, bank and patch, or by the audio
  sources its map of recordings plays, never by position.
* A frontend depends on `auris-session`, its own transport or toolkit, and the presentation
  crate for its *reader*; nothing else in the workspace. There are two presentation crates for
  the two kinds of reader: `auris-i18n` is every word said to a person, `auris-toolbox` every
  word said to a model — tool names, descriptions, schemas and the work behind them, in English,
  since neither protocol has a language field. The window is the only reader `auris-i18n`
  answers in a chosen language; the CLI links it and holds it to `Language::English`, because a
  Windows console on another code page turns Japanese into mojibake and a pipe into a tool that
  assumes ASCII does worse — see the constant's own doc comment in `auris-cli`. `auris-mcp` and
  `auris-agent` both take the toolbox, which is what keeps the tool called `compose` identical
  at both doors; each keeps its transport to itself (`rmcp`+`tokio`, `rig`+`tokio`). The
  desktop is the one frontend that also links `auris-agent`, because the agent door is a
  library the window runs on a background worker rather than a program of its own. A frontend
  naming `auris-engine`, `auris-core` or `auris-io` means logic that belongs in the session
  layer has leaked upward — move it down instead of adding the dependency.

New work that is a *command* (anything a user could ask for) goes in `auris-session` so every
frontend gets it. New work that is *presentation* stays in the frontend.

## The project folder

A project is a folder holding `MySong.auris` and an `Audio/` directory, and `Session::save_as`
creates it — choosing `MySong.auris` writes `MySong/MySong.auris`. The invariant that makes the
whole thing work is **one folder, one project**: two documents in one folder would share its
`Audio/`, and Save As would leave both pointing at the same files.

* An asset reference is an `AssetPath`, not a path. `Inside` is relative to the folder so the
  folder can be moved; `External` is absolute because nothing else would find it. `Inside` paths
  are stored with `/` separators on every platform — `Audio\kick.wav` is a *file called that* on
  a Mac, and a Windows-saved project would open there with silent tracks.
* Which one an asset gets is **policy**. Imported audio is copied in; a SoundFont is a library
  shared by every project, so no project takes a copy. Importing one places it *once* on the
  application's shelf — `SoundFonts/` beside `soundfonts.json`, a hard link where possible — and
  the document names that file, never the downloads folder it was picked from.
  `Session::collect_assets` is the opt-in that copies the fonts into the project too, for archiving.
* Never `Path::join` a stored relative path — an absolute one would discard the folder.
  `AssetPath::resolve` rebuilds it component by component for exactly that reason.
* `Workspace/` is where agents read and write without asking: a file tool given a path relative
  to it is checked by `Session::resolve_workspace_path` and skips the permission prompt. Nothing in
  the document points into it (loading from it copies into `Audio/`), but Save As and recovery
  carry it with the folder.
* A file that has moved is searched for by name and confirmed by size, and what is found is
  written back into the document. Missing assets are reported, never fatal: the project opens
  with that one track silent. The report is a `MissingAsset` — which file, audio or SoundFont, and
  the tracks that play it — and a font no track plays is not in it.
* Opening tolerates silence; **exporting does not**. A render writes an unplayable track as
  silence and succeeds, so `auris render` and `auris video` ask `Session::silent_tracks` first and
  refuse without `--allow-silent`, and the window asks before it opens the file dialog.

Bump `Project::FORMAT_VERSION` whenever an older build could *misread* a newer file, and carry the
other direction with `serde(default)`. A new field carries backwards on a default; a new *variant*
of a stored enum does not, and is a bump. What the number is today, and why each bump happened, is
the constant's own doc comment — read it there rather than copying it here, where it would be wrong
by the next one.

## The score does not change; the performer does

What a saved file guarantees across builds is the **text**: notes typed, edited or frozen, with
every random choice pinned by a seed the file carries. Everything that *performs* the text —
instruments, effects, the composer when asked to write again — is code, and code improves; a seed
names a take within a build, not an archival format, and freezing is how a take is kept. Two
corollaries hold: never keep an old algorithm around to reproduce an old result, and never rewrite
a clip implicitly — regeneration is always a command aimed at the clip. The full three-clause
contract is in `auris_session::guide` under "Clips that write themselves".

## Conventions

* Comments, documentation and the README are written in English.
* Every public item carries a doc comment (`#![warn(missing_docs)]` is on in each crate). CI
  builds the docs with warnings denied, so a link that does not resolve fails the build too — a
  doc comment naming a private item wants backticks, not brackets.
* The workspace has no root crate, so the account of how the crates fit together is
  `auris_session::guide`. That is the only crate depending on every other, and so the only place
  intra-doc links to them all resolve. Anything about the system as a whole belongs there.
* Run `cargo fmt --all` and `cargo clippy --workspace --all-targets` before committing.
* DSP code lives behind unit tests that assert on numbers (levels, frequencies, lengths)
  rather than on "it runs".
* **The window is testable.** `auris_gpui::harness` opens the whole application with no display,
  no GPU and no audio device behind it, and drives it from `cargo test` — real keymap, real view
  tree, real session. A gesture is made as a gesture (press, move, release) and the document is
  asked what happened. `docs/development.md` has the account; the two limits are that nothing may
  assert on a pixel (`NoopTextSystem` gives every glyph the same metrics and the scene is thrown
  away) and that the transport is invisible (`is_playing` and the playhead are atomics the audio
  thread writes, and there is no audio thread). The second is why a decision still belongs in a
  free function even when a window test could nearly reach it.
* `cargo test -p auris-gpui --bins`. That crate is a binary, so `--lib` finds no target.

## Realtime rules

`Instrument::process` and `Effect::process` run on the CoreAudio callback thread. No
allocation, locking, blocking or I/O in those paths. Anything expensive goes in `prepare`,
which the engine calls from a normal thread. The engine communicates with the audio thread
through a bounded command channel and hands over ownership of pre-built graphs; the audio
thread returns replaced graphs down a second channel so they are dropped off the RT thread.

## Commands

```bash
cargo run                                   # launch the DAW (default-members)
cargo run -p auris-cli -- help              # the command line frontend

cargo test --workspace                      # all tests
cargo clippy --workspace --all-targets      # lints
cargo doc --workspace --no-deps --open      # the API documentation
uv run tools/eval/music.py renders/ --json scores.json   # learned aesthetic scores (see docs/evaluation.md)

```

Before and after touching a writer or an audio constant, run the measuring instruments —
`docs/evaluation.md` is the account of what they read and how to use the baseline diff. They
are dev tooling only; no release build carries them.
