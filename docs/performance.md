# Shaping a clip's performance

[日本語](performance.ja.md)

Select a MIDI clip and use **Performance** in the inspector. These controls work on authored
and generated clips. They change playback and MIDI export while preserving the
original score. Save stores the controls and seeds; disabling a control restores the score's
behaviour for that stage. Dragging a control is one undoable edit.

Every clip has four dials: **Swing**, **Gate**, **Humanize** and **Shape**. Shape moves the
melodic contour, the phrase swell and the beat accent together, keeping the proportions
between them, so its value is the strongest of the three; on a clip with none of them it starts
the contour, or the swell on a drum clip. The three stay separately adjustable under
**Expression**.

Everything else is a technique — articulation, voicing, ghost notes, strum, harmonic pedal,
and melodic expression — listed under **Techniques** only once the clip uses it.
**+ Add a technique** lists the rest and starts the chosen one at a moderate setting; an added
technique keeps its row at zero until another clip is selected.

Only the techniques the clip's instrument plays are offered: a keyboard has the harmonic pedal
and chord voicing/rolled strokes, but no pitch bends; a guitar has strums, ghost notes and
pitch bends, but no pedal; a kit has neither gate nor phrase shaping. The family is read from
the track's sound, as the preset picker reads it, and a synthesiser or an unrecognised
instrument is offered everything. A technique already on a clip stays visible wherever it came
from, so it can always be turned off. Agents read the same list from `inspect_performance`'s
`suited_stages`.

The piano roll and drum editor have three tabs: **Source** edits the stored notes, **Overlay**
edits the stored notes with the performed notes drawn faintly behind them, and **Performance**
previews the notes sent to playback, including inserted ghost notes, timing and velocity
changes, and each loop pass. The preview updates while you drag an inspector control, and after
undo or redo. Performance is read-only: switch to Source or Overlay to edit notes. All tabs
share the same scroll and zoom so you can compare them in place. Singer pitch contours and
editable expression lanes remain in Source.

Under the ghost-note technique, open **Ghost note settings** for independent density, duration,
and placement: sixteenth-note gaps, eighth-note offbeats, pickups before an attack,
or a repeating bar pattern. Variation changes how often the repeating pattern takes a
fresh draw in a bar or loop pass. Density changes select more or fewer positions from the
same seeded take; changing loudness does not reroll it. New ghosts default to pickups.
**Preserve long rests and phrase endings** leaves the final tail and gaps over two quarter
notes silent. **Ghost source** can restrict generation to one MIDI pitch (for example the
snare); other kit voices can continue playing underneath it.

**Strum settings** adds a continuous eighth- or sixteenth-note hand clock. With alternating
direction, rests advance the hand too; inserting another chord does not flip all later
strokes. The clock follows the project bar lines, including when a clip starts mid-bar.
Upstrokes can strike only the highest one to four pitches and have their own
velocity scale. Downstrokes can emphasize lower pitches. This uses pitch order, not a
guitar fingering model. Skipped pitches remain in Source; freezing explicitly removes
those attacks from the visible phrase while preserving hidden notes outside the clip.
**Time per string** gives the stroke's length per string instead of for the whole chord,
so a six-string chord takes longer than a power chord and a partial upstroke is quicker.
**Stroke variation** lets each stroke's speed and string spacing wander a little; the wander
is reproducible from the chord's position, and at zero every chord is struck alike. Listeners
need about 15 to 20 ms to tell which of two sounds came first, so a whole-chord spread under
about 10 ms is heard as every string at once; `lint_project` reports such a guitar part, and
`inspect_performance` returns the measured spread of the performed chords.

**Expression** splits the Humanize wander between timing and velocity without
changing the take's seed: the balance dial runs from all timing to all velocity, with both
alike in the middle, and appears once there is a wander to split. Humanize sets how much;
the balance sets what kind.
Phrase swell adds a crescendo and decrescendo between the first and last attacks; a rest
longer than a quarter note starts a new phrase. Beat accent is signed: positive emphasizes
quarter-note beats, negative emphasizes eighth-note offbeats. Push / lay back moves the
performance by up to 50 ms in either direction, bounded by the clip's start.

**Shared motion** blends private variation with a timeline-aligned gesture. Clips using the
same ensemble group share that gesture across tracks, pitches and loop boundaries;
their independent timing and velocity strengths still apply. This common pulse is measured
in beats at the 120 BPM humanisation scale so clips with different start tempos agree.
The private component retains its millisecond scale.

