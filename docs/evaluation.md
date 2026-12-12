# Evaluating what the composer writes

[日本語](evaluation.ja.md)

Development measurements, none part of any release build. They exist for the same reason
every level and timing constant in this workspace was calibrated by rendering and measuring:
a change to a writer or a dial should be judged against numbers first and ears always.

The [physical-instrument measurements](physical-copy-synthesis.md) compare the piano, guitar,
strings, reeds, whistles and hammered strings with frozen cohorts of real recordings, through
the actual Rust renderer: temporal mel-spectrogram distance on held-out pitches and dynamics,
and per-partial decay, register level and soundboard knock across a Steinway's keyboard.
This acoustic distance complements the symbolic and learned song measurements below.
The drum kit, the guitar amplifier and the choir are fitted to recordings as well, each on its
training notes only and evaluated on held-out ones.
The drum-kit calibration fits seven kit families to 151 real drum hits (the Salamander
Drumkit), with separate attack/body/tail loss. `tools/eval/drum_acoustics.py` measures each
pad's per-octave decay, bloom, diffuse level, second decay (a drum's ring, a cymbal's stick
transient), the level of a crash's late stick burst and, for a crash or open hat, the share and count of resolved lines in the tail on the
training hits and writes
`crates/auris-synth/src/drumkit/acoustics.rs`; `tools/eval/fit_physical_pack.py` then fits
strike and radiation; `tools/eval/drum_band_search.py` searches one cymbal's per-octave decay
and level on its training hits, which the single fitted decay cannot give different rings;
`tools/eval/drum_ab.py` compares two kit builds on the held-out hits.
The [guitar-amplifier experiment](electric-guitar.md) adds an oversampled amplifier and a
paired clean/pedal recording benchmark with pitch-grouped splits.
The choir calibration fits the native vocal-tract ensemble to
real sustained vowels, with 24 training notes and 80 notes from separate held-out singers.
The [piano stretch tuning](piano-stretch-tuning.md) is how the piano's fundamentals leave
equal temperament: the rule; the fundamentals, heard pitch, octaves and string stiffness
measured at thirteen keys beside the same reading of a recorded Steinway; and the tests that
hold them.

## Native instrument upper-midrange voicing

The 2026-10-19 upper-midrange study screens the native instrument families, additional pulse/saw/FM lead patches and
unmodulated controls. The worker uses the actual instrument implementation at 44.1/48/96 kHz
and velocities 0.35/0.65/1, with 1.2 seconds held in each 1.8-second capture.

Pulse and saw leads receive a Q=0.9 section at 3.2 kHz, cutting at most 3 dB. This runs per
voice before its amplitude envelope. The wet amount falls linearly from full at a 1 kHz
fundamental to zero at 2 kHz, with 3 ms smoothing for bends, glides and timbre changes. FM
applies up to 3 dB while its modulation envelope is active; an unmodulated sine is unchanged.
The preview voice reduces its 2.6 kHz formant by up to 20% with the same fundamental
protection, retaining the two lower formants. This does not change the physical choir's vocal
tract.

The following medians describe the paired probe windows whose fundamental is below 1.4 kHz
and whose original 2–5 kHz power exceeds 1% of audible power. Attack is 0–150 ms; sustain is
150–1200 ms. The values are absolute band-power deltas, without gain normalization.

| Sound | Attack 2–5 kHz | Sustain 2–5 kHz |
| --- | ---: | ---: |
| Pulse lead, width 0.125 | -2.21 dB | -2.21 dB |
| Saw lead | -2.25 dB | -2.25 dB |
| Factory FM | -2.11 dB | — |
| Preview voice | -1.36 dB | -1.37 dB |

The report also retains deltas after audible-power matching, to distinguish spectral
changes from overall attenuation. Hann-periodogram normalization excludes frequencies
below 30 Hz, so a narrow pulse's DC offset cannot hide its upper harmonics. All tested
notes at MIDI 96 and above match the baseline sample for sample. The choir, complete drum kit
and legacy noise drum also remain identical, as do sine/triangle and zero-index FM controls.

`tools/eval/references/instrument-harshness.json` retains the cohort, hashes and results.
The symbolic ruler is unchanged. A frozen solo pulse-lead melody through `music.py` has
TuneJury delta -0.0278 and MuQ-MuLan positive-cosine delta -0.000028 under matching
conditions. These coarse diagnostics do not establish improved musical preference or
perceived timbre. Listening files compare common gain and a separately labeled AC-RMS-matched
candidate, without limiting. Keep the original worker before rebuilding the changed DSP:

```sh
uv run tools/eval/instrument_harshness.py <before-worker> <after-worker> target/instrument-harshness/fix
uv run --with pytest --with numpy --with scipy --with soundfile pytest tools/eval/test_instrument_harshness.py
uv run --with ruff ruff check tools/eval/instrument_harshness.py tools/eval/test_instrument_harshness.py
```

## Inspecting the saved score

```
uv run tools/eval/structure.py before/ --json before-structure.json
uv run tools/eval/structure.py after/ --baseline before-structure.json --json after-structure.json
```

Reads ordinary notes from saved `.auris` projects, including actual lyric-bearing singer
clips. It measures within-clip bar rhythm repetition/variety, contiguous monophonic leaps,
foreground/support onset collisions and sounding overlap, and minimum noncrossing chord
voice motion with separate entering/leaving voice counts. Chords, stabs and arpeggios count
as support; only chords and stabs count for voice motion. Silence, rests and clip boundaries
do not become artificial melodic leaps. A ratio with no observations is `null`.

The report also validates note bounds and finite data, saves source hashes, and pairs projects
by filename stem. Repetition, overlap and complexity have musical uses: none of these numbers
is a universal quality score. This reads written text, not performance transforms or audio;
muted clips/tracks are excluded from musical measures, while validation covers all stored
notes. It does not simulate loops, routing, solo or audio clips.

### Line form, entries and predictability

```
uv run tools/eval/melody_form.py MySong/MySong.auris --json form.json
uv run tools/eval/melody_form.py runs/ --track Vocal
```

Cuts the foreground (the first singer track, or `--track`) into lines at the lines of the song-wide
lyric annotation, at clip boundaries and at rests of a beat or more; a looped clip is read once
for every pass. A line still longer than
four bars is cut again at its longest rest of half a beat or more, so a verse breathed in eighth
rests under one annotation is not counted as one line. A line belongs to the section most of its
notes start in, which keeps a line entering with a pickup in its own section. Each line gets a letter
in its section's form (the same onsets and pitches share a letter; the same onsets under other
pitches add a prime), the beat it enters on and whether that is a pickup, its syncopated and
anticipated notes, the spacing of its onsets, the scale degree and chord it ends on, Huron's
contour type, and an IDyOM-style short-term information content: a PPM model over (interval,
inter-onset interval) symbols that learns only from the song so far, so an exact repeat falls
towards zero bits a note. Sections add their chord loop and main drum bar, and strummed tracks
report the spread their strum stage gives each chord.

Flags mark extremes only: every line of a section identical, nine lines in ten entering on one
beat, no line entering in the second half of a bar, no syncopated note at all, every line one note count, one onset spacing for most notes, no line
ending on the tonic, several lines in a row predictable from the song so far, three sections
sharing one drum bar, a chorus looping the verse's progression from another chord, and a guitar
strummed over less than 10 ms (below every shipped preset) or not at all. The song whose
friends' feedback prompted the script raises all of them. None is a target, an absent flag is
not a judgement, and the model knows nothing about a genre's conventions.

### How conventional a melody is against a corpus

```
uv run tools/eval/melody_corpus.py train corpus/ --out model.json --name "corpus name"
uv run tools/eval/melody_corpus.py score MySong/MySong.auris --model model.json
uv run tools/eval/melody_corpus.py lines corpus/
```

The long-term half of the same IDyOM-style model. `train` counts a PPM model over the same
(interval, inter-onset interval) symbols from a folder of MusicXML or MIDI melodies, and
cross-validates the corpus in five folds. `score` gives each line of a song its information
content under the frozen model, and the song's mean as a z-score against the corpus's own
cross-validated songs. Low means the melody is made of the corpus's commonplaces; it is never a
target in either direction.

