# Drum tracks

[日本語](drums.ja.md)

Drums have their own track kind, separate from melodic software instruments. Create a drum
track to start with the built-in kit, or select a SoundFont or hosted instrument for that track.
Changing its sound preserves its drum identity. Composed percussion and imported MIDI channel
10 parts use drum tracks. Older projects migrate explicit percussion metadata while preserving
their stored notes and performance.

## Physical kit and motion display

The built-in kit models a struck circular membrane for kicks, snares and six tuned toms,
and damped bending modes of metal plates for hats, crash and ride. A lossy cavity follows
the moving drum head. Beside the resolved modes, each pad has a diffuse field in nine
octave bands: the snare's wires, the shell and beater, and the modes of a cymbal too dense
for the plate to resolve. A crash, open hat or ride carries most of that field as a few hundred
split pairs of decaying lines, which beat slowly as a slightly out-of-round cymbal's do, with
the share, count and spread of lines measured in each octave of recorded tails; only the rest
is noise. Every band, modal or diffuse, falls at the rate measured for that
octave on recorded drums, and most carry a second, measured decay beside the first: the ring
a snare or tom head and its room keep once the strike has fallen 30 dB, and the stick's
transient on an open hat or ride before the cymbal blooms, and a cymbal's upper bands bloom after the strike the way the
recordings do (a crash's sound nearly in full at the strike and grow a little more). A
crash also carries its stick: a short burst between 400 and 630 Hz that lands about ten
milliseconds after the strike, as it does on the recordings. Nothing else shortens a hit. A struck kick or tom starts sharp and settles
onto its tuning, further the harder it is hit, and a harder blow brightens a drum head.
Beater hardness and strike position change the distribution of modal energy; damping and
resonance decay change how fast every band falls (100% is the measured rate).
The level parameter keeps its existing identity in saved projects.

The kit follows the GM map for alternate hits. Try acoustic bass drum (35), side stick (37),
hand clap (39), electric snare (40), pedal hat (44), China (52), ride bell (53), splash (55),
second crash (57) and second ride (59). These use the existing pad families with their own
tuning, excitation and decay. The acoustic snare (38) modulates wire noise with head motion.
Run `cargo run -p auris-synth --example drum_demo -- variants.wav --variants` to hear
the isolated hits followed by a groove.

Open the kit's instrument editor to see the actual modal displacement on a tilted surface
grid and the first eight modal magnitudes. Up to four recent hits are displayed together,
with separate membrane and plate geometry. Use Previous drum / Next drum to choose a pad,
then Play to strike it repeatedly. Display gain and Freeze affect only observation.
Closing the editor disables spatial reconstruction; audio rendering is unchanged.

A cymbal rings out whatever its note's length. **Cymbal Choke** makes the end of a crash or ride
note a hand closing on that cymbal: the wash stops in about a tenth of a second, its top first,
from wherever it had fallen to. Each crash (49, 52, 55, 57) is its own cymbal; the ride's bow,
bell and edge (51, 53, 59) are one, which stays open while any of its keys is held. How fast the
fingers stop it is an estimate, not a
measurement. It is off by
default, and hats and drums ignore it.

## Editing and generation

Opening a drum clip shows the drum editor. Its rows use the track's authored assignments and
the MIDI addresses present in the clip. Drum clips move and paste between drum tracks; melodic
clips remain on melodic or singer tracks.

Drum generation works on an empty timeline without a chord progression. The full-kit, kick,
snare and hi-hat presets use the selected range's meter and groove; generating or regenerating
them does not add chords to the project.

Generated drum clips have a **Drummer** inspector. Move the performance pad to the right for
greater complexity and upward for greater intensity; a drag is one undoable edit and keeps the
take's seed. Choose a groove, adjust fills, swing and dynamics, or select another take. A kit
with independent writers also exposes each rhythmic voice's complexity, intensity and take.
Editing one writer preserves the other voices and their saved assignments. Authored fixed
rhythms retain their rhythm while intensity remains adjustable. Freezing keeps the current
notes and the drum track while removing the generation recipe.

## Manual programming and drum maps

The drum editor's left side is an ordered map of named lanes. A lane can use any MIDI note from
**0 to 127**, and manual lanes do not need to be one of the six sounds used by automatic drum
generation. Use the map menu or a lane's context menu to add, rename, remove or reorder lanes,
change their MIDI note, or assign an optional generation role. A full General MIDI template is
available when it is a useful starting point. CLAP instruments that expose note names provide
those names automatically; General MIDI percussion SoundFont banks use the standard names.

The three view buttons separate common jobs:

- **Map** keeps the authored lane order and also shows unmapped notes already present in the clip.
- **Used** shows only MIDI notes used by the current clip.
- **All 128** exposes every physical MIDI note while discovering or mapping a kit.

An empty map offers General MIDI, a saved map, MIDI Learn and a new blank lane as starting
choices. MIDI Learn accepts the next note played through Musical Typing or the next row clicked
in **All 128**. Double-click a lane name to rename it; its full name is also available in a
tooltip when the fixed-width column truncates it.

The grid takes the piano roll's gestures and its snap. The create gesture (⌘-click, Ctrl-click on
Windows, unless the setting says otherwise) adds a hit, and dragging on from it paints one at every
grid step the pointer passes, so one stroke can write a repeated pattern; when the snap is finer than
a hit's marker, the stroke skips steps so the markers never pile up. A plain
drag on empty grid sweeps a selection, a drag on a hit moves it, ⌥-drag (Alt-drag) copies it, and
the delete gesture removes it — dragging on from empty grid erases every hit the stroke crosses. Each
stroke, lane reorder or mapping command is one undoable edit.

