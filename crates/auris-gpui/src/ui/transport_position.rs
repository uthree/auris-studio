//! Bar and beat notation shared by the desktop transport and mobile timing editor.

use auris_session::prelude::{SignatureMap, TICKS_PER_QUARTER, Ticks};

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