Two corpora were tried. PJS (100 short songs written for phoneme balance, CC BY-SA 4.0) is
Japanese but nothing like a fast rock song, and every trial song scored above it. 620 lead
sheets with lyrics tagged pop or rock from PDMX's conflict-free, deduplicated subset (CC0 and
public domain; 189,217 notes; cross-validated 5.57 ± 1.65 bits a note) are the better reference:
fourteen trial songs fell between -0.6 and +1.3 sd of it. The PDMX melody is the first non-drum
track's top line, which is a piano's right hand where a score has no lead part. Both models are
kept on the machine that trained them; a model inherits its corpus's licence.

`lines` cuts each MIDI file's sung part into lines by `melody_form.py`'s rule and reports where
a corpus's lines enter the bar; the two entry warnings take their thresholds from it. It counts
the files whose first melodic track is named as a voice (`--any-part` counts the rest too) and
that hold eight lines or more, which is what the warnings need. In the 282 such PDMX songs:

| Per song | Median | 90th percentile | 95th percentile | Songs at the warning |
| --- | --- | --- | --- | --- |
| Share of lines at the commonest entry point | 45% | 75% | 87% | 3.2% reach 90% |
| Share of lines entering in the second half of a bar | 44% | 82% | 91% | 4.6% have none |
| Share of onset spacings taken by the commonest one | 52% | 75% | 82% | 10% reach 75% |

Each entry warning therefore fires on one corpus song in twenty to thirty. The note-value
warning sits at the 90th percentile and fires on one in ten: at the 95th, four songs composed in
a row all finished at 76-78%, just under it. With `--any-part`, 518 songs give 3.9%, 5.8% and
11% for the three rows.

### Which habits tell a set of songs from a corpus

```
uv run tools/eval/melody_profile.py corpus corpus/ --out corpus-profile.json
uv run tools/eval/melody_profile.py songs runs/ --out songs-profile.json
uv run tools/eval/melody_profile.py compare corpus-profile.json songs-profile.json
```

The entry warnings above came from looking for one habit. This looks for all of them at once.
`corpus` and `songs` give every melody one value for each of thirty features — where its lines
enter the bar, how its onsets sit on the beat, how long its notes and lines are, how its pitch
moves, how much it repeats itself — after cutting both sides into lines by one rule: a rest of a
beat or more, and a line over four bars again at its longest rest. Lyric annotations and clip
boundaries are ignored, because a MIDI file has neither. `compare` prints the two groups' medians,
the corpus's 5th to 95th percentile, and the chance that a song of the second group has a higher
value than a corpus song: 0.5 means the feature cannot tell the groups apart.

The 282 PDMX sung parts beside 27 sung workshop songs, the last candidate of each thread
(2026-11-30). The first eight rows are the features that separate most; the last three are among
the many that do not:

| A song's | Corpus | 5th–95th | Workshop | Outside that range | Chance of a higher value |
| --- | --- | --- | --- | --- | --- |
| Lines entering in the second half of a bar | 43% | 5–91% | 0% | 67% | 0.09 |
| Lines entering on the downbeat | 14% | 0–66% | 75% | 63% | 0.90 |
| Lines entering as a pickup | 32% | 0–77% | 0% | 0% | 0.14 |
| Lines sharing the commonest entry point | 45% | 26–87% | 76% | 37% | 0.83 |
| Different line rhythms, per line | 0.61 | 0.23–0.94 | 0.22 | 56% | 0.22 |
| Different bar rhythms, per bar | 0.31 | 0.11–0.66 | 0.16 | 48% | 0.24 |
| Bars with the rhythm of four bars before | 21% | 0–53% | 44% | 48% | 0.68 |
| Onsets on a sixteenth or finer | 10% | 0–57% | 0% | 0% | 0.29 |
| Mean interval, semitones | 2.0 | 1.2–2.9 | 1.9 | 4% | 0.52 |
| Range of a line, semitones | 7 | 3–10 | 7 | 0% | 0.49 |
| Bars a line lasts | 1.9 | 0.9–4.0 | 1.8 | 11% | 0.50 |

