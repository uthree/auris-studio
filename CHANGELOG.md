# Changelog

Auris Studio is at `0.x`. **Nothing is stable there** — the project file format, the
configuration files, the key binding ids and every public API may change in any release, without
a migration path. The version number is the promise, and `0` is the promise that there is none.

The release workflow reads the section whose heading matches the tag, so the headings are the
format rather than a convention: `## <version> — <date>`.

## 0.33.0 — 2027-01-01

**Atelier Glass card UI alignment and refreshed Crystal Halo Orbit app icons, hosted VST3
instrument parameter editing in `plugin_state`, shared desktop/Android MIDI chord entry and
live session telemetry, and major Android accessibility, settings, and singing workflow
improvements.** Auris Studio refreshes its app iconography and aligns the desktop workspace,
editors, plugin windows, and auxiliary windows with Atelier's Glass card design; extends the
agent/MCP `plugin_state` tool to inspect and edit hosted VST3 instruments alongside CLAP
plugins; extracts shared session helpers for live MIDI chord entry, input peak metering,
playhead timing readouts, tuning warnings, voice scan progress, bilingual settings search, and
DiffSinger setup; and brings 48 dp touch targets, drag-to-reorder tracks, stacked MIDI
controller lanes, AI Workshop personalization editing, and refined native dialog/shortcut
handling to Android.

### Desktop UI and branding

* **Atelier Glass card alignment and Crystal Halo Orbit icons**: updates Atelier assets,
  refreshes the Crystal Halo Orbit app icons (`.svg`, `.icns`, `.ico`, `.png`, and title-bar
  icon) and aligns workspace chrome, arrangement, mixer, editors, plugin windows, and auxiliary,
  workshop, rhythm, and issue report windows with Atelier's Glass card design while removing
  square background bleed at rounded card corners (`#532`).

### Agent and hosted plugins

* **Hosted VST3 instrument support in `plugin_state`**: extends `plugin_state` in `auris-session`
  and `auris-toolbox` to inspect and edit parameters of hosted VST3 instruments in addition to
  CLAP plugins, backed by external VST3/CLAP round-trip smoke test coverage (`#533`).

### Shared desktop and Android workflows

* **Live MIDI chord display and keyboard chord entry**: shares live MIDI chord recognition and
  entry helpers across desktop and Android (`auris_session::midi_chord`), displaying held MIDI
  chords in the Android transport without interfering with editable position text and filling
  the chord editor directly from a MIDI keyboard (`#528`).
* **Shared metering, playhead timing, tuning warnings, and voice scan status**: shares input peak
  metering with armed channel levels and latched clipping indicators/reset, live playhead tempo,
  meter, and chord readouts with active timing edits during playback, tuning warnings and
  semitone-only instrument badges, compact track status and solo dimming, piano roll curve
  visibility and data markers, and voice range scan progress and skipped-speaker reporting
  (`#457`, `#458`).
* **Shared settings search, singing setup, and performance help**: shares bilingual settings
  search matching with live Android IME filtering (`#525`), unifies DiffSinger setup sections
  and field labels while allowing bank registration and folder reselection from Android settings
  (`#508`), shares performance help while collapsing Android processor choices around their
  current value (`#514`), and adds local AI Workshop personalization editing to Android settings
  and Agent preferences (`#522`).

### Android editor parity, accessibility, and fixes

* **Accessibility and adaptive layouts**: enlarges standard Android touch targets to 48 dp,
  adapts editor navigation and short track headers to large system text scales (`#529`), scales
  signal-flow mixer controls, song lane labels, and MIDI event rows, and improves TalkBack
  descriptions (`#457`, `#458`).
* **Arrangement, piano roll, singing, and windowing fixes**: adds drag-to-reorder track headers
  with edge scrolling, stacked bend/MIDI controller lanes, and preserved split-pane scroll
  positions (`#457`, `#458`), preserves completed voice range measurements when cancelling or
  leaving the voice finder (`#457`, `#458`), allows single VVM removal from an inactive Android
  VOICEVOX CORE library missing its dictionary (`#531`), routes split mixer shortcuts to the
  visible focused arrangement pane (`#515`), and redraws resized Android surfaces behind native
  dialogs without restoring focus (`#516`).

## 0.32.0 — 2026-12-30

**Prism wavetable/spectral synthesizer with a dedicated GPUI editor, five new studio DSP effects
(including SADIE II HRTF 3D spatializer), Harmonizer/Arpeggiator/Note Repeat/Legato performance
stages, expanded chord lane notation with live MIDI keyboard chord readout and entry, VOICEVOX
0.27 singing tension curves, dry rock guitar presets, and major Android editor parity.** Auris
Studio gains a flagship wavetable and spectral synthesizer with lock-free patch updates and a
full visual modulation/wavetable editor; adds Multiband Comp (OTT), Hyper Dimension, Phaser,
Flanger, and SADIE II HRTF binaural 3D spatialization; introduces four clip performance stages
with clarified labels and bypassed-slot preservation; expands stored chord notation and adds live
MIDI chord entry in the transport LCD; adds VOICEVOX 0.27 tension curves and relaxed DTM music
linting; and brings 24 live mixer effect displays, ordered performance editing, and broad
accessibility and singing setup improvements to Android.

### New instruments, DSP effects, and guitar realism

* **Prism wavetable/spectral synthesizer and dedicated GPUI editor**: adds `Prism`
  (`auris.synth.prism`) with dual wavetable oscillators, warp modes, FFT spectral warp, dual
  multi-mode filters, MSEG/LFO modulation matrix, an 8-slot built-in FX rack, custom WAV wavetable
  import, 10 factory presets, lock-free runtime patch updates and realtime telemetry, agent
  `plugin_state` support, and a dedicated GPUI editor (`#506`).
* **Five new studio DSP effects**: adds `Multiband Comp (OTT)` (`auris.fx.multiband`),
  `Hyper Dimension` (`auris.fx.dimension`), `Phaser` (`auris.fx.phaser`), and `Flanger`
  (`auris.fx.flanger`) (`#506`) alongside the `SADIE II` HRTF binaural 3D spatializer
  (`auris.fx.spatial3d`) (`#490`), all with complete Japanese translations in `auris-i18n`
  (`#490`, `#502`).
* **Dry rock guitar presets and tighter palm mutes**: models humbucker coil spacing and palm
  pressure for three dry rock guitar presets, tightening palm mutes under amp distortion and
  damping repicked strings (`#505`).

### Performance stages and score expression

* **Harmonizer, Arpeggiator, Note Repeat, and Legato**: adds three new clip performance stages —
  `Harmonize`, `Arpeggiate`, and `NoteRepeat` — with desktop/Android UI, clarified Japanese and
  English parameter labels, and agent tooling (`#502`), and replaces the harmonic `Pedal` stage
  with `Legato` (note-length extension without generating CC64) while automatically stripping
  removed `pedal` slots when opening pre-v47 files (`#520`).
* **Bypassed slot preservation and inspector toggle fix**: preserves bypassed performance slots
  and stable slot IDs when editing active stages on desktop and Android (`#495`), and stops
  mouse-down propagation on inspector performance and effect slot toggle buttons so toggling
  bypass no longer expands or collapses the detail panel (`#518`).

### Expanded harmony notation and live MIDI chord entry

* **Broader chord lane coverage and MIDI keyboard chord readout/entry**: expands stored harmony to
  cover altered, extended, omitted-tone, quartal, and polychord notation, fixes secondary-dominant
  slash basses and bare thirteenth numeral extensions, and adds live MIDI keyboard chord readout
  in the transport LCD and chord entry (`#524`; `Project::FORMAT_VERSION` 45 → 48 across `#502`,
  `#520`, and `#524`, backward compatible with versions `27..=47`).

### Singing synthesis and music linter

* **VOICEVOX 0.27 singing tension curves**: adds VOICEVOX 0.27 tension curve synthesis and editing
  support on desktop and Android (`#475`), with clear guidance explaining when a singer can use
  tension curves (`#485`).
* **Relaxed music linter rules for real DTM arrangements**: relaxes overly strict music linter
  rules for authentic DTM layering, doubling, and idioms (`#476`).

### Desktop workflows and shared UI

* **Atelier upgrade and Ctrl+click terminal links**: upgrades `atelier` and switches the embedded
  terminal to `atelier::terminal` for Ctrl+click link support (`#469`).
* **Shared desktop and Android workflows**: respects solo routing in silent-track export warnings
  (`#491`), opens singing settings directly from an empty voice finder (`#509`), shares startup
  keyboard navigation (`#501`), audio and video export options (`#488`, `#489`), performance preset
  labels and family suggestions (`#494`), and bounded ChatGPT rejection hints (`#484`).

### Android editor parity and mobile improvements

* **Live mixer effect graphs, ordered performance editing, and singing setup**: brings 24 live
  mixer effect graphs and cards (`#465`, `#470`) and ordered performance chain editing with shared
  parameter labels (`#496`) to Android; streamlines VOICEVOX and LeapSinger voice setup, folder
  picking, import validation, and optional ONNX Runtime emulator singing tests (`#474`, `#482`,
  `#498`, `#504`, `#507`, `#510`).
* **Accessibility, typography, audio focus, and agent workflows**: keeps playback running through
  Android notification ducking (`#497`), scales chord, key, and lyrics lanes with system text size
  (`#472`, `#492`), exposes localized composer actions to accessibility services (`#500`), wraps
  long automation choices (`#493`), preserves project names on create, save as, and rename
  (`#483`), restores agent conversation model and reasoning effort (`#487`), checks selected agent
  connections from Settings (`#486`), suggests missing model replacements from Workshop ranking
  (`#503`), and refines Android localization, rulers, dialogs, search bars, permission labels, and
  host test coverage (`#466`–`#468`, `#471`, `#473`, `#477`–`#481`).

## 0.31.0 — 2026-12-27

**Complete 128-program General MIDI physical and hybrid instruments, realtime visualization GUIs
for every built-in effect and physical instrument, tempo-synced TranceGate and Granular Cloud
effects, stronger rule-based phrase generation, unified 3-D sound/drum/voice maps, desktop
completion notifications, and deeper Android editor parity.** Auris Studio now covers all 128
General MIDI bank 0 programs with sample-free built-in sounds calibrated to -23.0 LUFS; every
built-in effect and physical instrument ships with allocation-free realtime telemetry and a
dedicated visualization GUI; the rule-based composer gains typed multi-phrase schemas, foreground
avoidance and five new grooves; sound, drum kit and singer maps unify in a tabbed window with
improved acoustic clustering and automatic VOICEVOX Engine singer discovery; and desktop and
Android share more track, map, localization and agent workflows.

### Physical instruments, acoustic realism, and General MIDI coverage

* **All 128 General MIDI programs covered with built-in sounds**: adds six calibrated physical and
  hybrid instrument families — Physical Electric Piano (tine, reed, clavinet), Physical Saxophone
  (alto, tenor, soprano, baritone), Physical Organ (tonewheel B3, flue pipe, accordion, harmonica,
  cathedral reed tutti, 60s transistor combo, 90s house organ), Wavetable + 4-Op FM hybrid synth,
  Physical Percussion (PhISEM shakers/jingles, cajon, conga, claves, triangle, chimes, gran cassa),
  and Physical Folk Strings (koto, shamisen with sawari ridge, ukulele) — alongside Artcore/Botanica
  instruments, foley kit, orchestral/environmental sounds, and `Notes Only` mode for Physical Folk
  Reed (`#446`, `#447`).
* **Acoustic realism refinements**: adds plucked-string bridge preload thump, piano midrange
  aftersound with scatter beat cap, per-string bowed loop loss and fortissimo stability, hand cymbal
  choke (`cymbal_choke`) for crashes and rides in Physical Drums, tapered double-reed tonguing,
  refined handbell and glockenspiel modes, restrike damping, brass mutes, rubbed bowl, Choir
  short-tract causal interpolation, and recalibrated preset levels (`#446`, `#461`).

### New audio effects and complete visualization GUIs

* **TranceGate, GuitarCabinet, and Granular Cloud**: adds tempo-synced 16-step `TranceGate`
  (`auris.fx.trance_gate`) with eight built-in patterns, swing, gate duty, depth, and click-free
  ramps; physical speaker enclosure `GuitarCabinet` (`auris.fx.cabinet`) with cone excursion
  compression and continuous mic placement; and `GranularCloud` (`auris.fx.granular`) (`#446`,
  `#449`).
* **Realtime telemetry and visualization GUIs for every effect and physical instrument**: adds
  allocation-free `ResonanceMonitor` telemetry and dedicated plot/interactive views across all
  built-in DSP effects (including `TranceGate`), resonators, and physical instruments, with layout,
  octave-range, focus, and hit-testing fixes (`#461`).

### Rule-based composition and phrase generation

* **Richer phrase generation and five new grooves**: exposes typed `generate_phrases` schemas and
  role-based `edit_notes` vs `generate_phrases` guidance, inherits genre `PerformanceStyle` and
  default grooves, adds `foreground_clips` register-aware avoidance, fixes compound meters and
  high-density / power-chord / `break_beats` behavior, adds five new grooves (`boom-bap`,
  `jazz-swing`, `city-pop-16`, `two-beat`, `offbeat-house`) with Japanese descriptions, and bumps
  `Project::FORMAT_VERSION` 44 → 45 with recipe figure/foreground persistence (`#459`).

### Unified sound, drum, and voice maps and VOICEVOX

* **3-D drum kit map, `search_drums`, and unified tabbed map window**: adds a 3-D acoustic drum kit
  map, the `search_drums` agent tool, and unified sound/drum/voice map tabs with centered scan
  progress (`#440`).
* **Improved acoustic clustering and VOICEVOX discovery**: refines timbre, drum, and singer map
  clustering with silhouette-guided Ward cuts, spectral evolution/texture weighting, CLAP preset
  recovery, and resumable per-speaker VOICEVOX scanning, while exposing all VOICEVOX Engine singers
  automatically on connection and load (`#441`, `#448`).

### Desktop workflows, agent tooling, and bug fixes

* **Background task notifications and CLI agent improvements**: adds native desktop notifications
  when background tasks complete, lets CLI agent backends opt in to host MCP servers and skills
  (including Windows Antigravity junctions), restores director model and composer CLI per Workshop
  conversation, detects npm-installed Codex on Windows, simplifies the external agent handoff
  prompt, and fixes a `tiny-skia` assertion on narrow video export bars (`#443`, `#444`, `#445`,
  `#451`, `#452`, `#456`).

### Android editor parity and workflows

* **Shared maps, VOICEVOX management, and desktop-aligned headers**: brings shared sound/drum/voice
  map controls and live split-screen resizing to Android, shares settings and VOICEVOX models with
  AI Workshop, aligns compact track headers, solo dimming, and mute/solo selection with desktop,
  updates composer/dialog translations in place on language changes, paginates slash suggestions,
  and hardens localized workspace exports (`#450`, `#453`, `#454`).

## 0.30.0 — 2026-12-22

**SSOT parameter tooltips and piano-roll dynamics, a live MCP status bar indicator, Japanese lyric
pronunciation fixes, extended Android editing and workflows, and Atelier shared foundations.**
Built-in instruments, effects and performance processors now share single-source descriptions across
desktop hover tooltips and agent inspection; piano rolls gain a dynamic marking strip and pitch-register
velocity tilt; live MCP connections show directly in the status bar; attached MIDI references carry
Program Change and Bank Select events; Japanese vocal pronunciation and alignment improve without an
installed dictionary; Android adds track timeline zooming, gestures and workflow refinements; and
shared bridge, timeline and workspace infrastructure moves into `uthree/atelier`.

### Live MCP, agent tooling, and Japanese lyrics

* **Live MCP connection indicator**: adds heartbeat/disconnect presence tracking in `auris-mcp --live`
  and `auris-gpui::live_bridge` (excluding internal `workshop-*` subagents) with a localized status
  bar badge showing connected clients and active tool execution.
* **Japanese lyric pronunciation and alignment**: resolves kanji-derived particle readings (`は` →
  `/wa/`, `へ` → `/e/`) and compound `へは`/`へも` particles, preserves explicit word-boundary spaces
  in `analyze_lyrics`, unifies `write_lyrics` / `write_lyrics_batch` error hints with
  `unfilled_notes` and non-destructive `pronunciation_hints`, and updates agent tool guidance to use
  `edit_vocal_notes` and sung kana pronunciation in `reading`.
* **Program Change and Bank Select in MIDI references**: records channel Program Change events with
  active Bank Select MSB (`CC#0`) and LSB (`CC#32`) in attached MIDI references while keeping existing
  DAW track import behavior unchanged (`#424`).
* **On-demand agent documentation and `mixer_graph`**: adds curated `tool_help` examples and
  `related_docs` links, sharpens first-sentence tool descriptions without splitting `e.g.`/`i.e.`,
  expands `mixer_graph add_effect` parameter summaries from 16 to 24 controls with `choices` and
  `description`, clarifies original lyric spelling for video captions, and fixes preset names in
  `LIVE_MCP_INSTRUCTIONS`.

### Inspector tooltips, dynamics, and performance

* **SSOT parameter descriptions and hover tooltips**: adds `ParamDescriptor::description` across all
  performance processors, physical instruments, and all 21 built-in effects (14 in `auris-dsp` and 7
  resonators in `auris-synth`), with complete Japanese translations in `auris-i18n` and desktop
  inspector hover tooltips.
* **Piano-roll dynamic markings and pitch-register tilt**: adds score-level `DynamicMark` markings
  (`ppp`..`fff`, `sfz`, `fp`, `<`, `>`) with `roll-dynamics` strip editing, move/copy/split/join/loop/
  freeze/Undo support, optional continuous CC11 derivation, `edit_dynamics` agent tooling, and
  `Interpretation.register` velocity tilt (`Project::FORMAT_VERSION` 43 → 44, backward compatible with
  27..=43).

### Android editor and workflows

* **Extended Android track editing and controls**: adds a track timeline with shared desktop controls,
  recording inputs, synchronized section/chord/lyric lanes, playhead follow, two-finger scrolling and
  independent time/row zoom; piano-roll two-finger pitch scroll, vertical pinch zoom, one-beat loop
  clear and ruler bar-line snapping; plus drum editor, MIDI learn, split view, session recovery,
  locally installed CLAP discovery, archive/file-picker, appearance (system light/dark Glass palette),
  and VOICEVOX/DiffSinger/LeapSinger policy link improvements.

### Shared foundations (`uthree/atelier`)

* **Atelier repository rename and shared crates**: updates repository URLs from
  `uthree/design-language` to `uthree/atelier`, adopts `atelier-bridge`, `atelier::timeline`, and
  `atelier::workspace` (removing duplicated bridge, timeline, dock and tab-bar code), and adopts
  data-driven `atelier-bridge` external agent APIs with `CliPaths` migration from legacy fixed CLI
  path fields so new coding agents surface automatically across menus, settings, launchers, and AI
  Workshop.

## 0.29.0 — 2026-12-20

**A live MCP bridge with an embedded CLI agent terminal and parallel AI Workshop, an Android GPUI
editor, richer MIDI expression and note-roll video visualizers, and refined physical instruments
and singing synthesis.** External coding agents can now edit the live desktop session over
`auris-mcp --live`, run inside an embedded terminal or in parallel in the AI Workshop, and share
the Android GPUI editor with desktop. Note editing adds reusable curves, ornaments, techniques,
independent chord voices, grooves, and chord-tone glissandi, while video export gains scrolling
audio waveforms, velocity bars, pitch bend motion, and mix-driven spectrum/stereogram visualizers.

### Live MCP bridge, embedded CLI agent terminal, and AI Workshop

* **Persistent live MCP bridge (`auris-mcp --live`) and `auris mcp setup`**: connects Codex,
  Claude, Antigravity, OpenCode, and T3 Code directly to running Auris Studio windows over loopback,
  with auto-registration, stale path repair, session-scoped auto-approval for reversible edits,
  external agent launchers, and grouped `ActiveMcpBurst` version history pairs.
* **Embedded GPUI CLI terminal and multi-candidate AI Workshop**: adds a desktop `portable-pty` +
  `alacritty_terminal` panel with TrueColor, Japanese IME, geometric block elements, and drag-and-drop
  paths, alongside a parallel CLI-subagent AI Workshop with live mini-timelines, audition players,
  and a synced Composer CLI reasoning effort picker (with the director fixed at Medium).
* **Independent monospace font setting**: adds `mono_font_family` under Settings → Appearance,
  applied live to `Theme::mono_font`, `LogView`, and the embedded terminal.
* **FreeHand workflow and workshop refinements**: replaces the legacy desktop chat/workshop UI with
  the FreeHand + Auris craft harness, retains substitutions and unmet requests on Workshop candidate
  cards, withholds live tools when asking for song directions, and improves the audio-capable
  composer listening harness (disabling rock finger noise in rock-oriented genre guides).

### Android editor and shared UI

* **Android GPUI editor (`auris-mobile`)**: adds a GPUI-based Android editor sharing arrangement,
  piano roll, video export, and agent UI code with desktop.

### MIDI editing, expression, performance, and glissando

* **Curve generation and reusable gestures**: generates MIDI and automation curves from shared
  shapes (`tool_help` loads detailed operations on demand) and saves/applies reusable pitch bend and
  CC gesture patterns across notes.
* **Ornaments, techniques, independent voices, and shaping**: writes trills, tremolo, rolls, grace
  notes, and flams in a single `edit_notes` call; resolves named techniques against each
  instrument's choice list; separates selected chord tones for independent pitch and CC expression;
  and shapes dynamics, timing, and articulation with reusable grooves and previews.
* **Glissando chord steps and clip previews**: adds a `chord` step-set preset to `edit_glissando`
  and desktop/Android piano-roll menus (`Notes of the Chord` / `コードの構成音`), and draws glissando
  objects directly in timeline clip previews.
* **Performance chain and overlay UI**: unifies performance chain slots with effects, adds inline
  inspector parameter editing, and draws performance overlay notes as outlines.

### Video export visualizers

* **Waveforms, velocity, pitch bend, and mix visualizers**: adds scrolling audio track waveforms
  (`--no-audio-waveforms`), velocity bars inside notes (`--no-velocity`), vertical pitch bend
  animation (`--no-pitch-bend`), and bottom-left spectrum / bottom-right stereogram visualizers
  (`--no-spectrum`, `--no-stereogram`) with a customizable visualizer colour across desktop, mobile,
  and CLI. Audio-only projects can now export video.

### Physical instruments

* **Unified playback and export quality**: gives each physical instrument one quality setting used
  for both live playback and offline export.
* **Strings, drums, and piano**: refines physical strings against recordings and rapid passages;
  adds per-part shaping controls and Rock/Tight Pop presets to Physical Drums; and balances physical
  piano bass, tames keybed knock, and adds a `key_noise` parameter.

### Singing synthesis and sound search

* **DiffSinger pitch and duration predictors**: enables DiffSinger variance/duration prediction
  with shared phoneme ID support and per-speaker onset timing after Japanese sokuon.
* **Voice synthesis settings and audio-file search**: organizes singing synthesis and VOICEVOX
  settings into a dedicated tab, and adds audio-file sound search to the timbre map UI and docs.

## 0.28.0 — 2026-12-14

**Playable built-in instruments, a singing voice map, recording-calibrated physical models, and
medleys and web reading in the AI workshop.** Built-in instrument visualizations become live
playable displays in both the instrument view and track grid tiles; singing voices can be browsed
and searched by measured brightness, breathiness, depth and melody range; the full physical suite
from drums and timpani to winds, mallets, guitars and piano is calibrated against recordings; and
the AI workshop can assemble medleys and mashups from other Auris projects while live agents read
public web pages and tune Ollama runtimes cleanly.

### Playable instruments and desktop UI

* **Playable built-in instrument displays**: integrates playable live visualizations across the
  instrument view and track grid tiles — including a live grand piano driven by physical soundboard
  motion and partial decay with glissando play and pitch-class voice colouring, acoustic and
  electric guitars with live string and body motion, and playable views for strings, winds,
  percussion, voices and synths.
* **Audio export dialog layout**: sizes the dialog to its settings, caps height to the viewport,
  and scrolls with keyboard focus while keeping the title and action buttons visible across narrow
  windows, format switches and Japanese text.

### Singing voice map and synthesis

* **Find Voices (`auris voice-map`, `search_voices`, and Find Voices window)**: probes every
  installed singer onto fixed brightness, breathiness and depth axes (`voice_timbres.json`),
  groups similar voices, auditions directly from the scan's middle-C phrase, and ranks or filters
  speakers against a melody's pitch span with on-demand range scanning.
* DiffSinger dictionaries now resolve Japanese glide and affricate spellings.

### Physical instruments

* **Piano**: refines damper and bridge-radiation behavior calibrated against MAESTRO performances.
* **Drum kit**: adds distinct General MIDI articulations calibrated against recorded drum kits.
* **Timpani**: calibrates single strokes and rolls against VSCO-2 recordings with filtered mallet
  contact and rebalanced factory `Timpani roll` loudness.
