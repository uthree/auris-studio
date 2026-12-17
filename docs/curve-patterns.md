# Reusable clip gestures

Use the live agent's edit_clip_curve action with a MIDI clip ID and a primary
curve such as {"kind":"bend"} or {"kind":"controller","number":11}.
Start with operation {"kind":"list_patterns"} for short summaries and pass
the returned revision as expected_revision on writes. The bundled names
are bend_hold, dip and swell.

Save a custom operation once per installation.

```json
{
  "kind": "save_pattern",
  "name": "lead_lift",
  "pattern": {
    "description": "Lift the lead and ease off expression",
    "points": [[0,0],[0.3,1],[0.8,1],[1,0]],
    "controllers": {"11":[[0,1],[1,0.65]]}
  }
}
```

Apply it to two storage indices from read_notes.

```json
{"kind":"apply_pattern","name":"lead_lift","notes":[0,3],"depth":2,"duration":0.75}
```

Depth scales the primary values only. Times span the first through last tick
of the selected fraction of each note. Omit notes for all notes, optionally
filtering by min_ticks. Affected lanes are replaced inside the windows and
pinned just outside them. Undo restores the original lanes together. The
local library is independent of project undo and cannot change a stamped song.

Bend and CC affect the whole channel. For chords choose one representative
note per window and explicitly set allow_chords to true. Overlapping target
windows and colliding points are rejected before any lane is changed.
