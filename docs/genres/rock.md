# Genre: Rock and band

Guitars, bass and drums as a band: eight-beat drums, power chords, a riff that carries the identity as much as the vocal does, and a two-beat drive in the chorus at fast tempos.

## Score

- Tempo 110 to 180 BPM in 4/4; power ballads 66 to 80. Form: intro riff, verse, pre-chorus, chorus twice, a solo or bridge, a last chorus, the riff again as the outro.
- Harmony is mostly diatonic triads and power chords (`5`): I bVII IV, i bVI bVII, vi IV I V, with borrowed bVI and bVII in major keys. Chords change on the bar or the half bar; a chorus moves faster than the verse.
- Write the riff first: a one- or two-bar figure on the low strings, mostly roots and fifths with a passing note, repeated under the verse and returning between sections. The melody sits on chord tones with eighth-note drive; the chorus lifts and holds long notes over the band's eighths.
- Look up Motif repetition and development, Chorus lift and Section roles.

## Arrangement

- Two guitars on `auris.physical.electric_guitar`: one rhythm (`rock_rhythm_guitar`, power chords and palm-muted eighths), one for the riff, fills and the solo (`lead_guitar`). Bass (`finger_bass`) locks to the kick in root eighths. Drums: choose `Rock drum kit` via `search_instruments` (or `Tight pop kit` for fast punk/J-rock, never leaving the long-tailed overhead default untouched), with performance `pop_drums` and groove `basic-rock` or `eight-beat` — kick on one and three, snare on two and four, eighth hats in the verse, crash and open hats in the chorus. Use `set_instrument_params` (`cymbal_decay`, `kick_click`, `kick_tune`, `room`) if crashes still ring across fast phrases or the kick hides behind the guitars.
- Build by register and density: verse guitars muted and low, chorus open chords and the second guitar an octave up. Alternate short fills with a pickup, a slide or a gap before the next section. Straight feel: swing stays at 50.
- Each guitar gets `auris.fx.guitar_amp` when it is chosen: rhythm `drive_db` about 18 to 24 with `cabinet` 2 (closed), the lead 28 to 34, a clean verse part 0 to 6. A dry pickup is not a rock guitar. The bass stays dry or takes a little `auris.fx.tube`.
- Turn off `finger_noise` (`0`) with `set_instrument_params` on the physical electric guitars and bass so high-gain amps and dense rock mixes do not exaggerate string squeaks.
- For a wide chorus use a second rhythm take with its own expression seed or accents. Start around pan -0.55 and +0.55. Check `arrangement_shape` for matching takes in `guitar_doubles`. Leave space for the lead.
- Look up Sounds that need an insert, Kick and bass together and Fills and crashes at transitions.

## Mix

- Guitars wide (one each side), bass and kick centred, the lead or riff on top. Bright and dense: target -10 to -12 LUFS, -1 dBTP.
- For a denser rhythm tone, audition `auris.fx.body` into `auris.fx.distortion` (mode 0, drive around 10 dB) before the amp, then `auris.fx.compressor` (around 4:1, 10 ms attack, 120 ms release). Keep any room subtle. Match the pair's level against the amp-only take and check in mono. If the words or pick attacks disappear, reduce the drive or thin competing strings and synth before raising the faders.
- Effects: the guitar amps stay. High-pass the guitars (`auris.fx.eq` `hp_freq` 80 to 120 Hz) so the bass owns the low end; route the drums to a bus with `auris.fx.compressor` (`ratio` 3 to 4, `attack_ms` 10 to 30) for glue; one `auris.fx.reverb` room (`room_size` 0.3 to 0.5) on a return for drums and guitars, and `auris.fx.plate` or a quarter-note `auris.fx.delay` (`sync` 5) for the lead or the voice.
- Look up Choosing a space and Insert order.
