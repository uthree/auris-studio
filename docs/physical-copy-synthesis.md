# Physical instruments against real recordings

[日本語](physical-copy-synthesis.ja.md)

The physical piano, guitar, strings, reeds, whistles, flute, hammered strings and brass are measured against
frozen cohorts of **real recordings**. Each tool plays the recorded notes through the actual
Rust instrument and reports how far the result lies from the recording. The instrument is
played by the worker, `physical_fit_render`: freeze a copy of it before changing anything that
sounds, and measure both builds afterwards. None of these tools changes an instrument.
Downloads, Python, plots and listening files are development tools, and no recording enters
the product.

What the instruments currently read is reported with them, in
[physical instruments](physical-instruments.md). This page is what the tools record, measure
and need.

## Piano, guitar and violin

The [University of Iowa Musical Instrument Samples](https://theremin.music.uiowa.edu/MIS.html)
are created by Lawrence Fritts and the Electronic Music Studios. The university permits their
download and use in projects without restrictions. Recording details and original download links
are on the [piano](https://theremin.music.uiowa.edu/MISpiano.html),
[guitar](https://theremin.music.uiowa.edu/MISguitar.html) and
[2012 violin](https://theremin.music.uiowa.edu/MISviolin2012.html) pages.

The cohort uses the Steinway model B played by Evan Mazunik, Raimundo 118 classical guitar
played by Brian Penkrot, and Nicolai Tambovsky violin played by Leonid Iogansen. Guitar and violin
were recorded in an anechoic chamber; piano was recorded in a room. A distance to these
recordings therefore includes the microphone and, for the piano, the room.

There are 36 source captures and 165 extracted notes, at pp/mf/ff mapped to velocities
0.35/0.65/0.95. These are ordinal performance conditions, not measured MIDI velocities.
The download lock is `tools/eval/references/iowa-captures.json`. The note lock,
`iowa-notes.json`, records each source, cut offset, pitch, measured tuning, split and SHA-256.
The downloader verifies original hashes. The preparation tool can verify the complete note lock.
Prepared float WAVs omit timestamped PEAK metadata so repeated extraction preserves byte hashes.

| Instrument | Pitch coverage | Training notes | Validation notes |
| --- | --- | ---: | ---: |
| Piano | 48, 52, 55, 60, 64, 67 | 6 | 12 |
| Guitar | 40–47, 50–59, 64–71 | 34 | 44 |
| Violin | 55–59, 62–71, 76–83 | 30 | 39 |

Piano pitches 52/60/67 are held out. Guitar/violin pitches whose MIDI number modulo three is one
are held out. All pp recordings are also held out, including pp on otherwise trained pitches.
The split is part of the frozen cohort: a search over an instrument's controls, or over the
voicing dials a `physical-calibration` build of the worker takes in a request's `dials`, may
read the training notes only, and the validation notes are the ones to quote. They are new
pitches and weak dynamics from the same recording sessions, not new instruments.

Pitch-conditioned harmonic tracking locates stable scale notes and requires ascending order.
Onset detection backtracks up to 200 ms and uses a local 2% RMS threshold with a 5 ms guard.
Audible harmonics estimate a fixed tuning offset, checked within 75 cents of the label; weak
harmonics are excluded. The renderer receives this measured offset before note-on. No pitch,
time alignment or per-note synthesis parameter is adjusted to a recording.

### Temporal mel distance

Every note is mono at 24 kHz and covers the first **one second** after onset, with the key held.
This common window fits every capture. Each whole note is normalized to RMS 0.1. Individual
frames are never normalized, so attack and decay remain measurable; there is no time warp.

Two Hann STFTs use 512/2048-sample windows and a 240-sample hop. Sixty-four triangular HTK mel
bands span 30 Hz to 10 kHz with unit-area normalization. Power is compressed as
`log(1 + 10000 * mel_power)`. For each resolution, absolute error is averaged separately over
the first 15 frames and remaining frames; their means have equal weight. The final distance
averages both resolutions and all notes equally. Smaller is closer under this definition. It is
a dimensionless acoustic distance, not a perceptual quality score or a measurement in decibels.
It discards phase and resolves harmonics only within its bands; listening and pitch/stability
tests remain needed. `tools/eval/physical_mel.py` is the definition.

`evaluate_physical_mel.py` reports the distance of both builds for every note of both halves
of the split, with each build's factory parameters and hash. Both builds play at those factory
settings, which for the Strings is a section of three players where the recording is a solo
violin. `--production-rate 48000` plays both builds at 48 kHz and resamples them into the same
24 kHz measure.

It also emits a deterministic audition: piano, guitar, violin, each in the order
**recorded / before / after**, with whole-note RMS matched and common peak headroom. The mf
validation note nearest MIDI 60/55/67 is chosen ahead of scoring; no best-performing note is
selected. Plots use the same color scale for each instrument's three panels.
Audition cuts have 5 ms boundary fades to prevent clicks; scoring uses the untouched PCM.

## Piano performances and pedal changes

For a blind comparison, keep copies of the two `piano_performance` workers and run
`uv run tools/eval/piano_blind.py path/to/before path/to/after listen.html`.
Open the standalone page locally. It embeds stereo WAVs of original seven-second
phrases. Each excerpt has a constant gain targeting −21 LUFS, with shared peak
headroom per pair. Both sources run on the same audio clock. Switching crossfades
at the current position. The page saves nothing until the listener exports results.

The four scored pairs cover soft arpeggios, upper-register melody, pedalled chords
and legato. Each version appears first twice. A duplicate with reversed order and
an identical pair check consistency without contributing extra votes. Keep the
mapping and other listeners' responses hidden until voting is complete. This is
a preference test, not a statistical test of audibility. A model without audio
input cannot serve as a listener.

Use the paired audio and MIDI in [MAESTRO v3](https://magenta.tensorflow.org/datasets/maestro)
for playing and release behaviour. Keep the Iowa notes for isolated attacks and decay.
The recordings and MIDI are CC BY-NC-SA 4.0. Keep them local. The manifest pins eleven pairs
by SHA-256. Use an unpacked MAESTRO root containing the year directories or fetch only those
pairs with HTTP range requests.

```sh
cargo build --release -p auris-synth --example piano_performance
uv run tools/eval/piano_performance.py target/maestro-v3.0.0 prepare
uv run tools/eval/piano_performance.py target/maestro-v3.0.0 score target/release/examples/piano_performance target/performance.json
```

On Windows append `.exe` to the worker path. Save a copy of the worker before editing the
piano and score both builds. The first six performances were used for development. The
two in `damper_check` were added after choosing the damper settings. The 2017 Chopin
Op. 27 No. 1 in that pair was then used to diagnose excessive bass sustain. The
`nocturnes` group checks that change on another performance of the same piece and
on Op. 27 No. 2 and Op. 9 No. 2. These groups are independent of the dataset's
own train, validation and test split.

Op. 27 No. 2 was subsequently used to investigate the middle register and treble.
Treat the nocturnes as regression cases for these changes.

The worker plays the first 45 seconds from time zero, including tempo changes, releases
and the original values of CC64, CC66 and CC67. The meter adds stereo powers in 50 ms
Hann windows every 25 ms. It removes one gain offset per take, the median difference
in the first 75 ms after attacks. The report gives mean absolute level error in dB
over 60 Hz to 12 kHz and the mean of four band errors split at 260 Hz, 1 and 4 kHz.
Signed bias lists the overall difference (model minus recording) followed by the four
bands. Each performance with qualifying windows has equal weight.

`treble_mae` measures the 4–12 kHz band with that same broadband gain offset.
`treble_attack` and `treble_decay` split the performance windows at 75 ms since the
last strike. Both require recorded treble power more than 10 dB above its fifth
percentile in the excerpt. This reduces the influence of background noise without
letting the synthesiser choose the windows. The percentile is a proxy for quiet
passages, not a measurement of the room in isolation.

- `performance` covers windows centred within 1.5 seconds of a strike.
- `pedal_chord` starts 75 ms after the latest strike and requires three distinct damped
  keys struck in the last two seconds and released under CC64 of at least 64. Lifting
  below 64 clears this set. This threshold only selects windows for analysis.
- `block_chord` requires three of these attacks within 80 ms. `pedal_only` requires
  no keys still held. `partial` and `full` divide pedal chords at CC64 value 96.

The piano, hall and microphone placement differ across recordings. Treat these errors
as evidence about the sound of a passage, not a measurement of damper travel.

## A Steinway from C1 to C8

The University of Iowa's [Steinway model B recordings](https://theremin.music.uiowa.edu/MISpiano.html),
performed by Evan Mazunik, supply mf notes on every C from C1 to C8, and pp/ff notes on C2, C4,
C6 and C7. pp C6 and pp C7 lie within a few dB of the recording's noise floor and are not
measured: 14 of the 16 locked captures are. URLs, sizes and hashes are in
[piano-register-captures.json](../tools/eval/references/piano-register-captures.json).
The same mf Cs, with twenty more notes, are what the [stretch tuning](piano-stretch-tuning.md)
and the stiffness of the piano's strings are read beside, under a lock of their own.

`piano_register.py` measures at 24 kHz on onset-aligned notes, every 25 ms, against each file's
own noise floor:

| Measure | What it compares |
| --- | --- |
| decay | Each of up to twelve partials' level relative to itself at 100 ms, with the recording's floor added to the render |
| envelope | Broadband level relative to 100 ms, through the same floor |
| spectrum | Partial levels over 50–400 ms relative to their total |
| level | 50–500 ms level, compared with the same-dynamic C4 through offsets frozen at the start |
| knock | Band power under 0.6 f0 at 20/60/120 ms, absolute through the same offsets, above the floor only |

Each is a mean absolute distance in decibels. Every measure is relative within one note except
`level` and `knock`, which go through the per-dynamic offsets taken at C4. One recorded piano,
one microphone position and three dynamic labels stand behind them, and there is no reference
for the dampers, the release or the pedal. These measures describe resemblance to recordings,
not preference; listen.

### What a note does, rather than what one take did

Both measures above hold a rendered note to one recording frame by frame, which holds the model
to the recorded piano's own beats: a unison that beats as much but at another moment reads as
wrong. `piano_character.py` reads statistics of a note instead, the same way from the recording
and the render, over 83 notes of the same Steinway from A0 to C8 at three dynamics, locked in
[piano-character-captures.json](../tools/eval/references/piano-character-captures.json):

| Measure | What it compares |
| --- | --- |
| balance | Octave bands against the note's total at the blow, in the tone and later, where the recording stands 10 dB clear of its noise |
| level | Each note against the mean of the mezzo-forte notes: the keyboard and the range of touch, without the overall gain |
| decay | The median fall of each octave band's partials over the first second and the next two |
| spread | How unevenly one note's partials fall: the interquartile range of their first-second decays |
| stages | How far the first twelve partials fall over their first second and over the two after, the median over the note's partials of each: a unison's prompt sound and its aftersound |
| wobble | How far a partial swings about its own decay: the beats of a unison or of a wound string's planes |
| metal | Energy in peaks off the transverse series against the energy on it, from A0 to A4 at mezzo-forte and fortissimo |
| pulse | How strongly the bands from 500 Hz to 4 kHz pulse once a period, from A0 to E4 at mezzo-forte and fortissimo |

Each recording's noise is the quietest tenth of its frames, bin by bin; a partial is followed
only while it stands 15 dB clear of it. Each measure is the rms of model minus recording in
decibels, divided by the rms the recordings reach against one another on it — each note
against the nearest recorded note of the same dynamic — and the total is their mean, so it can
be handed to a search. On that scale one is as far from the recording as its neighbouring keys
are from each other. In decibels the decay of a band, on which neighbouring keys of the
Steinway already differ by 10 dB, outweighed the beats of a unison, on which they differ by
1 dB, and a search on the sum moved the middle of the keyboard away from what two blind
listening rounds against the recording preferred. It still does by a little, which is why the
stages are read as medians: read partial by partial, which partial meets a beat's trough at the
moment it is read decided the measure. The recordings are measured once and kept beside them.

### Three-second piano baseline

The [factory piano baseline](../tools/eval/references/piano-baseline-29feb006.json)
uses the 83 locked character recordings. This is a development cohort already used
to voice the piano. Reserve additional keys for a final test before fitting another model.

```sh
cargo build --locked --release -p auris-synth --example physical_fit_render
uv run tools/eval/piano_character.py target/piano-character prepare
uv run tools/eval/piano_baseline.py target/piano-character \
  target/release/examples/physical_fit_render target/piano-baseline.json \
  --source-revision "$(git rev-parse HEAD)"
```

On Windows the worker is `target/release/examples/physical_fit_render.exe`.
The worker renders each key held at its factory settings at 48 kHz. Recording
and render are downmixed to mono and aligned independently with the character
measure's onset detector at 32 kHz. Both use their original tuning. At 24 kHz,
the mel distance uses the same two windows, hop, bands and log compression as
the one-second measure above. RMS gain is fixed per take using the first three
seconds; samples beyond three seconds supply the last windows' real context.
Each time-frequency cell must stand more than 10 dB above that recording's
10th-percentile power in the same mel band and resolution. Only the reference
determines this mask. Excess model energy in masked cells is outside this score.

Average absolute error over valid cells within each window, then equally over
windows and available takes in each phase, then equally over the three phases
(0–0.15, 0.15–1 and 1–3 seconds). The JSON records valid cell counts and both
render and reference values for the diagnostics. Positive bias means stronger
0.5–1 kHz envelope modulation (A0–E3, mf/ff), a faster 2–4 kHz partial decay
(C3–C5, loss in dB over 1–3 seconds), or a larger same-key dynamic step. The
latter uses the original levels before per-take normalization and requires both
recordings' 50–500 ms broadband levels to exceed their own floor (10th percentile
of 20 ms frame powers) by more than 10 dB. Missing measurements
are null and excluded from paired errors; check the paired counts before comparing builds.

### Midrange decay and bass pulse experiments

Build the calibration worker to reproduce the loss traces and the signal taps. The
application's standard build does not include these dials. These probes disable the
later position-dependent radiation and independent keybed path to match their
historical controls.

```sh
cargo build --locked --release -p auris-synth --example physical_fit_render --features physical-calibration
worker=target/release/examples/physical_fit_render
ref=target/piano-character
uv run tools/eval/piano_experiment.py middle "$ref" "$worker" target/piano-middle.json
uv run tools/eval/piano_experiment.py unison "$ref" "$worker" target/piano-unison.json
uv run tools/eval/piano_experiment.py cohort "$ref" "$worker" target/piano-cut.json --cut 1
uv run tools/eval/piano_experiment.py low "$ref" "$worker" target/piano-low.json \
  --control tools/eval/references/piano-baseline-29feb006.json
```

The friction probe scales only the frequency-dependent part of the strings' own
loss, at full depth from 2 to 4 kHz with transitions to 1.5 and 5 kHz. The spread
probe scales the offsets of the unison strings in that same band. Cohort runs
apply each dial at full depth on C3–C5 and taper it over six keys on each side.
`cohort --cut 0` reproduced every baseline note and aggregate value. The results
from the 83 locked recordings were:

| Calibration | C3–C5 tail log-mel L1 | C3–C5 partial decay MAE (dB, 31 takes) | All-take log-mel L1 |
| --- | ---: | ---: | ---: |
| Factory | 0.075495 | 16.367 | 0.221725 |
| Friction cut by 50% | 0.075597 | 9.369 | 0.221810 |
| Friction cut by 100% | 0.075855 | 6.865 | 0.221944 |
| Friction cut by 100%, spread at 15% | 0.075638 | 11.399 | 0.221930 |

For mf C4 and D4, the full friction cut changed the 1–3 second partial drops
from 35.61 and 39.48 dB to 23.78 and 23.68 dB. The recordings dropped by 11.24
and 1.24 dB. The median loss to the bridge among the slowest modes of each
partial was 11.51 dB/s on C4 and 9.59 dB/s on D4. Narrowing the spread to 15%
alongside the full cut moved those two drops to 12.74 and 4.51 dB, but widened
the decay error across the cohort compared with the cut alone. No candidate
reduced both the C3–C5 tail log-mel error and partial decay error, so these
settings remain experimental. There was no evaluation on a held-out recording.

The bass run uses the final output's onset and estimated fundamental for all
of each note's taps. The first tap is the bridge-weighted sum of the string
rotors, including longitudinal vibration. The bridge tap adds the voice's
damping and declick. The board input also includes sympathetic vibration. In
the 20 paired A0–E3 mf and ff takes, the mean excess modulation in 500–1000 Hz
was 12.35 dB at the string output and board input, 12.39 dB after the board and
in the final output. The board changed individual takes by −1.53 to +2.14 dB.
Muting longitudinal vibration raised the mean excess at the first tap to
12.66 dB. The first available string sum already contains nearly the full
excess, so the condition for prototyping a new soundboard was not met.

### Bass bridge phase

The bass now rotates each partial's complex bridge coefficient by a smooth
curve of frequency, leaving its magnitude and pole alone. All modes of a
partial rotate by the same angle. The correction spans 250–1500 Hz, is fully
applied through E3, and tapers to zero at B♭3. The calibration worker can still
reproduce the original bass with dial 132 set to zero. The midrange cohort and
bass tap commands above use that setting to preserve their original controls.

The phase-curve trial gave these results before the later radiation and
keybed changes. The second set contains 25
takes from 13 keys of the same Iowa Steinway B, absent from the development
cohort and held out of this phase-curve selection.

| Reference takes | Bass pulse MAE (dB) | All-note log-mel L1 | Body log-mel L1 |
| --- | ---: | ---: | ---: |
| Development (83 takes, 20 pulse pairs) | 12.39 → 8.73 | 0.22172 → 0.22074 | 0.21078 → 0.21090 |
| Held-out keys (25 takes, 15 pulse pairs) | 7.77 → 5.15 | 0.22481 → 0.22405 | 0.22352 → 0.22493 |

To score the same held-out keys against the current factory, use a worker
built without calibration, as in the three-second baseline above.

```sh
lock=tools/eval/references/piano-steinway-b-holdout.json
uv run tools/eval/piano_character.py target/piano-holdout prepare --lock "$lock"
uv run tools/eval/piano_baseline.py target/piano-holdout \
  target/release/examples/physical_fit_render target/piano-holdout-result.json --lock "$lock"
```

### Coupled hammer and string prototype

Use the calibration worker above to compare A3, C4 and D4 at mf and ff with
the factory soundboard.

```sh
uv run tools/eval/piano_experiment.py coupled "$ref" "$worker" target/piano-coupled.json
```

Calibration dial 133 selects the contact model for these three keys. The
factory model is 0, shared string modes are 1, and shared modes with a
single exponential felt memory are 2. The prototype uses the existing
string frequencies and decay rates. It projects the displacement back
to the strike point with positive unison weights and solves the compressive
force implicitly at each output sample. The felt memory uses a 0.35 ms time
constant and a 0.5 weight as trial values. The bridge listener and
soundboard use the same settings in all three cases.

The report includes the 48 kHz contact force in newtons, strike-point
displacement in metres, and the scaled bridge drive before the body
in model units. It also compares onset-aligned 2–4 and 4–8 kHz energy as a
share of 125 Hz–8 kHz energy in the first 30, 30–80 and 80–150 ms.

| Contact | Attack log-mel L1 | Body log-mel L1 | Tail log-mel L1 | 0–30 ms, 2–4 kHz share MAE (dB) | 0–30 ms, 4–8 kHz share MAE (dB) |
| --- | ---: | ---: | ---: | ---: | ---: |
| Factory | 0.37543 | 0.16951 | 0.05606 | 2.95 | 4.88 |
| Shared modes | 0.37625 | 0.16952 | 0.05590 | 2.65 | 4.88 |
| Shared modes and felt memory | 0.37821 | 0.17106 | 0.05620 | 2.65 | 5.11 |

Across these six Iowa Steinway B recordings, sharing the modes reduced the
2–4 kHz error in the attack. The 4–8 kHz share of ff A3 remained about
12 dB below the recording in the first 30 ms. The prototype is available in
calibration builds. There was no held-out comparison or fit to a measured
hammer or bridge force.

### Position-dependent radiation and recorded attacks

Build the calibration worker above and prepare the development recordings
and both held-out sets.

```sh
ref=target/piano-character
worker=target/release/examples/physical_fit_render
holdout=tools/eval/references/piano-steinway-b-holdout.json
midrange=tools/eval/references/piano-steinway-b-midrange-holdout.json
uv run tools/eval/piano_character.py "$ref" prepare
uv run tools/eval/piano_character.py target/piano-holdout prepare --lock "$holdout"
uv run tools/eval/piano_character.py target/piano-contact-holdout prepare --lock "$midrange"
uv run tools/eval/piano_radiation.py radiation "$ref" "$worker" target/piano-radiation.json \
  --held target/piano-holdout "$holdout" --held target/piano-contact-holdout "$midrange"
uv run tools/eval/piano_radiation.py splice "$ref" "$worker" target/piano-splice.json \
  --held target/piano-holdout "$holdout" --held target/piano-contact-holdout "$midrange"
```

The radiation probe blends the stock soundboard output with a separate
3.7–8.2 kHz path driven by the bridge tap. The 129-tap FIR has its delay
compensated offline. Both the bridge feedback and the case use the stock
model. Compare one common blend with a blend fitted at three bridge
positions and interpolated by MIDI key. The grid fit minimises the
4–8 kHz energy share errors in 0–30, 30–80 and 80–150 ms on 30 development
recordings. The bridge input is simulated. No measured force-to-pressure
impulse response was used.

The splice takes the closest development key at the same dynamic,
resamples its recording to the pitch of the synthesised note, and fits
gain and phase alignment from the low partials around the splice.
The equal-amplitude raised-cosine crossfade runs from 20 to 40 ms.
The same 28 takes on 14 unseen keys are used for both trials. Their
recordings enter the comparison after the candidates are determined.

| Candidate | Attack log-mel L1 | First 30 ms, 4–8 kHz share MAE (dB) | Attack improvements out of 28 |
| --- | ---: | ---: | ---: |
| Factory | 0.29432 | 7.88 | |
| Common radiation | 0.29446 | 7.84 | 6 |
| Radiation by bridge position | 0.29422 | 5.90 | 13 |
| Recorded attack | 0.27597 | 4.66 | 25 |

The position-dependent path reduced the narrow-band error across all
three attack windows. The effect on the full attack was small. The splice
gave a larger improvement even with donor keys shifted by one or two
semitones, although both B-flat 3 takes became worse in log-mel. The
unscaled splice equals the factory waveform from 40 ms onwards. Its
later log-mel scores move slightly because the metric normalises RMS
over the whole note. The 50–500 ms ff-to-mf level-step MAE was about
1.66 dB in all trials.

The built-in Piano now uses the position-dependent radiation path. In a
chord, each sounding or sympathetic string course contributes to the
weighted bridge signals at its own position before the soundboard mixes
them. The original soundboard still carries the full input. The extra
path uses the filter to replace a share of that soundboard output with
direct radiation from the bridge. The fitted blend is applied from MIDI
49 to 75, with six-key tapers outside that range. The body control scales
the correction together with the soundboard response.

The audio callback uses a symmetric FIR designed at the host rate and
aligns the rest of the piano with its approximately 2 ms group delay.
At 48 kHz the integrated output, aligned to the audition, differed by
at most 0.004% RMS of the audition's first 150 ms across the same 28
takes. Dial 135 at zero recovers the pre-adoption output in the
calibration worker. The offline experiment above already sets this dial.

### Touch response, keybed impact and part-pedaling probes

Use the same worker and the Iowa reference and holdout directories above.
These variants require the calibration feature. With no dials set, the
worker produces the integrated position-dependent piano.

```sh
for probe in touch keybed; do
  uv run tools/eval/piano_touch.py "$probe" "$ref" "$worker" "target/piano-$probe.json" \
    --held target/piano-holdout "$holdout" --held target/piano-contact-holdout "$midrange"
done
mkdir -p target/piano-next
for key in C1 A1 G2 G3 D4 A4; do
  name="${key}_np_pp_fp.wav"
  curl -fsSL "https://research.spa.aalto.fi/publications/papers/jasael-part-pedaling/sounds/$name" \
    -o "target/piano-next/$name"
done
uv run tools/eval/piano_touch.py pedal target/piano-next "$worker" target/piano-pedal.json
```

For each strike experiment, the candidates were selected on the development
keys and measured on the same 28 held-out takes, with the known 2 ms FIR
delay removed and each note's factory onset used for all candidates.
Two STFT resolutions with masks around the estimated stiff-string
partials gave similar estimates for the rise in 2–4 kHz energy from mf to
ff. The shortage appeared both close to the partials and in the residual.
The residual includes leakage around changing partials.

| Attack candidate | 0–150 ms log-mel L1 | Improvements out of 28 |
| --- | ---: | ---: |
| Integrated factory | 0.29422 | |
| Steeper velocity curve, anchored at mf | 0.29379 | 17 |
| Compression-dependent felt slope | 0.29967 | 7 |
| Case muted | 0.29664 | 13 |
| Independent keybed impulse, delayed by 2.5 ms | 0.29256 | 22 |

The keybed pulse uses the existing case resonators and a fixed 0.7 ms
triangular drive. The pulse's impulse is scaled by the hammer's incoming
momentum and the existing case gain. The calibration dials are 136 for
the felt knee, 137 and 138 for keybed delay and gain, and 139 for the
amplitude threshold in the damper contact probe.

The built-in Piano now uses the independent keybed pulse from MIDI
49 to 96 (C-sharp 3 through C7). An added comparison with the same
pulse found improvements on 15 of 18 scorable high notes, and on 3 of 11
held-out low notes. The C8 recording had a larger error with the pulse.
The blend therefore tapers into the former hammer-driven case between
G2 and C-sharp 3 below the tested range, and between C7 and C8 above it.
A case-owned queue keeps an impact at its scheduled sample even if its
string voice is reused. In calibration builds, a negative value for
dial 137 recovers the former case; an explicit nonnegative delay enables
the untapered trial across the keyboard.

The part-pedal recordings use a Steinway C with no pedal, partial pedal
and full pedal. The key-release time is estimated from the unpedalled
take. A fixed level measured before release is used per take. The
primary score compares the difference in log-mel between partial and
full pedal over 50–1150 ms after release. The time and frequency
resolutions are the same as the strike measure. On the three held-out
notes (A1, G2 and D4), constant damping scored 0.142686 and
amplitude-dependent contact scored 0.142683. The absolute half-pedal
log-mel errors were 0.038720 and 0.038689.

### Per-key partial table

The laws in `struck.rs` set every key's partials the same way, and the
recorded Steinway does not: the error left after them follows the key
(the same key at mf and ff agree) and not the frequency (other keys'
partials at the same frequency do not). `piano_partials.py` is that
measurement. The built-in Piano therefore lays a table over the laws,
one row per key in `physical/piano_table.rs`, with four columns per
partial: a gain on what the bridge hears of it, a loss added to how fast
it dies, a gain on what the bridge drains from the unison's shared
motion, and a gain on the aftersound against the prompt sound. The
aftersound column raises each slow motion by its share of the fastest
motion's decay, so the blow is left where it was. The table is
generated, never edited.

```sh
lock=tools/eval/references/piano-steinway-b-all.json
uv run tools/eval/piano_partial_table.py <calibration-worker> target/piano-table.json   --takes target/piano-all "$lock"   --write-table crates/auris-synth/src/physical/piano_table.rs
```

`target/piano-all` holds every mf and ff take of the Iowa Steinway B
(174 takes; A0 and B-flat 0 have no mf); the lock gives each one's URL
and hash. The tool renders with the shipped table's dial (140) at zero,
so it fits the whole table whatever the worker ships. Each take's table
is fitted in three rounds of render, measure, correct, on partial levels
at the blow (5–105 ms), at 0.3–0.7 s, and at two points on a line fitted
through 0.2 s slices from 0.8 to 3.4 s. A short window there would read
the phase of the unison's beat in the treble rather than the decay. The
recording's own level is taken out as the difference in the partials'
summed energy. The loss is the slope between the two late points and
the gain what is left at the blow. What then remains a second on, the
prompt sound's fall against the aftersound, goes to the aftersound
column below F5 and to the bridge column from F5 up: a treble partial
has no slow motion for the aftersound to raise, and raising it there
moved the level the wrong way as often as the right one. A key's row is
the mean of its mf and ff tables. pp takes make no table: they read too
close to the recording's floor.

The fit holds each partial at the blow against the recording, after the
recording's own level is taken out, so nothing in it holds a key's level
just after the blow, where the aftersound has already risen: written as
fitted, B1 stood 6.4 dB and E5 7.7 dB above their neighbours in the first
third of a second. The level a table gives a key is not a measurement of
the piano, so `--write-table` gives it back: it renders every key at
velocities 0.35, 0.65, 0.8 and 0.95 with and without the table, and moves
each row's gains until its level over 20–350 ms is where the piano
without a table has it (largest key left 1.0 dB off).

Each table was judged on the same key's other dynamic, so no scored take
was fitted on. On the 172 takes of the 86 keys recorded at both
dynamics, the log-mel phases and `piano_character`'s stages (how many dB
more than the recording the first partials fall in their first second,
and in the two after, as an rms):

| Keys | Attack | Body | Tail | Stages, first | Stages, later |
| --- | ---: | ---: | ---: | ---: | ---: |
| All, no table | 0.320 | 0.166 | 0.086 | 4.45 | 9.42 |
| All, gain and straight loss | 0.263 | 0.139 | 0.061 | 4.47 | 10.88 |
| All, with aftersound (shipped) | 0.278 | 0.167 | 0.107 | 5.34 | 7.38 |
| A0–B2, no table → shipped | 0.373 → 0.333 | 0.298 → 0.293 | 0.159 → 0.208 | 2.84 → 4.71 | 3.91 → 2.54 |
| C3–E5, no table → shipped | 0.263 → 0.171 | 0.142 → 0.157 | 0.060 → 0.094 | 5.03 → 5.76 | 11.61 → 8.16 |
| F5–C8, no table → shipped | 0.331 → 0.333 | 0.085 → 0.079 | 0.052 → 0.040 | 5.58 → 5.52 | 14.65 → 16.35 |

The measures disagree. A straight loss per partial makes no prompt sound
and aftersound, and the later stage went further from the recording with
it; the aftersound columns bring it closer, and take the log-mel body and
tail further. Two blind A/Bs of nine notes from C2 to C6 against the
recording decided: the straight table was heard as more like the piano
than no table, and the aftersound table as more like it than the
straight one. Above E5 the attack does not move even with each take's
own table, so what is wrong there is not the partials, and the later
stage in the treble is not recovered either. A pp take gets worse at the
attack with the mf and ff tables: the change of colour with touch is the
hammer's, and the table does not hold it.

With the aftersound table built in and levelled, the three-second
baseline on the 83 development takes, against no table and the straight
table before it:

| | No table | Straight table | Aftersound table |
| --- | ---: | ---: | ---: |
| log-mel | 0.214 | 0.174 | 0.191 |
| Attack | 0.324 | 0.270 | 0.260 |
| Body | 0.210 | 0.173 | 0.193 |
| Tail | 0.107 | 0.078 | 0.120 |
| Bass pulse error (dB) | 8.74 | 5.63 | 7.41 |
| 2–4 kHz tail drop error (dB) | 16.24 | 16.54 | 12.16 |

Those takes' mf and ff are in the table, so this is not held out; the
cross-dynamic table above is. `piano_character.py` went from 1.11 to
1.08 in total (the straight table 1.12): decay 1.07 → 0.99 and stages
1.60 → 1.36, where the straight table had taken them to 1.15 and 1.84;
metal went the other way, 1.18 → 1.39. The levelled table passes the
evenness check (no key more than 3 dB from its neighbours, C1 to E7).

## B♭ clarinet

The [University of Iowa Bb Clarinet MIS page](https://theremin.music.uiowa.edu/MISBbclarinet.html)
identifies a Buffet R13 Bb clarinet, Glenn Bowen, recorded on 3 August 1998
in the Wendell Johnson anechoic chamber with a Neumann KM 84, at 16-bit,
44.1 kHz mono. The [MIS collection terms](https://theremin.music.uiowa.edu/MIS.html)
permit downloading and using these recordings in any project without restrictions.
An online preparation run caches both pages beside the original captures.

The frozen cohort uses `D3B3`, `C4B4` and `C5B5` recordings at `pp`, `mf` and `ff`:
34 sounding pitches, MIDI 50–83, and 102 note instances. The filenames identify
concert pitches: D3, C4 and C5 fundamentals are approximately 147, 262 and 523 Hz.
Do not transpose these labels for the instrument's Bb designation. All three
dynamics of each even pitch belong to training (51 notes); odd pitches belong to
validation (51 notes). This holds out pitches within one instrument, player and
recording setup, rather than an independent instrument or player.

Chronological regions are detected using a 5 ms RMS envelope at 2% of capture
peak, with short gaps merged. Each note starts with 5 ms preroll and ends 250 ms
after its detected region, then is cropped or zero-padded to three seconds and
polyphase-resampled to 24 kHz. Detected region duration supplies an approximate
hold, capped at 2.98 seconds in the renderer. Some notes therefore sustain for
the entire retained window; T90 measures energy timing in that window, rather
than a complete physical release. Velocity maps `pp/mf/ff` to 0.35/0.65/0.95;
these are development choices, not measured MIDI velocities. Measured recording
detuning is passed to the renderer. Source and prepared hashes, times and pitches
are retained in `tools/eval/references/clarinet-notes.json`.
The manifest checksum normalizes CRLF to LF so Git's platform line endings
do not invalidate it.

`clarinet_copy.py` measures the worker's `clarinet`, the Reeds instrument. Both signals receive
a causal 30 Hz highpass and whole-note RMS normalization to 0.1. There is no time warping or
framewise gain adjustment. The log-mel configuration is the one above: 512/2048 Hann windows,
240-sample hop and 64 bands from 30 Hz to 10 kHz. Its mean absolute distance is weighted
0.3/0.3/0.4 over attack (0–50 ms), body (50–250 ms) and tail (250 ms–3 s). Beside it stand
the 20 ms RMS-envelope distance in dB and the absolute error of T90, the time containing 90%
of the band-limited energy. A paired bootstrap with 2,000 resamples keeps all dynamics of each
pitch together. The instrument plays at 24 kHz unless `--rate 48000` asks for 48 kHz, which
is then resampled to 24 kHz for the same measure.

## Hammered dulcimer and tin whistle

The reference manifest is `tools/eval/references/folk-notes.json`. It contains 18 notes:
10 dulcimer pitches (six training and four validation) and eight whistle pitches (four training
and four validation). MIDI pitches are disjoint between the splits. The whistle material is one
continuous D-major scale, so its notes are steady excerpts from one recording rather than eight
independent takes. The dulcimer clips are complete public previews, but the available dulcimer
material is a public HQ MP3 preview transcoded to WAV; the original WAV download requires a
Freesound login.

The whistle source is [Whistle.wav on Wikimedia Commons](https://commons.wikimedia.org/wiki/File:Whistle.wav)
([direct WAV](https://upload.wikimedia.org/wikipedia/commons/6/65/Whistle.wav)), licensed CC BY-SA
4.0. Its author field is not machine-readable; the manifest credits Escola Superior de Música de
Catalunya (ESMUC), without asserting that credit as an author identity. Dulcimer previews come
from [iternetcone's Freesound pack](https://freesound.org/people/iternetcone/packs/19445/) and
the individual source pages recorded in the manifest; they are CC BY 4.0. The prepared reference
manifest checksum is `bcf55f3f56d867ec5f3e88aaf7813b9963df7009e891520ded691f182be19016`,
with CRLF normalized to LF. Each raw capture and prepared WAV also has a strict byte checksum.
Harmonic spacing and autocorrelation distinguish the weak fundamentals of C4/D4/E4 from their
stronger upper partials. The separately recorded High C5/High D5 notes remain distinct pitches;
the rounded octave audit is retained in `tools/eval/references/folk-pitch-audit.json`.

`folk_copy.py` measures the worker's `hammered_dulcimer` and `tin_whistle`, the Hammered Strings
and Whistles instruments. Renderer velocities are fixed at 0.65, rather than inferred from
recording dynamics. Measured source detuning is passed to the renderer; available excerpt
duration supplies an approximate note hold. Dulcimer uses the phase-weighted log-mel distance
of the clarinet (30% attack, 30% body, 40% tail), envelope error, and T90; whistle uses
steady-excerpt log-mel and envelope error. The two are different and their numeric values must
not be compared between instruments. Notes are normalized to RMS 0.1 after a causal second-order
30 Hz highpass, without time warping or framewise gain adjustment. Whistle references discard
the first 150 ms and last 100 ms of each stable scale region; the comparison uses up to one
second of the retained steady excerpt and the same duration of synth audio starting 200 ms after
note-on. T90 is the time containing 90% of band-limited energy in the retained three-second
window, rather than a measurement of a complete physical decay beyond the available preview.
`--rate 48000` is as for the clarinet.

Each validation result covers only four held-out pitches, so the paired 95% interval of a
change, from 2,000 paired pitch bootstrap resamples, is wide. These are regression measurements
for a small corpus, not evidence of a perceptual difference.

`folk_tuning.py` is an independent pitch probe. It holds notes for 1.2 seconds at velocities
0.35, 0.65 and 0.95, at 24 and 48 kHz: the whistle over D5–D7 (MIDI 74–98) and the dulcimer over
C3–C6 (MIDI 48–84). It discards 350 ms and checks the strongest peak across 20 Hz to
min(10 kHz, 0.49 × sample rate), alongside the interpolated fundamental peak.

## Slapped bass

A slapped note has no reference of its own to be held against: no two basses, pickups or
recording chains sound alike, and a model voiced toward one bass would be measured as wrong
against the next. `bass_slap.py` therefore measures a *technique*. Its recordings are single
notes of the [IDMT-SMT-Bass dataset](https://zenodo.org/records/7188892) (Fraunhofer IDMT,
Jakob Abeßer; CC BY-NC-ND 4.0), which has every note of three electric basses played
finger-style, with the thumb and popped. Each measure of a thumbed or popped note is taken
less the same measure of the same note, on the same bass through the same pickup, plucked.
That difference is what the hand does, and it is the same kind of number for a rendered note
as for a recorded one.

The notes are those of the neck pickup (`EQ_1`) on all four strings of all three basses. The
open strings and the fifth and twelfth frets, 36 notes each way, are the ones the model was set
on; the third and eighth frets, 24 each way, had no part in it. `fetch` reads only those notes
out of the 1.6 GB archive, by HTTP range requests; nothing is redistributed or committed.

A note is read from its onset, the first sample a tenth as large as its largest, over six
tenths of a second at 44.1 kHz. Its *attack* is the first 40 ms and what it leaves is *held*,
from 0.1 s to 0.4 s.

| Measure | What it reads |
| --- | --- |
| Level | RMS of the first 0.4 s |
| The blow over the note it leaves | RMS of the attack over RMS of what is held |
| The peak over the note | Largest sample over the RMS of the first 0.4 s |
| The fundamental's share | Power within a major third of the fundamental, over all of what is held |
| Fall | RMS from 0.05 s to 0.15 s over RMS from 0.45 s to 0.55 s |
| Bands | Share of the power in each octave band from 90 Hz to 5.76 kHz, in the attack and in what is held |

The model is first voiced toward the recorded basses, whose plucked notes are darker than the
default patch's: **Pickup Resonance** at 1.5 kHz, a fingertip (**Contact Hardness** 0.1) for
the plucked notes and the bone of the thumb (0.9) for the slapped ones, the slapping hand over
the last fret at 32% of the string. Every note is played at a velocity of 0.8; how hard the
recorded notes were played is not known. Five numbers in
`crates/auris-synth/src/physical/slap.rs` were then set by this measure and nothing else about
the model was: the force of a pluck at full velocity (6.5 N), which says how far a string of a
given loudness swings; how much of its speed a string keeps where it meets a fret (a quarter);
the speed of the thumb at full velocity (3.5 m/s) and how much of its mass the string feels
(4 g); and how hard a pop pulls beside a pluck (0.9). The rest is geometry: a 34-inch scale,
twenty frets, strings 4 mm over the line of the frets at the saddle.

Read on 2026-11-24, slapped less plucked, recorded and then rendered:

| | Level | Blow over held | Peak over note | Fundamental | Fall |
| --- | --- | --- | --- | --- | --- |
| Thumb, notes the model was set on | −1.7, −1.7 dB | 4.0, 2.0 dB | 4.6, 3.6 dB | −4.1, −3.5 dB | −0.2, 0.9 dB |
| Pop, notes the model was set on | −1.8, −3.1 dB | 2.9, 3.2 dB | 3.6, 3.2 dB | −0.6, −4.8 dB | 0.8, 1.4 dB |
| Thumb, held-out notes | −3.3, −2.2 dB | 6.0, 3.1 dB | 6.0, 5.1 dB | −4.7, −3.8 dB | 0.5, 1.3 dB |
| Pop, held-out notes | −2.1, −3.9 dB | 2.1, 4.1 dB | 2.6, 3.8 dB | −0.6, −6.2 dB | 0.7, 1.6 dB |

The octave bands from 180 Hz to 2.88 kHz come up by much the same amounts. On the held-out
notes a thumbed attack gains 0, 7, 11 and 19 dB on the recorded basses and 1, 6, 12 and 21 dB
here; a popped one gains −1, 7, 13 and 20 dB and −2, 2, 13 and 22 dB.

Two things are still out. A thumbed note's blow stands 2 to 3 dB less over the note it leaves
than a recorded one's. And the recorded basses' thumbed notes are as loud beside their
plucked ones on every string — 1.8, 2.7, 1.3 and 3.5 dB quieter from the low string to the
high — where the model's run from 0.1 dB louder on the low string to 3.8 dB quieter on the
high: the same thumb at the same speed gives a heavy string more than a light one, and a
player evens that out.
Above 2.88 kHz the difference is not a measure of anything: a rendered plucked note has
nothing there at all, and a recorded one has its noise floor.

The spread between recorded notes is several decibels on every measure and wider than that on
the fundamental's share, which depends on where each bass's pickup lies under each note. These
are regression measurements of whether slapping changes a note as a hand does, not evidence
that a slapped note sounds like any one bass.

## Winds

The [Iowa MIS](https://theremin.music.uiowa.edu/MIS.html) brass and woodwind captures are
chromatic phrases at *pp*, *mf* and *ff*: the B♭ trumpet without vibrato over E3–B5, the
horn over C4–B4 and, at *ff* only, C2–B3, the tenor trombone over E2–B3, the tuba over C1–B2
(no *pp* under C2, whose capture is mostly the room), the flute without vibrato over B3–B4 and
C6–B6, the oboe over C4–B5 and the bassoon over C2–B3. The low octaves matter: the bell's
corner only reaches into the brass loop below a third of it, so a dial fitted on the middle of
the range alone is never seen there. The horn fitted on C4–B4 played C2–B3 as little more than
its first two harmonics, where the recordings have a dozen; refitted on all of it, the horn's
held-out distance over the whole range went from 7.0 to 3.4 dB on the harmonics alone. `wind_profile.py` cuts
each capture into its notes and names each by what it sounds: a capture's quiet notes are
sometimes missed and its long ones split, so the place of a note in the file is not its pitch.
Each note is taken to be the last one again (a split) or up to three semitones over it, and
the candidate whose harmonics stand furthest over the points between them wins, no higher
than the capture's last note. The tuba's *pp* C2–B2 capture still yields one note, and the
horn's *mf* C2–B2 is left out: its notes break between registers and are not named reliably.

It reads each note's first ten harmonics, in decibels under its strongest, from 0.25 to 0.85 s
after its onset, and plays the same pitch at velocity 0.3, 0.65 and 1.0 for the three dynamics,
read from 0.3 to 0.8 s. The distance is the mean absolute difference of the ten, both floored
at −60 dB. For the brass it also takes in the octave bands at 2, 4, 8 and 16 kHz, in decibels
of the whole note and floored at −70 dB. Without them the measure never saw past the tenth
harmonic, which is 1.3 kHz on a trombone's C3, and the model went unchecked where it was
furthest off: the wave reaching its bell had fronts a sample sharp, rounded by a single
one-pole stage, and it had ten to thirty decibels too much from 4 to 16 kHz — heard as a
train of clicks. Three stages and a refit on the wider measure bring the bands to within a
few decibels; the held-out distances, bands included, went from 6.2, 4.5, 5.7 and 3.5 dB for
trumpet, horn, trombone and tuba to 2.4, 3.0, 3.5 and 4.0. The tuba's lips were then set a
little nearer the note than the fit put them, 0.66 of it rather than 0.63, which costs 0.3 dB
and keeps its soft high notes from sagging twenty cents flat. The lowest and highest note of each capture are fitted on; the middle one is held
out. `fit` searches the instrument's family of dials in `auris_synth::physical::dials` by
differential evolution (seed 20261128, eight candidates a dimension, thirty generations). For
the brass the softest breath is kept at or above 0.055, so that every note speaks; for the
double reeds the lips' opening was then set by hand so that *pp* to *ff* spans what the Iowa
players' does, twelve to sixteen decibels, which the envelopes cannot see. The cor anglais and
the piccolo have no capture and were not fitted.

The measure is a spectral envelope, not a timbre: it says nothing of the attack, and it is
one player and one room for each instrument. It also does not see how much a note brightens
from *pp* to *ff* beyond what the three envelopes show, and the horn and the trombone
recordings brighten more than the model does. The oboe's held-out notes keep their strongest
harmonics in the third and fourth, near a kilohertz, where the model's are in the first two.

## Timpani

The [VSCO-2 Community Edition](https://github.com/sgossner/VSCO-2-CE) has single strokes on
five drums, whose notes the recordings sound at 90, 122, 143, 169 and 190 Hz; it is CC0.
`timpani_profile.py` reads, for four windows after the stroke (0–0.15, 0.15–0.5, 0.5–1.2 and
1.2–2.5 s), what share of the sound lies within 3.5 % of the note, the fifth, the octave and
the tenth over it, what share lies anywhere else from 30 Hz to 2 kHz, and how far each window
is under the first. The model plays each drum's nearest note at velocity 0.85, and the
distance is the mean absolute difference from the five recordings' mean.

The recordings settled what the model had wrong. A tenth of a second after the stroke most of
their sound is not at the four partials at all; half a second on, the fifth is louder than the
note and stays so; and the octave fades more slowly than the note. The model had the note
strongest throughout and next to nothing between the partials, and read 11.8 dB. The mode
table's decay times and radiation were then set by hand against the measure, which reads
2.0 dB. What it does not see: the recordings' level falls nine decibels over the first half
second and the model's four, and the lowest drum's recording keeps its note strongest
throughout, which the model, one table for every drum, does not. The *piano* strokes and the rolls are not compared.

## Running the measures

Run Python tools with `uv`. On Windows, use the installed `uv.exe` path if it is missing from
PATH, and `.exe` worker paths. The tools use script environments; no trainer environment or GPU
is required. Preparing the folk cohort also needs `ffmpeg` on PATH for the MP3 previews; the
clarinet and folk fetchers take `--offline` to prepare from cached captures.

```sh
cargo build --release -p auris-synth --example physical_fit_render
# Freeze this executable before changing any audio code, as <before-worker>.

uv run tools/eval/fetch_physical_reference.py target/physical-reference
uv run tools/eval/prepare_physical_reference.py target/physical-reference \
  --lock tools/eval/references/iowa-notes.json
uv run tools/eval/evaluate_physical_mel.py target/physical-reference \
  <before-worker> <after-worker> target/physical-eval

uv run tools/eval/piano_register.py target/piano-register prepare
uv run tools/eval/piano_register.py target/piano-register evaluate \
  <before-worker> <after-worker> target/piano-register/evaluation.json

uv run tools/eval/piano_character.py target/piano-character prepare
uv run tools/eval/piano_character.py target/piano-character compare \
  <before-worker> <after-worker> --json target/piano-character/compare.json
uv run tools/eval/piano_character.py target/piano-character score <worker> \
  --dials '{"77": 0}'

uv run tools/eval/fetch_clarinet_reference.py target/physical-next/clarinet-reference \
  --lock tools/eval/references/clarinet-notes.json
uv run tools/eval/clarinet_copy.py target/physical-next/clarinet-reference <after-worker> \
  target/physical-next/clarinet-validation.json --baseline <before-worker>

uv run tools/eval/fetch_folk_reference.py target/folk-physical/reference \
  --lock tools/eval/references/folk-notes.json
uv run tools/eval/folk_copy.py target/folk-physical/reference <after-worker> \
  target/folk-physical/dulcimer-validation.json --model hammered_dulcimer \
  --baseline <before-worker>
uv run tools/eval/folk_copy.py target/folk-physical/reference <after-worker> \
  target/folk-physical/whistle-validation.json --model tin_whistle \
  --baseline <before-worker>
uv run tools/eval/folk_tuning.py <after-worker> target/folk-physical/folk-tuning.json

uv run tools/eval/bass_slap.py fetch target/slap-reference
uv run tools/eval/bass_slap.py measure target/slap-reference <after-worker> \
  target/slap-reference/measure.json
uv run tools/eval/bass_slap.py fetch target/slap-reference --fret 3 --fret 8
uv run tools/eval/bass_slap.py measure target/slap-reference <after-worker> \
  target/slap-reference/measure-held-out.json --fret 3 --fret 8

uv run tools/eval/wind_profile.py fetch target/wind-reference
uv run tools/eval/wind_profile.py measure target/wind-reference <after-worker>
uv run tools/eval/timpani_profile.py fetch target/timpani-reference
uv run tools/eval/timpani_profile.py measure target/timpani-reference <after-worker>
uv run tools/eval/bow_profile.py measure target/physical-reference \n  <before-worker> <after-worker> --json target/bow-profile.json
# Fitting needs a worker built with --features physical-calibration.
uv run tools/eval/wind_profile.py fit target/wind-reference <calibration-worker> Oboe
```

Pin the recorded dependency versions for exact extraction of the Iowa cohort: NumPy 2.5.3,
SciPy 1.18.1, SoundFile 0.14.0. Its canonical note-manifest SHA-256 is
`878f66a719dd47400ad6246d9a23c8ecb09676c26837bbfa569993099b76c4bc`.
Manifest identity uses sorted, compact JSON encoded as UTF-8, independent of file line endings.
The reports record worker hashes, factory parameters and every per-note distance. A rebuilt
executable's hash depends on its toolchain and build path; compare PCM and metrics rather than
expecting an archived worker's hash.

```sh
uv run --with numpy --with scipy --with soundfile --with pytest pytest \
  tools/eval/test_physical_mel.py tools/eval/test_piano_register.py \
  tools/eval/test_piano_character.py \
  tools/eval/test_clarinet_copy.py tools/eval/test_fetch_clarinet_reference.py \
  tools/eval/test_fetch_folk_reference.py tools/eval/test_physical_ab.py \
  tools/eval/test_bass_slap.py
uv run --with ruff ruff check tools/eval
cargo test -p auris-synth --example physical_fit_render
```

The numeric tests reject silent/non-finite candidates, verify gain and polarity invariance,
detect changed pitch/harmonics/attack/decay, check extraction/tuning, read known decays and
onsets back from synthetic notes, and protect the fixed training/validation separation.

## Listening to two builds

`physical_phrases` saves three fixed, editable projects: piano chords and a line, guitar
picking and strumming, and an overlapping violin phrase with Legato on. Render each with the
`auris` CLI frozen before a change and with the one built after it, as `piano.wav`,
`guitar.wav` and `violin.wav` in a directory per build. `physical_ab.py` then lays the pairs
end to end, before then after, at one RMS with both peaks below 0.9, and writes the gains
beside the WAV, so that a change of level cannot pass for a change of tone.

```sh
cargo run --release -p auris-session --example physical_phrases -- target/phrases
mkdir -p target/phrases/before target/phrases/after
<before-auris> render target/phrases/piano/piano.auris -o target/phrases/before/piano.wav
<after-auris> render target/phrases/piano/piano.auris -o target/phrases/after/piano.wav
# The same for guitar and violin, then:
uv run tools/eval/physical_ab.py target/phrases/before target/phrases/after target/phrases/ab.wav
```
