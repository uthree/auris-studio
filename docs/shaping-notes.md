# Shaping authored notes

Use edit_notes with the revision from read_notes. Request tool_help for
edit_notes with operation shape for detailed fields. Keep all edits in
a batch either previews or writes. Each clip appears once. A preview returns
a count and the first eight results in time order without editing the score.

```json
{
  "expected_revision": "copy-from-read_notes",
  "input": {"kind":"inline","edits":[
    {"kind":"shape","clip":12,"settings":{
      "preview":true,
      "select":{"bars":[9,16],"voice":"top"},
      "ramp":[0.4,0.9],
      "pattern":{"gate":[0.85,0.6],"offset":[0,12]},
      "variation":0.03,"jitter_ms":4,"seed":42
    }}
  ]}
}
```

Remove preview to write editable notes in a single undo step. When the
score changes, read again. Static edits keep existing recipes, controllers
and performance stages. Use set_performance for playback-only changes.

## Selection and ordering

Selection uses original notes and intersects all supplied filters. Bar
and beat numbers start at one, storage indices at zero. Ranges are inclusive.
Filter by pitch, velocity, length_ticks, section, beat, drum_voice, phrase_end
or voice (top, bottom, inner or solo). Chords share an exact onset. Each
matching onset advances the pattern once, even when it has several notes.
Every N starts with the first matching onset. Probability and humanization
require a seed. Silence of at least gap_ticks (default 480) divides phrases.
A loop uses the stored pass. Singer tracks are excluded.

## Reusable shapes

Choose a preset (funk, hats or arch), a pattern, or a groove source.
Pattern arrays cycle independently. Velocity is absolute in 0..1. Gate
multiplies duration, offset moves attacks in ticks. Ramp interpolates
absolute velocity across matching onset times. Arch emphasizes phrase
centres. Then multiply, add, variation and compression toward 0.5 apply.
Out-of-range velocities are clamped and counted. Delay and jitter use
the song tempo map. Legato ends notes at the next onset plus legato_ticks
without crossing phrase boundaries. Invalid timing rejects the whole batch.

To extract and transfer a feel, set groove_from to a source clip ID and
grid_ticks to its subdivision (240 for sixteenths). Use 1..256 notes with
one attack per occupied grid cell. The pattern follows occupied attacks,
skips rests and uses nearest-grid offsets and duration/grid ratios.
Preview includes the resulting pattern for reuse in a different song.
The destination keeps its pitches. Use grid-length destination notes to
recreate the original durations.
