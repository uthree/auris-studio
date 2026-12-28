//! Tempo labels shared by the desktop and touch rulers.

use auris_session::prelude::TempoPoint;

/// What the ruler writes at a tempo change: its BPM, and an arrow when it glides to the next.
pub fn tempo_mark(tempo: &[TempoPoint], index: usize) -> String {
    let change = &tempo[index];
    match change.ramp && index + 1 < tempo.len() {
        true => format!("{} →", format_bpm(change.bpm)),
        false => format_bpm(change.bpm),
    }
}

/// A BPM written the way a musician says it: whole numbers bare, anything else to one place.
pub fn format_bpm(bpm: f64) -> String {
    if (bpm - bpm.round()).abs() < 0.005 {
        format!("{bpm:.0}")
    } else {
        format!("{bpm:.1}")
    }
}

#[cfg(test)]
mod tempo_mark_tests {
    use super::*;
    use auris_session::prelude::{TempoMap, Ticks};

    #[test]
    fn a_gliding_change_reads_with_an_arrow_and_a_last_one_without() {
        let mut map = TempoMap::constant(120.0);
        map.set_point(Ticks(3840), 90.0);
        map.set_ramp(Ticks::ZERO, true);
        map.set_ramp(Ticks(3840), true);
        let points = map.points();
        assert_eq!(tempo_mark(points, 0), "120 →");
        assert_eq!(tempo_mark(points, 1), "90");
    }
}
