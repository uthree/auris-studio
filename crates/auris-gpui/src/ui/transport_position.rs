//! Bar and beat notation shared by the desktop transport and mobile timing editor.

use auris_session::prelude::{Project, SignatureMap, TICKS_PER_QUARTER, Ticks, TimeSignature};

/// Musical context at the cursor, including tempo ramps and changes of key.
pub(super) struct PlayheadContext {
    pub(super) bpm: f64,
    pub(super) signature: TimeSignature,
    pub(super) chord: String,
    pub(super) degree: Option<u8>,
}

pub(super) fn playhead_context(project: &Project, at: Ticks) -> PlayheadContext {
    let numeral = project.harmony.chords.numeral_at(at);
    PlayheadContext {
        bpm: project.tempo_map.bpm_at(at),
        signature: project.signatures.signature_at(at),
        chord: numeral
            .map(|n| n.name_in(project.harmony.keys.key_at(at)))
            .unwrap_or_else(|| "—".to_owned()),
        degree: numeral.map(|n| n.degree),
    }
}

/// Prefer held MIDI notes only for display, leaving the stored song chord intact.
pub(super) fn displayed_chord<T>(
    song: (String, T),
    live: Option<String>,
    accent: T,
) -> (String, T) {
    live.map_or(song, |name| (name, accent))
}

#[test]
fn releasing_midi_notes_restores_the_song_chord_and_its_style() {
    let song = ("F".to_owned(), 4);
    assert_eq!(
        displayed_chord(song.clone(), Some("Em".to_owned()), 9),
        ("Em".to_owned(), 9)
    );
    assert_eq!(displayed_chord(song.clone(), None, 9), song);
}

pub(super) const POSITION_UNIT: i64 = TICKS_PER_QUARTER / 96;

/// The playhead position as the readout writes it: bar, beat and hundredth, counting from one.
///
/// Nothing about the tempo comes into it. Bars are a function of the meter alone — the tempo map
/// decides how long a bar *lasts*, never where it *is* — and this used to be asked of the tempo
/// map anyway, which was the wrong object holding the right arithmetic.
pub fn format_position(at: Ticks, signatures: &SignatureMap) -> String {
    let (bar, beat, tick) = signatures.bar_beat_at(at);
    format!("{bar}.{beat}.{:03}", tick / POSITION_UNIT)
}

/// Reads a position back out of what [`format_position`] wrote.
///
/// Forgiving about how much of it is there — `17` is the top of bar seventeen and `17.3` is its
/// third beat — because the trailing fields are almost always zero and typing `.1.000` every time
/// is the sort of thing that makes people go back to the wheel. Strict about the rest: a beat past
/// the end of its bar is a typo rather than a way of writing the next bar, and answering it by
/// silently jumping somewhere else would be worse than saying no.
pub fn parse_position(text: &str, signatures: &SignatureMap) -> Option<Ticks> {
    let mut fields = text
        .split(['.', ':', '|', ' '])
        .filter(|field| !field.is_empty());
    let bar: i64 = fields.next()?.trim().parse().ok()?;
    let beat: i64 = fields
        .next()
        .map_or(Ok(1), |field| field.trim().parse())
        .ok()?;
    let unit: i64 = fields
        .next()
        .map_or(Ok(0), |field| field.trim().parse())
        .ok()?;
    if fields.next().is_some() {
        return None;
    }

    // Refused before the bar is looked up, because the bar is the one field with no upper bound:
    // sixteen typed nines is a number no timeline reaches, and `bar_start` would spend the whole
    // map walking towards it and overflow at the end. A bar past any song is a typo like any
    // other. The limit is generous — a thousand hours at 120 BPM.
    const BARS: std::ops::RangeInclusive<i64> = 1..=1_000_000;
    if !BARS.contains(&bar) {
        return None;
    }
    // Which meter the beat is checked against is the meter *of that bar*: `2.4` is a typo in 3/4
    // and a position in 4/4, and after a change the answer differs from bar to bar.
    let start = signatures.bar_start(bar as u32);
    let signature = signatures.signature_at(start);
    let beats_per_bar = i64::from(signature.numerator.max(1));
    let ticks_per_beat = signature.ticks_per_beat().raw().max(1);
    let units_per_beat = ticks_per_beat / POSITION_UNIT.max(1);
    if !(1..=beats_per_bar).contains(&beat) || !(0..units_per_beat).contains(&unit) {
        return None;
    }
    Some(start + Ticks((beat - 1) * ticks_per_beat + unit * POSITION_UNIT))
}

#[test]
fn playhead_context_reads_the_current_stretch_and_chord_gaps() {
    use auris_session::prelude::Numeral;
    let mut project = Project::new("Transport", 48_000.);
    let bar = project.signatures.bar_start(2);
    project.tempo_map.set_point(Ticks::ZERO, 100.);
    project.tempo_map.set_point(bar, 82.5);
    project.signatures.set_point(bar, TimeSignature::new(7, 8));
    let numeral = Numeral::parse("IV").unwrap();
    project.harmony.chords.set_point(bar, Some(numeral));
    project.harmony.chords.set_point(bar + Ticks::QUARTER, None);
    let before = playhead_context(&project, bar - Ticks(1));
    assert_eq!(before.bpm, 100.);
    assert_eq!(before.signature, TimeSignature::new(4, 4));
    let active = playhead_context(&project, bar);
    assert_eq!(active.bpm, 82.5);
    assert_eq!(active.signature, TimeSignature::new(7, 8));
    assert_eq!(
        active.chord,
        numeral.name_in(project.harmony.keys.key_at(bar))
    );
    assert_eq!(active.degree, Some(numeral.degree));
    let rest = playhead_context(&project, bar + Ticks::QUARTER);
    assert_eq!(rest.chord, "—");
    assert!(rest.degree.is_none());

    project.tempo_map.set_ramp(Ticks::ZERO, true);
    let halfway = Ticks(bar.raw() / 2);
    assert!((playhead_context(&project, halfway).bpm - 91.25).abs() < 1e-9);
    let key = auris_session::prelude::MusicalKey::parse("D").unwrap();
    project.harmony.keys.set_point(bar, key);
    assert_eq!(playhead_context(&project, bar).chord, numeral.name_in(key));
}