* **Guitars and bass**: refines plucking and playing articulation against recorded performances.
* **Mallets and bells**: tunes mallet attacks, decay and factory patch levels, calibrates physical
  bells against recordings, and improves decay detection for slowly decaying notes.
* **Woodwinds and brass**: gives each flute and reed its own spectral response and varies brass
  bell radiation with breath and pitch while keeping tuning independent of output filters.

### AI Workshop, live agent, and Ollama

* **Medleys and mashups from attached Auris projects**: attach `.auris` projects to Song Workshop
  messages to extract and place exact multi-track excerpts (`source_material` `outline`, `fit`,
  `place`), adopting library SoundFonts, copying recordings and checking harmonic and tempo fit.
* **Live web page reading (`read_web_page`)**: lets the live agent read public web pages as
  paginated Markdown through the host approval gate, with pinned public-DNS resolution and
  Shift_JIS/EUC-JP decoding.
* **Ollama runtime settings and lower context pressure**: adds English and Japanese controls for
  model retention (`keep_alive`), idle timeout, per-candidate attempt budget, and cross-conversation
  parallel candidate queueing (1–3); compacts repeated tool inspections (with opt-in
  `full_response`) and delegates rare `operation` schemas to `tool_help` so the default native
  catalog stays within 32k context.
* **Composition, vocal phrasing and mix tooling**: adds reversible `gain_ride` automation,
  `source_material` `pin` for reversible score trials, mix normalization that preserves automated
  source faders through a dedicated master gain insert, and improved melodic and mix diagnostics.

## 0.27.0 — 2026-12-12

**Version history on disk, scale-step glissandi, and physical instruments that carry the sounds of
playing them.** Songs keep named versions and undone branches in a History panel where any version
can be auditioned live; the SoundFont player and audio sampler become one instrument; the physical
piano and ensemble gain mechanical noise, fretwork, and Steinway-matched voicing; and the agent
composes faster with local audio transcription, measured singer ranges, and phase-scoped workshop
sessions.

### Editing and history

* **Version history built on Undo**: projects keep `.auris-history/` on disk with every save,
  before/after every agent request, and named versions (`File → Name Version…`). Undoing and
  making a new edit preserves the discarded redo stack as a branch. **View → History** opens a
  History panel showing semantic diffs in tracks, clips, notes and bars, with live A/B **Listen**
  auditioning alongside **Restore**.
* **Scale-step glissando lines**: draw a glissando as a curve on the piano roll (white, black,
  chromatic or project-key steps) with draggable control points, dynamics and legato, or bake it
  into ordinary notes. Agents and MCP clients reach the same lines through `edit_glissando`.
* **Unified drum editor gestures**: the drum editor now uses the piano roll's create, select,
  move, copy, delete and snap controls while keeping step-painting and sweep-erasing strokes.
* **Simplified performance layer** (format v42): `NoteTransform` consolidates from 20 to 9 stages
  and drops redundant groove, octave, transpose and volume-contour stages (existing projects
  migrate on load).
* Singer clips draw only the sung pitch curve, with a **Pitch curve** toggle in the piano roll
  header to hide the curve and ornament handles while editing notes.
* Mix export gains an **Intro + Loop** toggle for looping WAV and Ogg renders.

### Physical instruments and sampler

* **Unified sampler (`auris.sampler`)**: merges the SoundFont player and audio sampler into one
  instrument with an opt-in **Envelope** override switch for SoundFonts, and aligns SoundFont
  default loudness with the −23 LUFS built-in reference (format v40, migrated on load).
* **Grand piano voiced against Iowa Steinway Model B recordings**: per-key partial and aftersound
  tables, a two-stage duplex shimmer bank, wooden key-strike bloom, hammer felt grain, balanced
  registers, damper hiss on moving strings, sustain-pedal knock, and smoother raised-cosine keybed
  attacks with longitudinal-stretch optimizations.
* **Mechanical and playing nuances across the physical suite**: guitars and bass gain dead notes,
  fret buzz and wound-string slide squeaks; bowed strings gain fingerboard slur knocks, bow-speed
  sway and per-instrument cello/contrabass bodies; winds gain key/valve knocks and audible breaths;
  the harp adds pedal knocks, hand-stop noise and recorded-rate treble decay; the vibraphone adds
  recorded damping, damper-rail knocks and motor hum; brass, reeds, flutes and choir refine
  vibrato, transients and dynamic balance.

### Singing

* **Measured singing voice ranges**: `auris voice-range` and the agent's `measure_voice_range`
  probe each speaker across C2–C6 to record usable and comfortable pitch spans; the score linter
  warns outside the usable span and generated vocal lines stay within the comfortable range.
* Japanese sokuon (っ/ッ) lyrics convert standalone sokuon notes into score rests with rhythm lints.

### Composing with the agent and Song Workshop

* **Local audio chord recognition and polyphonic transcription**: `analyze_chords` reads imported
  audio tracks, and `transcribe_audio` transcribes polyphonic audio, instruments and vocals locally
  with YIN and a bundled Basic Pitch ONNX model.
* **Audio listening for Codex and longer excerpts**: audio-capable Codex models receive `listen`
  and `localAudio` attachments automatically; `listen` now accepts excerpts up to ten minutes and
  returns richer acoustic and mix diagnostics.
* **Faster Song Workshop and agent workflows**: fresh phase-scoped workers (Score, Arrangement,
  Mix) with batch editing tools and unified `set_performance` batches; workshop candidates record
  model-wait, tool and host timing breakdowns, can be opened or saved from checkpoints when
  stopped, and refresh agent limits on recovery.
* **Sound design skill and `/sfx` command**: adds the `auris-sound-design` skill and `/sfx` in
  the Agent panel; new songs composed from the Agent panel now run through all three phases without
  stopping at a demo.
* `silent_note` audio lint reports chord notes an instrument drops; omitted phrase seeds now draw
  at random instead of counting up from zero; Antigravity CLI invocations isolate their profiles
  with `--gemini_dir`; Claude Code 2.1.346+ MCP startup waits cleanly for `auris_live`.

Projects now save at format v42 (v40 unified sampler, v41 glissando lines, v42 simplified
performance transforms); older files migrate on load, though legacy `checkpoint-*.json` snapshots
are replaced by `.auris-history/` and are not migrated. SoundFont tracks now play roughly 7.4 dB
quieter by default to match built-in instruments at −23 LUFS.

## 0.26.0 — 2026-12-05

**Sound effects and game cues, and the VOICEVOX Engine started for you.** A sound-effect
instrument, Ogg delivery with loop points and short game cues join the composer; the physical
instruments learn to breathe and turn the bow; a song's timeline can be written out for cutting a
music video to it.

### Game audio and sound effects

* **Add a sound-effect instrument** with a pitch program (slide, jump, retrigger, vibrato), a
  punchy envelope, swept filters, a flanger and a bitcrusher.
* **Ogg Vorbis export**, with loop points as Ogg tags and a WAV `smpl` chunk. `auris render` adds
  `--sections`, `--intro-loop`, `--trim-silence` and `--mono`, and `--sample-rate` renders at
  88.2, 96 or 192 kHz.
* **`compose_cue`** writes victory, level-up, item, game-over and stinger cues in the song's key and
  tempo.
* Add five effects: filter, ring modulator, pitch shifter, transient shaper and gate. Audio clips
  can be pitched, stretched, faded and normalised.
* Loop music written in the workshop loops again.

### Physical instruments

* **Bows end and players breathe.** Strings turn the bow, brass, reeds and whistles can run out of
  breath (off by default), and the choir's singers breathe in turn so a note goes on. Slurs reach
  only as far as a player could slur.
* String sections and brass play chords out of the box: Legato starts off for them, and the solo
  strings turn it on themselves.
* Low bowed notes no longer crackle and settle quickly after an attack or a bow turn; soft brass
  notes keep sounding under a held key.
* The piano's bass and treble radiate more like the recorded Steinway, and the keybed knocks.

### Singing

* **Auris starts, stops and restarts the VOICEVOX Engine** from Settings → Singing Synthesis, finds
  it where VOICEVOX installs it, and starts it when a VOICEVOX voice sings. It stops only the
  Engine it started.
* Held vowels and 言う are sung as Japanese says them: 行こう is "ikō", 言う is "yū".

### Composing with the agent

* Agents compare sound settings and sound-effect candidates by measurement, find and import audio
  from the web, and keep reusable Python or Node.js scripts in a shared library.
* `generate_phrase` chooses and varies a groove, and refuses to write drums for a kit with an
  unassigned part instead of writing an empty clip.
* Workshop songs get a limiter on the master, so `normalize_mix` reaches its target in fewer
  calls; workshop cards show production time and tokens.

### Exporting and projects

* **`auris timeline` and `export_timeline`** write a song's sections, lyrics, cuts, drums and mouth
  shapes in seconds and frames, with subtitle files and markers for DaVinci Resolve and Premiere Pro.
* **Imported SoundFonts are kept** in Auris's own `SoundFonts/` folder, so deleting the download no
  longer silences a song. A render or export that would leave a part silent asks first, and
  `auris render` refuses without `--allow-silent`.
* Hosted plugins whose file has moved are relinked by the id they were saved with.

### Interface

* The track grid scrolls, and its tiles are sized with Ctrl+wheel or a slider.
* On Windows the Japanese IME's own keys switch it on and off in text fields, a plugin editor no
  longer makes the app log borrow errors, and closing a window no longer logs "window not found".
* Dragging a generated clip to a chord shorter than half a beat no longer crashes the bass writer.

Projects that never stored the Legato of the physical strings or brass now play overlapping notes
separately. Lyrics already stored with a held う need writing again to be sung as a long vowel.

## 0.25.0 — 2026-11-28

**An orchestra of physical instruments, and techniques that MIDI has no message for.** Brass,
flutes, double reeds, harp and timpani join the physical models, the piano is voiced against a
recorded Steinway, and the drum kit is recalibrated against recorded drums.

### Physical instruments

* **Add physical brass** (trumpet, horn, trombone, tuba), **flutes** (concert flute, piccolo),
  **double reeds** (oboe, cor anglais, bassoon), a **harp** and **timpani** with a roll. General
  MIDI programs 46, 47 and 56–73 play them, and each has factory presets.
* **Playing techniques**: slap, thumb, pop and harmonics on the bass; harmonics on the guitars;
  pizzicato and bowed tremolo on the strings; flutter-tongue on the reeds and whistles. They are
  also sounds of their own — Slap bass, Pizzicato strings, Tremolo strings, Guitar harmonics — and
  the matching General MIDI programs resolve to them.
* **The piano is voiced against the Steinway**: a brighter middle, the two-stage decay of a real
  unison, a bass that rings like wire, and three strings from F2.
* **The drum kit is recalibrated against recorded drums**: every band rings at its measured decay,
  cymbals ring on hundreds of split modes rather than noise, and the crash blooms after the stick.
* The violin, clarinet and tin whistle slur out of the box: Legato now starts on.

### Synthesiser

* The subtractive synth gains drive after the filter, a low cut, a clean sine sub, a pitch
  envelope, FM, and a filter LFO locked to the tempo; three new patches — House Bass, Growl Bass
  and Reese Bass — use them.

### Analysis

* The drum kit analyzer reads recorded drums' roles correctly: snares, low toms, open hats and
  crashes it used to confuse are told apart.

Projects that never stored the violin's, clarinet's or whistle's Legato now slur on loading.

## 0.24.0 — 2026-11-23

**Play a drum kit from your own audio files, and re-sing only what an edit touched.** The audio
analyses nobody used — tempo and chords from audio, and instrument estimation — are removed.

### Instruments and sounds

* **Add a drum sampler** that plays a drum track from the project's audio files, one pad per
  lane. Pads take a level, tune, one-shot and choke group (hi-hats start in one), round-robin
  takes, and are built by **Add Pads…** or by dropping files; `load_sample` uses it on drum tracks.
* **The sound map and `search_instruments` read one catalog**: built-in instruments, SoundFont
  presets, saved user and factory sounds, and every CLAP and VST3 instrument with its presets.
  Plugins are listed and measured in the plugin worker process for every frontend, and much
  faster; **Rescan Library** lists them again.

### Singing

* **VOICEVOX re-sings only the phrases an edit touched.** On a 93-second song, changing one lyric
  takes about 1 second instead of 8, and rendering the same score again is immediate.
* **Every sung note carries its own mora.** A kanji phrase written across notes labels each note
  with the kana it sings rather than putting the whole word on the first note and `+` on the rest.
  The written spelling lives on the song's lyric lines.

### Composing with the agent

* The pictures `inspect_audio` and `modulation_spectrum` return have labelled axes: frequencies,
  note names, bar numbers and band centres.
* An attached audio file reaches Claude Code and Codex as a reference, without tempo or chord
  measurements; `export_audio_attachment` gives the file when it is needed.

### Removed

* *Analyze BPM & chords* and *Estimate instruments* on audio clips, the `analyze_audio` and
  `analyze_instruments` tools, and `auris analyze-audio` / `auris analyze-instruments`. Chords are
  still recognised from written notes, and humming still converts to notes.

### Building from source

* `tools/setup-windows.ps1` fetches the ASIO SDK itself, so an ASIO build no longer fails while
  extracting it under PowerShell 7.

Lyrics written with `+` continuation notes in earlier builds are not converted; run *Write Lyrics*
on those phrases again.

## 0.23.0 — 2026-11-19

**Hum a melody into the piano roll, and play the physical instruments' techniques with standard
MIDI controllers.** The performance controls are reorganised so each control lives in one place
and each instrument is offered the techniques that suit it.

### Playing and recording

* **Voice input.** With it on, Record on a note track writes down what is sung or hummed, through
  the same take as the MIDI keyboard: count-in, record mode, loop passes and quantize all apply.
  It is switched from the Record button's menu or Settings → MIDI → Voice input.
* **Convert Humming to Notes** on an audio clip's menu writes a hummed recording onto a new
  instrument track under it.
* The workshop's reference piano roll can record from a MIDI keyboard or a voice.

### Physical instruments

* **Techniques are standard MIDI controllers**, so imported MIDI and live playing reach them:
  half pedalling (CC64), sostenuto (CC66), soft pedal (CC67), legato footswitch (CC68),
  portamento (CC65, CC5), palm mute on the guitars and bass (CC75), bow placement and hammer
  hardness (CC74), breath (CC2) and the vibraphone's motor (CC1).
* A live MIDI keyboard sends the pedal at every depth to instruments that answer it.

### Performance

* **One home for each control.** Swing and gate belong to the performance stack rather than the
  phrase recipe; timing and velocity wander become Humanize and one balance dial.
* The performance section opens with Swing, Gate, Humanize and a new **Shape** dial; other
  techniques appear once a clip uses them, and **+ Add a technique** offers only those that suit
  the instrument — no pedal on a guitar, no strum on keys.
* Starting values and the score-reading stages are sized against measured human playing, so a
  moderate amount sounds like a pianist rather than past one.
* Takes sit on one row: previous, the take number, next, then Write It Again.

### Composing with the agent

* **Every genre names the effects its parts and its mix take**, and the mix phase works through
  them before normalising; an electric guitar gets its amplifier when it is chosen.
* Agents can read and replace a hosted CLAP instrument's whole state (`plugin_state`), reaching
  sounds that live outside its parameter list.
* `edit_recipe`, `generate_phrase` and `accompaniment` no longer take `swing` or `gate`; they are
  `set_performance`'s.

### Hosted plugins

* VST3 plugins in the Windows per-user folder are found without a custom search path, and Dexed
  no longer crashes when it is removed.

A saved clip's recipe `swing` and `gate` are ignored on loading; the notes already written in it
are unchanged until it is written again.

## 0.22.0 — 2026-11-18

**Play and record from a MIDI keyboard, and tune a song to something other than equal
temperament.** Every built-in sound now plays at the same loudness by default, and seven effects
model the thing that moves rather than the curve it is usually reduced to.

### Playing and recording

* **MIDI keyboard input.** Every input is opened and plugged-in keyboards are picked up; notes
  sound on the selected track and are recorded with velocity, pitch bend and controllers.
* Step input (Ctrl+Shift+K / ⌘⇧K), loop recording into takes, merged or replaced, record
  quantize, octave shift (Shift+Z / Shift+X) and latency calibration for MIDI.
* Settings → MIDI turns MIDI and each input on or off and sets the octave, latency, velocity curve,
  record mode and quantize; the first-run guide has a MIDI keyboard step.

### Tuning and performance

* **A document has a tuning** that every instrument follows: equal divisions from 19 to 53, just
  intonation, quarter-comma meantone and Pythagorean on the song's key, Werckmeister III,
  Bohlen–Pierce, or any Scala `.scl`/`.kbm`. It is on the harmony lane's menu.
* Clips gain performance stages that read the score — contour, voicing, articulation and a
  pedal that follows the clip's harmony — and the player's touch: brightness that follows the
  attack, per-note vibrato and intonation.
* **Tempo changes can glide** to the next one, so a ritardando is one point rather than one per
  beat.

### Arranging and sound

* **Add seven physical-model effects** with live views: sympathetic strings tuned to the song's
  chords, body resonance, plate and spring reverbs, tape echo, a tube stage and a rotary speaker.
* **Every built-in instrument and factory patch plays at −23 LUFS by default**; they were 22 dB
  apart, so changing a sound no longer means moving its fader.
* Chord and pad parts are placed around a centre note and can sound a chosen number of notes.
* Hosted plugins are no longer reloaded on every edit or on opening a project, and a VST3 plugin
  that crashed on its instance being released (Ample Guitar M Lite) no longer takes the
  application down.
* Imported SoundFonts can be removed from the library.

### Composing with the agent

* A song says its genre and usage, and is held to the checks that style keeps: a loop or a cue
  is not asked for an intro, and every genre has its own guidance and loudness.
* The lead, kit, bass and arpeggio that `write_phrase` writes are retuned against measured
  pop and rock scores: a lead moves like a sung line, and the kit has a crash, a tom and fills.
* Agents read a modulation spectrogram in beats, and `inspect_audio` chooses its range and frames
  its picture.
* Tool results and note lists cost fewer tokens, and the composer tool calls that failed or
  round-tripped most are fixed.
* The agent's tool calls are folded under one line; workshop conversations are listed by their
  last message; agent CLIs are updated from their settings row.
* `normalize_mix` says when its target lies outside the style's range, and lyric lines too long
  for a video subtitle are linted.

### Interface

* The visualizer gains a chromagram card, a finer spectrogram and a spectrum drawn as a curve.
* The drum editor edits neighbouring clips, the piano roll zooms on its own axis, and the track
  grid has its own way back to the arrangement.
* The model list opens wide enough to tell models apart.

### Fixes

* Curves keep their shape when clips are split or joined, and a folded send keeps its automation.
* The audio sampler ends one note per release; MIDI import plays a part on the program another
  track gave its channel.
* Project sample rates outside 8 kHz–768 kHz are refused, and the analog synth no longer panics at
  a very low one.
* The desktop no longer panics on Windows while measuring truncated text.
* `auris` builds on Linux again.

Projects are now saved as format 39, which adds the document's tuning, the score-reading
performance stages and gliding tempo changes; earlier builds cannot open them.

## 0.21.0 — 2026-11-13

**The whole-song composition engine is gone.** Songs are written by the agent, phrase by phrase,
with `generate_phrase` and the other phrase-level tools; the whole-song composer, its commands and
the `.asong` examples are removed. Building from source now needs Rust 1.100.

### Composing with the agent

* `generate_phrase` writes any part, a sung lead included, from starting controls.
* The composer reads Japanese rhythm as text rather than having to hear it, and a sung melody is
  measured against its lyric's pitch accent (`lyric_accent`).
* The workshop composes finished songs from the first round, is guided and checked on melody,
  drums and strumming, and is offered only the tools that work and do something for it.
* Workshop candidates are rated in place, and each workshop round keeps a generation log.
* A tool outside the catalog is answered instead of ending the turn, and an OpenCode turn ends
  when the provider fails.
* Pictures and audio a tool answered with are shown in the agent conversation; the whole
  conversation and the log can be selected, and a whole message copied from its footer.
* Overlapping clips on one track are linted, and the agent is told which curve lanes a clip has.
* Every VOICEVOX singing style is listed as a library voice of its own.

### Arranging and sound

* **Add a subtractive synthesiser** with seven built-in patches: SuperSaw, pad, lead, bass, PWM
  strings, brass and pluck.
* **Add formula-based electronic drum kits and kick basses.**
* **Sends are folded into outputs.** A track output carries its own level and tap point (before
  or after the fader); a reverb feed is simply a second output at a lower level.
* **Effects are rows of their strip** rather than nodes of the mixer graph, and comments can be
  pinned to mixer graph nodes.
* The physical instruments are rebuilt and show what is inside them; the choir sings on
  self-oscillating vocal folds, the guitar's open strings ring, and the bow's steady push no
  longer leaks out through the bridge.
* The synth pictures — FM, chiptune and physical — are edited by dragging them, as curve editors.
* The sound map has one arrangement and the sound search one request.
* General MIDI programs survive MIDI import and export.
* VST3: Serum loads despite an empty `moduleinfo.json`, and no longer crashes after rediscovery
  on macOS.

### Interface

* **Add a MIDI event list** beside the piano roll, and show bar numbers over the piano roll.
* Type names, lyrics, chords and comments where they are shown.
* The playhead is followed with Follow and Back to Playhead.
* Plugin parameters turn on knobs, and colours, meters, figures and text fields are drawn by
  Atelier.
* The file name is the song's only title.
* Every launch writes a log file and every panic a crash report; Help → Open Log Folder shows
  them, and the next start offers an unseen report for an issue.
* `.auris` projects open from Explorer with Auris Studio.
* Japanese text keeps its width in narrow columns and its line height in Markdown answers.
* Text-field Undo and Redo work; the per-message Copy buttons are gone.

### Command line

* `auris render` keeps an existing WAV unless given `--force`.

Projects are now saved as format 37, which folds sends into outputs and moves comments pinned to
an effect onto its strip; earlier builds cannot open them.

## 0.20.0 — 2026-11-06

### Composing with the agent

* **Phased composition is the default.** Every model composes in score, arrangement and mix
  phases, runs the music linter before moving on, and is sent back to a song that stops short of
  what its phases require or still carries lint warnings. A composition can be started at a
  chosen phase from the agent chat, and the agent may ignore a lint finding once the user
  confirms.
* **An agent whose model takes audio input hears the song itself.** `listen` renders up to eight
  bars and delivers the WAV to the model that called it — in the desktop, with the request after
  the tool result; through `auris-mcp`, as MCP audio content — and `compare_to` delivers before
  and after at one common gain. It is offered to the desktop agent on an OpenAI-compatible
  provider (an Ollama `/v1` endpoint is asked whether the model takes audio), and not to Codex,
  Claude Code, OpenCode, Antigravity or rig's Ollama adapter, none of which can pass audio on.
* **The separate audio critic is gone.** `listen` no longer uploads to a configured reviewer:
  `AURIS_AUDIO_URL`, `AURIS_AUDIO_MODEL`, `AURIS_AUDIO_API_KEY_ENV` and `AURIS_AUDIO_AUTO_SELECT`,
  its `focus` and `aspect` arguments, the load-consent dialog and `tools/audio-review` are removed.
* **Performance presets by instrument family.** Presets live in
  `performance-presets.json` in the configuration directory, the agent lists them with
  `performance_presets`, and listing them for a clip names a `suggested_preset` for its
  instrument and notes — a rolled, pedalled piano for held chords, a strum for an acoustic
  guitar, pickups for a finger bass. The arrangement instructions ask the agent to start every
  part it wrote, the melody included, from one.
* A SoundFont track now files its performance presets by its General MIDI patch, and a bassoon
  is a wind rather than a bass.
* **Each project has a `Workspace/` folder** that agents read and write without a permission
  prompt; Save As and recovery carry it with the project.
* Whole songs can be attached as MIDI references in agent conversations.
* Agents can delete section names and key changes with `edit_harmony`.

### AI workshop

* Workshop songs are produced side by side: a busy conversation keeps working in the
  background, with its own queue.
* A loop song auditions as a seamless loop.
* The summary of earlier choices can be rewritten by hand.
* The end of the transcript stays above the composer.

### Arranging and sound

* **Add an audio sampler** that plays an audio file across the keyboard, or a map of several
  samples, each placed by its measured pitch.
* **The SoundFont player's forced envelope is removed.** A font plays as it was made; to reshape
  a sound, render it and play the result in the audio sampler.
* Join adjacent MIDI clips into one (⌘J / Ctrl+J, or `edit_clip` join), and edit the
  neighbouring clips straight from the piano roll.
* The physical-model view draws each body as the instrument it is.

### Interface

* Track headers name what plays the track — the preset, sample, plugin or voice — and say when
  nothing does.
* Colour tracks by their sounds' timbre clusters from the Find Sounds button or the track menu.
* The sections, key, chords and lyrics strips are shown and hidden one by one, and a key is
  stored only where it changes.

### Video export

