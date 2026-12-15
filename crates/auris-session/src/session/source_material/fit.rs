//! How well two stretches of music would sound at once: what a mashup is chosen by.
//!
//! Laying one song's vocal over another's backing works when the two agree bar by bar — the same
//! chord, or chords sharing most of their notes — after the vocal has been moved into the
//! backing's key, and when the tempo the vocal will be sung at is not far from the one it was
//! written for. Those are numbers, so they are measured here rather than left to a model's
//! memory of two songs: every transposition within a tritone is tried against the written
//! chords, and the tempo and meter of both are reported beside them.
//!
//! It reads the written harmony, not the notes. A song whose chords were never written has
//! nothing to compare, and the answer says so.

use auris_core::theory::chord::Chord;
use auris_core::theory::key::Key;
use auris_core::{Project, Ticks};
use serde_json::{Value, json};

/// The most bars compared, and listed.
const MAX_BARS: u32 = 64;
/// Tempo changes above this fraction are reported as audible.
const NOTICEABLE_TEMPO: f64 = 0.08;

/// One stretch of one song.
pub(super) struct Stretch<'a> {
    pub project: &'a Project,
    pub from: Ticks,
    pub to: Ticks,
}

impl Stretch<'_> {
    fn bars(&self) -> u32 {
        let signatures = &self.project.signatures;
        signatures.bar_of(self.to - Ticks(1)) + 1 - signatures.bar_of(self.from)
    }

    fn chord(&self, bar: u32) -> Option<Chord> {
        let signatures = &self.project.signatures;
        let at = signatures.bar_start(signatures.bar_of(self.from) + bar);
        self.project.harmony.chord_at(at)
    }

    fn key(&self) -> Key {
        self.project.harmony.key_at(self.from)
    }
}

/// The semitones within a tritone that move `from`'s tonic onto `to`'s, by way of the relative
/// key when one is major and the other minor.
pub(super) fn key_shift(from: Key, to: Key) -> i32 {
    let target = match from.is_minor() == to.is_minor() {
        true => to,
        false => to.relative(),
    };
    let up = (target.tonic.semitones() - from.tonic.semitones()).rem_euclid(12);
    // -6..=5, the range every transposition is tried over, so the two answers can agree.
    if up >= 6 { up - 12 } else { up }
}

/// How many notes two chords share, out of the notes either holds.
fn agreement(a: Chord, b: Chord) -> f64 {
    let a: Vec<_> = a.classes();
    let b: Vec<_> = b.classes();
    let shared = a.iter().filter(|class| b.contains(class)).count();
    let all = a.len() + b.iter().filter(|class| !a.contains(class)).count();
    match all {
        0 => 0.0,
        _ => shared as f64 / all as f64,
    }
}

/// Mean agreement over the bars both stretches have chords in, with `shift` applied to the
/// first, and how many bars that was.
fn agreement_at(over: &Stretch, under: &Stretch, shift: i32) -> (f64, u32) {
    let bars = over.bars().min(under.bars()).min(MAX_BARS);
    let mut total = 0.0;
    let mut counted = 0;
    for bar in 0..bars {
        if let (Some(a), Some(b)) = (over.chord(bar), under.chord(bar)) {
            total += agreement(a.transposed(shift), b);
            counted += 1;
        }
    }
    match counted {
        0 => (0.0, 0),
        _ => (total / f64::from(counted), counted),
    }
}

fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// How `over` would sit on `under`, bar against bar from both starts.
pub(super) fn fit(over: &Stretch, under: &Stretch) -> Value {
    let by_key = key_shift(over.key(), under.key());
    let mut shifts: Vec<(i32, f64, u32)> = (-6..=5)
        .map(|shift| {
            let (score, bars) = agreement_at(over, under, shift);
            (shift, score, bars)
        })
        .collect();
    shifts.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.abs().cmp(&b.0.abs())));
    let compared = shifts.first().map_or(0, |best| best.2);
    let (at_key, _) = agreement_at(over, under, by_key);

    let bars = over.bars().min(under.bars()).min(MAX_BARS);
    let best = shifts.first().map_or(by_key, |best| best.0);
    let per_bar: Vec<Value> = (0..bars)
        .map(|bar| {
            let a = over.chord(bar).map(|chord| chord.transposed(best));
            let b = under.chord(bar);
            json!({
                "bar": bar + 1,
                "over": a.map(|chord| chord.name_in(under.key())),
                "under": b.map(|chord| chord.name_in(under.key())),
                "agreement": a.zip(b).map(|(a, b)| round(agreement(a, b))),
            })
        })
        .collect();

    let bpm_over = over.project.tempo_map.bpm_at(over.from);
    let bpm_under = under.project.tempo_map.bpm_at(under.from);
    let change = bpm_under / bpm_over - 1.0;
    let meter_over = over.project.signatures.signature_at(over.from);
    let meter_under = under.project.signatures.signature_at(under.from);

    json!({
        "over": {"key": over.key().to_text(), "bpm": round(bpm_over), "meter": meter_over.to_string(), "bars": over.bars()},
        "under": {"key": under.key().to_text(), "bpm": round(bpm_under), "meter": meter_under.to_string(), "bars": under.bars()},
        "transpose_by_key": by_key,
        "agreement_at_key": round(at_key),
        "best_transpositions": shifts.iter().take(3).map(|(shift, score, _)| json!({"transpose": shift, "agreement": round(*score)})).collect::<Vec<_>>(),
        "bars_with_chords_compared": compared,
        "per_bar": per_bar,
        "tempo_change_percent": round(change * 100.0),
        "tempo_noticeable": change.abs() > NOTICEABLE_TEMPO,
        "meters_match": meter_over == meter_under,
        "note": if compared == 0 {
            "No bar has written chords in both; agreement cannot be measured. Write or recognise the harmony first."
        } else {
            "Agreement is the share of chord tones both bars hold after transposing the over part (1 identical, 0 none). It reads written chords only, from both starts; it is not a listening result."
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::theory::numeral::Numeral;

    fn song(key: &str, numerals: &[&str], bpm: f64) -> Project {
        let mut project = Project::new("Song", 48_000.0);
        project.set_bpm(bpm);
        project.harmony.keys.set_initial(Key::parse(key).unwrap());
        for (bar, numeral) in numerals.iter().enumerate() {
            project.harmony.chords.set_point(
                Ticks(3840 * bar as i64),
                Some(Numeral::parse(numeral).unwrap()),
            );
        }
        project
    }

    fn whole(project: &Project, bars: i64) -> Stretch<'_> {
        Stretch {
            project,
            from: Ticks::ZERO,
            to: Ticks(3840 * bars),
        }
    }

    #[test]
    fn the_same_progression_a_tone_apart_agrees_fully_once_moved_into_the_key() {
        let vocal = song("D major", &["I", "V", "vi", "IV"], 90.0);
        let backing = song("C major", &["I", "V", "vi", "IV"], 99.0);
        let fit = fit(&whole(&vocal, 4), &whole(&backing, 4));
        assert_eq!(fit["transpose_by_key"], -2);
        assert_eq!(fit["agreement_at_key"], 1.0);
        assert_eq!(fit["best_transpositions"][0]["transpose"], -2);
        assert_eq!(fit["per_bar"][1]["over"], "G");
        assert_eq!(fit["tempo_change_percent"], 10.0);
        assert_eq!(fit["tempo_noticeable"], true);
    }

    #[test]
    fn a_minor_key_is_moved_onto_the_relative_of_a_major_one() {
        assert_eq!(
            key_shift(
                Key::parse("B minor").unwrap(),
                Key::parse("C major").unwrap()
            ),
            -2,
            "B minor onto A minor, C major's relative"
        );
        assert_eq!(
            key_shift(
                Key::parse("F# major").unwrap(),
                Key::parse("C major").unwrap()
            ),
            -6
        );
    }

    #[test]
    fn songs_without_written_chords_say_so() {
        let empty = Project::new("Empty", 48_000.0);
        let fit = fit(&whole(&empty, 4), &whole(&empty, 4));
        assert_eq!(fit["bars_with_chords_compared"], 0);
        assert!(fit["note"].as_str().unwrap().contains("cannot be measured"));
    }
}