| Control | What it does |
| --- | --- |
| Swing | Delays offbeats on an eighth- or sixteenth-note grid. |
| Gate | Shortens held notes, opening space for subsequent articulations. |
| Interpretation | Combines melodic contour, chord voicing balance, pitch-register tilt (`register`: higher notes louder / lower notes softer around the clip median, or reversed when negative), and phrase articulation on the written score. |
| Dynamics | Performs score dynamic markings (`ppp`..`fff`, `sfz`, `fp`, and `<` / `>` hairpins) placed on the piano roll's dynamics strip (or via `edit_dynamics`), with `amount`, `contrast`, and optional `continuous` CC11 generation for sustained instruments. |
| Ghost notes | Inserts quiet notes on silent grid positions according to pattern, density, velocity and length. |
| Strum | Spreads simultaneous notes across 0–100 ms (or per string) in low-to-high, high-to-low or alternating directions. |
| Expression | Adds smooth timing and velocity wander, phrase swell, beat accent, millisecond pocket delay and shared ensemble motion. |
| Harmonic pedal | Carries releases towards the next change of the clip's harmony and emits CC64 sustain. |
| Melodic expression | Generates continuous pitch bend (scoop, vibrato, intonation, fall, glide) and CC74 brightness on monophonic lines. |

The inspector places new stages in the table's order. Each stage sees the preceding stage's
result, so ghost notes can be strummed and inserted notes can be humanised. An existing custom
stack keeps its order. Insertions do not feed back into their own stage.
After timing changes, inserted notes are trimmed or omitted where they would overlap another
note on the same pitch. Written notes take priority, including across scoped drum voices.

Expression stores its seed. Reopening and replaying the same arrangement gives the same
result; different clip-loop passes have different variation. Nearby times share a gesture,
but pitches retain small individual differences. The timing scale remains tempo-independent
in milliseconds (nominal 6 ms at full strength, bounded to about 18 ms before tick rounding).
The smooth mixture has less variance than independent per-note noise. The corresponding
nominal velocity scale is 6% of the written velocity.

**Keep the Performance** writes the first pass's performance, including inserted notes and
generated curves, into the score and clears all performance stages. It is undoable. A frozen
loop repeats that take. Generated-clip recipe freezing is a separate control.

## Automatic pitch gestures

On an instrument clip, open **Melodic expression** in Performance. Scoop and fall have separate
depth and duration controls. Vibrato has depth, rate in Hz, onset delay and natural variation;
it fades in over 100 ms and fades out toward the release. Intonation adds subtle pitch lean off
equal temperament, and **Brightness** emits CC74 tracking velocity dynamics. Melodic connection
controls the duration on each side of a note change: the outgoing note bends toward the midpoint
of the two pitches, and the incoming note starts at that same pitch and settles onto its own.
Ascending and descending lines use the same rule. Connected ends use this transition instead of
a scoop or fall.

Use a monophonic instrument track: channel pitch bend affects every sounding voice on it.
Overlapping notes, chords and notes shorter than 80 ms receive no generated gesture. Connections
stop at gaps over 60 ms or intervals over two octaves. Each attack/release gesture is capped
at half the note's duration. Duration and vibrato rate follow actual elapsed time, including
tempo changes. The generated bend follows the final performed notes, including humanisation,
and is added to the authored bend within the existing +/-12-semitone range.

The **Performance** tab shows the resulting pitch line and a read-only bend lane, including
loop repeats. Controls update both immediately. Source notes and hand-drawn curves remain
unchanged until **Keep the Performance** writes the first pass's bend, sustain and brightness
as editable points. Undo restores the original notes, points and controls. Gaps and clip/loop
ends reset generated bend; written bend values still apply in gaps. MIDI export includes these
curves and selects a +/-12-semitone range with RPN 0 when needed, so deep falls survive export
and reimport. Built-in instruments and CLAP note-expression instruments receive bends in
semitones. Live VST3 and MIDI-only CLAP playback retain the host's existing +/-2-semitone range;
the deeper control range is audible with instruments that accept it.

Agents use `set_performance` (single target or batch `edits`) to apply presets and tune
settings, and `inspect_performance` before and after targeted edits to distinguish stored
controls from measured effects. The first-pass diagnostics report note changes, controller
contributions and inapplicable conditions. Audio comparison is still needed to verify the
selected instrument's response.