* Spread tracks in depth with an optional parallax scroll and haze (`--parallax` on the CLI).
* Add silence before and after the song, and give lyric subtitles their own colour.

### Speed and fixes

* Offline rendering, waveform analysis and video backdrops run in parallel, and linting, audio
  analysis and bulk note deletion are faster.
* Fix layer performance, export tails, video notes and Save As aliases.
* The CLI finds a project's audio when it opens the project by a bare file name.

Projects are now saved as format 35, which stores the audio sampler's samples as a map; earlier
builds cannot open them.

## 0.19.0 — 2026-11-03

**Intel Macs are no longer supported.** The macOS release is built for Apple silicon only, and
its downloads are now named `macos-aarch64` instead of `macos-universal`. Because of that
rename, **Auris Studio 0.18 and earlier on a Mac will not offer this update**: download the
disk image from the release page once, and later updates arrive in the application again.
Windows is unaffected.

### Composing with the agent

* **Add a music linter** that reports problems in the score, offers the obvious fixes, gives the
  agent tools to read and apply them, and keeps ignore rules with a reason. Linted notes are
  underlined with a yellow squiggle in the piano roll.
* **Pin comments on tracks and clips and inside the piano roll**, and let the agent read and
  write them.
* Fit lyrics to melodies: `analyze_lyrics` counts note slots per mora, held long vowels and っ
  as a rest, checks each phrase against its melody, and returns a reading `write_lyrics`
  accepts note by note. Workshop composers read kanji lyrics with the shipped dictionary.
