# Song timeline

[日本語](song-timeline.ja.md)

Writes when things happen in a song, in seconds, so that a music video can be cut to it.

```bash
auris timeline Song.auris --fps 60 --audio Song.wav      # Song.timeline.json
auris timeline Song.auris -o Song.srt                    # subtitles
auris timeline Song.auris -o Song.lrc                    # lyric sheet
```

Agents have the same thing as `export_timeline`, with `output`, `fps` and `audio`. Its result
carries the sections, the strongest cuts, the ends and the warnings, so a short job need not open the file.

Times follow the tempo map and start where a whole-song render starts. They are the score's: a
change heard in the mix can come later than the section boundary it belongs to, and a sung
consonant can come before its note. With an audio file, `heard` says where the sound turns. Listen
to the render before settling a cut.

## JSON

Every time is `{"seconds": 62.4, "frame": 3744}`; `frame` is the nearest one, counting from 0, and
is there only with a frame rate. Ends are exclusive, so one section's end is the next one's start.

| Field | What it holds |
|---|---|
| `document_revision` | The revision the agent tools report. Any edit to the song changes it |
| `ends` | `last_note`, `score` (last clip) and `last_bar` |
| `audio` | With an audio file: its `sha256`, its `end` with the effect tail, `audible_end`, where it was last above -60 dBFS, and `shift_seconds` |
| `loop` | The cycle region, while cycling is on |
| `sections` | `label`, `instance`, `start`, `end`, and the `bar` and `beat` it starts on. With audio, `heard` |
| `cuts` | The moments a picture could change at; see below |
| `bars` | Every bar with the time of each beat |
| `tempos`, `meters` | The changes; a tempo glide is listed beat by beat |
| `lyrics.lines` | `text`, `start`, `end`, and `sung`: first sung note to last |
| `lyrics.syllables` | Every sung note: `text`, `phonemes`, `track` and the index of its `line` |
| `levels` | With audio: `loudness_lufs`, and `low`, `mid` and `high` from 0 to 1, a point every `interval_seconds` of the file |
| `warnings` | What to know before relying on the file |

A note that carries on the word before it has an empty `text` and `"continues": true`. Muted
tracks and clips have no syllables. `lyrics.line_source` is `lyrics` for the song's own lyric
lines, or `notes` when there are none and the lines were read off a singer track, split at its
rests.

To tell whether a timeline is still current, compare `document_revision` with the song's and
`audio.sha256` with the soundtrack's. A WAV shorter than the score gets a warning: it is an
excerpt, or an earlier render. A lyric line shown for under half a second gets one too.

## Cuts

Each cut has `at`, `bar`, `beat`, its `reasons`, and a `strength` from 0 to 1 that ranks the cuts
of one song. Things within a quarter note of each other are one cut, at the strongest of them.

| Reason | When |
|---|---|
| `section` | A named section begins |
| `parts_enter`, `parts_leave` | A part rests four bars or more; or three or more parts together, from a bar and a half |
| `break`, `return` | Every instrument and drum stops for a quarter note or more, after playing steadily for two bars, and comes back |
| `fill` | The last drum bar of a section adds four or more hits to the section's usual bar |
| `key`, `meter`, `tempo` | The key or the meter changes, or the tempo by 5% or more |
| `sound` | The sound changes and the score gives no reason. Its strength is 0: judge it by `heard` |

A part is taken to be silent while the volume automation on its track, its output or a bus it
passes through holds it 24 dB or more under its loudest. Automation of an instrument or an effect
is not read, and neither is what an audio clip contains: it plays from its start to its end.

## The sound

`heard` compares the two bars before a moment with the two after it. `offset_seconds` is how much
later than the score the change comes, `change_db` how different the sound is across the spectrum
and `louder_db` how much louder. On a cut it is the change within 0.2 seconds. On a section it can
be up to a bar and a quarter away, when a change there is clearly larger than any on the spot: the
band that comes in a bar late, or the stop before a chorus. Nothing is listed where no change of
3 dB or more was found, which does not mean that nothing is heard.

`audio.shift_seconds` is how much later the file plays the song, up to five seconds either way, as
it does behind a title card. Anything under a tenth of a second counts as 0, and it is null when
the notes could not be matched. Add it to the times here to cut to that file; `levels`,
`audio.end` and `audio.audible_end` are on the file's own clock already.
