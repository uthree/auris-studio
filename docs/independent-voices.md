# Independent expression inside chords

Use read_notes to get the current revision and storage indices. In edit_clip
on an instrument clip, pass this operation with the revision filled in.

```json
{"kind":"isolate_voice","indices":[2,5,8],"expected_revision":"..."}
```

The selected notes move to one new matching track. Use the returned clip ID
with edit_clip_curve for bends or CC expression. Read the new clip first.
The other chord tones stay in the original clip. A single Undo reverses
the separation. Later curve edits have their own undo steps.

Select a nonempty proper subset without overlapping notes. Separate additional
voices with fresh indices. The operation requires an independent pitched
instrument with built-in processing. Freeze recipes and bake glissandi and
performance before splitting. The new track gets its own mixer, instrument,
automation and effects. Processing two voices separately can change the
sound of nonlinear effects and increases CPU use. This workflow needs no
MPE device and does not write MPE messages.