* Give the agent read-only `melody_shape` and `arrangement_shape` checks (register, leaps, the
  chorus's lift, parts per section, fills, intro and outro length), and ask in the prompts for a
  chorus that lifts, eight-bar intros and outros, and fills into choruses.
* Sing swung clips swung, and swing sixteenths in proportion under eighth swing, so the voice
  no longer runs straight against swung accompaniment; `set_performance` warns when parts
  disagree about swing.
* Add song-wide lyrics: a timeline lane, written by the agent and shown as video subtitles.
* Sing the particles は and へ as wa and e.
* Tell the agent which Auris it is driving, hand CLI agents a bounded history and let them
  resume their own sessions, and launch Codex's native program behind npm and bun installs.
* An opt-in phased composing profile (`AURIS_COMPOSITION_WORKFLOWS=1`) splits the work into
  score, arrangement and mix phases. The default is unchanged.

### AI workshop

* Label candidates (`1B` and so on) on the cards, in feedback and for the director, and let a
  direction name earlier candidates as sources whose clips are restored exactly.
* Show the composer's own activity line, wrapped within the card.
* Give workshop composers the user's SoundFonts, and say why a font is missing.
* Delete conversations, and keep long references out of the transcript.

### Arranging and sound

* **Add a sustain transform** that holds every release on like a pedal.
* Chord clips can put a root below the voicing and strum by note value; consecutive identical
  chords merge into one span.
* Make physical-model accuracy adjustable for live playback and rendering, stretch-tune the
  physical piano to its own inharmonicity, and redraw the physical-model view so every body can
  be touched.
* Fix dry audio leaking through mono external effects.

### Video export

* Caption the chord progression, and pick any colour for the note roll.
* Fix a crash on narrow chord progress bars.

### Interface and installation

* Offer the spacious two-row top bar again, as the default.
* Give Cargo installs an app shortcut and an upgrade command.
* Delete installers and helper copies left by earlier updates, and sweep the staging files an
  interrupted download leaves behind.

### Fixes from the November reviews

* Keep an approved audio URL from redirecting onto the local network, ask before searching a
  folder the agent names for audio, and redact other spellings of a private path in issue
  reports.
* Bound undo by what it holds as well as by its number of steps, answer a cancel while another
  process holds the project lock, and let conversation transcripts use their full 64 MiB.
* Say that audio opens on Play instead of that there is none, stop warning about a dictionary
  nothing asked for, and publish documents and exports with the same permissions as their
  neighbours.

Projects are now saved as format 34, which adds the sustain transform; earlier builds cannot
open them. macOS now needs an Apple silicon Mac; the Windows requirements are unchanged from
v0.18.0.


## 0.18.0 — 2026-11-01

### Arranging

* **Add layers: instrument tracks that follow another track's notes.** A layer plays a melodic
  or singer track's clips through its own instrument, strip, sends and automation, and can
  reshape what it borrows by key range, top or bottom voice, transposition, velocity and timing.
* **Loop clips from the agent and the inspector.** The clip inspector has a Loop switch that
  shows how many times the content plays, and, as in Logic, dragging the upper half of a clip's
  far end loops it while the lower half lengthens it. Repeats are drawn paler.
* Treat singer tracks as mono channels placed by their pan; width comes from sends to a stereo
  bus.
* Calibrate input latency for recorded vocals and musical typing from Settings → Audio, by
  measuring count-in clicks through a loopback or a microphone.

### Agent and AI workshop

* **Let the agent ask with choice cards**, exclusive or multiple, in the editor's agent panel and
  in the workshop.
* **Make agent-written songs loud enough.** New documents end their master in a limiter at
  -1 dBTP, and `normalize_mix` leans on it, so a song the agent writes note by note no longer
  comes out around -24 LUFS.
* Place agent notes by bar and beat instead of raw ticks, and report positions the same way when
  notes are read back.
* Keep AI workshop conversations in one application-wide library, so earlier conversations are
  listed again after a restart.
* Summarize long workshop conversations and preference histories automatically; older
  preferences are archived, not deleted.
* Remember the last model and reasoning choice across the editor's agent and the workshop, with a
  fallback when the remembered model is no longer offered.
* Draw attached pictures at their own size and keep inline previews in proportion.
* Copy the whole log, or the whole agent conversation as Markdown, and select text in either.

### Sounds and singing voices

* **Measure each sound's ADSR envelope** and search the sound finder by attack, decay, sustain and
  release; the agent's instrument search takes the same ranges.
* Redraw the broken sound-family icons and draw each family once, in Atelier's geometry.
* Show VOICEVOX speakers' faces in the library, list one row per voice with its styles in the
  inspector's speaker picker, and keep the inspector's controls from being squeezed in a short
  window.

### Video export

* **Export a note-roll video** with the mix as the soundtrack. Auris uses an installed ffmpeg and
  never bundles one; `AURIS_FFMPEG` overrides the search.

### Interface

* Carry the transport in the title bar when the window is at least 1280 pt wide.
* Fix the UI/UX audit findings: overlapping readouts, cut-off menu and snap labels, cramped track
  headers, the mixer graph's first view and the video-export dialog's layout.
* Follow Atelier 331aa75 (flat Glass buttons, the effort picker, readout strip, piano keyboard
  and note roll), draw the workshop sidebar as Glass chrome, and lay out the personalization
  history as Atelier groups.
* Open Settings from the start screen, by its button or the usual shortcut.

### Project

* Add screenshots to the README and an introduction page on GitHub Pages.

Projects are now saved as format 33, which adds layers; earlier builds cannot open them. Files
from format 27 onwards still open. Minimum platform requirements are unchanged from v0.17.0.


## 0.17.0 — 2026-10-31

### AI workshop

* **Rename “Create with AI” to “AI workshop”** and ask for one to three song candidates
  instead of always three.
* Continue from the latest song when a round produced a single candidate, without choosing it
  first. Failed revisions keep the earlier baseline, including after reopening, and successive
  edits of a selected song build on the previous revision.
* Keep written lyrics separate from their kana pronunciation, so song cards show the lyrics as
  written. An explicit reading works without the Japanese dictionary.
* **Edit attached MIDI references in the normal piano roll**, with the same note editing,
  snapping, zoom and Undo/Redo as the song editor, and lyrics entered through the usual prompt.

### Sound library

* Focus the library on one section and return to the full tree from the library button.
* Show instrument-family artwork in the inspector, chosen from the shared sound classification
  and any manual corrections.

### Development

* Reduce development build storage by keeping limited debug information and disabling
  incremental compilation by default; `docs/build-performance.md` shows how to opt back in.

Projects continue to use format 32. Minimum platform requirements are unchanged from v0.16.0.


## 0.16.0 — 2026-10-30

### Editor and project windows

* **Use a compact title bar with Undo/Redo, configurable menu shortcuts and dock switches.**
  Keep playback controls and readouts together, with the native menu retained on macOS.
* Move between the start screen and editor in the same window. Closing the last project tab
  returns to the start screen; a single project keeps its tab bar hidden.
* Share reasoning-effort and fast-mode controls between the Agent panel and AI song workshop.
  Keep generated songs and musical attachments inline with quieter copy and activity controls.

### Sound search and singing voices

* **Search sounds using supported Japanese and English impressions and onomatopoeia.**
  Inspect the interpreted terms and switch the timbre map from similarity coordinates to
  brightness, attack speed and sustain. The same character search is available to agent tools.
* Show saved VOICEVOX speakers as individual library voices, and guide users through starting
  the Engine and recovering a failed connection.

### Appearance and startup

* Switch the glass effect independently of the color theme, choose additional theme presets,
  and import VS Code JSON/JSONC palettes as editable custom themes.
* Show available updates, download progress, retry and restart actions on the start screen.
* Confirm deletion or reset of saved song-personalization preferences.

Projects continue to use format 32. Minimum platform requirements are unchanged from v0.15.1.


## 0.15.1 — 2026-10-30

### Agent limits

* **Configure Auris tool calls per request in Settings > Agent.** The default is 1000;
  choose between 100 and 10000. The setting is shared by the agent panel and AI song creation,
  with a separate allowance for each parallel candidate.
* Stop before executing a call beyond the allowance, retaining completed edits and candidate
  checkpoints. Show localized limit messages and allow explicit continuation after increasing
  the limit. API model-turn allowances follow the configured tool-call allowance.
* Include the tool-call limit in settings drafts, saved preferences and Revert behavior.

Projects continue to use format 32. Minimum platform requirements are unchanged from v0.15.0.

## 0.15.0 — 2026-10-30

### Projects and conversations

* **Edit several projects in tabs within one window.** Keep each project's document and
  conversations independent, and confirm unsaved changes before closing a tab.
* Queue follow-up messages while the AI is working, or interrupt the current turn to send a
  new direction. Restore keyboard focus after sending a waiting message.
* Give song candidates feedback, inspect their scores, and open a candidate directly from its
  card. Browse workshop conversations in a sidebar and group musical references in one menu.
* Show tool-specific icons and persistent activity counts while songs are being authored.
  Expand tool details when needed without filling the conversation with individual calls.
* Inspect, edit and reset the local song-personalization history in Settings.
* Suggest the song's own title when saving projects and exporting audio.

### Sound browsing and desktop interface

* **Audition sounds independently in the timbre map**, with a note keyboard for previews.
* Identify sound groups with musical icon presets, automatic suggestions and persistent manual
  corrections in the library.
* Apply the current Atelier controls and layout guidance across the desktop, including compact
  layouts, settings, title bars and auxiliary-window glass backdrops.

### Problem reporting and installation

* Prepare problem reports from the application and optionally ask an available AI agent to
  investigate. Review diagnostic information and explicitly authorize sharing before submission.
* Document installation from source with Cargo.

Projects continue to use format 32. Minimum platform requirements are unchanged from v0.14.0.

## 0.14.0 — 2026-10-29

### Conversations and songwriting

* **Attach MIDI, chord progressions and sound references to agent conversations.** Preview and
  edit MIDI attachments, add lyrics, import MIDI files, and reuse archived music references in
  the AI song workshop.
* Choose how many song candidates to create, request additional candidates, and copy song
  titles and concepts. Numbered alternatives make follow-up choices easier to identify.
* Select and copy conversation text, view archived attachments, and read workshop replies as
  Markdown. Share slash commands between chat interfaces and switch models with fuzzy completion.
* Streamline composition guidance and audition unfinished songs. Place chord changes explicitly
  within bars, preserve mixed harmonic rhythm, and retain imported MIDI clip duration.
* Respect Ollama models' context limits and improve Claude Code prompt delivery and recovery
  after refused tools.

### Interface and instruments

* **Refresh the desktop with Atelier Glass styling**, a liquid-metal welcome background, shared
  conversation controls, and redesigned settings and singing-voice setup windows.
* Explore sounds in a 3D timbre map with cluster colors shared by the library and optional
  AI-generated cluster names. Redesign the physical-instrument visualizations.
* Show stereo meters when the channels differ, spread physical instruments across the stereo
  field, and activate hosted plugins at the sample rate used for rendering.
* Add installation guidance and update notices for agent CLIs and singing backends.

### Reliability and integration

* Harden tool permissions and trace correlation, imported transcription acceptance, synthesis
  provenance, and performance-control contracts for external model integrations.
* Improve development build profiles and CI caching, and avoid launching duplicate update helpers.

Projects continue to use format 32. Minimum platform requirements are unchanged from v0.13.0.

## 0.13.0 — 2026-10-27

### Conversational songwriting

* **Develop songs through a persistent conversation.** Describe a direction, compare three
  independently authored candidates as they finish, and continue from the exact selected score.
  The director suggests arrangement changes without starting another batch until requested.
* Retain comparisons, audition audio and candidate checkpoints across restarts and Save As.
  Recover interrupted production from checkpoints with bounded retries, and save individual
  candidates as separate projects without replacing an existing destination.
* Optionally remember local song choices for future requests. Inspect or delete preference
  history, and disable recording and retrieval independently of the current conversation.
* Expand shared melody, phrasing, prosody, arrangement and mix guidance. Startup composers use
  the agent's note-editing tools and review the complete mix before returning a candidate.

### Audio and instruments

* **Recover audio output after device loss, sleep or a failed open.** Retry in the background,
  retain the musical position and reconnect the graph when output returns. Windows recovery
  preserves ASIO thread affinity and replaces disconnected non-ASIO opener workers.
* Use a shared audition player with seeking and volume controls across preview interfaces.
* Preserve imported MIDI endings through the final sustain-controller and pitch-bend events.
* Rework the physical piano across its registers and tune the mallet instrument's resonators.

### Plugins and agent settings

* Open native plugin editors directly, bring existing windows forward, and close VST3 editors
  reliably. Distinguish CLAP and VST3 plugins in their controls.
* Fix hosted parameter controls, initialize external effects before processing, and verify
  agent-driven instrument and effect edits through the session tools.
* Show agent-provider connection status and installed CLI versions in Settings.
* Correct the custom window title bar and package both English and Japanese README files.

Projects continue to use format 32. Minimum platform requirements are unchanged from v0.12.0.
Windows v0.10.0 and v0.11.0 still require one manual upgrade using the Windows installer.

## 0.12.0 — 2026-10-25

### Projects and getting started

* **Open multiple projects in separate windows.** Each window keeps its own document and
  conversation; realtime audio belongs to one project at a time.
* Choose a new or recent project at startup, and use the first-run guide to configure audio,
  agents, recording input, singing voices and appearance.
* Browse agent settings in collapsible provider sections with logos, identify providers in
  model selection, and use larger startup icons with consistently sized action buttons.
* **Preserve singer voices when saving a project copy.** Save As keeps voice-model references
  usable in the new folder instead of leaving singing clips unable to synthesize.

### AI song production and listening

* **Develop song ideas in the AI song workshop.** Generate candidates, audition them before
  adoption, and refine editable drafts with vocals and chosen sound sources. The original
  request remains available as a reference for later edits.
* Automatically choose a reachable local audio reviewer, request confirmation before loading
  a model, and distinguish connection, model and configuration failures. Music Flamingo reviews
  use short free-text feedback.
* Keep full original lyrics as singing clip names, and expand the composition skill with vocal
  production and post-composition arrangement workflows.
* Split long VOICEVOX singing requests into bounded windows with neighbouring context and short
  crossfades, preserving lyrics, duration, expression and displayed pitch while reducing Engine load.

### Editing and agent reliability

* Navigate the arrangement, piano roll and drum editor with horizontal scrollbars using an
  ordinary mouse.
* Configure tool-failure limits, and allow Claude to recover from failed tool calls within
  that budget. Supported agent backends also expose their native fast-mode controls.
* Fix Enter submission of agent slash commands, and keep active CLAP parameter displays from
  waiting on the plugin's audio-processing lock.
* Add Japanese README and documentation, with instructions for installing the composition skill.

Projects continue to use format 32. Minimum platform requirements are unchanged from v0.11.1.
Windows v0.10.0 and v0.11.0 still require one manual upgrade using the Windows installer.

## 0.11.1 — 2026-10-25

### Automatic updates

* **Fix Windows updates stopping before installation.** The update helper no longer exits
  with a stack overflow before it can verify and install a downloaded package.
* Test the actual helper process in debug and release builds. Windows release packaging also
  checks that the shipped helper replaces an older executable through the real installer.
* **Windows v0.10.0 and v0.11.0 require one manual upgrade.** Download and run
  `auris-studio-v0.11.1-windows-x86_64-setup.exe` from this release. Their existing helper can
  crash before installation, so Restart and Update cannot install its own repair. Later
  updates use the repaired helper installed by this version.

Project format and minimum platform requirements are unchanged from v0.11.0.

## 0.11.0 — 2026-10-24

### Agent backends and conversations

* **Use installed OpenCode and Antigravity CLI models.** Discover their models alongside
  Codex, Claude Code and configured API providers, and edit the live, unsaved song through
  the existing permission and Undo paths. Each CLI has its own executable-path setting.
* **Queue follow-up messages and interrupt with priority requests.** Queued text, references
  and selection context survive conversation restoration, paused until resumed. Requests
  are checkpointed before model work so interrupted turns retain their intent.
* **Follow ongoing work in readable history.** Conversation rows expose current activity,
  clearer tool details and progress without repeating metadata as messages.
* **Edit the shared system prompt in Settings.** Multiline instructions apply across agent
  backends, with an explicit Apply action and reset to the default. Independent approval
  reviews retain their separate instructions.

### Composition and audio materials

* **Retain a conversation's production record.** Keep musical intent, roles, motifs and
  decisions alongside attributed tool observations. Revision-bound evidence makes stale
  measurements distinguishable from checks of the current document.
* **Compare exact composition candidates before adoption.** Experimental tools retain an
  immutable baseline and alternatives, preview the same range, protect selected phrases and
  apply the chosen snapshot in one Undo edit. Scoped pitch and cadence variations preserve
  protected notes. Candidate tools and modular composition workflows remain opt-in.
* **Arrange around explicitly selected foreground clips.** Backing generation reads selected
  written notes, clip windows and loops while preserving protected and unselected clips.
  Full-song vocal guidance covers later verses, choruses and endings, with coverage checks.
* **Find and process audio materials.** Agents can search Wikimedia Commons, import direct
  audio URLs and retain source hashes and attributed creator/license metadata. Clip trimming
  and reversal create new audio while preserving the original source and supporting Undo.
  Recorded provenance does not verify usage rights or musical suitability.

### Plugin editors and compatibility

* **Navigate large plugin parameter lists efficiently.** Editors with thousands of parameters,
  including Vital, render visible rows and retain scrolling and keyboard navigation across
  the entire list.
* Projects continue to use format 32. Platform requirements are unchanged from v0.10.0.

## 0.10.0 — 2026-10-24

### Installation and updates

* **Install the desktop application on Windows and macOS.** Releases now include a per-user
  Windows installer and a universal macOS DMG alongside the portable archives. The desktop,
  command-line tools, update helper and Japanese dictionary come from the same build.
* **Check for updates from the application.** Installed copies can download updates in the
  background and apply them after quitting or choosing Restart and Update. Portable copies
  and source builds open the release page instead. Background updates can be disabled in Settings.

### Composition and agents

* **Use installed Codex and Claude Code backends.** Both share the live session tools, streamed
  progress, cancellation and permission controls. Persistent conversations keep separate histories,
  drafts and attachments, with clearer model selection and reasons when sending is unavailable.
* **Generate accompaniment around a protected melody.** Add or regenerate selected backing parts
  in one undoable operation, request melody-aware harmony proposals, and inspect arrangement,
  phrase breathing and instrument-aware endings before accepting bounded repairs.
* **Shape and verify the performance.** Agents can inspect and edit articulations, strum, groove,
  pitch, expression and automation, then read back the performed notes and curves. Recipe controls,
  regeneration and checkpoints use the same commands across frontends.
* **Review audio before delivering it.** Agents can audition unsaved work, compare immutable
  renders, import references and prepare audio or MIDI exports without saving over the open project.
  A reusable composition skill documents the desktop, CLI and MCP workflows.

### Mixer, singing and sound libraries

* **Edit signal flow in the mixer graph.** Connect tracks and buses, use parallel outputs,
  inspect live wire levels, and arrange or zoom the graph. Layout and camera state are saved
  with the project, and graph moves support Undo.
* **Preserve VOICEVOX consonants when changing dynamics.** Velocity and expression scale decoded
  audio instead of weakening the Engine's articulation. Extended kana, anticipated consonants,
  short gaps and duration validation are handled more consistently.
* **Inspect and repair lyrics explicitly.** Lyric diagnostics expose phrase capacity and timing
  problems; guarded repairs preserve unrelated notes and reject stale changes.
* **Reuse imported SoundFonts across projects.** A shared library catalog makes imported fonts
  available to new sessions. Library icons retain their source-type colors.

### Rendering, editing and reliability

* **Render hosted plugins more reliably.** VST3 instruments activate their main output and use
  the correct offline processing mode and block configuration. CLAP instruments release held
  notes when transport stops, and plugin loading respects configured trust boundaries.
* **Keep rendered peaks within the ceiling.** True-peak limiting accounts for inter-sample
  overshoot, and agent exports measure and attenuate overloaded audio before integer encoding.
* **Keep desktop edits and unsaved work intact.** macOS quit and close requests use the unsaved
  work flow; native text editing, clipboard operations, note gestures, drum remapping and settings
  field caret placement receive cross-platform fixes. Permission-rule migration preserves denials
  without broadening old grants.

### Compatibility

* Projects are saved as format 32. Formats 27 through 31, including v0.9.0 projects, can be opened;
  saving writes format 32, which older applications may not read. Keep a copy before upgrading.
* macOS 13.4 or newer and Rust 1.95 or newer are required. Windows release builds include ASIO.
  Desktop installers remain unsigned; platform first-launch instructions are in the release notes.

## 0.9.0 — 2026-10-19

### Instruments and arrangements

* **Play built-in physical instruments without downloading samples.** Piano, acoustic and
  electric guitar, bass, bell, mallet, violin, clarinet, hammered dulcimer and tin whistle provide
  instrument-specific controls. Physical Choir adds wordless ensemble vowels, and the drum kit
  uses modeled percussion voices. Instrument visualizers show the relevant controls and motion.
* **Compose with instrument-aware presets.** Arrangements use physical instrument themes,
  developed sections, dedicated drum patterns and preset effect chains. The grand piano and
  other physical models gain calibrated responses and improved performance controls.
* **Keep your own sounds.** Save instrument settings as named user presets, organize them in
  the sound library and reuse them on other tracks.

### Editing and desktop

* **Switch between the timeline and a track grid.** Monitor physical-instrument motion and
  stereo waveforms in a responsive grid, with track selection, mute and solo controls.
* **Control piano-roll snapping more precisely.** Smart and fixed grids, relative or absolute
  snapping, and temporary snap overrides support both aligned notes and intentional offsets.
  Toolbar customization and note preview controls make common editing actions easier to reach.
* **Keep the selected object visible in the inspector.** Track and clip context stays above
  scrollable settings, with collapsible sections, clearer hierarchy and corrected label
  truncation. macOS window behavior and collapsed picker labels are also improved.

### Singing, files and rendering

* **Use DiffSinger and LeapSinger voicebanks.** DiffSinger runs acoustic and vocoder ONNX
  models, including supported variance predictors. LeapSinger setup exposes model paths and
  frame settings, with validation before rendering.
* **Preserve imported MIDI expression.** Controller and pitch-bend state before the first
  note carries into the imported clip, and sustain changes keep their authored timing.
* **Protect files and cancel background work reliably.** Saving over the current project
  detects external edits, and drum analysis workers honor cancellation. Mix normalization
  and encoded WAV checks improve rendered-audio handling.

### Compatibility

* Projects continue to use format 31. Optional voice models are configured separately from
  the application download.
* Source builds require Rust 1.95 or newer. Workspace dependencies have been refreshed;
  Windows release builds continue to include ASIO support.

## 0.8.0 — 2026-09-19

### Composition and editing

* **Build larger arrangements with clearer musical controls.** The composer adds B and C
  sections, phrase-aware development, instrument participation controls and responsive progress.
  Mood, tonality and pace provide a simpler starting point, while bounded composition search can
  preview and adopt exact chord progressions before writing the song.
* **Enter and shape richer harmony.** Chord input accepts absolute names, Roman numerals, added
  tones, 6/9, eleventh and thirteenth qualities. Key-aware completions are coloured by scale
  degree, and accompaniment presets now share one density model across composition workflows.
* **Edit notes and rhythms directly.** Piano-roll selections can be moved, resized and edited as
  a group, with clearer drag readouts and Alt-drag duplication. Melodic and drum generators gain
  manual rhythm grids in resizable utility windows.

### Agent workflow

* **Work with an agent inside the desktop application.** The embedded worker streams progress,
  supports cancellation and permission modes, compacts long conversations and keeps editable
  session history. It can compose through explicit track and note edits, inspect rendered audio
  and use the instruments that are currently available in the session.
* **Use smaller, safer tool contracts.** Live editing and MCP schemas provide bounded paging,
  compact responses, atomic track setup and note replacement, file-backed score input and
  actionable validation errors. Large reports and searches remain usable without unbounded model
  context or partial project edits.
* **Use the agent panel comfortably at different sizes.** Responsive controls, clearer status,
  corrected Markdown lists, improved focus handling and settings integration make conversations
  easier to manage in both narrow and wide layouts.

### Audio and desktop

* **Inspect audio in stereo and in time.** The visualizer adds stereo spectrum monitoring, a
  time-domain oscilloscope and clearer monitoring controls. The piano roll can overlay performed
  notes while keeping source and performance views distinct and editable.
* **Export through a dedicated dialog.** WAV, FLAC and MP3 share one export workflow with saved
  settings. Track-list density is resizable, detachable panels use native utility windows, and
  dropdowns, theme colours and platform font fallbacks are more consistent.
* **Configure singing voices from Settings.** Voice connections and setup live with the other
  application preferences. VOICEVOX lyrics, short rests and tempo changes preserve note timing
  more reliably and report invalid notes in the editor.
* **Map drum instruments manually.** The drum workflow can analyze, audition and assign named
  lanes, retain ordered manual mappings and remap generated parts without rewriting unrelated
  notes.

### Compatibility

* **Projects use format 31, and this release opens format 31 only.** Projects saved by v0.7.0
  use format 26 and cannot be opened here; projects saved by v0.8.0 cannot be opened in v0.7.0.
  No automatic migration is provided.
* Local Windows builds enable ASIO explicitly when required. Release builds continue to package
  their supported audio backends and the standard project resources.

## 0.7.0 — 2026-09-08

### Composition and performance

* **Shape the performance while keeping the written notes.** New articulation, ghost-note,
  strumming, expression and groove controls change playback and MIDI export. Source and
  Performance tabs compare the editable score with its performed result. **Keep the
  Performance** makes that result editable in one undoable step.
* **Add automatic pitch gestures.** Scoops, falls, vibrato and melodic connections follow
  eligible solo notes while preserving hand-drawn bends. MIDI export carries the generated
  curves and their bend sensitivity, including tracks that share a MIDI channel. Song presets
  supply performance settings suited to their instruments, adjustable after generation.
* **Compose looping background music.** The new game-loop preset creates a sixteen-bar
  chiptune cycle. Loop endings work across styles, and **Export Cycle** warms instruments and
  effects before writing exactly one repetition.
* **Compose songs with clearer lyric controls.** Basic and detailed views separate everyday
  controls from the full arrangement. Voice and speaker selection, lyric-capacity feedback,
  repeated-verse matching and fixed-length vocal rhythms help lyrics fit the chosen form.
  Generated chord progressions follow section lengths and can connect half-bar changes.

### Analysis and sound selection

* **Review music analysis before applying it.** The Analysis menu and results panel collect
  written-chord estimation, audio tempo/chord analysis and isolated-melody transcription.
  Accepted drafts become editable chords or notes; the original audio remains intact.
  Optional local ONNX models add instrument tagging and mixture transcription. These model
  weights are separate downloads; see `docs/music-analysis-models.md` for their requirements,
  including MuScriptor's noncommercial terms and per-use acknowledgement.
* **Find related sounds on the Timbre Map.** Browse, audition and compare built-in instruments
  and loaded SoundFont presets by their measured acoustic features, then adopt a sound on
  the selected track with Undo. The map requires no pretrained model or network service.
* **Render tracks to audio and inspect the mix.** Instrument, drum and singer tracks can be
  converted to audio in one undoable operation. Spectrograms now include rendered instrument,
  drum and singer tracks and a project-wide mix overview.

### Singing and the desktop

* **Keep VOICEVOX articulation when editing expression.** Relative pitch and energy changes
  preserve the Engine's contour, unvoiced frames and phoneme balance. Japanese prolonged
  vowels, small-tsu closures and short timing edge cases are handled more consistently.
  The piano roll can show backend pitch alongside the host contour, restricted to written
  note spans.
* **Find settings and customize the workspace.** Search settings in Japanese or English,
  choose panel positions, and edit theme palettes for tracks, library categories, chord
  degrees, transport indicators and note-velocity gradients.
* **Overlapping SoundFont notes release correctly.** Releasing one occurrence of a pitch
  no longer prematurely cuts another held occurrence.

### Compatibility

* **Projects use format 26, and this release opens format 26 only.** Projects saved by
  v0.6.0 use format 21 and cannot be opened here; projects saved by v0.7.0 cannot be opened
  in v0.6.0. No automatic migration is provided.
* Model tools consolidate regeneration in `regenerate_clips`, with an explicit `take`
  policy, and send-level edits in `routing`. `set_effect` requires a slot.

## 0.6.0 — 2026-09-07

### Drums and generated parts

* **Drums have their own track and editor.** Dedicated percussion tracks use named drum rows
  and editable MIDI assignments. The built-in polyphonic kit supplies kicks, snares, hats,
  cymbals and toms, with shared hat choking. Composed percussion and MIDI channel 10 imports
  use drum tracks; drum tracks export on channel 10 without consuming melodic channels.
* **Measure and assign drum sounds.** Background analysis measures built-in, SoundFont and
  hosted instruments and proposes musical roles from their rendered audio. Apply a map for
  future generation, or retarget generated clips with an undoable command. Manual assignments
  remain available, and analysis alone changes no notes.
* **Shape generated parts in the inspector.** Drummer and the melodic Session Player offer
  complexity/intensity pads, phrasing controls and take selection. Each pad gesture is one undo
  step and preserves the seed. Shared drum kits retain independent settings for individual
  voices. Newly generated parts start on bar lines.

### The desktop

* **Audio tracks can show spectrograms.** Switch from the waveform to a frequency display
  calculated in the background. It follows clip trimming, stretching and looping while
  describing the source recording.
* **The window follows your appearance settings.** Themed title bars bring playback and panel
  controls together. Clearer icons and panel indicators, an interface font picker, custom
  colour themes and keyboard-friendly settings selectors improve navigation. The library has
  clearer grouping and search results, and macOS panel controls align with the window edge.
* **Singer controls show who is singing and what is happening.** Named voice and speaker
  selection, portraits and persistent render feedback make failures and stale takes visible.
  VOICEVOX speaker discovery runs asynchronously, and leading-consonant handling fixes
  first-beat synthesis failures.
* **LeapSinger joins the singing backends.** Exported acoustic models and NHVSing vocoders
  render locally through ONNX, selected through a `.leapsinger.json` entry. Model preparation
  is documented in `docs/singing-backends.md`.
* **Windows supports ASIO.** Choose the audio backend and inspect the buffer size actually
  reported by the device. Source builds can download a missing standard SoundFont in the
  background; release archives continue to include the standard sounds and Japanese dictionary.

### Files, Agent and MCP

* **Autosave preserves the last manual save.** Unsaved changes go to a private session
  snapshot, including before the first save. Save and Save As write the permanent document;
  closing without saving keeps the last manually saved document.
* **Model tools can revise an existing project.** Expanded clip, harmony, routing, effect,
  automation and file operations support local edits, with checkpoints and protection against
  conflicting disk changes. Shared schemas and `tool_help` expose exact arguments. Invalid
  calls receive corrective feedback, while repeated failures stop the tool loop.
* **Preview and compare actual audio.** Short previews are available as local WAV files and
  MCP resources. The `listen` tool sends excerpts to a separately configured audio-capable
  critic. The optional Python reviewer is in `tools/audio-review` in the source checkout;
  release binaries include the tool interface, not that service or its model weights.
  Reviews remain experimental and depend on the chosen model.

### Compatibility

* Project format advances from **19 to 21**. Older percussion tracks migrate from explicit
  source or drum metadata while preserving their stored notes and performance. **Every project
  saved by this release uses format 21 and cannot reopen in v0.5.0**, including projects without
  drums.
* Native Auris voice metadata remains version 2; existing v0.5.0-compatible voices need no
  re-export. LeapSinger rerenders can differ with the same seed; saved audio takes preserve
  the performance.
* Model calls now require `add_track.kind` and `add_clip.name`. The `set_effect` schema requires
  an explicit slot.

## 0.5.0 — 2026-09-05

### The voice trainer moved in

* **`training/` is now part of this repository.** The Python project that trains the singing
  voices — PyTorch and Lightning, its own `uv` environment, its own documentation — was a
  repository of its own (`uthree/auris-singer`) and is now a directory here, history and all. It
  is not part of the Rust workspace, `cargo` never sees it, and no release archive carries it.
* **The voice file format is checked across both languages.** An exported `.onnx` is a contract
  between the trainer that writes it and `auris-singer` that reads it, and several halves of that
  contract were written down twice — the metadata key, the format version, the reserved symbols,
  the phoneme table down to which symbols are voiceless. Nothing could compare them while the two
  lived apart, to the point where a comment in `auris-vocal` asserted that its voiceless list
  matched the trainer's symbol for symbol: true when written and unverified ever after.
  `training/tests/test_host_contract.py` is that comment executable, and CI runs it on every
  change to either side.
* **PyTorch is no longer pinned to a CUDA index.** The trainer named the CUDA 12.8 wheels
  outright, which is right on a machine with a card and wrong on every other;
  `uv pip install --torch-backend=auto` reads the driver and chooses.
* **A voice is measured through the host, not only through PyTorch.** Training's validation
  sings in PyTorch and export's verification compares one runtime against another on random
  inputs; neither sees what `auris-singer` does with the file — the chunking of a long
  timeline, the arrangement of frames into tokens, the energy scale, its own noise, its own
  copy of the runtime — or what `auris-vocal` decided before it. `training/scripts/evaluate_host.py`
  sings the validation set's own curves through the application and reports the trainer's
  own metrics beside a PyTorch reference and beside the same utterances sung as one song, so
  a seam or an arrangement bug shows as a number; `--score` composes from lyrics and sings
  through `auris sing`, the path a person walks. Two CLI commands are the doors: `auris
  frames` writes what a singer track will be sung as, and `auris sing-frames` sings such a
  file through a voice into a WAV, with `--report` writing the session's account of the render
  — chunks, load and render time, which processor sang.
* **The words are measured, not only the tune.** The corpus run splits its spectral distance
  by the manner class of the phoneme on each frame — vowels, consonants, the sibilants on
  their own — and measures the sibilant tilt, the energy above 4 kHz against below on /s/
  frames, render against recording. It is the consonant-width study's measurement made a
  permanent column: a voice that tracks its pitch to the cent and hums through every /s/ now
  shows it as a number.
* **A rest is a seam.** The singer cut a timeline into inferences only where twenty seconds
  of frames forced it, so a four-line verse with two seconds of rest between the lines was
  one inference — and a voice is trained on phrases cut at their pauses, so a rest longer
  than a breath inside one inference is a place it has never been. Measured, the lines after
  the rests came out with phoneme error rates of 0.47 and 0.67 sung whole, 0.10 and 0.23 sung
  each in its own inference. Chunks now break at every rest longer than half a second as
  well, which costs nothing audible since the cut was in silence anyway.
* **A voice says how loud its consonants are, and the frames listen.** The energy a singer
  track's frames carried was the note's velocity on every phoneme, a plateau — and measured
  on JSUT-song a voiceless plosive or fricative sings twenty-odd decibels under the vowel
  after it, a voiced consonant six to nine, an approximant three. A /k/ at the vowel's level
  is a /k/ the model has never heard, and on the labelled corpus that plateau alone cost the
  phoneme error rate 0.25 → 0.56, more than the consonant widths and the note-flat pitch
  together. An export now carries `phoneme_levels`, measured by
  `training/scripts/measure_phoneme_levels.py` from a labelled dataset the way the widths are
  measured from labels; choosing the voice copies the table into the document beside the
  widths, and `auris-vocal` turns each consonant down by its measured decibels.
* **The pitch travels between notes that touch.** The frames a voice was fed held each
  note's pitch to its last frame and jumped on the first frame of the next, and no singer
  does that: measured on JSUT-song, across 1,568 note changes of a semitone or more, the pitch
  takes a median 60 ms to cross from one note to the next, starting some 20 ms before the
  next note's first phoneme and ending 50 ms after it. A model trained on that has never
  seen a step. `auris-vocal` now draws an 80 ms straight line centred on every boundary where
  one note ends exactly as the next begins, each half capped at a quarter of its note. It is
  a note change, not a portamento: a rest between the notes leaves each on its own pitch, and
  a fall or a scoop written on either note replaces it, since those are the slides somebody
  meant. The roll's sung pitch curve draws the same line. Through the host over ten takes the
  words came out at a phoneme error rate of 0.29 against the step's 0.30, inside the spread
  between takes; the line is there because every voice was trained on one, not for that
  number.
* **A voice can start from another run's weights.** `training/scripts/train.py --init-from`
  takes the generator and discriminator out of a checkpoint and nothing else — no optimizer
  state, no step count — so a voice can be pre-trained on a speaker's read speech and finished
  on their songs. `configs/preprocess/jsut.yml` prepares JSUT, the JSUT-song singer's 6.6 hours
  of prose, through the song's own preparation script; the consonants a 21-minute singing
  corpus holds a few hundred of, the speech holds thousands. Measured on the `base` voice,
  speech first and then the song took the corpus phoneme error rate from 0.20 to 0.12 against
  the recording's own 0.09, and a composed verse's from 0.31 to 0.23 — the stops and the
  flap, which the tally had named, most of all.
* **The Namine Ritsu preparation writes its labels too.** The database's hand-corrected mono
  labels were read for the phrase boundaries alone; `prepare_namine_ritsu.py` now writes them
  out as seconds per phoneme beside each phrase, and the preprocessing config names the
  folder, so the voice trains on the labels the way JSUT-song does.
* **A batch is all-labelled or all-searched.** Training takes the labelled durations only
  when every utterance in a batch has them, so a corpus mixing a labelled source with an
  unlabelled one — JSUT-song beside VocalSet — quietly sent most of the song's batches back
  to alignment search. The bucket sampler now keeps the two apart. VocalSet's clips carry
  labels of their own besides: a clip is silence, one vowel, silence, and the silence
  detection that cut it is its alignment.
* **The consonant tables are the speaker's.** A voice's consonant widths and levels were one
  table for the whole model; a model trained on several corpora now carries one of each per
  speaker, and choosing a speaker copies that speaker's into the document. The metadata format
  is **2** for it — a version-1 table has no speakers and would read as no table at all, so
  the host refuses a version-1 voice with a line saying to re-export it, and the exporter
  refuses a version-1 table. `measure_phoneme_durations.py --data` measures every speaker of
  a labelled dataset at once, as the level script always did.
* **A voice's speakers can be chosen.** A voice trained on several corpora carries one
  speaker per source, and the host always sang the first. A singer track now names the
  speaker who sings, saved with the document and part of what pins a take; **Track → Next
  Speaker** moves round the voice's list, `auris sing --speaker` and `auris sing-frames
  --speaker` take the name, the `sing` tool has a `speaker` argument, and
  `evaluate_host.py --speaker` measures one. A name the voice does not have is refused with
  the ones it does, at the command and never mid-render. `train.py --init-from` lets the
  speaker tensors start afresh, so a multi-speaker base can finish as a single voice.
* **A consonant releases into its vowel.** The level table turns each consonant down by
  its measured decibels, and the frames held that level to the consonant's last frame — a
  stop at its closure's level to the end, which is a stop that never bursts. Measured on the
  labels, a voiceless plosive sits 25 dB under its vowel through the closure and 8 dB under
  it over its last 20 ms, and every consonant class rises the same way. The last twenty
  milliseconds of a consonant are now sung at the vowel's level. Through the host over ten
  takes of the composed verse, /k/ was heard as /k/ 37 times in 40 instead of 25 and the
  phoneme error rate went 0.23 → 0.13.
* **The listener says which phonemes it lost.** The phoneme error rate was one number per
  column; the host evaluation now keeps the edit path behind it and tallies every phoneme
  asked for against what was heard, over every take of every utterance. The table ends with
  the worst phonemes — asked, heard right, dropped, heard as what — and the phonemes the
  listener inserted, and the report carries the counts per column.
* **The host spells ざ and にゃ the way the voices were trained.** Both of `auris-vocal`'s
  front-ends — the kana table and the OpenJTalk map — wrote ざ行 as `z` and にゃ行 as `nʲ`,
  while the trainer's own OpenJTalk map writes `dz` and `ɲ`, so every voice was trained on
  those and the host sang ざ, ず, ぜ, ぞ, にゃ, にゅ, にょ through embeddings nothing had ever
  trained. Both symbols were in the phoneme table, which is all the contract checked; it now
  also checks that every symbol the host can emit is one the trainer's front-end writes.
* **A corpus's labels align the training, where it has them.** Training recovered every
  phoneme-to-frame alignment by monotonic alignment search, labels or no labels, and
  measured against JSUT-song's labels the search gives ɕ two thirds of its frames and ts
  under three fifths, one ɕ in three no more than two frames, and puts a boundary
  100–170 ms off on average — a consonant's worth. A preprocessing source can now name
  a `duration_dir` of labelled seconds per phoneme; the preprocessor stores them as frames,
  training expands the phonemes by them and skips the search (`data.use_durations`), the
  host evaluation measures every voice on the same labelled alignment, and
  `scripts/compare_alignment.py` prints the search against the labels by class.
  `scripts/prepare_jsut_song.py` writes the durations beside the transcripts.
* **And whether the words can be heard.** `--asr` transcribes every render with a
  recogniser in the voice's language — ReazonSpeech for Japanese, the `asr` extra — turns
  the transcript back into IPA through the trainer's own front-end and reports the phoneme
  error rate against what was asked for, with the recording's own rate beside it as the
  ceiling a speech recogniser reaches on song. Another language is one class registered
  under its code.

### The words write the tune

* **Singing synthesis can take the GPU.** Settings → General chooses where a voice model
  runs its inference: Auto (the default) sings on the platform's own GPU provider —
  DirectML on Windows, Core ML on macOS — wherever the runtime offers one, and falls back
  to the CPU where it does not, including mid-render: a provider that accepts the session
  and then refuses its shapes (DirectML does, to this model family, today) demotes the
  voice to the CPU and the render finishes. Forcing GPU makes those refusals visible
  errors instead; CPU opts out entirely. The choice applies from the next render — no
  relaunch.

* **Consonants take the width their voice measured.** A newer auris-singer export carries
  per-phoneme consonant durations measured from its training data (`phoneme_durations` in
  the model's metadata — consonant length in sung Japanese spans a factor of three by
  phoneme class, so one fixed width mistimed half the inventory). Choosing the voice copies
  the table into the document beside its name, and everything that lays phonemes out reads
  it: the sung frames, the drawn segmentation, the divider grab, the dragged-note preview.
  Old exports, and tracks with no voice, keep the fixed sixty milliseconds. A table in a
  unit this build cannot read is refused outright rather than misread by two orders of
  magnitude.

* **Compose from lyrics, the Orpheus way.** `compose_lyrics` at both model doors — and
  `Session::compose_from_lyrics` beneath it, for every frontend to come — takes Japanese
  lyrics and writes a song: phrases cut where a singer breathes, one note per mora, and a
  melody found by dynamic programming under the constraint Orpheus made famous: the tune
  must not contradict the lyric's spoken pitch accent. Chords are stamped visibly into the
  harmony lane first (王道進行 by default; a harmony already written is left alone), the
  standard band comes along behind on its usual recipes, and every note lands carrying its
  mora and phonemes, ready for `sing`. Kana lyrics compose without any dictionary — the
  accent constraint simply has nothing to say, and the answer says so — while a configured
  Japanese dictionary reads each phrase's accent nucleus and makes the melody follow the
  words. The same lyrics and seed write the same song.
* Under the hood, three seams left open on purpose: `Contour` (rise / fall / no-fall /
  free) lives in `auris-core` and names no language, so another prosody — or a learned
  model — can produce it; the accent analysis in `auris-vocal` reads jpreprocess's own
  accent phrases, from the same dictionary run that already yields phonemes; and the pitch
  search in `auris-compose` is one function with rhythm assignment as its own stage, so a
  richer rhythm scheme or a trained melody engine can stand beside either without touching
  the rest.
* **In the window: File → Compose from Lyrics…** — also findable in the command palette,
  with an empty keystroke slot for whoever wants one. Type the words — Return breaks a
  phrase, secondary-Return composes — and the piano roll opens on the song; every run draws
  a fresh seed and the status bar names it,
  so a take can be asked for again at any of the model doors. The refusals speak through
  the same field: empty words, or kanji with no dictionary anywhere, say exactly that.
* **Lyrics join the song sheet, right on the sheet.** The sheet's third column is now the
  words themselves: one multi-line box per section, in the order the form plays them, no
  button and no popup between the writer and the verse. Click a box and it is a real editor
  in place — Return breaks a phrase, Tab walks to the next section, a click lands the caret,
  the IME composes where the text is — and every keystroke is already on the sheet's dials;
  Escape just puts the keyboard down. The margin measures the words as they are typed: a
  note count per line (one note per mora), and in each box's heading the bars the sung
  rhythm needs against the bars the section has — red once the words would outrun it, and
  computed by the very reading and rhythm Write uses (`Session::measure_lyrics`), so the
  display cannot drift from what happens. The parts moved beneath to make the room: a strip
  of cards, two abreast, scrolling past its height. The `.asong` format grows the matching
  `lyrics = "..."` field, round-tripped like every other, shown in the annotated reference
  example. Writing the piece adds a Vocal track beside the band, one clip per playing of
  each lyrical section, the melody searched over that section's own harmony; every playing
  of a chorus sings the same chorus. Lyrics nobody can read cost their sections and are
  named in the report, never the piece. File → Compose from Lyrics… grew the same multi-line
  field: Return breaks a line there too, and secondary-Return composes.
* **A composed vocal arrives ornamented, by rule.** The first note of each phrase scoops
  in, notes held past half a second sway (the vibrato waits out the front of the note and
  fades in), and the line's last note falls away — the phrase-final syllable is now held a
  half note, which is both what a sung phrase does and the room the sway needs. The
  ornaments are the ordinary scoop / fall / vibrato fields, visible on the pitch curve and
  editable one by one; the rules are a starting point, never a verdict.
* **Singer voices join the library, on the instruments' own terms.** The browser grows a
  Voices section: every `.onnx` in a `Voices` folder — beside the binaries, in the
  configuration directory, or under `AURIS_VOICES` — plus any folder registered from the
  section's *Add Voice Folder…* row (remembered, never copied, exactly like plugin
  folders). One click puts a voice on the selected singer track the way one click puts a
  sound on an instrument track; the search box finds voices by name beside everything
  else; Track → Choose Voice… keeps the file dialog for the one-off file somewhere
  unusual.
* **The Japanese dictionary now ships with a release.** `naist-jdic` (jpreprocess's build,
  BSD-3-Clause) travels in a `Dictionary` directory beside the SoundFonts — inside the
  bundle on macOS — fetched at packaging time by `tools/fetch-dictionary.sh` against a
  digest recorded once, in `auris_session::library`, where the fonts' manifest already
  lives (`auris dictionary --manifest` prints it, `auris dictionary` says what is
  installed). Kanji lyrics read out of the box, and a melody composed from lyrics follows
  their accent out of the box. The settings entry becomes an **override**: choose a folder
  to swap in your own build, Clear to return to the shipped one, `AURIS_DICTIONARY` to
  point the search elsewhere entirely. The shipped archive is v0.14.0's — jpreprocess's
  v0.15.0 release ships no standalone dictionary — and the accent test proves it loads
  under the 0.15 crate rather than assuming so.

## 0.4.0 — 2026-08-31

### The singer gets a real voice

* **Singing-voice synthesis works end to end.** A singer track can now be pointed at a trained
  voice model — one self-contained `.onnx` file, chosen the way a SoundFont is and left where it
  lies — and asked to **sing**:
  notes and lyrics become frames, the frames become a waveform, and the waveform lands in
  `Audio/` as the track's *take*, an ordinary audio source that plays, exports and reopens
  with everything else. Track → Choose Voice… and Track → Sing in the window (the render runs
  off the main thread behind the export overlay, with the same stop button), and
  `auris sing <project> [--track <name>] [--voice <model.onnx>] [--seed <n>]` at the command
  line.
* **A take is kept, never silently rewritten.** Every random choice is pinned by a seed the
  document stores, so the same document, seed and voice render the same audio on any machine.
  Editing notes after a render leaves the take playing — a voice someone chose does not fall
  back to the formant preview over one edited word — and the track header says
  *behind the notes* until Sing is pressed again. Clicked notes still audition through the
  preview instrument while a take plays.
* **The take keeps up with the score by itself.** Once a track has a voice, editing the notes
  *is* the ask: shortly after an edit settles, the window re-renders the take in the
  background — no overlay, no button, just the header badge reading *… ♪ voice* while the
  CPU is spent, which is the standing rule that a cost switched on without a click must say
  so on screen. A burst of edits coalesces into one render; an edit landing mid-render
  cancels the stale work between chunks; a manual Sing or an export takes the stage and the
  background render steps off it. Refusals worth acting on — an unsaved project, a voice
  that stopped loading — are said once in the status bar rather than once per frame, and an
  empty or voiceless track is simply left alone.
* **The model doors sing too.** Three additions to the toolbox, identical over MCP and in the
  agent panel: `add_track` accepts kind `singer`, `write_lyrics` lays a phrase across a clip's
  notes one syllable each (`notes` reads the words back beside the pitches), and `sing`
  renders the track through its voice model into the project's take — so a model can write a
  song and make it sing without a window open. Twenty-nine tools in all.
* **A dragged note previews in the real voice.** Grabbing or dragging a note on a voiced
  singer track no longer strikes the formant instrument: the model sings that one note — its
  own syllable, half a second at the grabbed pitch — in the background, and the engine plays
  the render at once, transport rolling or not. Renders are cached by voice, seed, pitch and
  syllable, so a drag is instant everywhere it has already been; short sequences sit well
  inside what a desktop CPU renders faster than real time. Tracks with no voice keep the
  formant preview, and chords stay on the instrument path. Under the hood the engine grew
  one-shot playback: a pre-rendered buffer crosses the command channel whole, is mixed in by
  the callback without ever being freed there, and travels back up the retired-data channel
  when replaced — the `SetGraph` discipline in miniature.
* **The piano roll draws the sung pitch curve.** Editing a singer clip overlays the contour
  the voice will actually sing — the note's pitch plus its bend curve, in fractional
  semitones, with consonants riding their vowel and rests leaving a gap in the line — over
  the notes, the way vocal editors draw it. It is computed from the same frames the model is
  fed, cached against the document revision like the take badge, so what is drawn and what
  is sung cannot drift apart.
* **And the phoneme segmentation beside it.** The same frames say where each phoneme's time
  actually falls — the sixty milliseconds a consonant takes at a note's edge, the vowel
  stretched over the rest — and the roll now draws it: a faint divider inside the note at
  each cut, the symbol above the note at the position its frames begin. The old untimed
  phoneme list above a note yields to this wherever frames exist; zoomed far out the symbols
  step aside and the dividers stay.
* **The cuts are draggable.** Take hold of a divider and the phoneme to its left is pinned
  to that many seconds — stored on the note beside its phonemes (`Note::phoneme_seconds`),
  so the adjustment travels, saves and re-renders with the word. The timing rule lays the
  unpinned phonemes out around the pins, squeezing proportionally where pins outgrow the
  note; retyping a lyric clears its pins, the note's menu offers Reset Phoneme Timing while
  any stand, and one drag is one undo step.
* **A note can wear pitch ornaments: scoop, fall, vibrato.** しゃくり rises into the note
  from below, a fall drops away at its end, a vibrato sways around it once settled — each a
  handful of numbers stored on the note (`Note::scoop` / `fall` / `vibrato`), shaped by one
  public function (`auris_vocal::ornament_offset`) that the frames, the painter and the
  editor's grab test all read, so drawn, heard and grabbed can never disagree. The note's
  menu toggles each ornament on with defaults taken from singer measurements, and every
  ornament then carries a handle on the drawn pitch curve: the scoop's and fall's at the
  corner of the gesture (drag for span and depth at once), the vibrato's at the crest of its
  first sway (onset and depth). Scoop and fall cap at half the note so they cannot collide;
  ornaments are pitch, not phonemes, so they survive the lyric being retyped; one drag is
  one undo step, and the take re-renders itself afterwards like after any other edit.
* Under the hood: the new `auris-singer` crate runs the model on the CPU via onnxruntime,
  cutting the timeline at silences into chunks of at most twenty seconds — the model's
  attention grows with the square of the frame count, and a whole song in one inference has
  taken a machine down — and deciding each frame's voicing from the phoneme class
  (`auris_vocal::is_voiceless`), never from `f0 > 0`, which would hum through every /k/.

### The conversation moves into the window

* **The Agent panel** — View → Agent, docked on the right beside the inspector the way an
  editor's chat sidebar sits. Ask for a piece, watch each tool call land in the transcript,
  read the answer; provider, model, URL and API-key variable are set in the panel and saved
  to the shared settings, which `auris-agent` on the command line now reads as its flag
  defaults. The window spawns `auris-agent --json` beside its own binary and speaks JSON
  lines over its pipes, so the frontend boundary holds: the window never learns what an LLM
  client is.
* The two ends of one file, settled: the window **saves before every message**, so the model
  always reads the document as it stands; when a tool call writes the project back, the agent
  reports it (`changed` events, from the new `auris_toolbox::WRITES_PROJECTS` list) and the
  window reloads — automatically while it holds nothing unsaved, by an offered button when it
  does. The whole policy is a plain function with tests; the window only obeys it.
* `auris-agent --json`: newline-delimited JSON for a host program — `{"say": …}` in;
  `ready`, `call`, `result`, `changed`, `answer`, `error` out. A provider failure is an
  `error` event rather than an exit, because the host's window is still open.
* From the first live sitting: **provider and model are both picked, not typed** — the panel
  runs the new `auris-agent models` (Ollama asked in its own words, context windows included;
  OpenAI-compatible via `/models`) and fills a dropdown, refetching when the provider or URL
  changes. A **context gauge** in picocode's image sits over the input — `↑ prompt ↓ written`,
  a bar filling the chosen model's window, yellow from 60% and red from 85% — fed by token
  counts that now ride every `answer` event. **Tool rows open on a click** to the whole answer
  the model saw, which makes the transcript the loop's log. And a send with no model
  configured now says so in the transcript instead of silently doing nothing, which is what
  the first Enter ever pressed in the panel ran into. From the sittings after it: **picking a
  model applies it on the spot** — the choice writes through to the settings as the menu
  closes, and Enter in the chat treats a completed settings form as applied, so the Apply
  button now only serves the typed fields.
* **The model can edit the arrangement in place.** Six tools at both model doors, so one more
  part is an edit rather than a recomposition: `add_track` (a new track in an existing
  project, voiced by a built-in id or any General MIDI sound by name or number — the shipped
  font is adopted into the project in the same step), `add_part` (a generated part written
  onto a track from the harmony already under the song, recipe kept so `another_take` and
  `write_again` apply), `set_instrument`, `rename_track`, `remove_track`, and
  `list_instruments` for the vocabulary. Twenty-three tools in all. Behind them,
  `Session::set_track_general_midi` is new: font adoption and preset choice as one undo step.
* **The window notices another writer.** Edit an open project from outside — the MCP door
  driven by Claude Code, a sync service, anything with the file — and the window follows: it
  reloads silently while it holds nothing unsaved, and puts a Reload button in the status bar
  when it does, saying what stands to be lost either way. While that choice stands, autosave
  holds its fire — writing over another writer's version is a decision, and ⌘S is where
  decisions are made. Watching is a half-second stat of one file; the whole policy is two
  tested functions (`should_autosave` grew an `overwritten` clause, and
  `external_change_action` is the window's side).
* **The model can place notes, and derive a band from them.** Four more tools at both doors,
  for the melody-first way around: `add_clip` opens an empty clip, `edit_notes` places and
  removes notes by name and bar in one call ("F#4", bar 2, beat 3.5), `notes` reads a clip
  back numbered in time order — the numbers are the removal address — and `accompany` reads a
  melody clip and writes the key, the chords and a backing band under it without touching a
  note of the tune, `Session::accompany` finally reachable from outside the window.
  Twenty-seven tools in all.
* **The model can be handed audio.** `auris-agent --attach mix.wav "how is this?"` sends the
  file base64-encoded as an OpenAI `input_audio` content part beside the words, and the JSON
  wire takes `{"say": …, "audio": ["mix.wav"]}` per message. OpenAI-compatible servers only —
  Ollama's API has no audio field, and the agent says so up front rather than after the
  request is built. wav, mp3, flac, ogg, aac, aiff and m4a are typed by extension.
* A review of the two model doors and the panel, and the mends it asked for: a silent reload
  no longer leaves a rename sheet open over a document that is gone (the sheet comes down
  with the document that raised it); an audio attachment over 25 MB is refused by its size
  on disk before a byte is read; the `models` listing gives up after twenty seconds instead
  of parking a thread behind a server that never answers, and a second press of refresh no
  longer stacks another question behind the first; a non-UTF-8 line on the `--json` wire is
  an `error` event, as promised, rather than the end of the process; `edit_notes` refuses a
  velocity outside 0-1 the way its siblings refuse their ranges — and its description now
  names the real default, 0.75, with a test pinning the prose to the constant; absurd
  octaves and bar counts are refused rather than overflowed.

### The model gets its hands on the mixer

* Five tools at both model doors, asked for by the first model to drive the improve loop —
  it had spent an afternoon moving tenths of an LU by reseeding parts, against problems that
  were mixer-level all along. **`mixer`** reads the whole board: every fader, pan, send and
  effect parameter with its key, value and range. **`set_level`**, **`set_send`** and
  **`set_effect`** move one each — the master limiter's `input_db` is now a dial a model can
  back off when `analyze` says the climax is pinned. **`section_gain`** holds a track's (or
  the master's) gain at a level across one named section: dynamics without rewriting a note.
* Behind that last one is a new session command, **`Session::hold_automation`** — hold a
  parameter at a value across a stretch, short ramps at the edges, the surrounding lane (or
  the fader's own position) preserved, holds on different sections composing, one undo step.
  Every frontend gets it; the desktop's automation lanes draw what it writes.

### The doors meet a model where it stands

* Every tool that opens a project now resolves its path the way `compose` saves: absolute
  (relative asks are read against the host's working directory), and reaching one folder down
  when `Name.auris` really went to `Name/Name.auris` — the nesting is one-to-one, so it is
  walked rather than taught as an error. `compose` and `render` answer with absolute paths,
  because that line is what a model copies its next call from. Found live: a gemma-class
  8B model handed back exactly the relative shorthand it had asked `compose` for, stalled on
  file-not-found before the change, and completed the same loop after it.

### A fourth frontend, where Auris dials the model

* **`auris-agent`** is the mirror of `auris-mcp`: instead of waiting for a model's harness to
  connect, Auris connects to the model — a local [Ollama](https://ollama.com) server
  (`--model qwen3:8b`), or anything speaking the OpenAI chat-completions dialect behind
  `--provider openai` and `--url` (OpenAI, LM Studio, vLLM, OpenRouter) — hands it the same
  twelve tools, and runs the loop itself via [rig](https://crates.io/crates/rig). With a
  prompt it asks once and prints the answer on stdout, narrating each tool call on stderr so
  a pipe keeps the answer and a person sees the work; without one it holds a conversation,
  carrying the transcript forward — the improve loop with a person in it. An API key is only
  ever named by environment variable, never typed into a command line.
* The tools themselves moved into **`auris-toolbox`**, a presentation crate for the reader
  that is a model, the way `auris-i18n` is for the reader that is a person: one module per
  tool — name, description, argument schema, work — shared by both doors, so `compose` at the
  MCP door and `compose` at the agent door are the same text, the same schema and the same
  code by construction. (The MCP macro reads descriptions only from literals, so that door
  carries a copy — held word-for-word equal to the toolbox text by a test.) The agent's whole
  loop is itself under test against a scripted OpenAI-compatible server: the fake model calls
  a tool, the real toolbox answers, and the answer rides back over the wire.

### A third frontend, for readers that act on the answer

* **`auris-mcp`** puts the same headless session behind the
  [Model Context Protocol](https://modelcontextprotocol.io), over stdio, so a language model's
  harness can drive Auris as tools — `claude mcp add auris -- ./target/release/auris-mcp` is
  the whole installation. Seven tools cover the loop of writing a song and hearing it:
  `spec_reference` teaches the `.asong` format by example, `check_spec` validates a draft and
  answers with every default filled in, `compose` writes and saves the piece, `render` makes
  WAV files (the mix, or stems), `describe` reads a project back, and `list_presets` /
  `list_progressions` are the quotable vocabulary. Errors are tool answers rather than
  failures — a rejected spec names its lines and fields, which is exactly the loop a model
  iterates in.
* The loop that improves a piece: **`analyze`** renders a project and listens in the model's
  place — loudness and peaks for the mix, per named section (the dynamic arc as numbers), and
  on request per track alone, soloed through its buses. Behind it is a new session command,
  `Session::analyze`, so every frontend can ask the same question. Against the answer a model
  edits the spec and composes again, or aims **`another_take`** (same ask, next seed) or
  **`write_again`** (same seed, follows the harmony as it stands now) at one clip, addressed
  by the numbering `describe` now prints beside every clip — along with each clip's recipe,
  seed, and whether a hand has edited it. Every take names its seed, and `another_take` takes
  a named `seed` back — the first model to drive the loop lost a take it liked behind the
  advancing counter, and a rewrite that measured worse should never be a one-way door.
  **`teach_progression`** keeps a chord progression by name on this machine;
  **`forget_progression`** takes it back out.

### Arrangement: the joins learn a second word

* A new part role, the **riser**: General MIDI's reverse cymbal (program 119), written by the
  same writer that places the crash and answering the same question one section early — it
  swells through the last second before every arrival the crash then opens, the sample's own
  peak landing five milliseconds ahead of the downbeat (measured on the shipped font; the lead
  converts per section tempo, so the swell is the same second of cymbal at any speed). Declare
  it with `role = "riser"`; the pop-band, city-pop and synthwave presets now do.
* A piece can end by leaving the room: **`ending = "fade"`** rides the master fader from unity
  to silence across the final eight bars (or the whole final section, where it is shorter), and
  is the composer's first piece of written **automation** — the ride arrives as an ordinary
  lane on the master gain, in the same view as one drawn by hand, so it can be reshaped or
  deleted like anything a person wrote. A fading piece takes no landing bar; the fade is the
  deliberate refusal of one.

### Performance: the score does not change, the playing does

* Any note clip can now carry a **performance**: humanize, swing and gate dials in the
  inspector that change what is *heard* — playback and MIDI export both — while the piano roll
  keeps showing the notes exactly as written. Setting a dial back to its resting position
  removes it entirely; **Keep the Performance** writes what is heard into the notes, the same
  trade as freezing a generated clip's recipe. The format version moves to 18 for the new
  field.
* The humanize wander is drawn from a seed stored in the file, so a project sounds the same on
  every open — and it is drawn afresh for **every pass of a loop**, so a repeated bar is loose
  differently each time around instead of rehearsing the same accidents. Its feel is
  calibrated to the composer's own: the same milliseconds of wander, the same velocity spread,
  at every tempo.
* A transpose transform exists alongside the three dials (session API only for now), and the
  stack is ordered — the panel keeps swing in front of humanize, so the swing still finds its
  offbeats before the wander moves them off the grid.
* **The composer performs through the same stack now.** A generated clip's text lands on the
  grid — only the groove's swing is still written — and its feel arrives as transforms on the
  clip: the wander per pitched part, plus a new deterministic **lean** (the hat a touch early,
  the snare laying back, exactly as the composer always played them). One Humanize dial edits
  it, in the Performance section; the recipe's own humanize dial is gone, and regenerating or
  re-rolling a clip touches the text alone — the feel you set stays set, though another take
  re-seeds the wander so one number still names both. The kit keeps time as before and, being
  wander-exempt, no longer varies its stroke with the dial. The format version moves to 19 for
  the new transform kind.
* **A generated clip knows when it has been edited by hand.** Every write stamps a digest of
  the notes into the recipe, and a clip whose notes have drifted from it shows a standing note
  in the inspector — "edited by hand; writing it again replaces the edits" — for as long as
  they differ. Undoing the edit clears it, a resize or a split does not raise it, and nothing
  is blocked: regenerate still does exactly what it says. Files from before this field simply
  never warn.
* A saved file now records **which build saved it**. Opening a project another build saved puts
  a note on the status line (and on the command line's stderr): the piece sounds exactly as
  saved, but regenerating any clip writes in the current composer's style — so a take worth
  keeping wants freezing first. Informational only; nothing is blocked.

### Singer tracks: notes that carry words

* A new track kind for a singing-voice synthesiser. Its clips are ordinary note clips — the
  piano roll, the lanes and every clip gesture apply unchanged, and a melody moves freely
  between an instrument track and a singer track — but each note can carry a **lyric** and the
  **IPA phonemes** it is sung as. The format version moves to 17 for the new track kind.
* **Double-click a note to type its word**; Return commits and walks to the next note, so a
  verse is typed straight through. *Write Lyrics…* lays a phrase across the selection one mora
  to a note; *Edit Phonemes…* corrects a reading by hand and leaves the word as spelt.
* **Kana lyrics need nothing installed.** Kanji is read through a Japanese dictionary — a
  prebuilt `naist-jdic` folder from the jpreprocess releases, named in *Settings → General*
  and loaded where it lies, like a SoundFont. Only new kanji ever asks for it, with an error
  naming the setting.
* **File → Export Singer Frames…** writes what a voice model consumes: phoneme id, pitch in
  Hz and energy per 10 ms frame (the hop is stored on the track), as JSON. Pitch is the note
  plus its bend curve; energy is the velocity under an envelope, scaled by controller 11.
* Until a model is wired in, the track previews through **Vocal**, a new built-in instrument —
  three formants over a saw, one open vowel — that answers the modulation wheel with vibrato
  and the expression pedal with level, the same controller the frames read as energy.

### Four more colour schemes

* **One Dark, One Light, GitHub Dark and GitHub Light** join the four the application shipped
  with, so a project can be worked on in the palette the rest of the desk is already in. Each is
  the editor theme's own numbers — its background's hue and lightness, and the blue it marks a
  selection with — and the other thirty colours are derived from those, as every scheme's are.
* They are held to the same rules as the rest: the surfaces stack the same way round, body text
  clears 7:1 on the hardest of them, and a group's mark can be seen at every hue. Two of the four
  had to give a little to pass — One Dark's window is a shade deeper than the editor's, or a
  failure in the status bar would not have been readable, and GitHub Light's is a hair under white
  so the timeline still sits below the window it is cut into.

### The whole band can hear itself

* **Monitoring is a switch per track**, like the arm, and up to eight play at once — each through
  its own strip and its own armed input channels. A band therefore hears itself the way it will be
  recorded: every player through their own fader, their own effects and their own microphone.
* The ninth is refused rather than silently dropped. Every path back into the mix is a ring that
  has to exist before the input device starts, because the input callback may not make one.

### A meter for every armed track

* Each armed track's header shows **what is arriving on its own input channels**, as a thin bar
  beside the one that shows what the track puts out. Four microphones on a four-input interface
  are four readings; the transport bar's meter stays what it was, the whole device in one number.
* It appears only while the track is armed and something has the device open, and it latches a
  clip like every other meter — cleared with the rest by clicking the master block.

### Two takes can be joined without a hole in the join

* **Crossfades.** Drag one clip over another on the same track and let go: the join is shaped as
  part of the same undo step as the move, the earlier fading out across the overlap while the
  later fades in across the same stretch. How long the join is is how far you dragged — nothing
  moves to make room. A fade you drew is never written over, and **Crossfade** on either clip's
  menu makes the join on demand where one is.
* **Fade-In Shape** and **Fade-Out Shape** on the same menu choose the curve by hand, for a join
  made by dragging a fade rather than by asking for one.
* A clip's fades now carry a **shape**, one for each edge. An edge fade stays a straight line;
  a crossfade uses the equal-power curve, so the pair holds its level through the middle of the
  join instead of dipping about three decibels there. The arrangement draws the curve it plays.
* **The project format is version 16.** An older build ignores the shapes, so every crossfade in
  the piece would play as two straight ramps with a hole in the middle — and the next save would
  write the shapes away.

### The mix, taken apart

* **Stem export**: *File → Export Stems…*, or `auris render --stems <folder>`, writes one WAV per
  track into a folder, named after the track. Each one is that track as it sounds soloed — the
  buses it is routed through included, so a part sent to a reverb arrives with its reverb.
* Buses get no stem of their own and muted tracks are skipped, so the set of files is the mix
  taken apart rather than the mix plus a handful of silent ones. Two tracks of one name still make
  two files.
* Every stem carries the master chain, because a stem is what the mix sounds like with one part in
  it. That means they sum back to the mix exactly where the chain is linear, and not where it is a
  limiter — one to bypass before exporting stems that have to add up.
* One graph, played once per track: a hosted plugin is instantiated once for the whole export
  rather than once per stem.

### Four bars before you have to play anything

* **A count-in**, one to four bars, chosen by right-clicking the metronome button. Press Record
  from a standstill and the click counts those bars before the song moves: the playhead waits
  where the take will begin, and the transport bar counts the beats down where it usually shows
  the take's clock.
* Bars are counted in the meter you are in and at the tempo where the take begins — fourteen beats
  for two bars of 7/8, four for two bars of 6/8 — and the click sounds for the count whether or
  not the click itself is switched on.
* It works at bar one, which is where it is wanted most: the count is held in front of the
  playhead rather than played through a stretch of timeline that would have to exist.
* Recording begins with the count rather than after it, so nothing of the first beat is lost to a
  device opening. The count is trimmed off the clip and kept in the file.
* Pressing Record over a song that is already playing starts recording at once. The bars are going
  past already.

### A band can go down at once

* **Every armed track records**, each from its own input channel — one file and one clip per
  track, from one press of Record. Arming a second track adds a take rather than moving the first
  one, which is what the arm button did before.
* A track takes the whole device where that is a pair or less and a single channel otherwise — the
  lowest one nobody else is reading — so four armed tracks on a four-input interface land on
  inputs 1 to 4 without anything being chosen, and one track through a stereo interface still
  records both sides. **Record Input** on a track's menu offers every channel on its own and every
  pair together, and picking one arms the track as well.
* A channel the interface does not have records silence rather than its neighbour: an arm outlives
  the box it was made for, and a take holding the wrong microphone would pass for a good one.
* Monitoring follows the channels the track it plays is armed to read, so listening to a track
  armed to input 5 plays input 5. Still one track at a time — there is one ring and it carries one
  stereo pair.
* A take on several tracks is one undo step, and the report says which of them came back with
  nothing.

### An effect can listen to another track

* **A compressor can be keyed from the kick drum.** An effect slot names a track to listen to, and
  the effect hears *that* instead of the signal passing through it — the built-in compressor, and
  any hosted CLAP plugin with a sidechain input, which has been handed a silent port since the day
  ports were handed over at all. The **Sidechain** row appears on the slots whose plugin has
  somewhere to put a key and nowhere else.
* What the effect hears is what the source puts into the mix: its chain, its fader, its pan and its
  mute. Pulling the kick down ducks less; muting it stops the duck.
* A key is an edge in the routing like an output or a send, so the track that makes it is mixed
  first, and one that would leave a strip waiting for itself is refused — left off the list rather
  than offered and then rejected. Deleting a track clears the keys read from it, and a file
  carrying an impossible one is repaired on open.
* Nothing pays for it unless it is used: a buffer per track something actually listens to, and only
  where the effect in the slot has a reading for one. A project with no key in it copies nothing.
* Format version 15.

### The shipped font's pianos play

* **`rustysynth` is forked into `vendor/rustysynth`, and reads the modulator lists the published
  crate discards.** A modulator is how a SoundFont says that a controller reaches a parameter, and
  the ordinary way to make a sampled sound respond to how hard it is played is to set a filter low
  in the generators and open it with one driven by velocity. MuseScore General's acoustic pianos do
  exactly that, so with the modulators thrown away the piano played through a filter nothing ever
  opened — twenty decibels under every other program in the font, and *falling* by twenty more
  between MIDI velocity 74 and 76, where a layer boundary swapped one static filter setting for
  another that the discarded modulators were meant to override. Playing harder made it quieter.
* One note at middle C now runs -21.1, -20.2, -18.4, -17.6, -14.3, -13.4, -12.1 and -11.3 dBFS
  across velocities 70 to 115, monotonic and level with the rest of the font. The jazz trio preset,
  whose piano and lead were both 25 dB under their own bass, composes to -14.1 LUFS instead of
  -16.9 with no fader running out of travel; it was -27.0 before any of this.
* Of the 128 melodic programs, 101 are unchanged to the sample, the three acoustic pianos come up
  19.9, 19.5 and 11.7 dB, and the other 24 move by less than 3 dB.
* Deliberately partial, and the fork's README says why: only the two filter destinations are read
  through modulators, only controllers that hold still for the length of a note are modelled, and
  the specification's own default modulator list is still not implemented. What a font says about
  loudness with a modulator is left alone, because the velocity-to-attenuation curve the sampler
  already compensates for would otherwise be counted twice.

### A composed piece arrives mixed

* **Composing ends by listening to what it wrote.** Every track is rendered on its own, measured as
  programme loudness to ITU-R BS.1770, and its fader moved until the part sits where a part of that
  kind belongs; then the whole piece is lifted onto −14 LUFS. A fader position is not a level — what
  a track is worth depends on the instrument that answered, and the same number on the same fader
  is a lead at −18.6 LUFS on the built-in synth and −25.8 through the shipped font. The eight
  presets used to span ten decibels, from −17.0 to −27.0 LUFS; they now sit between −14.0 and
  −17.9.
* **Compose → Balance the Mix** does it to the open project, for a piece written before this
  existed or one whose instruments have changed since. Only a track that knows what it is gets
  moved — the composer writes down what each part is aiming at, and a hand-made track has no such
  number — so running it over a mix of your own normalises the loudness and leaves your balance
  alone. Running it twice does nothing the second time.
* It costs a render per part and two of the whole piece, which is about two and a half seconds for
  an eight-part song, and the window does not answer while it runs.
* Two limits it reports rather than hides: a fader stops at +12 dB, so a part on an instrument
  quieter than that can reach ends up short and the status line says by how much; and the master
  fader sits after the master's effects, so the limiter's ceiling now guarantees what leaves the
  chain rather than what leaves the mixer.
* `auris_dsp::loudness` is the meter behind all of it — the K-weighting, 400 ms blocks and the two
  gates, with the filter re-derived per sample rate rather than tabulated at 48 kHz. Checked
  against libebur128 on five composed renders, agreeing within a tenth of a decibel.

### The composer plays steadier

* **A composed part no longer varies how hard it strikes by half its own level.** Every difference
  in strength the composer writes — the metric hierarchy, a ghost note, the lean across a phrase,
  the rise through a fill — is now played at a quarter of what it says, so a part's strokes sit
  within about a tenth of the level it is played at instead of a fifth to a half of it. The kit is
  where it was most audible: a rock hat ran from 0.20 to 1.00, which on an instrument whose every
  stroke is the same sound reads as a drummer who cannot hit the thing evenly. The proportions are
  scaled and not replaced, so a ghost is still the quietest thing in the bar and a downbeat still
  the loudest.
* **The timing wander is 6 ms at the top of the humanize dial rather than 15.** Fifteen was chosen
  against the default setting alone, and the presets ask for more than the default: measured across
  the eight of them it moved a jazz piano by up to 27 ms and an ambient bell by 25, which is not a
  player relaxing. Two parts written on one tick still do not land on one tick, and nobody is
  waiting for anybody.
* A section's intensity is untouched and keeps the whole of its travel: how hard a passage is
  played is a different question from how much one stroke of it varies, and it was the second one
  that sounded like bad playing. Both dials still reach 0, which is still a sequencer.

### The palette answers to English too

* **A command is found by its English name whatever language the interface is in.** A window drawn
  in Japanese shows 保存 and now also matches `save`, which is what the documentation, the
  keystroke chart and every other audio program call it — the language on screen is a display
  choice, and it should not decide which alphabet somebody has to type in. Both spellings are
  matched and neither is preferred: the better of the two scores counts, so a row cannot out-rank
  another merely by being matched twice. The key search in the settings window reads the same way,
  since the two lists are supposed to mean the same thing.
* The language rows are matched from both sides, since they are the one place where what is drawn
  does not follow the setting: `language` now finds 言語 · 日本語 from an English window, as it
  already found Language · English from a Japanese one.

## 0.3.0 — 2026-08-22

### Plugins somebody else wrote

* **Auris hosts CLAP plugins**, instruments and effects alike. They are found in the platform's own
  search paths, listed in the browser under the built-ins as one branch per file, and placed on a
  track or into a chain the way anything else is. The graph cannot tell a hosted plugin from a
  biquad, so automation, presets and the parameter panel work on one exactly as they do on ours.
* **A file's branch is shut until you open it**, and that is not about size: opening one loads it,
  and loading a plugin means running somebody else's code in this process. That has to be something
  a person did, rather than something a panel did on their behalf while they were looking for a
  reverb.
* **A plugin opens its own window**, floating above the application and told which window to stay
  above. Plugins that draw into a window rather than making one — anything built on JUCE, which is
  most of them — are lent a plain native window to draw into, because a host with nothing to give
  them shows nothing at all.
* **The parameters are asked of the plugin, not guessed from the document.** A preset loaded
  inside it, a knob turned in its own window, its own MIDI mapping: all of them move parameters
  the session never hears about. The document is asked first and the plugin second, so the panel
  beside a plugin's window agrees with the window.
* **A plugin is sent the note dialect it declares** — CLAP's own or MIDI, and the better half of
  each from one that speaks both. One that speaks neither gets no notes, rather than events sent
  into a void.
* **Where else to look is in the browser**, at the foot of the plugin list: point at a `.clap` or
  at a folder holding a hundred of them, and it is remembered. A plugin built in a working tree or
  kept on an external disk was previously unreachable however plainly it could be pointed at.

### The computer keyboard is an instrument

* **`a` to `;` is a piano** — Logic and GarageBand's layout key for key, including the keys that
  look arbitrary, because a layout a hand already knows is the whole point and one that is nearly
  the same is worse than one that is plainly different. `1` and `2` bend, `3` to `8` are the
  modulation wheel, `z` and `x` move the octave, `c` and `v` the velocity, and Tab sustains.
  ⌘K switches it on, and has to carry a modifier: a bare letter could not switch off a keyboard
  that plays nearly every bare letter.
* **The keyboard is drawn while it is on**, so which octave the hands are in, how hard they are
  striking and where the wheel was left are on screen instead of in your head. Every control lights
  while it is in force, and the bar across the top says where those seventeen semitones sit on the
  whole of MIDI.

### Audio follows the tempo

* **A recording can be stretched to the piece instead of being left behind by it.** Playing a file
  faster is a resampling away and takes the pitch with it; this is WSOLA, which lays overlapping
  windows down at a new spacing so every period inside one keeps its length and only the number of
  them per second changes.
* **Per clip, from its menu.** A clip knows what tempo it was recorded at and whether it should
  follow the piece's, and everything that asks how long it is asks what it plays as rather than
  what was stored — so the arrangement and the renderer come from one number.
* **A following clip says so on its face**: a pill at the end of its name bar reading the stretch
  as a percentage of the recording. The number rather than a mark, because 100 % is a clip being
  played untouched and 150 % is one being pushed half again as long, and only the second is a
  reason to go and listen closely.
* **Cutting one does not change how it sounds.** A split or a front trim writes down the tempo the
  clip was anchored to, so two halves of a take the far side of a tempo change still play as one
  thing.

### A curve on any parameter, and a lane on any controller

* **Right-clicking a control offers automation on it** — a mixer fader, a send level, a plugin's
  row in the inspector. The document has always held those lanes and the engine has always played
  them; the track menu could only ever name a track's own fader and pan, so a lane on anything else
  could be written by hand and never edited.
* **A lane slides or steps, and either can be changed afterwards.** The shape used to be guessed
  from the parameter when the lane was made, and the guess was final — a fader meant to drop on the
  bar line rather than slide into it had no way to say so.
* **A clip carries any of the hundred and twenty-eight controllers**, not the wheel alone. The
  piano roll opens a strip for whichever ones you ask for, stacked in number order and remembered
  in the layout — an expression pedal, a breath controller or a sustain pedal now has somewhere to
  be written down.

### The export can be shaped, and called off

* **Depth, rate and dither are settings** rather than 24-bit at the project's rate every time.
  `auris export` has had the flags since the exporter was written and the window passed defaults;
  delivering a 16-bit master meant leaving the application.
* **A bounce can be stopped.** Export is the longest thing this application does and the overlay
  over it had one button, which appeared only once the render was over. A cancelled export is a
  third outcome rather than a failure: the bar stops where it got to and the line says what was
  written.

### The window opens where you left it

* **Its place and size are remembered** across launches. A DAW is arranged around a screen — pushed
  to one side of a second monitor, sized so the arrangement and the browser both fit — and doing
  that again every session is a tax on the thing the application is opened for. A remembered
  rectangle that no longer overlaps any display is ignored rather than restored somewhere no
  pointer can reach.
* **The projects opened lately are on the File menu**, ten deep, written the moment one is opened
  or saved under a name rather than on the way out: a recent list is worth most exactly when the
  last session ended badly.
* **`auris-studio Song/Song.auris` opens that song**, and so does double-clicking a `.auris` file
  with the application registered against it. The window used to ignore its argument.
* **Help → About** says which build this is.

### A meter says what already happened

* **Clipping latches.** A meter falls at 20 dB per second, so a single block over full scale is
  most of a decibel down by the next repaint and a clip nobody saw is a clip that was not reported.
  The latch is kept where every block is seen — the audio thread — and stays lit until it is
  cleared by clicking the master's meter.
* **The input meter moves whenever the device is open**, not only during a take. Setting a level is
  what somebody does *before* pressing Record, and a meter that appeared once the take began
  arrived too late to be used for it.
* **A take has a clock on it, and says while it is going wrong that it is.** How long it has run,
  frames the disk could not keep up with, a device that has disappeared — all three used to be
  visible only in the report after Stop, which is the wrong moment for every one of them.

### Finding things, and typing into them

* **The browser has a search field.** It holds every built-in instrument and effect, every `.clap`
  on the machine and every sound in every imported font — a General MIDI bank is a hundred and
  twenty-eight of them — and the only way to a name was to open the right branch and scroll.
* **Every panel that scrolls says where you are in it.** A bar appears along the edge of the
  browser, the inspector, the log, the lane column and the mixer's strips the moment there is more
  than fits, and takes no room at all while everything does. Pressing its track jumps there.
* **Shift makes a drag five times finer, and a value can simply be typed.** A full sweep of a
  slider is 220 pixels, which on a cutoff running 20 Hz to 20 kHz is about a hundred hertz a pixel
  at the bottom — fine enough to find a filter by ear and far too coarse to land on a number.
* **Double-clicking a track's name renames it**, on the header and on the mixer strip both. It was
  a menu row and nothing else, which is how a project ends up with eight tracks called Audio 1.
* The arrow keys move the selection, both keys labelled Delete delete, menus show which way their
  switches are set and which rows can do nothing, and the unlabelled buttons say what they are and
  which key also works them.
* Text fields answer the same editing keys everywhere — backspace, the caret keys, Select All, the
  clipboard — because there is now one table for them rather than four that had drifted apart. An
  IME composes into all of them.

### Effects can be dragged into order

* **Take hold of an effect's name and move it.** The chain rearranges as the pointer travels, in
  the inspector and on the mixer alike, and the whole drag is one undo step. Reordering used to be
  a chevron clicked once per position, or a menu row chosen again and again.
* **Every strip ends in an empty slot that adds an effect.** A track's strip in the mixer had no
  way to add one at all — the answer was a right-click on empty space — while the master's had a
  button above its chain instead of a slot at the end of it.

### Importing does not stop the window

* **A file is read on a worker thread.** A two-hundred-megabyte SoundFont, or an audio file being
  decoded and resampled, used to be read on the thread that draws: the status line said which file
  it was and then nothing answered until it was done, which is a freeze with a caption. Playback
  and everything else now carry on while it happens.
* Files dropped together are read one at a time, so a folder of takes does not arrive in memory all
  at once.

### Fixes worth naming

* A held note released while the pointer was over another window stops sounding. A release nobody
  was listening for used to leave it on.
* Playing the same pitch again cuts the first one, and a voice stolen for a new note is the one
  that has been sounding longest rather than the newest.
* Unison no longer stacks the chiptune past full scale, and a narrow pulse stays audible at the top
  of the keyboard.
* A cut no longer changes how a clip sounds, and quitting during a take no longer loses it.
* Changing the audio device while a take is running is refused rather than attempted.
* Undo steps through a gesture only once the gesture has finished.
* A project folder is recognised through a difference of case, and Save As points an asset back
  outside the folder when it cannot copy it in.


### One bad bar no longer costs the whole take

* **Punch recording.** Mark a stretch from the ruler's menu — or take the cycle region wholesale
  with **Punch Over Cycle Region** — switch it on with the transport's punch button or `⌘P`, and a
  take keeps only what falls inside it. The region is washed over the timeline in red while it is
  on, beside the cycle's own wash and distinguished from it by colour, because they answer two
  questions about the same bars: what is played again, and what is written down.
* **The transport rolls out of the take by itself** at the punch-out — the one part of punching
  nobody can do by hand with an instrument in both. It watches for the playhead *leaving* the
  region rather than passing the punch-out, because under a cycle it never passes it.
* **A punched take removes what it lands on**, on its own track and only where the new clip
  covers, in the same Undo step. A clip spanning the region comes back as two. Recording without
  punch cannot do this and does not: nothing knows where an ordinary take will end until it ends.
* **Record is still pressed by hand.** Punch decides what a take keeps, not when one begins.
* **The file holds the whole take**, not the trim, so a punch set to the wrong bar has not thrown
  away what was played. A take that missed the region entirely says so — a different sentence from
  an empty take, which would send somebody to check a cable that is fine.

### You can hear yourself now

* **The I button on an audio track plays the live input through it** — or `U`, or Transport → Input
  Monitoring. It joins the mix where the track's own material does: through the effects, the fader,
  the pan and wherever the track is routed. A singer hears themselves through the reverb they are
  about to be recorded into, and a muted track stays silent.
* **It works with the transport stopped and without a take running**, because setting a level is
  what somebody does before pressing Record. Recording and monitoring are independent switches on
  one device.
* **What it costs is on the status line every time it is switched on**, not once in a dialog:
  software monitoring adds latency and an interface's own direct monitoring does not. Roughly 32 ms
  at a 512-frame block, on top of what the hardware costs. Use one or the other — both at once is
  hearing yourself twice, a few milliseconds apart.
* **A monitor that breaks up says how many times.** The input and output clocks drift, and once the
  gap stops being usable the monitor jumps to the live edge rather than replaying what you have
  already heard. A handful over a session is the clocks; a stream of them is a block size that is
  too small, and Settings → Audio is where that lives.
* The input meter now moves whenever the device is open rather than only during a take — a meter
  that appeared after the take began arrived too late to set a level with.
* Track headers are twenty pixels wider by default, for the fourth button. A column you have
  already dragged keeps the width you gave it.

### The project saves itself

* **A project with a folder is written back over itself about every thirty seconds**, when
  something has changed and no drag is part way through. Nothing is announced — the unsaved mark in
  the title bar going out is the feedback, and a status line that says "saved" twice a minute is
  one that never holds anything else. A save that *fails* is reported every time.
* **It never invents a place to save.** A document that has never been saved has no folder, and
  choosing one on somebody's behalf puts their song where they did not put it. That first save is
  still a question — but pressing **Record** on an unsaved project now *asks* it, rather than
  refusing with "recording needs a project folder". The answer to a dead end is a dialog.
* What it costs is written down rather than glossed over: this writes the real file, not a recovery
  copy, so **closing without saving stops being a way to undo an afternoon**. Undo still is, while
  the window is open. **Settings → General → Autosave** turns it off.

### Audio tracks can be recorded onto

* **`TrackKind::Audio` has said "Recorded or imported audio" since the beginning, and only half of
  it was true.** Nothing in the workspace had ever opened an input device. Now: click an audio
  track, press **Record** in the transport (or `R`), play, and stop. The take lands as a clip where
  the playhead was.
* **The take goes where you are looking.** The selected audio track is the target, and its **R**
  button is outlined to say so before anything is pressed — arming first was a button press that
  said what the selection already said. Filling that button in *overrides* the selection, which is
  the one thing selecting cannot say: record the vocal while you read the drum part. Clicking it
  off hands the aim back.
* **A take is written as it happens**, straight into the project folder's `Audio/`, by a thread of
  its own — not on the UI thread, where a dialog that blocked for a second would cost the take a
  second of audio. Takes are 32-bit float, and that is not a setting: every integer depth is a
  decision about how much of a performance to throw away before anybody has heard it, and float
  cannot clip.
* **Recording needs a saved project**, and says so rather than inventing a temporary directory.
  Every other asset can sit outside the folder until a save picks it up; a take has to be written
  the moment it starts, and somewhere the machine tidies up is not that place.
* **Where the take lands is stamped by the audio callback**, not by the button. The first block to
  arrive reads the playhead, so a take begins at the frame it actually began at rather than one
  callback earlier. The input and output run on separate clocks and nothing here corrects for the
  drift between them: a take a few frames long by the end of an hour can be seen and nudged, and
  one that has been quietly resampled cannot.
* **Frames lost to a slow disk are counted and reported.** A hole moves everything after it
  earlier, which is a thing to be told about now rather than to find in a mix next week.
* The take is named after its track and numbered from the first gap — `Vocals 3.wav`, not a
  timestamp — because the folder is something people read a year later.
* The input device is chosen in **Settings → Audio**, and choosing one does *not* stop playback:
  it is opened per take, so it was never the output stream's business.
* Not in this pass: **monitoring**. You hear the song you are playing along to, not yourself
  through Auris. An interface's own direct monitoring covers it in the meantime.

### A SoundFont has an envelope now

* The sampler carries the **same four controls the built-in instruments do** — attack, decay,
  sustain, release — and the same draggable graph above them. They shape the font rather than
  replace it: a piano's hammer is still a hammer, and now you can fade it in, hold it under its own
  decay, or let it ring long after the key has gone.
* **It is off until you switch it on**, with an `Envelope` toggle and nothing else. While it is off
  the four sliders do nothing at all — the mechanism is not neutral, it is skipped, and the font
  plays exactly as it is written.
* **Switching it on costs something, and the window says so.** A shaped note needs a MIDI channel
  to itself, because channel expression is the only per-note gain the library exposes: polyphony
  drops to fifteen notes, and a drum kit's choke groups stop working — an open hi-hat is no longer
  cut off by a closed one. A caution strip sits under the graph for as long as the switch is on,
  because missing polyphony shows up as "the top note of my chord dropped out", which is a symptom
  that gets blamed on anything but the switch that caused it. Turning it back off restores
  everything at once, mid-note if need be.
* Once it is on, the envelope owns the note. A release of zero means the note stops when the key
  does, and the graph draws exactly that — a vertical drop with no tail. The default is a fifth of
  a second, which is close to what a General MIDI patch already does.
* A shaped note at full level is **exactly as loud** as an unshaped one, and the envelope is
  square-rooted on its way into the channel because the format squares it again — the same
  correction the sampler already made for velocity, and for the same reason. A release stated as
  half a second is half a second.
* The envelope generator moved from `auris-synth` to `auris-dsp`, so both instrument crates fade a
  note with the same code. Two definitions of what an attack of five milliseconds sounds like would
  have agreed right up until one of them was corrected.
* The envelope graph now counts towards the window's height the way the equalizer's curve does, so
  a plugin that has one does not lose sliders to it.

### The equalizer has a curve you can grab

* The window drew the spectrum going in and left you to aim at it with twenty-four sliders. It now
  draws **the response the equalizer is making**, over that spectrum, with a node on each band that
  is switched in. Drag a node: sideways is the frequency, up and down is the gain, and both at once
  is the pair you were thinking about when you reached for it.
* **The wheel over a node narrows the band.** Q is the third number a band has and there is nowhere
  on a two-axis graph to put it; the wheel is where every equalizer with a curve has put it, and it
  costs no screen — the graph sits outside the scrolling list, so the wheel over it meant nothing
  before.
* A **high-pass or low-pass node moves sideways only**, and its node sits on the centre line: those
  shapes have a corner, not a level, and the gain a slider would let you set is a number the audio
  never reads.
* A band that is **switched off has no node** and is not on the curve. The toggle in the list below
  is what switches it in — a handle floating over a shape it has no part in is a control that lies.
* The curve is drawn by the same crate that makes the audio, from the same band table, at the rate
  the engine is running at. A frontend that drew it itself would be a second implementation of the
  cookbook filters, and the two would agree until the day one of them was corrected.
* The sliders stay underneath. A graph is how a shape is *found* and a number is how it is *said* —
  6 dB is a value you type, not a pixel you aim at — and neither answers for the other.
* The equalizer's window is drawn wider, and the graph does not count against the height at which
  the slider list starts scrolling: the picture would otherwise have cost a third of the controls.

### A plugin window is as tall as what is in it

* **The last control was cut through the middle** — a compressor showed six and a half rows. The
  window's height was worked out by counting the rows and multiplying, which left out the four
  pixels between each pair and the padding around them, and it came out twenty-seven pixels short.
* That number is now a *ceiling* rather than a size. The body sizes itself to the rows it holds and
  stops at the ceiling, so a figure that is too small can only nudge where the window opens instead
  of cutting a control in half.

### The plugin window no longer lets the pointer through

* A press over a plugin's controls was reaching **whatever was behind the window as well**. gpui's
  hit test walks every box under the pointer until one blocks, and the floating editor blocked
  nothing — so dragging a slider over the mixer moved the slider *and* the fader underneath it.
* Dismissing a right-click menu had the same fault: the click that shut the menu also landed on the
  arrangement behind it and moved the playhead to wherever the pointer happened to be.

### A composed song is re-takeable one clip at a time

* Every clip **Compose a Song** writes now carries the recipe that describes it, so the commands a
  clip from *Write a Part Here…* has always answered to — Another Take, Write It Again, the dial
  panel, Keep This One — work on a whole composed piece. Right-click the chorus bass, ask for
  another take, and the chorus bass changes while the verse bass and the chorus drums stay where
  they are.
* That one field is the entire feature. Nothing downstream had to learn what a composed song is:
  the menu, the inspector panel and the painter's "this was written" mark all read
  `Session::clip_recipe` and nothing else, so they all started working at once.
* The recipe is read off the part **as that section played it**, not off the roster — a chorus that
  patched the bass an octave up produces a clip whose recipe says so.
* Each clip gets a seed of its own, a stream of the song's named by the part and the stretch: it is
  reproducible from the specification, different for every clip, and six digits, because a seed is a
  number a person reads off a panel and types back in.
* **A recipe describes a clip; it does not reproduce it.** A whole song is planned with things one
  clip has no room for — how far a repeated section departs from its first playing, what leads into
  what, the arch of intensity across the form — so writing a composed clip again hands it to the
  one-clip writer, which knows the document's chords and not the plan. The part, the register, the
  density, the chords and the feel all hold; the phrase moves. The same is true of dragging its
  edge, which is the same request. Keep This One is how a take stops being at the mercy of either.
* The alternative was making the composer write its clips through the one-clip writer so the two
  agreed exactly. That trades the composer's output — section variation, the joins between
  sections, the intensity arch — for a button's arithmetic, and the output is the product.

### A clip can be looped

* **Drag the right edge of a clip's name bar**, or *Loop Clip* on its right-click menu, on the Edit
  menu, or **L**. The clip goes on saying itself for as long as the edge is pulled, in faded
  repeats divided by a hairline. Dragging back over the clip's own end stops it — the same gesture
  run the other way, rather than a second thing to know about.
* The **name bar's** edge, and only it. The edge below still resizes, so how long the phrase is and
  how many times it is played stay two separate things you can change. On a clip nobody has looped
  yet the two sit on the same pixel, which is what makes the gesture findable at all.
* A loop is a **length rather than a count**, so the last repeat is cut off wherever the edge was
  let go. That is what makes the drag continuous, and it means a loop can stop half way through a
  bar because that is where the next clip starts.
* Both kinds of clip. On audio the fades stay on the clip's own two edges and the joins between
  repeats run flat: a fade-out at the end of every pass would pump once a bar.
* The repeats are **flattened when the graph is built**, so the audio thread never learns that a
  clip repeats — it plays a list it cannot tell from a song somebody duplicated by hand. Exports
  carry the repeats too, WAV and MIDI both, since a MIDI file has no notion of a region that
  repeats and the notes are the only honest way to write one down.
* Splitting a looped clip leaves neither half looping, because the repeats were of a block that no
  longer exists. Duplicating one puts the copy past the repeats rather than on top of them.
* **`FORMAT_VERSION` is 10.** The field carries backwards on a default, which normally does not move
  the number — but a version 9 build would open a song whose drum loop runs thirty-two bars, play
  the one bar, and write that back on the next save with the other thirty-one gone. Refusing at the
  door is the only honest answer.

### Notes can be quantised

* **Quantise Starts (Q), Quantise Lengths, and Quantise Both**, on the piano roll's right-click menu
  and on the Edit menu. Nothing could put a played part back on the grid after the fact; snapping
  applied while something was being dragged and not one moment later.
* Three commands rather than one with a setting, because the two numbers a note has are separately
  wrong. A part played a shade ahead of the beat wants its ragged lengths evened out and its feel
  left alone, and doing both to a take that needed one is how it stops sounding like anybody played
  it.
* They snap to the **division the grid button is showing**, which is on screen above the notes being
  moved: quantising to a value nobody can see is a jump with no explanation.
* A length never rounds down to nothing. On a sixteenth grid a clipped grace note becomes a
  sixteenth rather than silence — a note vanishing because it was played crisply is not a
  tidying-up.
* The status line says how many notes actually moved, which is the one thing worth knowing
  afterwards: four out of twenty means the other sixteen were already where they should be.

### There is a metronome

* **The button beside the cycle button, Transport → Metronome, or K.** A click on every beat while
  the transport rolls, an octave higher on the bar line. The application has had a tempo map, a
  meter map and a bar ruler since it was written, and no way at all to hear any of them.
* It clicks the beat you **feel** rather than the one the meter is written in: a bar of 6/8 gets
  two clicks, not six. Meter and tempo changes are both followed, so a piece that moves into 7/8
  at bar nine has its accents move with it.
* The click is laid **over** the mix — past the master fader, past the master mute, past the meters
  — so it cannot be turned down by accident, it is audible with every strip muted, and switching it
  on does not move a level meter. It **never reaches an export**: playback and an offline render
  take the same code path in every other respect, and this is the one line that differs.
* Stored with the project, like the cycle region, because whether a piece wants counting in is a
  fact about the piece. Not an undo step, for the reason cycling is not: a practice pass is a run
  of toggles, and those would push the edits the pass was checking off the end of the stack.

### Cut, copy and paste

* **⌘X, ⌘C and ⌘V**, meaning notes in the piano roll and clips in the arrangement — the same three
  keys scoped to wherever the keyboard is, exactly as ⌘A and ⌘D already were. On the Edit menu in
  pairs, and on the right-click menus of both surfaces. Duplicate has existed since the beginning
  and only ever laid a copy down *next to* the original; there was no way to move material
  anywhere else at all.
* What is on the clipboard is a **shape** rather than a place. Notes keep the gaps between them; a
  block of clips copied off four tracks lands on four consecutive tracks wherever you aim it, and
  goes on doing so after the tracks it came from have been reordered or deleted, because it was
  never holding those tracks' ids.
* A paste lands at the playhead; *Paste Here* on an empty lane lands it under the pointer, which is
  the one place a paste has a position of its own. What arrives becomes the selection. A paste that
  fits nowhere — the wrong kind of track, or rows running off the bottom of the list — lands what
  it can rather than failing whole.
* Its own clipboard, not the system's. Nothing here reaches another application and nothing copied
  in one arrives here.

### A melody can be given an accompaniment

* **Right-click a clip holding a tune → Accompany This Melody**, or Compose → Accompany the Melody.
  Its key is worked out and written into the harmony lane, one chord per bar is written under it,
  and bass, chords and drums are added as tracks *beside* it. The melody is not touched. One undo
  step for the lot.
* The composer could write a whole song from a specification and could write one part from chords
  that were already there. What it could not do is the thing a person actually has in front of
  them: sixteen bars they played, and no idea what goes underneath.
* The key comes from correlating what the melody plays — weighted by note length and by how hard
  each is struck — against Krumhansl and Kessler's probe-tone profiles. Each bar takes whichever of
  the key's seven triads accounts for most of it, with a thumb on the scale for what the bar
  *arrives* on and a little inertia so the progression does not change on every coin toss. Nothing
  draws a random number, so changing one note and pressing it again says what that note was doing.
* **It will be wrong sometimes, and it is built to be argued with.** A melody is one voice: a tune
  in A minor and a tune in C major play the same notes, and a bar of passing notes reads as the
  chord it passes through. So everything it guessed goes into the harmony lane where it can be seen
  and retyped, and every part it writes carries a recipe — correct a chord, press *Write It Again*,
  and the band follows.
* Each part gets a fitting General MIDI sound where the shipped font is installed, and the built-in
  oscillators where it is not, which the status line says.

### The library list is readable

* **Every row carries a colour mark**, and the marks line up into a column down the panel. A plugin
  wears its category's colour and so does the heading above it. A font's sounds are banded eight at
  a time — General MIDI's own sixteen families, Piano, Organ, Guitar, Bass — which is what turns a
  hundred and twenty-eight rows of small grey text into something an eye can find a place in. The
  percussion bank is one band rather than sixteen: its patches are kits, not programs.
* Nothing depends on the colour. Every coloured row still has its name and its number beside the
  mark, the mark is never the text, and the hues are spread as far apart as their count allows and
  then walked outwards until each clears 3:1 against the surface it sits on — in all four schemes,
  which is checked rather than eyeballed. A fixed lightness put one group in ten at 2.7:1 on
  Midnight, because lightness is not luminance and the gap between them is widest across the hues.

### A note can be placed without holding anything

* **Create can be a plain click.** ⌘-click is Logic's, and it is still the default, but holding a
  modifier to write a note is a thing you have to be told — and the first person to try this
  without being told said so. The Pointer section of Settings now offers the bare click alongside
  the three modifier gestures.
* Choosing it moves the rubber band to ⇧-drag, and a click on empty arrangement then makes a clip
  rather than moving the playhead. The settings page says both at the moment you choose it, and
  they are why the modifier is still the default. ⇧ already means *extend the selection* on every
  other press, so the gesture was there to be used rather than invented for the occasion.
* **Deleting cannot be a plain click**, and is not offered. Creating on a bare click leaves
  something you can see and undo; deleting on one would remove every note you reached for, and
  would leave no gesture anywhere meaning "just this one".

### Sixteen more commands you can put a key on

* Mute, solo and duplicate for a track; duplicate, split-at-playhead and mute for a clip; select
  all, duplicate, and transposition by a semitone or an octave for notes; add a bus. Every one of
  them was already in a right-click menu and reachable from nowhere else, which meant that
  working from the keyboard stopped at the point of actually editing anything.
* **A command can now ship with no key at all** and still be in the list. Mute wants M, solo wants
  S, and the mixer and the structure lane hold both; inventing ⌥⇧K so the row had *something*
  would take that chord from whoever wanted it and bury the commands that earned their key. The
  row is there with a dash on it, and one press puts your key on it.
* ⌘A and ⌘D mean the notes in the piano roll and the clips in the arrangement — the same key,
  scoped to where the keyboard is, which is what the panel outline has been telling you all along.
  ⌥↑ and ⌥↓ transpose by a semitone, ⇧⌥↑ and ⇧⌥↓ by an octave, ⌥X splits a clip, ⌘B adds a bus.
* The settings page groups them as **Notes** and **Clip** rather than as a second **Edit**
  section, which is what a second run of the same group would have printed.

### Composing has a menu

* **A Compose menu**, holding the song sheet and the specification file. It was one row in the
  middle of File, between Open Project and Save — and that row carried the label of the
  *specification file* route while dispatching the song sheet, so the way in that needs no file
  was announced as "Compose from Specification…" and the file route was in no menu at all.

### The tune is a line rather than a walk

* **A third of every melodic interval the composer wrote used to be a fourth or wider.** That is an
  arpeggio's interval distribution, not a tune's, and it is why a composed melody sounded unnatural
  while the accompaniment underneath it — which is a function of the chord and so is right or wrong
  locally — sounded like players. It is now one in seven, against the one in five a corpus of real
  melodies gives for leaps of *any* size.
* The measurement, the literature it is read against, what each of the five rules is for and what
  is still wrong are in **`auris_compose::melodic`**, which is a page of documentation and no code.
  The constants in the melody writer are what it argues for; neither makes sense without the other.
* What changed: the restated figure is *joined* to where the last bar left off instead of restarting
  from its structural pitch — the single worst fault, and one nothing had chosen; the interval table
  is the corpus distribution and has an entry for a repeated note, which it did not; the walk has a
  memory, so a leap is filled in and a step tends to carry on; a dissonance left by a leap resolves;
  and a phrase ends on a chord tone with a beat of air after it.
* No chord and no note count moved in any of the four fingerprint fixtures, which is the report on
  the change: the pieces are the same pieces with a singable line in them. Existing projects are
  untouched — this writes new material and does not migrate old.

### Compatibility

* `Project::FORMAT_VERSION` is 14, from 4. Every document written by 0.2.0 opens with everything
  in it; nothing written by this release opens in 0.2.0, which is what the number is for. Ten of
  the bumps happened one at a time and each one's reason is written down beside the constant — the
  short version is that automation, buses and sends, drum recipes, clip loops, per-controller
  curves and tempo-following audio are all things an older build would have ignored on the way in
  and written away on the next save.
* A clip's `modulation` curve is now an entry under controller 1 in a map of `controllers`, and an
  automation lane records the stable key of the parameter it drives beside the id that addresses
  it. Both changed shape rather than gaining a sibling.
* `Session::import_audio` and `Session::import_soundfont` still do the whole job, and each is now
  also available in halves: `decode_audio` and `read_soundfont` read a file from any thread, and
  `Session::place_audio` and `Session::install_soundfont` put what they read into the document from
  the thread that owns it.
* `settings.json` has grown the window's last rectangle, the projects opened lately, the extra
  places to look for plugins, and the export's depth, rate and dither. `layout.json` has grown the
  set of controller lanes the piano roll has open. Both are read with defaults, so an older file
  opens and is written back complete.

## 0.2.0 — 2026-08-07

### What an adversarial read of the composer's harmony found

The music theory, gone through looking for chords the composer plays that nobody wrote. Every one
of these was silent: the wrong chord sounded, the document recorded the numeral that was asked for,
and nothing anywhere said the two had stopped agreeing.

* **A numeral means the same chord wherever it is typed.** Colouring built its chords by hand
  instead of asking the numeral, so a borrowed chord and a seventh took different paths to the same
  question and answered differently. The whole of it now goes through `chord_in`, which is the one
  place that knows what a numeral means.
* **A seventh comes from the key rather than from the triad it lands on.** `vii7` in a harmonic
  minor key came out half-diminished where the key builds it fully diminished — a distinction the
  triad alone cannot make, and the leading-tone chord is where it matters most.
* **A lead-in is a fifth above the tonic it arrives at, in every mode.** It was built from the
  scale's fifth *degree*, which in phrygian and locrian is not a fifth above anything: a
  modulation into a locrian section was prepared by a chord a tritone from where it was going.
* **`ii/V` is the supertonic of V.** Everything in front of the slash was thrown away and every
  applied chord came out as the dominant seventh of its target — `ii/V`, `vii/V` and `IV/V` all
  parsed happily and all sounded as V7-of-V. An applied chord is now read in the key its target
  would be the tonic of, which is what the notation has always meant. `V/x` still takes its
  seventh: the tritone pulling into the target is the whole point of writing one.
* **A sixth leaves the fifth under it alone.** `Major6` and `Minor6` both hold a *perfect* fifth
  and the sixth was handed out on the strength of the third, so `vii6` came out with a perfect
  fifth and was no longer diminished.
* **A section ends where its progression ends.** A four-bar progression under a six-bar section
  played bars 1–4 and then 1–2, stopping in the middle of the loop; it now plays the whole thing
  and fills from the *end*, so the section lands on the chord the progression resolves to.
* **The octave figure moves an octave.** The bass folded `root + OCTAVE` back into its range, and
  the range is two octaves wide with the roots in the upper one — so for four of the seven degrees,
  the subdominant and the dominant among them, the leap was subtracted straight back and the bass
  restruck the note it was already on.
* **The bass is the bottom of the arrangement.** The pad ran from C2 and the bass from E1, sharing
  sixteen semitones, so a pad voicing could put a chord tone *under* the bass note — an inversion
  nobody wrote, decided by whichever tone happened to fold lowest. The pad now runs C3 to C5, and a
  test holds every pitched role above the bass's floor. No part may read another's notes, so the
  ranges are where this has to be settled.
* A tie between two scale degrees now rounds down rather than off the top of the scale.

### Compound time is counted in dotted beats

* **6/8 is two beats, not six.** The grid divided the note the denominator names, which made a
  "sixteenth" in 6/8 a thirty-second — the grid came out twice as fine as everything placing notes
  on it believed. A step is now a fixed note value in every meter, and the *felt* beat is derived:
  six sixteenths to a dotted quarter. Every part that asks "am I on a beat" gets the answer the
  meter actually has.
* **The metric hierarchy no longer offers a compound beat a halfway point.** A dotted quarter
  divides in three and in nothing else; its midpoint is a syncopation against the meter rather
  than a position the meter offers, and weighting it as a beat handed real weight to the one step
  in 6/8 that most needs to be heard as a departure. Swing is off in compound time for the same
  reason: the shuffle is already there.
* **A groove is mapped onto the bar rather than wrapped round it.** The built-in grooves are one
  bar of 4/4, and under a 6/8 bar the pattern restarted partway through, putting a second downbeat
  where the bar has no beat at all; under 3/4 the turnaround simply never played. The bar's first
  beat now takes the groove's first and its last takes the groove's last, which is what a drummer
  does with a pattern in a meter it was not written for.
* **`six-eight` and `slow-blues`** are grooves written *in* compound time — in eighths of a dotted
  beat rather than sixteenths of a plain one — so a song in 6/8 or 12/8 has a two-beat and a
  four-beat idea to reach for instead of borrowing a four-beat one. A groove now carries how many
  steps make one of its own beats. Nothing picks them automatically; a song names them the way it
  names any other groove.
* The bass reads the kick the same way the drummer does. It was reading the raw step index, which
  wrapped a groove shorter than the bar and truncated a longer one — so in every meter the groove
  was not written for, the bass followed a kick the kit was not striking.
* A rhythm somebody writes by hand is still a repeating cell, because that is what writing four
  steps under a 4/4 bar means.

### The panels answer the pointer

* **The song sheet's dials follow the mouse again.** The sheet is drawn on an occluding overlay,
  and gpui's hit test stops at the first hitbox that blocks — so the root's pointer handlers, which
  every drag in the application is tracked by, never saw a move over the sheet. A dial could be
  pressed and would not turn.
* **The piano roll draws the rest of the track.** The bars either side of the clip being edited
  were empty grid, so there was no way to see what the phrase before it ended on or what the next
  one starts from without closing the roll. The neighbours are now drawn behind it, flat and faint
  — no velocity in the fill and no selection outline, because a ghost that read like a note would
  be an invitation to edit something the roll will not edit.
* **The mixer scrolls, and says so.** A flex item's `min-width` is `auto`, which is the width of
  its content — so a panel holding fifteen channel strips asked the dock for the width of fifteen
  channel strips and got it. Nothing overflowed, because nothing was ever too small; the strips ran
  off the side of the window where no scroll could reach them. There is now a scrollbar under the
  strips, drawn only when there is something to scroll, with the thumb draggable and the track
  clickable to jump.
* One picker row and one way to open a menu. The song sheet, the inspector and a plugin's choice
  parameters were three copies of the same control, and twenty-eight call sites each wrote out the
  same eight lines to open a context menu.

### A section can change how a part plays

* **`[section.chorus.part.lead] octave = 6`.** A part was one setting for the whole song: whatever
  density, octave, gate and subdivision the roster gave it, it played that way from the first bar
  to the last. A section can now patch any of those, plus `rhythm` and `note` — the lead an octave
  up in the last chorus, the hat on sixteenths in the bridge.
* A **patch**, not a second declaration: what it does not name it does not touch, so a busier
  chorus is one line and adding a field to a part does not silently reset it in every section that
  tweaks one.
* The resolution happens once per part per section, and every pass reads it. That is the whole of
  the change and the only part of it with a trap: `shorten` and `humanise` run over the finished
  part *after* every section has been written, so a gate or a subdivision read off the roster there
  would be the one kind of per-section field that silently does nothing — a chorus cut to the
  verse's note lengths, or a section on triplets having its swing measured against sixteenths.
  Both are pinned by tests that fail when the resolution is taken away.
* Not patchable, by construction: the name, the role, the instrument, the program, the level and
  the pan. Those are not how a part plays, they are what its *track* is — one row, one instrument,
  one fader for the whole song. A chorus on strings where the verse was on a piano is two parts and
  the section roster is what brings each of them in. The line is not waiting to be lifted: a track
  that changed instrument half way through would have to be two tracks, and then it was two parts
  all along.

### A key change is arrived at rather than stumbled into

* **The last chord before a modulation becomes the dominant of the key being arrived at.** A
  transposed section used to begin and that was all: the piece stepped sideways and a listener
  heard the join as an edit. A `V7` names its tonic before that tonic has sounded, which is why
  every arranger reaches for it first and why nothing else does the job.
* One event, replaced in place — the section keeps its bars and its clips keep their lengths — and
  only where the key actually changes, so a piece that does not modulate is untouched whatever the
  field says. It runs *before* the melodic skeleton is chosen, or the tune would be the one part in
  the band still playing the chord that used to be there.
* The section keeps its own key and the chord is renamed against it, exactly as a borrowed chord
  is. The lane draws one key change, at the bar where it happens, with a chromatic chord leaning
  into it — not a second modulation half a bar early.
* This is the one thing in the format that rewrites a bar of a progression quoted by name. The
  trade is deliberate and `lead_in = "none"` refuses it: a modulation is a structural instruction
  asked for by hand, it outranks a chord chart, and there is no way to prepare a key change without
  changing the chord that prepares it.
* The composer's fingerprint test now compares chords rather than the text of their names. A
  numeral knows which letter its degree demands and a chord only knows whether its key leans sharp
  or flat, so B♭ and A♯ are one chord written twice — and the test flagged that as the two
  disagreeing.

### No bar takes the wheel

* **Sliders no longer answer a scroll.** Faders, sends, plugin parameters, clip dials, the song
  sheet's dials and the zoom sliders all took one. Every one of them sits inside a panel that
  scrolls, so rolling down a column of tracks changed the level of whichever fader the pointer
  crossed on the way — silently, with no drag to remember having started, and nothing on screen
  saying which one moved. A bar is swept with the pointer, and that is now the whole of how it is
  edited.
* The handler is gone from `value_slider` and `zoom_slider` themselves rather than from their
  callers, so there is no parameter left to pass one to and it cannot come back one control at a
  time. Scrolling still means scrolling everywhere it used to — the arrangement, the roll, the
  keyboard, the automation strips — and zooming by wheel still works over the timeline and the
  roll, which is where it was always reached for.
* The transport bar's tempo and signature readouts keep theirs. They are typed fields in window
  chrome rather than bars, nothing behind them scrolls, and the wheel there is a documented way to
  reach a near neighbour.

### A section can play at a tempo of its own

* **`[section.chorus] tempo = 132`.** A composed piece ran at one speed from the first bar to the
  last: the specification had a single `tempo`, and the whole thing arrived at the document as
  `set_bpm`. A section now names its own, the composer hands over a `TempoMap` rather than a
  number, and the changes are on the timeline's tempo lane where they can be dragged like any
  others. A point is written only where the tempo actually changes, on the same rule the key lane
  already followed.
* The wander follows it. Humanisation asks for a scatter in *milliseconds* and has to convert that
  into ticks, which needs a tempo — so the conversion is now per section. A chorus lifting from 60
  to 180 would otherwise have been scattered by the verse's number of ticks, which is three times
  the time the dial asked for, and that is exactly the failure the millisecond conversion was
  written to stop. `ScoreSettings` no longer carries a tempo at all: it lives on the section plan,
  in one place, so the two cannot disagree.
* It is a **step**, and that is stated rather than glossed. A ritardando slows *through* a passage;
  a section is a stretch of bars. Neither the specification nor `TempoMap`, which is
  piecewise-constant, can express a continuous change, and none of this pretends to.
* The meter is still one for the whole piece. Unlike the tempo, changing it changes the length of
  a bar, and every part is written against one grid.

### A section chooses who plays it

* **The song sheet can sit a part out.** `[section.x] parts = "…"` has been in the format the whole
  time and worked end to end, and there was no way to reach it without hand-editing a `.asong` —
  so a piece composed from the sheet was the same roster from the first bar to the last, however
  long it ran. Every section row now has a `7/7` button listing the roster with a tick against the
  parts that come in.
* The rule the button obeys is not a set toggle, and could not be. An empty list means
  *everything*, so switching the hat off in a section that names nobody has to write down the
  other six rather than remove a name from an empty list — which is what a plain toggle would do,
  and it does nothing at all. Turning the last one back on says everybody again rather than listing
  them, or the section would go on naming six when a seventh part is added and would be the one
  section that new part silently does not play in. The last part left cannot go: a section playing
  nothing is silence, and the spelling for it is already taken.

### Eight presets are eight draws

* **Every preset ships a seed of its own.** All eight left it at the default, so the shipped songs
  were eight arrangements over *one* set of random numbers — the same figure fell in the same bar
  of every piece, and hearing all eight was hearing one draw eight times. Which numbers they are
  does not matter and nothing claims it does; a test pins that no two are the same and that a
  ninth preset added without one fails rather than quietly rejoining the pile. Checked across
  seeds 0 to 8 of every preset: no draw loses a part, and none of the 72 reaches the master
  limiter, which stays where it was put — dormant.

### A cymbal marks where the form arrives

* **The kit has a crash.** A composed piece had nothing at the joins of its own form: the section
  changed and the only thing that marked it was a snare fill running into a bar that sounded like
  every other bar. `crash` is a new part role, and the writer behind it reads the *form* rather
  than a groove — it strikes the downbeat of a section that arrives at something at least as
  strong as the one before it, and stays silent where the arrangement is coming back down. The
  shipped pop form gets three: into the verse and into each chorus, and none on the verse after a
  chorus or on the outro. Six of the eight presets carry one. `DrumVoice::Crash` had existed the
  whole time and every groove returned an empty pattern for it, because a bar-long loop is the
  wrong shape for a thing that happens once a section.
* **The built-in cymbal is voiced as one.** `auris.synth.noisedrum` is a tom — noise through a
  band-pass swept down from where the note puts it — and at its defaults a part striking 49 came
  out at a spectral centroid of **342 Hz, ringing 595 ms**, which is a low tom under the name of a
  crash. It is now 3.6 kHz and 945 ms. A composed track can carry plugin parameters for the first
  time, and this is the only thing that uses it: opening the filter that far let through 13.5 dB
  more than the built-in snare across the first 300 ms, so the voicing carries the level that puts
  it back. The five General MIDI kits the presets use already place their crash within 1.4 dB of
  their own snare, and both sides are then separated by the same role gain.
* Worth knowing, and deliberately *not* changed: the rest of the built-in kit is the same
  algorithm at the same defaults, told apart only by which note each part strikes — measured, the
  kick, the snare and the hat sit at 190, 215 and 246 Hz, three thuds within 56 Hz of each other,
  and nothing about 246 Hz is a hi-hat. That is what the one preset on the built-in voices has
  always sounded like, and revoicing it is a decision about a preset rather than part of adding a
  cymbal.

### The composer keeps time, and a velocity means one thing

* **The kit does not wander.** Timing humanisation applied to every role including the drums,
  which is not what a kit does — the shipped presets scattered theirs by 4.9 to 14.0 ms, with
  single hits reaching 28.8. The kick, the snare and the hat now sit exactly on the grid. They
  keep their *lean* — the hat a little early, the snare a little late, the same whole number of
  ticks in every bar — because that is a player leaning and not a player being unreliable.
* **The dial reaches zero, and means the same thing at any tempo.** The wander was
  `6 + 19 × humanize` ticks, and the six was multiplied by nothing, so the dial was a step
  function with no setting between "quantised" and "±6 ticks". It is now **15 ms at the top of
  the dial**, converted through the tempo — so ambient at 64 BPM stops being three times looser
  than rock at 148 for no reason anybody chose. A generated clip reads the tempo underneath it
  rather than assuming 120.
* **A velocity means the same thing on every instrument.** The built-in voices were linear and
  the SoundFont sampler was squared, which is the SF2 default and what rustysynth implements —
  so the composer, which writes velocities for a linear instrument, got twice the dynamic range
  in decibels through the font. A part written MIDI 26 to 126 measured **27.4 dB through the
  sampler against 13.7 through a built-in voice**; it is now 13.8. This is a deliberate
  disagreement with other SoundFont players: a DAW where one number means two things depending
  on what is loaded is worse than one that is consistent with itself.
* **A composed piece is audible.** The sampler was voiced 11.5 dB below the rest of the
  application, so a composed mix landed 14 to 19 dB under a finished record. Composed mixes are
  now **13 to 16 dB louder**. They are still 1.5 to 8.3 dB short of a mastered piece, which is a
  crest-factor problem — arrangement and bus compression — and not something a gain constant can
  reach.
* **The shipped font's drum kits are brought level with each other.** They sit 7.95 dB apart at
  unity, which is calibration noise rather than a musical statement, and once everything got
  louder that error landed above full scale — city-pop clipped once a bar. A measured per-kit
  trim is applied where a composed part resolves to a kit, and a composed document carries a
  limiter on its master at −0.3 dB: dormant on 121 of 128 seeds of the one preset that needs it,
  and never touched by any other.
* Existing projects that use the sampler will be about 12 dB louder and half as wide in decibels.
  Nothing needs converting; the faders are where they always were.

### What a review of the whole thing found

Nineteen defects, from an adversarial read of every crate. The pattern worth naming is
that most of them are *asymmetries* — one branch of a pair doing the right thing while
its sibling does not, with a test on the correct half and none on the other.

* **A tempo change no longer erases the ones before it.** A tempo event at tick 0 in a
  later track — which format 1 files write routinely — threw away every change already
  read, and a file whose first tempo arrived partway in played its opening bars at that
  tempo instead of the default. The time-signature branch beside it had both cases right.
* **Stopping the transport lets go of the vibrato.** `Fm2::reset` zeroed the modulation
  wheel without re-deriving the depth it feeds, so a Stop, a Seek or a Panic taken mid
  curve left every later note swinging about fifty cents from a wheel nobody was holding.
  The chiptune never had this.
* **The composer writes down the chord it actually played.** Colouring rewrote the chord
  and left the numeral, and the numeral is what gets stored — so the harmony lane painted
  `Fm` over parts playing F♯ minor, and a generated Chords clip wrote the lane's version.
  Not one note moves; what changes is what the document says about them. The ambient
  preset was the same fault written by hand: `IVmaj7` in C lydian is F♯maj7, a tritone
  from the tonic, and it now uses the mode's own chords.
* **Trimming the front of a short clip does nothing instead of the wrong thing.** A clip
  shorter than the editing grid had its own floor applied as a ceiling, so touching the
  front edge moved it left, made it longer, and in the first bar drove its start negative.
* **An instrument takes its automation with it.** Swapping a track's instrument cleared
  the saved parameters and left the lanes, which bind by track and raw parameter id — so a
  curve drawn for one plugin swept an unrelated control on the next, in the exported file
  as well as in playback. An audition of a second SoundFont preset still keeps its curves.
* **A missing sample is no longer replaced by any file wearing its name.** The search
  passed no expected size, so the first match on name alone was adopted and written into
  the document. `AudioSource` now carries the fingerprint the SoundFont reference always had.
* **Save As takes a collected SoundFont with it.** A font stored inside the project folder
  was carried across as a reference to a file that was not there, and the copy opened
  elsewhere silent — with Collect Assets then answering "nothing to do".
* **A saved file carries the version of the build that wrote it**, rather than the version
  it was loaded with.
* **A muted track lets go of what was played into it.** Auditioning into a muted track
  filled a queue nothing drained, discarding note-offs once full and leaving voices
  sounding after the unmute.
* **The curve lane's grab zone is seven pixels at any scroll.** It was measured as a
  position rather than a length, so five bars along it had swollen to most of a bar: a
  press on empty strip seized a distant point, and a second point could never be added.
* **The arrangement lets go of a deleted clip and takes hold of what is drawn.**
  Alt-clicking a clip out of a swept selection left a dead id behind, which surfaced later
  as a failed Duplicate; and the rightmost column of a section's grab bar did nothing.
* **⌃⌘ chords can be bound on macOS**, and Ctrl+Win chords off it — both dropped a modifier
  and stored a chord the user had not pressed. The settings footer now shows ⌘S where it
  used to print `secondary-s`.
* **An "inside" asset path cannot escape the project folder on Windows.** A drive prefix in
  a hand-edited or shared document walked out of the folder the way a leading slash does.
* Counts in the README, the guide and `CLAUDE.md` that the code contradicted.

### A slash bass keeps its accidental

* A numeral's slash bass now carries an accidental of its own, so `v/b7` is a symbol a chord can
  be stored as. Without it, respelling a progression into a key whose scale is not the major's —
  harmonic and melodic minor, dorian, phrygian, locrian — resolved the bass as that key's own
  unaltered degree, and `@junjo` in A harmonic minor came out as `Em/G#` where it should be
  `Em/G`: a bass part sounding a minor second against the chord's own third, and the wrong numeral
  written into the document.
* **`Project::FORMAT_VERSION` is 9.** A version 8 build has no reading for the accidental — it
  falls through to the secondary-dominant branch, finds no roman numeral, and rejects the numeral,
  which fails the whole document rather than the one chord. The version is what makes that happen
  at the door rather than halfway through a harmony lane.

### A General MIDI SoundFont comes with it

* **Auris Studio now ships with MuseScore General**, 128 instruments and a percussion bank under
  the MIT licence. It is in the library panel from the moment the window opens, with nothing to
  import. Two oscillators and a noise drum were enough to hear the engine working and never enough
  to write anything, and "install a SoundFont from somewhere" is not a first five minutes anybody
  enjoys.
* Not in this repository, because the file is two hundred megabytes — more than GitHub accepts in
  one piece and far more than every clone of a source tree should carry. `tools/fetch-soundfonts.sh`
  downloads it, checks it against a SHA-256, and installs it where the application looks; the
  release workflow runs the same script before it assembles each archive. What is version
  controlled is the manifest, in `auris_session::library`, which is the part worth reviewing.
* The script asks `auris soundfonts --manifest` what to fetch rather than keeping its own copy of
  the list. A URL recorded twice is a URL that goes stale in one of the two places.
* Putting the font in the document is deliberately *not* an edit: no undo step, no dirty flag, and
  a new project nobody has touched is still unmodified. It is what this installation has, the same
  way the built-in instruments are, and neither belongs in a history of what somebody did.
* The search for an asset that has moved now covers the library directories, so a project saved on
  one machine and opened on another finds that machine's copy of the shipped font and writes the
  new path back. The reference most likely to break when a project is sent to somebody else is
  also the only one that always has an answer.
* A build with nothing installed starts, runs and composes on the built-in instruments — which is
  what CI does on every commit.

### The modulation wheel goes all the way through

* **View → Modulation** (`⌘⌥W`) puts a second strip under the piano roll, beside the bend. A clip
  carries the curve itself, the engine schedules it, the instruments answer it, and a `.mid` takes
  it out and brings it back as controller 1.
* One set of gestures and one painter for both strips. They differ in exactly two things — the bend
  goes both ways from a line across the middle, the wheel goes up from a floor — and two copies
  would have been two chances for the wheel to behave differently from the bend for no reason
  anybody could see. The same goes for the four session commands, which now take *which* curve.
* A clip's bend is now a `CurvePoint` list shared with its modulation, so the stored field is
  spelt `value` where it was `semitones`. **`Project::FORMAT_VERSION` is 8**: a version 7 document's
  bends would otherwise read as zeroes, silently, because the field has a default — and a slide
  somebody wrote would simply stop happening.
* Like the bend, a modulation curve that does not end at zero is let go before the clip ends. Both
  are channel state, and a clip finishing with the wheel up would leave everything after it
  wobbling.

### The built-in instruments have a vibrato

* **Vibrato Rate**, **Vibrato** and **Mod Depth** on the chiptune and the FM voice, and
  `NoteEvent::Modulation` — MIDI controller 1 — for a wheel to reach them by. The sampler passes
  it to the font, which is where a General MIDI set already has it wired to a vibrato of its own.
* `Vibrato` is zero by default, so a patch nobody has touched sounds exactly as it did before this
  existed and every piece already written is unchanged. `Mod Depth` is *not* zero — half a
  semitone, what a mod wheel does on almost every synthesiser ever sold — because a wheel that
  does nothing until a parameter is found is a wheel nobody discovers.
* One LFO per voice, restarted at each note on, so a chord struck together wobbles together. A
  single instrument-wide one would have every note somewhere different in its cycle, and the chord
  would arrive detuned by however far the wheel happened to be up. It keeps running while the
  depth is zero, so turning the wheel up mid-note picks the cycle up rather than jumping.
* A modulation rate now reads as `5.5 Hz` rather than `6 Hz`: below hearing the useful range is one
  decade wide, and rounded to a whole number half of it reads the same.

### The log has somewhere to go, and the release build has no terminal

* **View → Log** (`⌘⌥L`) opens a panel holding the last five hundred records the application
  wrote. Off by default, remembered in `layout.json`. A DAW is meant to fail quietly — a moved
  SoundFont costs one track its sound rather than the session — and every one of those quiet
  failures was logged to a terminal nobody was looking at. A track went silent and said nothing.
* Newest first, because the reason anybody opened it is the thing that just happened. **The log's
  status-bar icon turns amber** while there is a warning or an error nobody has read, which is the
  only part of this a person who never opens the panel will see.
* **A release build no longer opens a console window.** `windows_subsystem = "windows"`, so
  double-clicking `auris-studio.exe` gives the window and nothing else — where before it gave a
  black terminal beside the application, and closing that terminal closed the application. A debug
  build keeps its console, because `cargo run` and `RUST_LOG` are how this is worked on.
* The recorder sits in *front* of `env_logger` rather than instead of it, so the terminal and the
  panel can never disagree about what was logged.

### Eight whole songs to start from

* **Style** is the first row of the song sheet, and choosing one fills the rest of it: `chiptune`,
  `pop-band`, `city-pop`, `rock`, `jazz-trio`, `orchestral`, `synthwave`, `ambient`. Around thirty
  dials was a lot to be asked for before anything had made a sound, and knowing which of them
  matter is exactly what somebody opening a composer for the first time does not know.
* A style replaces the *whole* sheet — tempo, key, groove, progression, form and roster — because
  half a style is the arrangement of one at the tempo of another, which is not a style at all.
* `auris presets` lists them and **`auris compose --preset city-pop`** writes one with no file at
  all. Every other option means the same thing either way, because a named style and a file both
  arrive as the same text.
* Each preset is a `.asong` document embedded in the build rather than a structure assembled in
  code. A preset is meant to be read, the format was designed to be the readable one, and it makes
  the presets parser tests that fail loudly rather than silently.
* The part row's instrument picker now offers the General MIDI sounds, grouped into the sixteen
  families the standard already divides them into — a hundred and twenty-eight names in one menu
  is a menu nobody can read, and it would be taller than the screen. A drum part is offered the
  eight kits instead. Choosing a plugin clears the program, so the row never says one thing while
  the piece plays another.

### A composed part can ask for a real instrument

* **`program = "String Ensemble 1"` in a `.asong`** puts that part on the shipped SoundFont. By
  name — read case-, space- and punctuation-insensitively — or by number, for anybody working
  from a font's own listing. The composer had no way to name a SoundFont sound at all: an
  instrument was a plugin id, and a SoundFont's sounds do not have those.
* A part may carry `program` *and* `instrument`, and that is deliberate. The program is played
  where there is a font to play it from and the plugin is the fallback where there is not, so a
  specification asking for strings on a build with no library comes out as an oscillator rather
  than as silence — and the compose report names the missing library, so it is clear why.
* **On a drum part the same field is a kit**, because in General MIDI it is: the patch selects the
  whole kit and the note number picks the drum. Which of the two readings a number gets is never
  guessed at, because the role has already said — and a kit writes itself back out as
  `"TR-808 Kit"` rather than as whatever guitar shares its number.
* `auris compose --print` and the composed-track listing now name the *sound*, not the plugin the
  part would have fallen back to.

### A composed song arrives as a whole document

* **A composed piece now carries its own harmony and its own structure.** Both were computed and
  then dropped: the composer resolves a key and a full chord progression per section and names
  every stretch, and a composed song opened with an empty harmony lane and an empty structure lane
  over a piece that plainly has chords and sections. Worse than cosmetic, because a clip generated
  afterwards *reads* both — a part added by hand to a finished song had nothing to agree with.
* A key change is written only where the key changes, so a song in one key throughout has one
  point rather than one per section. Past the last bar the harmony and the structure both end,
  rather than the final chord and the outro running on for ever.
* **The drums can be asked for one voice at a time.** `Kick`, `Snare` and `Hat` join `Drums` in
  the part picker, so a hi-hat can be written onto a track of its own. A kit on one track is three
  voices no fader can separate; three tracks is a mix. `Project::FORMAT_VERSION` is 7.
* **A composed piece arrives with a rough mix.** The kit goes under one drum fader, the pitched
  parts share a room fed by sends, and the parts are spread across the stereo image instead of
  stacked in the middle. What stays centred is what a listener localises the song by — the tune,
  the bass and the kick — and nothing goes hard over, because a part at the edge of the image
  disappears on a phone. It is not a substitute for mixing; it is the ten minutes a person would
  have spent setting up before they could hear whether the piece was any good.
* More room means further away, which is the whole of the send ordering: the pad is furthest back
  because being a wash is what makes it a bed, and the tune is nearest. The bass and the kick get
  none at all — low frequencies in a reverb are mud. The reverb on the bus is set fully wet, which
  is the one setting a send/return reverb cannot be left at its default for.
* Not a note of what the composer writes moved: its tests compare whole pieces chord by chord and
  note by note, and they pass unchanged.

### Tracks can be dragged into order

* **Drag a track header up or down** to move it in the list. The arrangement reorders as the
  pointer moves rather than drawing a line and jumping on release, so what follows the hand is the
  arrangement itself. The whole drag is one undo step and one graph rebuild — a reorder is
  structural, and rebuilding on every pointer move would instantiate every plugin in the project a
  hundred times across one gesture.
* A press that does not travel is still a selection, and a press that lands on the header's fader,
  pan or mute keeps its own gesture: the header is the fallback grab, not the first claim.
* Only the list moves. Automation lanes, a routing output and a send all name a track by id, so a
  bus can end up above the tracks feeding it and nothing about the mix changes.
* **Fixed: an open automation lane pushed every header below it out of register with its track.**
  The lane column grew a row and the header column did not. The headers are now built from the same
  row walk the canvas uses, so the two cannot disagree, and the band beside an open lane carries
  the automated parameter's name.

### Buses and sends

* **A track no longer has to go to the master.** Its output is the master or a **bus**, and it can
  carry any number of **sends** — taps that feed a bus *as well as* wherever it goes itself. One
  reverb shared by six tracks is six sends; one fader over a whole drum kit is six outputs.
* A bus is a track kind rather than a thing of its own, so it has a fader, a pan, a mute, an effect
  chain, a colour and an automation lane without any of them being written twice, and every command
  that addresses a strip by track id addresses it too. What it has instead of clips is whatever is
  routed into it.
* Every mixer strip says where it goes; clicking that name offers the legal destinations, and the
  **+** beside it adds a send. A send's level is a mixer control like a fader — it drags, takes the
  wheel, resets on a double click and can be automated. Right-clicking one moves its tap before the
  fader or takes it away.
* **Solo travels both ways along the routing.** Soloing a drum track leaves the drum bus open, or
  its audio has nowhere to go; soloing the drum bus leaves the drum tracks open, or a thing with no
  material of its own plays silence.
* A route that would loop back on itself is refused, and the picker only ever offers destinations
  that would not. A file that holds one — nothing here can write one — is repaired on open with a
  line in the log, rather than refused.
* **Plugin delay compensation now follows the routing rather than the track list.** A limiter on a
  bus holds back the tracks that do *not* pass through it. Each outgoing copy of a track gets a
  delay of its own on top, so a track feeding the master dry while sending to that same bus has the
  dry and the wet arrive together instead of comb-filtering each other. Effect tails add up along a
  path the same way, so an export of a track ringing into a bus ringing into the master keeps going
  for all three.
* `Project::FORMAT_VERSION` is 6. A version 5 file opens; a version 6 file does not open in an
  older build, which is the point — the fields would be *ignored* rather than rejected, and a mix
  where six tracks feed one reverb would come up with all six routed dry and be saved back that way.

### MIDI files go in and out

* **File → Import MIDI File…**, or dropping a `.mid` on the window, reads it as a new piece: its
  tempo map, its meter, and one track per part. A new document rather than tracks added to the open
  one, because a MIDI file brings its own clock — its notes in a piece running at a different speed
  would be the right notes at the wrong lengths, with nothing on screen to say why. Unsaved work is
  asked about first, exactly as it is for Open.
* **File → Export MIDI File…** writes the other direction, at 960 ticks to the quarter note, so a
  piece that leaves and comes back has every note in the same place. A tempo does not survive
  exactly: MIDI stores whole microseconds per quarter, so 144 bpm returns as 143.999 88, while 96
  and 120 divide evenly and return exact.
* Four things real files do that a naive reader gets wrong are handled and tested: a note-on at
  zero velocity is a note-off; the same pitch struck twice before either release is two notes; a
  note nobody released is closed where its track ends; and two channels in one track are two
  instruments, which is what a format 0 file always is. A part on **channel 10** gets the
  noise-drum instrument.
* A file counted in **SMPTE frames** is refused rather than guessed at. It has no beats, so it has
  no bars, and putting it on a musical timeline would mean choosing a tempo on its behalf.
* What a `.mid` has nowhere to put, in either direction: audio tracks, the mixer, which instrument
  each track plays, and the automation.
* `MidiClip::playable_notes` is new, and the renderer now asks it too. Which notes a clip actually
  plays was written inline in the scheduler; a second copy in the exporter would have drifted into
  a file that is not the piece you can hear.

### Two things the backend could already do and nothing could ask for

* **A track's colour can be chosen.** It was picked from a palette by the track's position and
  then fixed there for good — and the order tracks were made in has nothing to do with which of
  them are drums. The track's right-click menu now offers the palette as swatches. Numbered rather
  than named, because the set holds two entries a reasonable person would call orange.
* **A whole track can be frozen.** *Keep Every Take Here* drops every recipe on it, so nothing on
  that track is written again when the chords underneath change. `Session::freeze_track` had been
  implemented and tested for some time with no way to reach it; the clip-level command was the only
  one on a menu. The status line reports how many clips it acted on, because a track reaches
  further down than the panel shows.

### Parameters move along the timeline

* The document holds **automation**: a curve per parameter, beside the tempo, the meter, the key
  and the chords. Right-click a track header for *Automate Volume* or *Automate Pan* and a lane
  opens under it; a press on empty lane writes a point and starts dragging it, the delete gesture
  takes one off, and a drag is one undo step.
* A parameter with no lane is **not automated at all** and keeps its stored value. Only an existing
  lane takes over, which is what lets a mix be automated one control at a time — and taking the
  last point off gives the parameter back.
* A lane is **not anchored at the start of the song**. It holds its nearest value flat outside the
  stretch it was written over, because it makes a claim about that stretch and none about the rest.
  A tempo has to be defined from the first sample; a filter cutoff does not.
* A lane carries how to get between its points. A fader runs in a straight line; a parameter with
  discrete positions **holds**, because interpolating a waveform chooser would sweep through every
  option between two settings and sound all of them on the way.
* Playback and export take the same path. Seeking or looping arrives at the values under the
  playhead rather than sliding to them — landing in the middle of a fade used to swell up to it
  from wherever the fader had been left.
* `Project::FORMAT_VERSION` is 5. This is a new field with a default, which normally does not move
  the version, but the direction that matters is the other one: an older build ignores a field it
  does not know, so it would open an automated mix, play it at the wrong levels, and write those
  levels back on the next save. Refusing to open is the only honest answer.
* `ParamTarget` moved from `auris-session` to `auris_core::param`, because a lane is a target and
  a shape and the document may not name a crate above it. `auris_session::param` re-exports it, so
  the old path still resolves.

### Files can be dragged into the window

* An audio file dropped on the window arrives on a **new audio track**; an `.sf2` goes on the
  library's shelf with the font opened where its sounds are chosen; a `.auris` project **opens**.
  All three were reachable only through a File menu that a person has to already know is there.
* A dropped project goes through the same unsaved-work guard the Open command does, and the guard
  carries the dropped path — answering *Save* saves what is open and then opens the one that was
  dropped, rather than saving and then asking again which file was meant.
* A project has to be dropped on its own. It is a document rather than something that goes into
  one, so a drop holding a project and three takes has no reading that does not risk the work on
  screen — import into a document about to be replaced, or replace the document the takes were
  meant for. Two projects have the same problem and no tie-break at all, so the whole drop is
  refused with a line saying why, and the border stays dark while it is still in the air.
* A drop is understood by what the file is rather than by where it was let go, so there is no
  target to aim at — the window takes it over the lanes, the mixer or the library alike. What the
  position decides is when: audio dropped on the lanes starts there, snapped to the grid the way a
  dragged clip is, and audio dropped anywhere else starts at the playhead.
* Several files at once are read in the order they were dragged, one at a time with the status
  line naming each, and a drop that only partly arrives says how many did and how many did not. A
  border lights up while a drag holding something readable is over the window, so a folder or a
  PDF says beforehand that it will not be understood.
* Importing audio now scrolls to the track it made, from the File menu as well as from a drop. On
  an arrangement taller than the window it was landing out of sight.

### Both edges of a clip are handles

* The pointer becomes a ↔ over one, so the grab can be seen before it is tried. Nothing on screen
  said the edges could be taken hold of, which made the whole gesture something you had to already
  know about. The zone the arrow lights up is the zone the press acts on, tested rather than
  trusted — including the band an audio clip gives to its fade handles, which the arrow stays out
  of because a press there takes a fade instead.
* A note's end in the piano roll gets the same arrow, and holds it back while the velocity tool is
  in hand, since that tool drags a note's velocity rather than its length.

* Dragging a clip's **left** edge trims its front instead of moving it. An audio clip's window
  walks into its source, so the material stays where it sounds and dragging back out uncovers what
  was hidden; a played clip's notes are rebased, keeping the sounding half of anything the cut runs
  through.
* A clip that **wrote itself** is written again at its new length, from either edge. It used to
  gain a tail of silence when pulled out and keep notes hanging past its own end when pulled in.
* An audio clip's edge now stops where its material does. Past the last frame it drew — and
  saved — a stretch of silence with the waveform ending part way, which the renderer clamped
  anyway: the picture and the sound disagreed.

### The time signature changes along the song

* The document's one time signature is now a map over the timeline, beside the tempo map, the
  harmony and the structure. A change is written from the ruler's right-click menu and lands on a
  bar line — a meter beginning mid-bar would leave that bar with no length and every bar number
  after it uncountable — and the ruler, the grid, the piano roll, the position readout and every
  command that counts bars follow it.
* The transport bar's centre now holds three readouts rather than two: position, tempo and
  signature. The signature shows the meter the playhead is in; clicking it drops the common
  meters, with *Other…* for anything else the notation holds.
* Editing the meter moves the bar lines and not one sample. Notes, clips, chords and sections are
  stored in ticks, so nothing under the ruler moves when the ruler is renumbered.

### The command palette does more

* Four commands that only the mouse could reach are now bindable, on the menus and in the palette:
  Tempo…, Time Signature…, Next Grid Division and Go to Position…
* The palette can set a value and not only fire a command. Type `1/16` for the editing grid, `6/8`
  for the meter, a colour scheme's name, or `日本語` to switch language — the languages listed in
  themselves, since the person opening that list is the one who cannot read the current one.

### Compatibility

* `Project::FORMAT_VERSION` is 4. A version 3 document opens with every note, clip and chord
  intact and comes up in 4/4, because the field changed shape rather than gaining a sibling. A
  document written in 3/4 by `auris compose` under 0.1.0 opens in 4/4 and wants its meter set
  again.
* `TempoMap::bar_beat_at` is gone; the arithmetic lives on `SignatureMap`, which is where bars
  were always decided. `Project::time_signature` is now `Project::signatures`, and
  `Session::harmony_grid` is now `Session::harmony_grid_at`, since which note takes the beat
  depends on where you are.

## 0.1.0 — 2026-08-05

The first release. What is here works end to end: write notes, play them through a built-in
instrument, shape them with effects, and render the result to a WAV file.

### The window

* An arrangement of instrument and audio tracks, with a bar ruler, a cycle region and a playhead
  that scrolls itself into view while the transport rolls.
* A piano roll with two tools — pointer and velocity — a mixer with per-track strips and a
  master bus, an inspector, and a library that browses instruments, effects and SoundFonts as a
  tree.
* Every panel is docked to the left, the right or the bottom, and can be moved between them from
  its icon in the status bar. Where you leave them is where they are next launch.
* A command palette, a right-click menu on every component, and a menu bar — drawn by the
  application on Windows and Linux, the system's own on macOS. Both answer to the keyboard.
* Colour schemes, chosen in the settings window and checked for contrast by a test.
* English and Japanese throughout, following the system locale unless told otherwise.

### Sound

* Chiptune, two-operator FM and noise-drum instruments, all band-limited where it matters.
* Effects: gain, pan, delay, reverb, chorus, distortion, compressor, limiter and a parametric
  equalizer with a spectrum analyser.
* SoundFont playback: `.sf2` files are imported once and referenced by font, bank and patch, so a
  project stays small and opens playing the same sound.
* A realtime engine on cpal with a bounded command channel, plugin latency compensation, effect
  tails summed along the chain, and pre-built graphs handed over so nothing is dropped on the
  audio thread.
* Audio import through Symphonia, resampled when the device disagrees with the project.

### Writing music

* A harmony lane holding a key and a chord progression, editable on the timeline and audible by
  pressing or sweeping it.
* A structure lane naming the song's sections.
* Clips that write themselves from a preset and the harmony under them, and remember the recipe
  so they can be written again after the chords change.
* Whole-song composition from a text specification, from the desktop application or the command
  line.

### Files

* A project is a folder holding `<name>.auris` and an `Audio/` directory. Imported audio is
  copied in; assets are found again by name and size when they move, and a missing one costs that
  track's sound rather than the whole document.
* Configuration lives in `~/.config/auris-studio/` on every platform, in four small JSON files a
  dotfiles repository can carry.
* WAV export at 16-bit, 24-bit or 32-bit float, for the whole project or for the cycle region.

### Frontends

* `auris-studio`, the desktop application, on macOS and Windows.
* `auris`, the command line tool, on macOS, Windows and Linux.
