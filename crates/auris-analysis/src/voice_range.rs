//! Where a synthesised singing voice actually sings, read from a probe of held notes.
//!
//! A voice is asked for one held note on every semitone of a wide span, once per probe vowel,
//! and each note is measured by [`crate::pitch::recording_pitch`]. Two things go wrong at the
//! edges of a voice, and they are told apart because they need different answers:
//!
//! * **The pitch leaves the note.** A model that turns a score into a pitch curve was trained on
//!   some range and invents the rest: measured on the VOICEVOX singing model, notes below E3
//!   came out fifteen to forty semitones *sharp*, and notes above G5 an octave or more flat.
//!   Nothing after that model can repair it, so the span where the pitch holds is the
//!   [`VoiceRange::usable`] one: a note outside it does not sound as written.
//! * **The voice frays while the pitch holds.** A decoder handed a pitch it rarely saw keeps
//!   the pitch but loses the periodicity — breathy, creaky, or a voicing that comes and goes.
//!   On the same engine, two of nineteen styles lost the bottom four semitones this way on あ
//!   and kept them on い. The span inside the usable one where the voice stays clean is
//!   [`VoiceRange::comfortable`]: where a melody should live.
//!
//! The pitch is judged *without* folding octaves, unlike the music linter's pitch rule: an
//! octave error is a note the listener hears in the wrong place, which is exactly what a range
//! is for. It is judged from [`NotePitch::best_hz`], not from the voiced pitch: a breathy voice
//! at the right pitch never clears YIN's threshold, and counting it out of tune put the bottom
//! of seven VOICEVOX styles a fourth too high.
//!
//! Clean is judged against the voice itself. Synthesised voices differ in how breathy they are
//! everywhere — a whispering style read 0.37 across its whole range where the clearest read
//! 0.02 — and a fixed limit on aperiodicity measures that character instead of a register. So a
//! note is clean when every probe vowel stays near the voice's own median across its usable
//! range ([`clean_limit`]). On VOICEVOX this put the fraying bottom of most female styles at
//! G3 to B3, and found the male styles clean down to E3 and fraying at G5.

use crate::pitch::NotePitch;

/// How far a probe note's pitch may sit from its written pitch and still count as that note:
/// a quarter tone, the music linter's own tolerance.
pub const IN_TUNE_CENTS: f32 = 50.0;
/// Aperiodicity at or under which a note is clean whatever the voice: the clean synthesised
/// voices measured read 0.01 to 0.10 through their middles.
pub const CLEAN_FLOOR: f32 = 0.12;
/// How far above its own median a note may read and still be clean, added and multiplied: the
/// wider of the two wins.
pub const CLEAN_MARGIN: (f32, f32) = (0.06, 2.0);

/// One probed pitch: the written note and what each probe vowel measured on it.
#[derive(Clone, Debug, PartialEq)]
pub struct ProbeNote {
    /// The written MIDI note.
    pub pitch: u8,
    /// One reading per probe vowel, in any order.
    pub readings: Vec<NotePitch>,
}

/// Where a voice sings, in MIDI notes, inclusive at both ends.
#[derive(Copy, Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct VoiceRange {
    /// The longest span of probed pitches the voice sings in tune; `None` when none were.
    pub usable: Option<(u8, u8)>,
    /// The part of [`Self::usable`] between its lowest and highest clean note: every probe
    /// vowel near the voice's own roughness ([`clean_limit`]).
    pub comfortable: Option<(u8, u8)>,
}

/// Whether one reading sounds as its written pitch.
fn in_tune(reading: &NotePitch, pitch: u8) -> bool {
    let written = 440.0 * 2f32.powf((f32::from(pitch) - 69.0) / 12.0);
    reading
        .best_hz
        .is_some_and(|hz| (1200.0 * (hz / written).log2()).abs() <= IN_TUNE_CENTS)
}

/// Whether at least two thirds of a note's readings sound as its written pitch.
fn mostly_in_tune(note: &ProbeNote) -> bool {
    let passed = note
        .readings
        .iter()
        .filter(|reading| in_tune(reading, note.pitch))
        .count();
    !note.readings.is_empty() && passed * 3 >= note.readings.len() * 2
}