Changing a lane's MIDI note has two explicit forms. **Mapping only** changes what future input and
generation address without touching the score. **Move existing hits** also retargets every hit on
the lane's old note. Removing a lane never deletes its hits; they remain visible as an unmapped
MIDI row.

Every mapping edit is automatically saved for the exact sound source: built-in instrument,
hosted plug-in file, or SoundFont file, bank and patch. A new track or a source selected later
restores that map without repeated setup. The user-level library is a convenience; the complete
ordered map is also embedded in the project, so moving the project to another computer preserves
its names, order and role choices.

The six inspector assignments remain shortcuts for automatic generation: kick, snare, closed
hat, open hat, crash and tom. Changing or clearing one updates the corresponding optional lane
role. These are musical choices and can be edited before sound analysis completes. Existing
notes and clip recipes stay unchanged, and existing recipes keep their saved assignments during
regeneration. A cleared role remains unassigned for new clips; the generator does not substitute
a conventional MIDI number.

## Drum sound measurement

The desktop automatically analyzes drum sounds in the background when a drum track is created
or loaded, and analyzes the new sound after its instrument, preset or parameters change. Each
track keeps its own analysis status and result. Select the track and open **Analysis → Drum Sound
Analysis…** to see whether analysis is queued,
running, complete, cancelled or failed. You can cancel a pending analysis, retry it after a
failure, or choose **Rescan Drum Sounds** from the track's context menu. Unchanged sources are
not repeatedly scanned; cancelled and failed analyses wait for a retry or a source change.

The worker triggers every MIDI key at three velocities, twice each, and measures the resulting
stereo audio. Built-in instruments, an explicitly selected SoundFont preset, and stateful hosted
CLAP or VST3 instruments use the same analysis. The analysis panel shows proposed roles, numeric
fitness, spectral centroid and energy duration.

Applying a result is a separate, explicit action. **Use Mapping for New Clips Only** saves the
proposal for future generation, including an empty or partial assignment. **Use Measured Drum
Mapping** also retargets existing generated drum notes and their recipes as one undoable edit.

Analysis itself does not edit the project. The selected instrument's current state is snapshotted
on its owning thread, then restored in an independent worker process. The worker renders the
instrument directly, before track inserts, sends and mixer gain. The parent can cancel a scan or
terminate it at its deadline. Results are rejected when the source has changed since measurement.
Replacing or reloading the document cancels its pending analyses and clears previous results.
Automatic analysis preserves authored assignments, clip recipes and stored notes.

The command line provides the same operation:

