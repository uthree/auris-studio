# Writing ornaments

Read the clip with read_notes. Pass its expected revision to edit_notes
and include an edit like this in the inline edits array.

```json
{"kind":"ornament","clip":2,"figure":"trill","indices":[0,4,8],"step_ticks":120,"interval":2,"min_ticks":480}
```

The storage indices refer to the original clip. Omit indices to filter the
whole clip by minimum duration. At 960 ticks per quarter, 120 gives 32nd
notes. Each selected note must be longer than the step. A final stroke
uses the remaining duration. Shorten the step or filter out short notes
before submitting. Invalid selections reject the entire batch.

| Figure | Result within the original note |
| --- | --- |
| trill | Alternate the source and a signed interval in semitones |
| tremolo | Repeated notes at the source velocity |
| roll | Repeated notes rising from half to full velocity |
| grace | One softer pitched pickup then the source pitch |
| flam | One softer same-key stroke then the main stroke |

Only trill and grace accept interval (default +2), and both need a
pitched instrument. Drums support the other three figures. Singer notes
are excluded. This is an explicit score edit. Undo restores the source
notes together. Read the new indices before applying another edit.
