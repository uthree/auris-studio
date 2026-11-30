# Song timeline

[日本語](song-timeline.ja.md)

Writes when things happen in a song, in seconds, so that a music video can be cut to it.

```bash
auris timeline Song.auris --fps 60 --audio Song.wav      # Song.timeline.json
auris timeline Song.auris -o Song.srt                    # subtitles
auris timeline Song.auris -o Song.lrc                    # lyric sheet
```

Agents have the same thing as `export_timeline`, with `output`, `fps` and `audio`. Its result
carries the sections, the ends and the warnings, so a short job need not open the file.

Times follow the tempo map and start where a whole-song render starts. They are the score's: a
change heard in the mix can come later than the section boundary it belongs to, and a sung
consonant can come before its note. Listen to the render before settling a cut.

## JSON

Every time is `{"seconds": 62.4, "frame": 3744}`; `frame` is the nearest one, counting from 0, and
is there only with a frame rate. Ends are exclusive, so one section's end is the next one's start.

| Field | What it holds |
|---|---|
| `document_revision` | The revision the agent tools report. Any edit to the song changes it |
| `ends` | `last_note`, `score` (last clip) and `last_bar` |
| `audio` | With an audio file: its `sha256`, its `end` with the effect tail, and `audible_end`, where it was last above -60 dBFS |
| `loop` | The cycle region, while cycling is on |
| `sections` | `label`, `instance`, `start`, `end`, and the `bar` and `beat` it starts on |
| `bars` | Every bar with the time of each beat |
| `tempos`, `meters` | The changes; a tempo glide is listed beat by beat |
| `lyrics.lines` | `text`, `start`, `end`, and `sung`: first sung note to last |
| `lyrics.syllables` | Every sung note: `text`, `phonemes`, `track` and the index of its `line` |
| `warnings` | What to know before relying on the file |

A note that carries on the word before it has an empty `text` and `"continues": true`. Muted
tracks and clips have no syllables. `lyrics.line_source` is `lyrics` for the song's own lyric
lines, or `notes` when there are none and the lines were read off a singer track, split at its
rests.

To tell whether a timeline is still current, compare `document_revision` with the song's and
`audio.sha256` with the soundtrack's. A WAV shorter than the score gets a warning: it is an
excerpt, or an earlier render. A lyric line shown for under half a second gets one too.