```sh
auris analyze-drums /path/to/Song.auris --track Drums
auris analyze-drums /path/to/Song.auris --track id:5 --first-note 0 --last-note 127 --apply
auris analyze-drums /path/to/Song.auris --track Drums --apply --remap-clips
```

The first command prints a JSON report. `--apply` saves the computed map for future generation;
`--remap-clips` also retargets existing generated drum notes, and the song before stays a version.
Untagged manually authored notes keep their pitches. If a generated voice requires a role the
scan did not find, remapping fails without changing the document. MCP and the agent expose
`analyze_drum_kit` with the same options. Its default report summarizes each audible note's
measurement ranges; `include_triggers` returns every recorded trigger. `inspect_composition`
reports individual drum writers; `edit_recipe` accepts `drum_voice` to change one writer's
musical controls.

MCP and the agent also provide `set_drum_assignment`. Supply a project, drum track, role and
`note` to add or change an assignment, or `remove: true` to clear it. Each actual change saves
a version and preserves existing clips.

## Evidence and assignment

The DSP classifier receives only PCM and its sample rate. MIDI addresses identify which key was
triggered; note names, General MIDI assignments, instrument names and sample labels do not enter
its calculations. An authored drum map records a musical choice independently of these measurements.

Channel powers are measured separately, preserving opposite-phase stereo sounds. Measurements
include peak and RMS level, onset delay, time to 90% of the captured energy, sustained energy,
and windowed spectra of the attack, body and tail. Spectral features include band energy,
centroid, flatness, peak concentration and the movement of the low-frequency spectral peak.

Explicit acoustic criteria produce six independent fitness scores: kick, snare, closed hat,
open hat, crash and tom. They describe suitability for a musical role, not probabilities of an
instrument's identity. A bright long sound can fit more than one role. Each note's aggregate
score is its lowest score across the measured velocities and repetitions; the report also keeps
every trigger and its variation. Automatic proposals require a minimum fitness of 0.55, and
roles without an eligible sound remain unassigned. These criteria are engineering hypotheses
that can be evaluated and revised without introducing name-based priors.

Notes are held through the recording window so a short note-off cannot make a sustained bass
appear percussive. Between triggers the worker stops voices and waits for quiet, preserving
round-robin variation instead of resetting the source before every hit. A tail that fails to
settle, invalid PCM, unavailable state restoration or failed processing invalidates the scan.

## Score and rendering

One kit track contains one instrument instance and one clip per section. Each note keeps a
stable voice tag. Composite recipes retain independent writers and fixed form accents, and
scoped performance transforms retain each voice's timing and velocity variation. Whole-kit
regeneration and individual-voice regeneration use the saved assignment. Accepting a partial
map does not invent sounds for absent roles when new clips are generated.

The built-in `auris.synth.drumkit` has a prepared voice pool, tonal kicks and toms, noisy snares,
high-frequency hats and cymbals, and shared open/closed hat choking. Render-time processing
allocates no memory. Its numerical measurements can be reproduced with:

```sh
cargo run -p auris-synth --example measure_drums
cargo run --release -p auris-synth --example drum_demo -- target/drum-demo.wav
```

The listening probe contains twelve isolated pads followed by an eight-bar groove, and reports
callback timing for 24 overlapping crashes with motion sampling off and on. One common gain
preserves pad balance; the example does not normalize each hit separately.

The session guide describes the crate boundaries. DSP tests check levels and spectral behavior;
session tests cover source isolation, map application, undo and regeneration. CLI integration
tests run the real child-process protocol, save the accepted map, reload it and regenerate.

Installed-plugin smoke tests live in `crates/auris-cli/tests/external_drum_probe.rs`. Set
`AURIS_CLAP_DRUM_SMOKE_PLUGIN` to a local CLAP instrument with an audible initial patch, then run
`cargo test -p auris-cli --test external_drum_probe an_external_clap_snapshot -- --ignored`.
The corresponding VST3 test is `an_external_vst3_snapshot`, using `AURIS_VST3_SMOKE_PLUGIN`.
These checks verify state restoration, real output and isolation; the initial patch need not
receive any drum assignment.