Read that table by the date of the songs before reading it as the composer's habit. Fifteen of the
27 were composed before 2026-11-10, when the entry and rhythm checks went in. The rhythm that kept
returning is theirs; the entries are not only theirs. The same comparison split by age, beside the eight takes of
[the next measurement](#how-far-takes-of-one-direction-wander) (two directions, four times each):

| Median | Corpus | 15 songs before 11-10 | 12 songs since | 8 takes, 12-01 |
| --- | --- | --- | --- | --- |
| Lines entering in the second half of a bar | 43% | 0% | 7% | 28% |
| Lines entering on the downbeat | 14% | 100% | 70% | 20% |
| Different line rhythms, per line | 0.61 | 0.16 | 0.49 | 0.73 |
| Different bar rhythms, per bar | 0.31 | 0.06 | 0.23 | 0.48 |
| Bars with the rhythm of four bars before | 21% | 79% | 13% | 4% |
| Onset spacings of the commonest length | 51% | 76% | 55% | 68% |
| Notes a beat or longer | 12% | 7% | 23% | 35% |

Two things read differently from the single table. One rhythm returning every four bars has gone: 13%
in the songs since, which the corpus's 21% cannot be told from. The 4% of the takes is two
directions and says nothing about other songs. Lines on the downbeat have not gone: the songs since 11-10 still enter there 70% of the
time and in the second half of a bar 7%. The eight takes do neither, but they cannot say that the
habit has passed. They are two directions, and the first asks in words for lines that enter before
the bar and for entries on the off-beat: its takes enter in the second half of a bar 37% of the time.
The second asks for a chorus that lands on the beat, and its takes do so 12% of the time, close to
the songs of the weeks before. The two together suggest that the direction's words set the entries, which two directions cannot
show. Of 157 logged directions, 16 name a pickup or a late entry.

A separation is a difference and not a fault. The corpus is pop and rock as somebody transcribed
it, in whatever language each score was sung; the workshop songs are all sung in Japanese, half
of them at 158 beats a minute or faster. A tempo changes what a beat holds, and a language
changes how many notes a line needs. Read a row as a place to look.

### Which habit to work on

The comparison above has one reference, transcribed mostly in other languages and at other tempos.
[weakness-selection-v1.json](../tools/eval/references/weakness-selection-v1.json), written first, asks
for the same difference against three: the PDMX sung parts, the 80 of them at 130 beats a minute or
more, and 581 songs of [POP909](https://github.com/music-x-lab/POP909-Dataset) (Chinese pop, MIT),
its MELODY track laid on the bars of its own beat annotation. The songs are those composed since
2026-11-10, one value a request: fourteen requests, thirty-five songs. A feature is a weakness when a
song has a chance of 0.75 or more, or 0.25 or less, of a higher value than each reference, on one
side, at p of 0.01, and the eight takes stand on that side too. The figures are in
[weakness-selection-2026-12-01.json](../tools/eval/references/weakness-selection-2026-12-01.json).

| Median | PDMX | PDMX, fast | POP909 | Since 11-10 | 8 takes | Chance of a higher value |
| --- | --- | --- | --- | --- | --- | --- |
| Lines entering on the downbeat | 14% | 18% | 17% | 61% | 20% | 0.90, 0.89, 0.81 |
| Lines entering in the second half of a bar | 43% | 48% | 50% | 9% | 28% | 0.15, 0.12, 0.19 |
| Lines entering as a pickup | 32% | 32% | 43% | 5% | 26% | 0.22, 0.19, 0.20 |
| Repeated pitches | 26% | 30% | 22% | 10% | 26% | 0.17, 0.12, 0.22 |
| Steps | 46% | 45% | 46% | 66% | 42% | 0.76, 0.77, 0.76 |
| Notes a beat or longer | 12% | 14% | 12% | 29% | 35% | 0.80, 0.74, 0.82 |
| Bars with the rhythm of four bars before | 21% | 26% | 18% | 15% | 4% | 0.43, 0.39, 0.46 |
| Bars whose rhythm came before, at any distance | 68% | 69% | 70% | 65% | 50% | 0.53, 0.49, 0.50 |
| Commonest onset spacing | 51% | 50% | 60% | 58% | 68% | 0.65, 0.68, 0.44 |

Of the five families only the entries pass, with three of their four features; how many lines share
the commonest entry misses it against the fast songs and POP909. The pitch rows pass for the songs and not
for the takes, so they may be out of date; the notes of a beat or longer miss the rule by the fast
songs. Nothing about repetition differs: the songs since 11-10 return as often as either corpus, at
four bars or at any distance. The takes alone return less, and they are two directions.

Where the downbeat entries are, in the 21 songs of those threads and their 884 lines, read as a place
to look: the chorus enters there in 72% of its lines and the verse in 45%; a line at the start of a
clip in 86%, but most lines are not at one, and those enter there 58% of the time; the songs whose
direction names a pickup or a late entry, 49% against 67%. By the number of songs, 48% of them have
one to four lines in the second half of a bar, one line in ten or fewer, where 3% of PDMX songs do.
A warning fires for a song with none, and a song that answers it needs one line. The warning about
entries cannot see past the line it asks for, and neither can a threshold put at the corpus's tail.

### Two ways to move the entries, and neither

```
uv run tools/eval/arm_compare.py takes.json second_half_entry_share --control control
```

[entry-intervention-v1.json](../tools/eval/references/entry-intervention-v1.json), written before
either was composed with, puts two changes against the composer as it is. One raises the second-half
warning from "no line" to one line in four, the 25th percentile of both corpora. The other leaves the
warnings and has `melody_shape` show, for the song and each section, the shares of lines on the
downbeat and in the second half of a bar beside the middle half of both corpora, with no value asked
for. Four directions that name no way of entering, two takes each, Sonnet: 24 takes, stopped on
entering the arrangement, after which the melody is fixed. `arm_compare.py` takes the mean difference
over directions and sets it against every exchange of takes within a direction. The figures are in
[entry-intervention-2026-12-01.json](../tools/eval/references/entry-intervention-2026-12-01.json).

| Mean | As it is | Higher threshold | Shown |
| --- | --- | --- | --- |
| Lines entering in the second half of a bar | 39% | 22% | 34% |
| the same, lines cut as the application cuts them | 49% | 33% | 42% |
| Lines entering on the downbeat | 31% | 38% | 34% |
| One-sided p of a rise in the first row | | 0.98 | 0.72 |

Neither passes, and neither was adopted. Four things were read from it:

* The composer as it is was already beside the corpora (median 38%, PDMX 43%), on directions whose
  logged songs stood at 0%, 4%, 10% and 12%. The instructions and checks on entries have not changed
  since 2026-11-10, so the composer's model is the likelier difference; nothing here tests that. Two
  of the four logged songs were by Sonnet, the others by Codex and Gemini.
* Cut as the application cuts them, all eight takes under the higher threshold stand at 29% to 38%,
  just above its 25%; the control's spread from 26% to 74%. The fall was found after the result and
  has no test of its own, but a threshold near the middle is read here as a level to write to, not
  one to pass.
* What is shown is read and left. One take read four times that every chorus line entered on the
  downbeat, beside a range of 0 to 49%, and kept them.
* The warning cuts lines at lyric annotations as well as at rests, and the corpora are cut at rests
  alone. Two takes of one direction had 35% and 38% by the warning's cut and 0% and 10% by the other:
  a line that follows the one before without a breath counts as an entry there.

The habit is not shown to remain with another composer either:
[entry-followup-v1.json](../tools/eval/references/entry-followup-v1.json), eight takes by gpt-6.1-terra,
gives a median of 24%, which is under its 25%, but a difference from Sonnet in the exchange test of 6
points (p 0.33), from 2% to 81% a song. Its median downbeat share of 56%, against 34%, is the higher, and at this many takes
it is one group of songs. The stop on entering the arrangement does not suit it: it arranges before it
sings and is sent back, so those takes ran to their end. Read a comparison of entries one composer at a
time.

Claude Opus, which the application is set to, was measured the same way
([entry-followup-v2.json](../tools/eval/references/entry-followup-v2.json)): eight takes of the four
directions. The median over directions is 32% of lines entering in the second half of a bar and 23%
on the downbeat, against the 27% and 36% written down first, so the habit is not shown there either.
The difference from Sonnet, 5 points fewer, has p 0.28. Four of the eight are still low: each
direction's first take is at 16% to 23% and its second at 40% to 64%. The Sonnet takes do not divide
like that, nothing here explains it, and the first takes alone would have given the other answer. A
habit that comes and goes between takes of one direction cannot be judged from eight.

What both composers share, read after the result, is elsewhere. Over their sixteen takes the chance
that a take has a higher value than a song of the three references is 0.75 to 0.90 for notes of a beat
or longer (a median of 28% of notes, against 12% to 14%), 0.09 to 0.25 for bars with the rhythm of
four bars before (1% for Sonnet and 9% for Opus, against 18% to 26%) and 0.13 to 0.26 for steps (31%
and 36%, against 45% and 46%). They are four directions and features chosen after looking, so they say
where to measure next and are not a finding.

### Three habits that held on new directions

The three were then measured again under rules written before any take
([melody-habits-v1.json](../tools/eval/references/melody-habits-v1.json)): nine directions not composed
again before, one take each by Sonnet and Opus, as seven requests, since some directions come from one
kind of request. A habit holds when each of the three references gives the stated side a chance of 0.75
or more and a one-sided p of 0.0167 or less, and both models stand on that side alone. All three hold
([melody-habits-2026-12-01.json](../tools/eval/references/melody-habits-2026-12-01.json)).

| Median over requests | Sonnet | Opus | References | Chance of the side | Largest p |
| --- | --- | --- | --- | --- | --- |
| Notes of a beat or longer | 30% | 25% | 12% to 14% | 0.80 to 0.91 | 0.0045 |
| Bars with the rhythm of four bars before | 5% | 1% | 18% to 26% | 0.86 to 0.91 | 0.0004 |
| Steps between notes | 36% | 31% | 45% to 46% | 0.78 to 0.86 | 0.0070 |

* Tempo does not explain them: against the 33 PDMX songs at 150 to 190 beats a minute the chances are
  0.83, 0.89 and 0.79.
* The missing four-bar return is not a return at another distance. At each song's best distance 22% of
  bars match, against 40% to 55%, and a song has 46 different bar rhythms for each hundred bars, against
  29 to 31.
* Fewer steps are not more leaps (9%, beside 9% to 13%) and not clearly more repeated notes.
* A likely cause, not tested: the composing instructions ask for a repeat only where the hook must be
  recognised and elsewhere for a changed rhythm in the tail, for longer values at arrivals, and for no
  line of one value; and `melody_shape` warned ten of the eighteen takes to "mix shorter and longer
  values". Nothing in them warns of a rhythm that never returns.

These are differences from sung melodies that are not in Japanese, on seven requests by one user.
Nothing here says a song is better for being nearer.

### Rewording the changed-rhythm instruction, and a habit gone the next day

The score phase asked for a repeat only where the hook must be recognised and "elsewhere keep its head
and change its tail (rhythm, ...)". On 2026-12-02 that sentence was reworded to vary a line by pitch more
than by rhythm and to let a line's rhythm come back later in its section, and tried against the composer
as it was: the nine directions above, one Sonnet take a side, rules frozen first in
`tools/eval/references/rhythm-return-v1.json`, the outcome in `rhythm-return-2026-12-02.json`.

| Measure (mean) | As it was | Reworded | Difference, p (upward) |
|---|---|---|---|
| Same rhythm as four bars before | 14% | 12% | -2 points, 0.69 |
| Same rhythm at the best distance | 41% | 46% | +6 points, 0.14 |
| Notes of a beat or more | 23% | 33% | +9 points |
| Steps | 67% | 58% | -8 points |
| Lines entering in the second half of a bar | 12% | 5% | -7 points |

* The rewording does not pass, and the sentence stays as it was. The primary measure did not rise, and
  the entries moved further from the references than the control takes' spread allows.
* The control did not show the habit it was meant to fix. Composed with the same binary and the same
  Claude Code a day later, it repeated the rhythm of four bars before in 14% of bars rather than 5%, and
  stepped in 67% of intervals rather than 36% (exchange p 0.016 and 0.002 against the day before;
  references 18% to 26% and 45% to 46%). The measurement reproduces the earlier takes' values, and the
  composer reads no local settings, so it is the composer's writing that moved.
* So a habit found in one day's takes is that day's leaning, not the composer's. An intervention is
  judged only against a control composed alongside it, as this one was, and a habit is confirmed again
  on the day before anything is changed to remove it.

### Advice from songwriting tutorials

Advice taken from transcripts of songwriting tutorials on YouTube, and not yet in the composer's
guidance, was tried as one added bullet in the score phase, each against its own same-day control: the
nine directions above, one Sonnet take a side, rules frozen before composing. The transcripts stay
outside the repository. `tools/eval/chorus_form.py` and `tools/eval/section_cells.py` read what the
advice asks for.

From thirteen English tutorials (`tutorial-advice-v1.json`, outcome in
`tutorial-advice-2026-12-03.json`): bring the chorus's hook back on its third or last line, make the hook's
last statement the chorus's peak, and let verse and chorus differ in how they move.

| Measure (mean) | As it was | With the advice | Difference, p (upward) |
|---|---|---|---|
| Choruses whose first line returns third or last | 37% | 44% | +7 points, 0.44 (6 directions) |
| Choruses whose peak comes in the second half | 4% | 39% | +28 points, 0.25 (6 directions) |
| Verse steps less chorus steps | 1 point | 8 points | +6 points, 0.049 |
| Distance from the references | 0.63 | 0.60 | -0.03, 0.22 (downward) |
| Steps | 63% | 50% | -13 points |
| Repeated pitches | 12% | 17% | +5 points, 0.006 |

* It does not pass, and the guidance stays as it was. The primary measure barely moved; the peak moved
  more, but on six directions that is not shown.
* Three takes sang each chorus as one or two lines without a rest, and the chorus measures cannot read
  those; the line cut, not the writing, decides how many directions are compared.
* Nothing broke: tool calls, loops and the distance from the references stayed where the control was.

From twelve Japanese tutorials (`tutorial-advice-ja-v1.json`, outcome in
`tutorial-advice-ja-2026-12-03.json`), composed after the English trial on the same day with a fresh
control: write a section's rhythm first as cells, bar 1's returning in bar 3 and bar 2's in bar 4; give
the chorus an anchor pitch on a fixed strong beat with one run in one direction between anchors; land an
octave leap on the tonic or the fifth and fall after it.

| Measure (mean) | As it was | With the advice | Difference, p (upward) |
|---|---|---|---|
| Bars whose rhythm returns two bars later in the section | 9% | 18% | +9 points, 0.022 |
| Every bar against two bars before (PDMX median 15%) | 9% | 17% | +8 points, 0.027 |
| Choruses with an anchor pitch | 56% | 94% | +38 points, 0.031 |
| Same rhythm as four bars before | 10% | 23% | +14 points, 0.008 |
| Distance from the references | 0.64 | 0.57 | -0.08, 0.086 (downward) |
| Corpus model z | -0.20 | 0.01 | +0.21, 0.068 |

* It does not pass, by the rule frozen first: the primary measure rose in the direction asked and the
  test passes, but the rise is 0.093 against the 0.1 required. The guidance stays as it was.
* It is the first rewording in these trials whose primary measure moved past the test, and both
  evaluation measures moved towards the references without reaching the test. Nothing broke, and the
  rhythm returning two bars later stayed under the PDMX upper quartile.
* Whether it holds is a question for another day's trial with a fresh control, not for a lowered
  threshold read off this one.

## What the accompaniment writers write

```
cargo run --release -p auris-compose --example dump_parts > takes.jsonl
uv run tools/eval/accompaniment_parts.py corpus takes.jsonl corpus/
uv run tools/eval/accompaniment_parts.py intrinsic takes.jsonl
uv run tools/eval/accompaniment_parts.py kit corpus/
cargo run --release -p auris-compose --example dump_parts -- --sweep > sweep.jsonl
uv run tools/eval/accompaniment_parts.py sweep sweep.jsonl
cargo run --release -p auris-compose --example dump_parts -- --neutral --seeds 500 > neutral.jsonl
uv run tools/eval/accompaniment_parts.py corpus neutral.jsonl corpus/
uv run tools/eval/accompaniment_parts.py together neutral.jsonl
```

The instrument for the parts `write_phrase` puts under a tune: the bass, the chords, the pad,
the arpeggio and the kit. It reads notes, not audio, so it says what a writer wrote and nothing
about how it sounds; run it on the commit before a change to a writer and on the one after.

`dump_parts` writes sixteen-bar takes as JSON lines: six charts, six idioms, three densities
and 24 seeds for each pitched part, and eight grooves at three densities and three intensities
for the kit — 12,102 takes. `--seeds N` changes the run of seeds, and `--sweep` writes the two
dials that are read as a curve instead, the chords' density from 0.6 to 1.0 and the kit's from
0.3 to 0.8. `--neutral` writes only what nobody has set — every part with no idiom at the default
density, the lead among them, the bass again under each groove's kick and the kit in every
groove — which is the dump to count a share over, at five hundred seeds or a thousand.

`corpus` measures the bass and the kit beside the bass and drum tracks of a folder of MIDI
files, on one ruler: everything quantised to sixteenths of 4/4 and cut into sixteen-bar windows.
`intrinsic` reads the pitched takes against the chords they were written over, which the dump
carries, and is all there is for the chords, the pad and the arpeggio: no score in the corpus
below carries one of them apart from the tune it accompanies. `kit` prints where a corpus's
kits put a crash, an open hat and a tom and what their fill bars look like. `together` reads
the `--neutral` dump, which holds a lead beside the parts under it, and prints how they sit
against each other: what is struck a semitone from the tune or above it, and what is struck
under the bass. `sweep` reads the
`--sweep` dump and prints the two dials as curves, which is how a cliff in one shows: the
chords used to strike 4.2 times a bar at a density of 0.75 and 6.8 at 0.76.

The reference is the PDMX subset the melody model reads: pop and rock scores with lyrics, 4/4
only. It holds 264 sixteen-bar bass windows from 51 files (General MIDI programs 32 to 39) and
165 kit windows from 37 — a drum window counts only with a kick and a snare in every bar and
two strokes of a timekeeper, since a tambourine part is not a kit playing time. A fill bar is
one with three snare and tom strokes more than the window's commonest bar has — the commonest
and not the median, which a kit that ghosts a stroke in every second bar lifts by half a stroke,
enough to hide half its own fills. Unstyled takes
at the default density stand here, over five hundred seeds — 3,000 bass lines and 4,500 kits, the
kit's over its nine grooves:

| A bass line | Corpus | Takes |
| --- | --- | --- |
| Notes in a bar | 5.4 (4.8–6.1) | 5.1 |
| Onset spacings of an eighth | 46% (37–54) | 49% |
| Onset spacings of a dotted quarter | 5% (3–8) | 12% |
| Intervals that repeat the note | 42% (34–49) | 47% |
| Mean pitch | 38.6 (37.4–39.6) | 38.4 |
| Time sounding | 87% (83–90) | 90% |
| Bars that strike their downbeat | 89% (85–94) | 94% |
| Notes tied over a bar line, in sixteen bars | 0.9 (0.3–1.5) | 0.9 |
| Bars with the rhythm of the bar before | 39% (31–47) | 38% |
| Different bar rhythms in sixteen bars | 5.1 (4.4–5.8) | 3.5 |

| A kit | Corpus | Takes |
| --- | --- | --- |
| Different bars in sixteen | 6.1 (5.2–7.1) | 5.2 |
| Bars the same as the bar before | 35% (23–48) | 36% |
| Fill bars in sixteen | 1.5 (1.0–2.0) | 1.3 |
| Kick strokes in a bar | 3.0 (2.7–3.5) | 3.2 |
| Sixteen bars that strike a crash | 66% (51–82) | 68% |
| Sixteen bars that strike a tom | 39% (24–53) | 45% |
| Sixteen bars that open a hat | 32% (18–49) | 31% |

The brackets are a 95% interval for the corpus's mean, from drawing its files again with
replacement. A take's figure inside them is not a difference worth closing; the report marks the
ones outside.

Three things to know before reading a difference. The corpus is scores somebody transcribed
and not performances, so a figure from it is a direction and never a target; it carries no
velocities worth reading at all. A window is cut from the top of the file and does not line up
with a song's sections, so nothing here says which bar of a phrase a fill or a crash belongs
in: both come out evenly spread over the bars of a four-bar phrase. And a share needs seeds. A
take draws its figure once, so 24 seeds are 24 draws however many charts they are multiplied
by; a crash meant for two takes in three measured nine in ten that way, and a bass that
measured 92 hundredths of the time sounding over 24 seeds measured 94 over five hundred, outside
the corpus's interval where the first figure had looked inside it.

The corpus stays on the machine that holds it, and so does anything counted from one song.

To put two builds of the writers through the learned ear as well, write the same bands with each:

```
cargo run -p auris-session --example band_takes -- bands/
```

`band_takes` saves twelve projects — a lead over each of six named progressions at two seeds,
and chords, a bass, an arpeggio and a kit written round it by `Session::accompany` — and prints
what the score linter finds in each. No model composes anything, so two builds given the same
seeds differ only by what their writers write. Render each with `auris render`, gain-match and
score them as below, and compare song by song: the pairs are the evidence, not the means.
These are instrumentals, so SongEval and Audiobox are the scorers to read.

To find which part moved a score, render both builds' projects with `auris render --stems`, sum
the five stems of a song with one part taken from the other build, gain-match each sum the same
way, and score those: the sums of a song then differ by one part. Done for the changes of #272
and #273, the kit accounted for all of SongEval's gain and the kit and the arpeggio for
Audiobox's loss, and the chords and the bass moved neither.

## Melody against the lyric's accent

```
cargo run --release -p auris-session --example accent_corpus -- --project song.auris...
uv run tools/eval/pjs_accent_lines.py <PJS_corpus_ver1.1> > pjs.jsonl
cargo run --release -p auris-session --example accent_corpus -- pjs.jsonl
```

Prints, per song, what the agent's `lyric_accent` tool measures: of the places where the
dictionary's Tokyo accent rises or falls between two sung notes, the share the melody follows,
repeats a pitch on, or opposes, with the verdict the tool would give if the song were one
section. It needs the installed Japanese dictionary.

The thresholds come from a published corpus of 1988 popular songs, which followed about 42%
of the accent's changes and opposed about 30% — `auris_session::session::lyric_accent` has the
figures. Measured on 40 saved agent songs (1959 lines, all read), the agent followed 39% and
opposed 34% on average, nearer to a melody that ignores its words (about 36% each).

PJS is a poor reference for this: its lyrics are sung kana with long vowels written by ear
(とー for 冬至, よおに for ように), the dictionary misreads them, and the accent is wrong
before any melody is compared. Its numbers measure the dictionary, not the composer.

## The learned ear

```sh
uv run tools/eval/music.py target/before --json before.json
uv run tools/eval/music.py target/after --baseline before.json --json after.json
```

Pass WAVs or directories of WAVs; each file's prompt profile is recognised from its
name, or named for all of them with `--preset`. Both models are development
tools; rendering and inference stay local. The initial run fetches several GB of
public weights into `target/composition-eval/models` and a pinned copy of the
official TuneJury source beside them. Python and packages are managed by uv.
`--device cpu` is the default; `--device cuda` requires a CUDA-enabled PyTorch.

[TuneJury](https://github.com/yonghyunk1m/TuneJury) predicts a scalar pairwise
preference reward. Its primary released head uses frozen CLAP-Music and MERT
embeddings, in training order `[CLAP audio, MERT audio, CLAP text]`. For these
post-hoc genre captions the evaluator uses the author's recommended empty-prompt
protocol: the text branch is 512 zeros. Reward is uncalibrated, has no 1–10 range,
and is comparable only under the same checkpoint and preprocessing conditions.

[MuQ-MuLan](https://github.com/tencent-ailab/MuQ) evaluates agreement with the
versioned positive and contrast descriptions in `tools/eval/music_prompts.json`.
The model receives float32 mono **24 kHz** PCM and returns joint music/text
embeddings. Normalize embeddings explicitly before computing `positive_cosine`,
`contrast_cosine`, and their `contrast_margin`. Similarity describes preset
identity, not preference. Freeze prompts before comparing candidates.

Both models read the same deterministic ten-second windows: first, middle and
last by default, or one centered window with `--segments 1`. Channel averaging
precedes polyphase resampling to 24 kHz; short clips repeat whole copies and
zero-pad the remainder. No gain normalization is applied. TuneJury's internal
CLAP encoder resamples to 48 kHz and quantizes, so windows below its int16
resolution are rejected alongside silence and nonfinite inputs. A partial or
invalid measurement saves diagnostics and exits unsuccessfully.

Reports contain per-window and mean scores, WAV hashes, model/source revisions,
downloaded artifact hashes, package versions and prompts. Baseline comparison
rejects changed measurement conditions. Keep per-preset paired deltas and excerpt
positions alongside means. A changed tempo can move the centered excerpt: inspect
the retained full renders as well. An unchanged-file comparison checks inference
repeatability. Model weights are CC-BY-NC 4.0; their use here is offline research.

Whole songs have two more scorers beside SongEval. `audiobox.py` runs Meta Audiobox
Aesthetics (CE, CU, PC and PQ, 1-10). `song_aesthetics.py` runs the multi-stem song aesthetics
model of Lv et al. (Overall, Singing, Melody, Arrange and AudioQ, 0-100). Each song is separated
with Demucs `htdemucs`, cut into 10-second windows every 5 seconds, and embedded with MuQ. Windows
with a silent vocal or a silent accompaniment are skipped. Both write the same report format as
`songeval.py`. Against a set of commercial songs, only the second model kept rendered songs apart:
every rendered vocal song scored below the lowest commercial one. That held at the commercial
songs' own loudness, which is about six decibels above a -14 LUFS render (see below). Audiobox PQ
rates clean renders above commercial masters. On an instrumental the separator hears the lead as
a voice, so the multi-stem model's score there means nothing.

### What the learned scorers were trained on

None of these models was trained on Japanese songs, so none of them can say whether a Japanese
lyric is natural, how well its prosody fits, or how its moras are laid on the notes. Those
questions are for the symbolic checks: `melody_shape`, the lyric fit and the score linter.

| Scorer | Training data | Japanese |
| --- | --- | --- |
| SongEval | 2,399 songs, English and Chinese, mostly AI-generated | none |
| Multi-stem SAE (Lv et al.) | the SongEval set, plus 1,569 Chinese songs, mostly made by people, scored on its five axes by four experts | none |
| Audiobox Aesthetics | 97k clips of speech, sound and music in roughly equal shares; the music sources are not named, and the speech is mostly English | not stated |
| TuneJury | 17.5k preference pairs from AIME, SongEval, MusicPrefs and Music Arena | not stated |
| MuQ `MuQ-large-msd-iter`, the encoder SongEval and SAE embed with | the Million Song Dataset | no breakdown published |

Use them on a Japanese vocal song this way:

* SongEval says nothing about the words, and it does notice a tune off its harmony, a clashing
  bass, drums off the grid and a performance taken away: read it for whether a change broke
  something. It prefers a plainer melodic rhythm, so never for that.
* SAE's Melody and AudioQ notice a tune's wrong notes. Its Arrange noticed none of the damages
  tried, in the tune or under it. Its Singing and Melody carry the four experts' taste for
  Chinese pop.
* [What each instrument notices](#what-each-instrument-notices) has the measurement behind both.
* On an instrumental, SAE has nothing to score, so SongEval is the main learned reference, read
  alongside Audiobox.

### Render the same way before comparing

* **Sample rate.** The workshop's `audition.wav` is a 22.05 kHz preview. On 「限界線を蹴り破れ」
  and on the 「限界線を蹴り飛ばせ」 candidate, auditions scored about three points lower on SAE
  Overall than 48 kHz renders of the same projects, and five to six lower on Singing and AudioQ. It also narrowed the gap between two songs: 3.4 points of
  Arrange between two auditions became 1.0 between their 48 kHz renders.
  * Score `auris render` output, never auditions.
* **Loudness.** SAE rises with loudness.
  * Raising the master limiter's input by 4 dB, from -14.0 to -10.7 LUFS, added 2.0 to 2.6
    points of Overall and about 2 of AudioQ on both songs tried.
  * Gain-matching the commercial set from about -8 LUFS down to -14 LUFS took 2.2 points off
    its Overall mean.
  * Compare at matched integrated loudness, and normalise reference songs to the renders'
    target rather than scoring their masters as they are.
* **What else moves it.** At matched loudness, mix and performance changes left SAE where it
  was. Each was tried on three songs and moved Melody, Arrange and Singing by under half a point:
  limiting harder and turning the result down, a glue compressor on the master, brighter
  guitars, a vocal delay, drums and bass up 2 dB, and vibrato on every note of half a second or
  more. Overall wandered by up to two points, and in both directions on the same change. Singing
  the take again with the same seed moved Singing by 0.1 at most and AudioQ by 0.4. Read SAE as telling songs
  apart. It cannot steer a mix.
* **What it does not see.** SAE scores windows of the song and averages them, so it cannot tell
  whether the song is finished. A composer given only the user's request and the tools
  (`AURIS_TRIAL_GUIDANCE=bare`) delivered four 21–43 second pieces of four tracks, with no
  effects. Gain-matched to -14 LUFS, they averaged 73.4 Overall and 81.1 Arrange. Two finished
  three-minute songs on the same request averaged 70.4 and 81.0. Audiobox did put the finished
  songs higher: PQ 7.2 against 6.8, CE 6.7 against 5.9. Check length, form and the mix before
  reading any learned score.

`songeval.py` and `song_aesthetics.py` take `--device cuda:0`, which a ROCm build of PyTorch also
answers. Audiobox takes the GPU whenever one is visible. On a GPU, scores match the CPU's to
0.001. Under ROCm 7.14 on gfx1201 the memory-efficient and flash attention kernels fail, so the
adapters turn both off. `song_aesthetics.py --precision bf16` is about 1.6 times faster but moves
scores by up to 0.8; fp16 turns MuQ's output into NaN.

## What each instrument notices

```sh
uv run tools/eval/known_damage.py bases <workshop threads> --out bases.json
uv run tools/eval/known_damage.py score Song/song.auris --melody 3 --out work/
uv run tools/eval/known_damage.py audio base.wav --bpm 120 --out renders/ --stem song
uv run tools/eval/evaluator_qualification.py --manifest manifest.json --scores songeval.json audiobox.json sae.json
```

A number is worth reading only for a change its instrument can be shown to notice, and nobody's
ear is needed to find that out: make a copy of a song that is worse in a known way and ask
whether the instrument scores it lower. `known_damage.py score` writes a saved project again
with one thing wrong in each copy, and `audio` does the same to a render where the damage is to
the form. Both also write a copy that is not worse — the whole song a semitone up, the same
samples under another name — which shows a scorer's taste for something that is not a fault, and
how far a score moves when nothing got worse. `evaluator_qualification.py` counts, for every axis
and every damage, the pairs in which the base scored strictly higher.

The damages and the rule are in
[evaluator-qualification-v1.json](../tools/eval/references/evaluator-qualification-v1.json),
written before anything was scored: an axis passes a damage with seven pairs or more, four wins
in five, and a one-sided exact binomial test against one half at 0.05. The same rule with the
copy winning is *reversed*: the axis prefers the damage.

### The learned scorers

Sixteen finished workshop songs, eight sung in Japanese and eight instrumental, one from each of
sixteen threads; 251 renders at 48 kHz, each gain-matched to -14 LUFS (2026-11-30). A singer
track whose notes changed was sung again. The counts for every axis are in
[evaluator-qualification-2026-11-30.json](../tools/eval/references/evaluator-qualification-2026-11-30.json).

| The copy has | SongEval, of 5 axes | Audiobox, of CE, CU, PQ | SAE, sung songs only |
| --- | --- | --- | --- |
| 18 dB into a hard clip | all | all | Singing, Melody |
| A low-pass at 3 kHz | all | all | Overall, AudioQ |
| The tune a semitone off its harmony | all | none; all on instrumentals | Overall, Singing, Melody, AudioQ |
| Four tune notes in ten out of key | 4, not Naturalness | none; all on instrumentals | Melody, AudioQ |
| One tune note in ten out of key | Musicality, Naturalness | none; CU and PQ on instrumentals | Melody, AudioQ |
| The bass a tritone up | all | none | none |
| The drums a sixth of a beat late | all | all | Singing, Melody, AudioQ; Arrange reversed |
| No performance stages, level velocities | all | none | none; Singing and Melody reversed |
| Each phrase's pitches in another order | Clarity | none | none; Arrange reversed |
| The tune on quarter notes | none; Memorability, Clarity and Naturalness reversed | none | none; Singing reversed |
| Its bars in another order | Clarity | none; PQ reversed | AudioQ |
| Its eight-bar blocks in another order | none | none; PQ reversed | none; Singing and AudioQ reversed |
| Four bars looped for its whole length | none | none | none; Singing reversed |
| The whole song a semitone up, no fault | Musicality prefers the base | none | none |

What follows from it:

* **SongEval notices wrong notes, a clashing bass, drums off the grid and a performance taken
  away**, on Japanese songs as on instrumentals. That is more than the gross audio faults it was
  held to before, and it makes SongEval the scorer to read for whether a change broke a song's
  pitch, harmony or ensemble.
* **SongEval prefers a tune flattened to quarter notes.** Naturalness scored the flattened copy
  higher in all sixteen songs. A change to a melody's rhythm cannot be judged by it: it would
  reward the plainest rhythm. The melody features above move the other way on the same damage.
* **Nothing here hears form.** Shuffling the eight-bar blocks or looping four bars for three
  minutes passed on no axis over the sixteen songs. On the sung songs alone SongEval did score
  the shuffled and the looped copies lower on three axes each; on the instrumentals it did not,
  and Audiobox PQ rates a shuffled song above the song.
* **SAE's Arrange passed nothing**, the two audio faults included, and scored the copy higher
  when the drums were late or the tune's pitches were dealt again. Its Melody and AudioQ notice a
  tune off its harmony down to one note in ten. Its Singing and Melody score a song *higher* with
  the performance stages removed, in all eight.
* **Audiobox notices a tune's wrong notes only where nobody sings**, and it notices late drums.

A pass says an axis notices that damage at that size on these songs. It does not say the axis
ranks two finished songs, and it is no measure of how much worse a copy is. With fourteen damages,
thirteen axes and three ways to group the songs, a pass standing alone can be chance: read the
rows that pass across axes.

The sizes matter as much as the directions. SongEval's Musicality fell by a median 0.25 for the
clip, 0.37 for the late drums, 0.13 for the tune a semitone off, 0.09 for four wrong notes in ten
and 0.05 for the lost performance. Moving the whole song up a semitone, which is no fault, moved
it by a median 0.05 in one direction or the other. A difference of a few hundredths between two
takes is inside what a change of key does.

### The checks the composer reads

The same score-level copies of thirty-four songs went through
`cargo run --release -p auris-session --example song_shapes`, which prints what the composing
agent reads: the score linter by rule, and the warnings of `melody_shape`, `arrangement_shape`
and `lyric_rhythm`. Nothing is rendered. A row counts the copies that raised more of a check
than their base did; the last two rows count the linter's findings of every rule:

| The copy has | What notices | Copies raising more |
| --- | --- | --- |
| The tune a semitone off its harmony | `OutOfKey` | 33 of 33 |
| One tune note in ten out of key | `OutOfKey` | 33 of 33 |
| The bass a tritone up | `OutOfKey` | 24 of 24 |
| Each phrase's pitches in another order | `HarshInterval` | 22 of 22 |
| The tune on quarter notes | `melody_shape`, sung songs | 15 of 17 |
| No performance stages | `arrangement_shape` | 27 of 34 |
| The drums a sixth of a beat late | nothing | 0 of 31 |
| The whole song a semitone up, keys with it | nothing, as it should | 2 of 34 |

The linter is a dependable reader of pitch against the written harmony. Two things it and the
shapes do not read: parts that are out of time with each other, and a tune whose contour has
been lost — `melody_shape` raised more for the dealt-again pitches in 2 songs of 34, and the
linter caught them only by the clashes they happened to make.

The melody features of `melody_profile.py` move as expected under the same damages. Flattening
the rhythm put more features outside the corpus's 5th to 95th percentile in all 27 sung songs, a
median of 5 becoming 12. Wrong notes raised the corpus model's information content in all 27, by
0.37 standard deviations for one note in ten and 0.88 for four. None of those features reads a
key or a chord, so they cannot tell a wrong note from an unexpected one.

### Whether a song fits its request

One experiment, kept as its result and not as a tool. Every finished workshop candidate — 135
songs of 55 threads — was embedded from its preview render, and each of 49 distinct requests and
each candidate's written direction from its text, by MuQ-MuLan and by
[EmbeddingGemma 2](https://huggingface.co/google/embeddinggemma-2), which puts text and audio in
one space and takes text in over a hundred languages. The question was whether a song lands
nearest its own text.

| | EmbeddingGemma 2 | MuQ-MuLan | Chance |
| --- | --- | --- | --- |
| A song's audio picks its request among 49 | 4% | 9% | 2% |
| Median rank of its request | 13 | 12 | 25 |
| It picks its direction among its thread's own | 39% | 43% | 31% |
| A sung song's lyrics pick its direction among 67 | 30% | — | 1% |
| Median rank of that direction | 4 | — | 34 |

Audio against a Japanese request is better than chance with both and useful with neither: the
request sat twelfth or thirteenth of forty-nine. EmbeddingGemma 2's audio encoder was trained on speech and
sound events, and it did no better than the music model. Its text is another matter: a song's
lyrics found the direction they were written for among sixty-seven in three songs of ten, and
within the first five in more than half. The requests include several that say only "leave it to
you" and several near copies of each other, so no model could have reached the top of this table.

## Blind listening with short cues

The [night race](../tools/eval/references/listening-pilot/edm/conversation.json)
and [last train](../tools/eval/references/listening-pilot/pop/conversation.json)
are development briefs for `workshop_trial`. Each uses candidate 1. Run from the
repository root with a signed-in composer and a fresh output directory per take.

```sh
cargo run --release -p auris-agent --example workshop_trial -- tools/eval/references/listening-pilot/edm 1 target/listening/edm-1
```

Set `AURIS_TRIAL_BACKEND` and `AURIS_TRIAL_MODEL` to pin the composer. Keep the
voice, sound library and duration fixed across a pair. A sung take and an
instrumental fallback are different tasks. Check the 16 bars (30 s for EDM,
32 s for pop), the final decay and the score lint before judging.

1. Check the listening path with two copies of a render and a third with its
   lead and doubles attenuated. Ask which sound alike and what changed. Verify
   timings and stereo claims independently. Record whether audio reached the
   composer separately from whether it reached the judge.
2. Compare a saved take with a local revision. Match integrated loudness with
   gain alone, lowering the common target if either would clip. Give each
   judge the brief and anonymous audio in a fresh conversation. Reverse the
   order for the second judge. Ask for a choice or tie, the audible difference,
   and where it occurs. Keep the scores and edit history hidden until then.
3. For EDM, check the build into bar 9 and whether the hook leaves space for
   the bass. For pop, check what the listener recalls and whether the third
   line of the chorus advances the lyric. In `melody_shape`, `opening_return`
   looks for the first four notes again within each section. The onset
   spacing must match. An interval match allows transposition. If none
   exists, a contour match preserves the relative order of all four pitches,
   including ties. Treat this as a location to inspect, never a score.
4. Keep disagreements and failed takes. A preferred edit to one song is a
   hypothesis for a workflow change. Test that change on fresh briefs against
   same-day controls from each composer, tracking completion and cost.

Two further briefs cover [chiptune](../tools/eval/references/listening-pilot/chip/conversation.json)
and [acoustic folk](../tools/eval/references/listening-pilot/folk/conversation.json).
Their scene changes fall at 12 and 15 seconds respectively. Both were used
to develop the checks, so reserve fresh material for an independent test.

The [rock](../tools/eval/references/listening-pilot/rock/conversation.json)
and [orchestral](../tools/eval/references/listening-pilot/orchestra/conversation.json)
cues share a 12-second reveal and a 24-second deadline. To isolate register,
move only the lead in bars 1–4 by an octave, keeping both versions in range.
For a separate test of composer audio input, give two fresh sessions the same
original score and measurements, and only one the original WAV. Limit edits
to the same lead notes in bars 7–10. Include the unedited version in the
comparison. Reverse the listening order in a fresh session. If a listener
switches choices with order, record that separately from a tie.

Prepare two or more equal-length PCM WAVs with ffmpeg on PATH. Check tails
before cutting to a deadline. The command writes a new directory of anonymous
16-bit WAVs and prints the private key, gains and measured levels separately.
Give listeners only the audio and the brief.

```sh
uv run tools/eval/blind_listening.py clips take.wav edit.wav > key.json
```

The default target is −21 LUFS. A high true peak lowers the target for the
whole set. Only gain changes. The tool checks the output loudness and peak
before publishing the set.

## Long songs and context compaction

`tools/eval/references/listening-pilot/long` is a 72-bar synthwave brief.
Run it through `workshop_trial` in a new output folder for each take. The
score lasts 172.8 seconds at 100 BPM. Keep the render tail. Compare the
first four lead pitches and relative onsets at bars 21, 41 and 57, listen
for a different answer each time, and check the bell track at bars 60 and
64. Check for drum attacks in bars 1–4, 49–52 and 69–72 and listen through
the final decay. A clean score lint alone cannot answer these questions.

Read `composer-log.jsonl` by phase. A `phase_split` starts a fresh working
context with a project handoff. Count Claude's `context_compaction` only
when the CLI reports a compact boundary. Keep the trigger and any reported
before and after counts and elapsed time. A `context_sample` records one
request, separate from cumulative usage. Claude input includes cache reads
and writes. Antigravity reports input and cached reads separately on
completed model steps. Neither a smaller sample nor a routine checkpoint
proves that a summary was made.

For a controlled comparison, start both arrangements from the same saved
score. Vary the compaction threshold only for the trial process, verify the
events and repeat both conditions. Compare anonymous, level-matched renders
in both orders. Record order-sensitive choices separately. The arrangement
phase protects the melody, so test recall separately: omit bars 57–64 of
the lead, supply the brief and remaining melody first, then the identical
backing, and request the missing phrase. Check hook timing, durations and
space for both bells before listening with the backing held fixed.

For a mix-only comparison, use `tools/eval/references/listening-pilot/waltz`.
The 96 bars in 3/4 at 96 BPM take three minutes before the tail. Save the
arrangement checkpoint and its production record at the handoff to Mix.
Start both mix workers from copies of that checkpoint with the same model
and assignment. Verify the meter, tempo, harmony, sections, instrument
states, clips and performance transforms against the checkpoint before
attributing any differences to the mix. Count compactions inside Mix only.
Listen to both original compositions separately from these mix comparisons.

Check the four-note return at bars 9, 41 and 65. The violin takes over
from the flute at 105 seconds, the flute comes back at 120, the ensemble
builds to a crest at 135–150, and the coda begins at 150. Check the last
beat and the decay beyond 180 seconds. A shared instrument family can offer
several voices, so verify the selected voice as well as the track name.

## How far takes of one direction wander

```sh
cargo run --release -p auris-agent --example workshop_trial -- <thread folder> <candidate> <take folder>
uv run tools/eval/take_variance.py takes.json --effects effects.json --json variance.json
```

A comparison of two prompts composes a direction under each and compares the scores, and one or two
takes a side have been read as an answer. How many it takes depends on how far a measure wanders
when nothing changes. Two directions of one sung thread were composed four times each by the same
build and model (Sonnet), and every take rendered at 48 kHz and gain-matched to -14 LUFS. The plan
is [take-variance-v1.json](../tools/eval/references/take-variance-v1.json), written first; the
figures are in [take-variance-2026-12-01.json](../tools/eval/references/take-variance-2026-12-01.json).

The spread is the standard deviation within a direction, pooled over the two. The next columns are
the difference two conditions of that many takes each must have to be found four times in five, and
the last two the smallest damage the axis was shown to notice on sung songs and the takes a side
needs for it:

| Measure | Spread | 2 takes | 4 takes | 8 takes | Smallest damage noticed | Takes for it |
| --- | --- | --- | --- | --- | --- | --- |
| SongEval Coherence | 0.057 | 0.16 | 0.11 | 0.08 | 0.053 | 19 |
| SongEval Musicality | 0.094 | 0.26 | 0.19 | 0.13 | 0.066 | 33 |
| SongEval Memorability | 0.101 | 0.28 | 0.20 | 0.14 | 0.064 | 39 |
| SongEval Clarity | 0.055 | 0.15 | 0.11 | 0.08 | 0.031 | 49 |
| SongEval Naturalness | 0.061 | 0.17 | 0.12 | 0.09 | 0.017 | 200 |
| SongEval, mean of five axes | 0.062 | 0.17 | 0.12 | 0.09 | — | — |
| Audiobox CU | 0.141 | 0.39 | 0.28 | 0.20 | 0.602 | 2 |
| SAE Overall | 2.69 | 7.5 | 5.3 | 3.8 | 0.69 | 241 |
| SAE Melody | 0.35 | 0.98 | 0.69 | 0.49 | 0.17 | 69 |
| SAE Arrange | 0.29 | 0.82 | 0.58 | 0.41 | none | — |
| Lines entering in the second half of a bar | 0.097 | 0.27 | 0.19 | 0.14 | — | — |
| Lines entering on the downbeat | 0.151 | 0.42 | 0.30 | 0.21 | — | — |
| Different line rhythms, per line | 0.094 | 0.26 | 0.19 | 0.13 | — | — |
| Different bar rhythms, per bar | 0.030 | 0.08 | 0.06 | 0.04 | — | — |
| Bars with the rhythm of four bars before | 0.032 | 0.09 | 0.06 | 0.04 | — | — |
| Accent changes the melody opposes, percent | 5.6 | 15.7 | 11.1 | 7.8 | — | — |

* **A learned score cannot compare two prompts at two takes a side.** SongEval hears a wrong note
  inside one song, because the song and its copy share everything else; between takes, the same
  difference is smaller than the spread. The genre benchmark's gate, a mean improvement of 0.03
  over the five axes, is half the spread of a single take on one direction. Its mean over seven
  genres is steadier than one direction, but not by enough to make two takes a side readable.
* **So hold the song still.** Score a change on copies of one song where that is possible, and use
  whole takes only for what the composer does with a whole song.
* **The rhythm features are the steadiest.** A difference in how a bar's rhythm varies and returns
  shows at two to four takes a side. Where lines enter is looser and follows the direction's words.
* **The linter has nothing left to say.** All eight takes finished with no warning and no
  out-of-key note: the composer clears what it can read, so a count of warnings compares nothing.

Eight takes know a spread only loosely: the 95% interval runs from 0.64 to 2.2 times the figure, so
the takes needed run from under half to nearly five times what the table says. One thread, two
directions, one model; a direction that leaves more open would wander further. Only the last three
takes are known to have run Claude Code 2.1.332, and the last two were both of the second direction.

## Performance dials against human playing

The starting value a technique takes when it is added from the performance section's
**+ Add a technique** menu, and where the **Shape** dial starts, are read from human performances
by `tools/eval/performance_stats.py`. Each stage scales its effect linearly with its amount, so a
statistic measured on human playing, divided by the stage's effect at full strength, is the
amount that reproduces it. Piano statistics come from 200 MAESTRO v3 performances (seed 0);
guitar strums from GuitarSet's 180 comping takes. The figures below are medians over pieces;
the full summary is
[performance-dials-2026-11-19.json](../tools/eval/references/performance-dials-2026-11-19.json).

| Technique | Human statistic | Implied amount | Start |
| --- | --- | ---: | ---: |
| Voicing | inner voices 13% under the top; bass 14% under; top 6 ms ahead | 0.52; 0.48; 0.38 | 0.5 |
| Pedal | 71% of notes released under the pedal | 0.71 | 0.7 |
| Sustain | 0.39 s held past release (0.78 beat at 120 BPM) | — | ¾ beat |
| Strum | 20 ms guitar stroke; 22 ms piano chord | 0.20; 0.22 | 0.2 |
| Articulation | leaps detached by 14 ms; repeated keys lifted 86 ms early (most legato quarter) | 0.48; 0.61 | 0.5 |
| Shape | melody 12% louder an octave up; 2% a doubled interval; last attack 4% softer; phrase arch | contour 0.62, 0.63, 0.61; swell 0.05 | contour only |

The data cannot set three things. A performance is not its score, so it cannot show which
steps were written legato; the articulation's step overlap is not measured. Ghost notes,
slides and mutes have no corpus here and start halfway. And one classical piano corpus is
one repertoire: these are starting points, not the right amount for every song.

The stages' own constants are set from the same measurement, so that an amount between 0.5 and
0.7 plays what the pianists did rather than an amount past full. Three readings need saying:

* The contour's three terms — pitch against the phrase mean, each interval against the phrase
  median, and the last attack — are fitted together, with the phrase arch beside them. A phrase
  often ends low, so its last note is soft partly because of its pitch; the plain ratio of the
  last attack to the rest (0.90) counted that twice, and with pitch fitted the last attack is
  only about 4% softer.
* The bass is read over every chord of two pitches or more, which is what the voicing stage
  softens: 14% under the top. In chords of three or more it is 19%, below the inner voices.
* A repeated key's lift grows with the interval, about two thirds of it from sixteenths to half
  notes, so the median (115 ms, amount 0.82) is the touch of repeats played detached. The stage
  lifts only written-legato repeats, and is matched to the most legato quarter of each pianist's
  lifts instead. It still keeps at least half of every written note.

```sh
uv run tools/eval/performance_stats.py MAESTRO_DIR GUITARSET_DIR --out stats.json
```

MAESTRO is CC BY-NC-SA 4.0: download both corpora under `target/` and commit only aggregates.

## Verify the measuring tools

```sh
uv run --python 3.11 --with pytest --with numpy --with scipy --with soundfile pytest tools/eval/test_music.py
uv run --with ruff ruff check tools/eval/music.py tools/eval/learned_models.py
uv run --with pytest --with mido==1.3.3 pytest tools/eval/test_accompaniment_parts.py
uv run --with ruff ruff check tools/eval/accompaniment_parts.py
uv run --with pytest --with mido==1.3.3 --with numpy pytest tools/eval/test_performance_stats.py
uv run --with ruff ruff check tools/eval/performance_stats.py tools/eval/test_performance_stats.py
uv run --with pytest --with numpy --with scipy --with soundfile pytest tools/eval/test_known_damage.py tools/eval/test_evaluator_qualification.py tools/eval/test_melody_profile.py
uv run --with ruff ruff check tools/eval/known_damage.py tools/eval/evaluator_qualification.py tools/eval/melody_profile.py
```

The contract tests require no model download. Real-model comparisons should use
the pinned evaluator environment and record all retained artifacts.
