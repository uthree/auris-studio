//! Fixed note divisions for piano-roll grid controls on desktop and mobile.

use auris_session::{
    PianoRollGrid,
    prelude::{TICKS_PER_QUARTER, Ticks},
};

use PianoRollGrid::*;

const WHOLE_TICKS: i64 = 4 * TICKS_PER_QUARTER;

pub(super) const NOTE_GRIDS: [(PianoRollGrid, &str, Ticks); 14] = [
    (Whole, "1/1", Ticks(WHOLE_TICKS)),
    (Half, "1/2", Ticks(WHOLE_TICKS / 2)),
    (Quarter, "1/4", Ticks(WHOLE_TICKS / 4)),
    (Eighth, "1/8", Ticks(WHOLE_TICKS / 8)),
    (Sixteenth, "1/16", Ticks(WHOLE_TICKS / 16)),
    (ThirtySecond, "1/32", Ticks(WHOLE_TICKS / 32)),
    (SixtyFourth, "1/64", Ticks(WHOLE_TICKS / 64)),
    (WholeTriplet, "1/1 T", Ticks(WHOLE_TICKS * 2 / 3)),
    (HalfTriplet, "1/2 T", Ticks(WHOLE_TICKS / 3)),
    (QuarterTriplet, "1/4 T", Ticks(WHOLE_TICKS / 6)),
    (EighthTriplet, "1/8 T", Ticks(WHOLE_TICKS / 12)),
    (SixteenthTriplet, "1/16 T", Ticks(WHOLE_TICKS / 24)),
    (ThirtySecondTriplet, "1/32 T", Ticks(WHOLE_TICKS / 48)),
    (SixtyFourthTriplet, "1/64 T", Ticks(WHOLE_TICKS / 96)),
];

pub(super) fn fixed_note_grid(choice: PianoRollGrid) -> Option<(&'static str, Ticks)> {
    NOTE_GRIDS
        .iter()
        .find(|(grid, _, _)| *grid == choice)
        .map(|(_, label, step)| (*label, *step))
}