/// A note's roughest reading: clean means clean on every vowel.
fn roughness(note: &ProbeNote) -> f32 {
    note.readings
        .iter()
        .map(|reading| reading.aperiodicity)
        .fold(0.0, f32::max)
}

/// The roughness a note of a voice may reach and still be clean, from the median roughness of
/// the voice's usable notes.
pub fn clean_limit(median: f32) -> f32 {
    CLEAN_FLOOR
        .max(median + CLEAN_MARGIN.0)
        .max(median * CLEAN_MARGIN.1)
}

/// Reads a voice's usable and comfortable range from its probe notes.
///
/// The usable range is the longest run of semitones whose notes mostly sound in tune. One
/// failing semitone between two passing ones does not break the run: a single wavering note
/// in the middle of a voice is a take, not a boundary. The comfortable range then trims the
/// usable one from both ends to its outermost clean notes that have a clean neighbour inside
/// them, so that one lucky note below a fraying register does not extend it.
pub fn estimate(notes: &[ProbeNote]) -> VoiceRange {
    let mut notes: Vec<&ProbeNote> = notes.iter().collect();
    notes.sort_by_key(|note| note.pitch);
    notes.dedup_by_key(|note| note.pitch);
    let tuned: Vec<bool> = notes.iter().copied().map(mostly_in_tune).collect();
    let passes = |index: usize| {
        tuned[index]
            || (index > 0
                && index + 1 < notes.len()
                && tuned[index - 1]
                && tuned[index + 1]
                && notes[index].pitch == notes[index - 1].pitch + 1
                && notes[index + 1].pitch == notes[index].pitch + 1)
    };
    let mut best: Option<(usize, usize)> = None;
    let mut start: Option<usize> = None;
    for index in 0..=notes.len() {
        let continues = index < notes.len()
            && passes(index)
            && start.is_none_or(|_| notes[index].pitch == notes[index - 1].pitch + 1);
        match (continues, start) {
            (true, None) => start = Some(index),
            (true, Some(_)) => {}
            (false, Some(from)) => {
                let length = index - from;
                if best.is_none_or(|(a, b)| length > b - a + 1) {
                    best = Some((from, index - 1));
                }
                start = (index < notes.len() && passes(index)).then_some(index);
            }
            (false, None) => {}
        }
    }
    let Some((low, high)) = best else {
        return VoiceRange {
            usable: None,
            comfortable: None,
        };
    };
    let span = &notes[low..=high];
    let rough: Vec<f32> = span.iter().copied().map(roughness).collect();
    let limit = {
        let mut sorted = rough.clone();
        sorted.sort_by(f32::total_cmp);
        clean_limit(sorted[sorted.len() / 2])
    };
    // An edge is a clean note with a clean note inside it: one lucky note at the bottom of a
    // fraying register is not where the register starts.
    let clean = |index: usize| rough.get(index).is_some_and(|value| *value <= limit);
    let first = (0..rough.len()).find(|&i| clean(i) && (clean(i + 1) || rough.len() == 1));
    let last = (0..rough.len())
        .rev()
        .find(|&i| clean(i) && ((i > 0 && clean(i - 1)) || rough.len() == 1));
    VoiceRange {
        usable: Some((span[0].pitch, span[span.len() - 1].pitch)),
        comfortable: first
            .zip(last)
            .map(|(first, last)| (span[first].pitch, span[last].pitch)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hz(pitch: u8, cents: f32) -> f32 {
        440.0 * 2f32.powf((f32::from(pitch) - 69.0) / 12.0 + cents / 1200.0)
    }

    fn reading(pitch: u8, cents: f32, voiced: f32, aperiodicity: f32) -> NotePitch {
        NotePitch {
            voiced,
            hz: (voiced > 0.0).then(|| hz(pitch, cents)),
            aperiodicity,
            best_hz: (aperiodicity < 1.0).then(|| hz(pitch, cents)),
        }
    }

    /// A probe of `low..=high` where `each(pitch)` gives the three vowels' readings.
    fn probe(low: u8, high: u8, each: impl Fn(u8) -> [NotePitch; 3]) -> Vec<ProbeNote> {
        (low..=high)
            .map(|pitch| ProbeNote {
                pitch,
                readings: each(pitch).to_vec(),
            })
            .collect()
    }

    #[test]
    fn a_pitch_model_that_runs_away_outside_its_range_bounds_the_usable_range() {
        // The VOICEVOX shape: in tune from E3 to G5, wildly sharp below, an octave flat above.
        let notes = probe(36, 84, |pitch| {
            let cents = match pitch {
                ..52 => 2400.0,
                80.. => -1200.0,
                _ => 10.0,
            };
            [reading(pitch, cents, 1.0, 0.03); 3]
        });
        let range = estimate(&notes);
        assert_eq!(range.usable, Some((52, 79)));
        assert_eq!(range.comfortable, Some((52, 79)));
    }

    #[test]
    fn a_voice_that_frays_at_the_bottom_is_comfortable_only_above_it() {
        // In tune everywhere, but rough below A3 on one vowel: usable, not comfortable. This is
        // the shape most VOICEVOX styles showed, the bottom fraying on あ and holding on い. The
        // rough notes have no voiced pitch at all, and their best one is still in tune.
        let notes = probe(52, 79, |pitch| {
            let (voiced, rough) = if pitch < 57 { (0.0, 0.3) } else { (1.0, 0.04) };
            [
                reading(pitch, 5.0, voiced, rough),
                reading(pitch, -5.0, 1.0, 0.03),
                reading(pitch, 0.0, 1.0, 0.02),
            ]
        });
        let range = estimate(&notes);
        assert_eq!(range.usable, Some((52, 79)));
        assert_eq!(range.comfortable, Some((57, 79)));
    }

    #[test]
    fn a_voice_breathy_everywhere_is_judged_against_itself() {
        // A whispering style: rough on every note, and rougher still at the bottom.
        let notes = probe(52, 79, |pitch| {
            let rough = if pitch < 55 { 0.9 } else { 0.37 };
            [reading(pitch, 0.0, 0.0, rough); 3]
        });
        let range = estimate(&notes);
        assert_eq!(range.usable, Some((52, 79)));
        assert_eq!(range.comfortable, Some((55, 79)));
        assert!((clean_limit(0.37) - 0.74).abs() < 1e-6);
        assert_eq!(clean_limit(0.02), CLEAN_FLOOR);
    }

    #[test]
    fn one_clean_note_below_a_fraying_register_does_not_extend_it() {
        let notes = probe(52, 79, |pitch| {
            let rough = match pitch {
                52 => 0.03,
                53..57 => 0.3,
                _ => 0.04,
            };
            [reading(pitch, 0.0, 1.0, rough); 3]
        });
        assert_eq!(estimate(&notes).comfortable, Some((57, 79)));
    }

    #[test]
    fn one_vowel_failing_does_not_move_the_edge_but_two_do() {
        let notes = probe(50, 70, |pitch| {
            let off = |fails: bool| reading(pitch, if fails { 700.0 } else { 0.0 }, 1.0, 0.03);
            [off(pitch < 52), off(pitch < 55), off(false)]
        });
        assert_eq!(estimate(&notes).usable, Some((52, 70)));
    }

    #[test]
    fn a_single_wavering_note_inside_the_voice_is_bridged_but_two_are_a_gap() {
        let wavering = |bad: &'static [u8]| {
            probe(48, 72, move |pitch| {
                let cents = if bad.contains(&pitch) { 80.0 } else { 0.0 };
                [reading(pitch, cents, 1.0, 0.03); 3]
            })
        };
        assert_eq!(estimate(&wavering(&[60])).usable, Some((48, 72)));
        // Two in a row split the voice, and the longer side wins.
        assert_eq!(estimate(&wavering(&[56, 57])).usable, Some((58, 72)));
    }

    #[test]
    fn an_octave_error_is_out_of_tune_and_silence_is_nothing() {
        let notes = probe(60, 72, |pitch| [reading(pitch, 1200.0, 1.0, 0.02); 3]);
        assert_eq!(estimate(&notes).usable, None);
        let notes = probe(60, 72, |pitch| [reading(pitch, 0.0, 0.0, 1.0); 3]);
        assert_eq!(
            estimate(&notes),
            VoiceRange {
                usable: None,
                comfortable: None
            }
        );
    }

    #[test]
    fn notes_arrive_in_any_order() {
        let mut notes = probe(55, 75, |pitch| [reading(pitch, 0.0, 1.0, 0.02); 3]);
        notes.reverse();
        assert_eq!(estimate(&notes).usable, Some((55, 75)));
    }
}
