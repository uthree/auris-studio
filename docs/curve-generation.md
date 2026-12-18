# Generating automation and MIDI curves

Use the same generate operation in automation (absolute ticks) and
edit_clip_curve (clip-relative ticks). One quarter note is 960 ticks.
Read the target first and include the resulting expected_revision on write.
Use native values such as semitones for bend and 0..1 for MIDI controllers.

```json
{"kind":"generate","shape":{"start_tick":960,"end_tick":4800,
 "wave":"sine","from":0,"to":1,"cycles":4,"resolution":16}}
```

Ramp, ease_in and ease_out travel from the first value to the second once.
Sine and triangle travel there and back. Square switches between the
endpoints and returns at each period boundary. Walk takes one pass and
requires an integer seed. Resolution is the number of subdivisions per
cycle, a multiple of four (default 16). Allow at least one tick per
subdivision. The final request is bounded to 4096 points including guards.

Both ends are inclusive. Choose an empty interval on a continuous lane.
The edit pins the original values one tick outside each end where possible,
so neighboring ramps retain their slope. Hold automation and discrete
parameters cannot use these generators. Undo removes the entire gesture.

## Measuring the native tool catalog

Run the following command on the same checkout and with the same settings
before and after extending a tool.

```sh
cargo test -p auris-agent --lib default_native_catalog_leaves_room_for_a_user_prompt -- --nocapture
```

The test prints the estimated cost of serialized definitions, preamble and
output reserve, along with per-tool estimates sorted by size. These are
the local context guard's estimates. A provider may tokenize differently.
Per-tool estimates round individually and exclude enclosing list punctuation.
Use the total to compare revisions. Detailed operation fields remain available
via tool_help with name and operation.
