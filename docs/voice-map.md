# Voice map

[日本語](voice-map.ja.md)

**Find Voices** places every installed singing voice by how it sounds, the way
[Find Sounds](timbre-map.md) places instruments. Open it from the top of the library, from
**Track → Find Voices**, or from a singer track's voice menu. Each speaker of each voice on the
shelf (every VOICEVOX style, every speaker of a DiffSinger or LeapSinger voice) is one point.

## What is measured

Each speaker sings the same short probe through the path a song is sung with: the syllables
あ い う え お ら さ on G3, C4 and G4, 0.6 seconds each with a short silence before every note,
about seventeen seconds in all. Every voice sings the same pitches, so two voices are compared
under one condition. Where a voice is comfortable is a separate measurement, the
[measured range](singing-backends.md#measured-range), and the window shows it when one has been taken.

The steady middle of every note is read for twelve MFCCs, spectral tilt, spectral centroid,
aperiodicity and the voiced share. All of them together decide the groups (colours) and the
"similar voices" distances. The three map axes are fixed scales, so installing another voice
does not move the ones already placed:

* **Brightness**, from the spectral tilt (energy above 1 kHz against below): −24 dB is the
  dark end and +6 dB the bright end.
* **Breathiness**, from the aperiodicity of the voiced part.
* **Depth**, from how far the vocal tract is stretched against a reference: the harmonic
  envelope of the vowels sung at G3 and C4 is warped onto a frozen template, and a longer
  tract (a lower, deeper voice) sits higher. A child-like voice comes out light, a male voice
  deep.

A probe costs about one synthesis per speaker, so the readings are kept in
`voice_timbres.json` in the configuration directory, beside the range book. Each entry is
stamped with the voice entry file's size and modification time. Opening the map again reads
the book and opens no voice whose speakers are all in it. A changed voice file, or
**Rescan Voices**, sings them again. The first scan says how many speakers it is singing while
it runs; Cancel, Close and Escape stop it.

## Using the window

The three columns follow Find Sounds:

* **The map.** Hover a point for its name and group, click it to hear it, and turn the map by
  dragging, with the view presets, or with the rotation buttons. The legend names each group
  after the voice nearest its centre.
* **Voices.** The list narrows by a target on each axis (Any, low, middle, high) and is ranked by
  distance from the targets. **Find Similar Voices** narrows it to the twelve voices nearest the
  selected one in the full measurement, until its chip is removed.
* **The selected voice.** Its voice entry, group, axis readings and measured range, an audition
  keyboard (C4–C5), **Use on Singer Track** and **Find Similar Voices**.

Choosing a voice plays its middle-C phrase from the scan at once when this scan sang it.
Another pitch, or a voice read from the book, is sung on a worker first. Auditions are matched
to the instrument map's level and go straight to the output.

Browsing, narrowing and audition do not change the document. **Use on Singer Track** points the
selected singer track (or the only one) at that voice and speaker, through the same voice load
the library's rows use. It is one undoable step, and the window stays open for further
comparison.

## The agent's `search_voices`

The agent reads the same book through `search_voices`: targets on the three axes, a voice to
resemble, and a melody span, which is checked against each speaker's measured range. It returns
speakers ranked by distance, with their groups and nearest neighbours. A scan in either place
makes the other one fast. The command line's `auris voice-map [--rescan]` prints the same map.

## Limits

* The probe sings Japanese syllables. A voice built for another language is still placed, but
  its vowels are read as the probe wrote them.
* VOICEVOX synthesis is not bit-identical from one run to the next. Two runs of one speaker land
  about a sixth of the distance to its nearest other speaker apart, measured on the 18 styles of
  VOICEVOX 0.26.2 on 2026-12-14.
* The axes describe the sound, not suitability for a song. Groups and distances are only as
  stable as the installed set: a group id holds within one map.
* One map holds up to 1,024 speakers; the status bar says when some were left out.
