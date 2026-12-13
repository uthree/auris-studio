//! Note divisions and zoom-dependent spacing for piano-roll grid controls on desktop and mobile.

use auris_session::{
    PianoRollGrid,
    prelude::{TICKS_PER_QUARTER, Ticks},
};

use super::time_axis::TimelineView;
#[cfg(target_os = "android")]
use crate::gpui;
use PianoRollGrid::*;
use auris_i18n::{Key, Language};
use auris_session::prelude::TimeSignature;
use gpui::px;

/// Grid divisions offered in the transport bar, as a fraction of a quarter note.
///
/// The command palette offers the same seven, so that typing `1/16` reaches the grid the button
/// cycles to. One list, or the two would drift.
pub(crate) const GRID_CHOICES: [(&str, i64); 7] = [
    ("1/1", TICKS_PER_QUARTER * 4),
    ("1/2", TICKS_PER_QUARTER * 2),
    ("1/4", TICKS_PER_QUARTER),
    ("1/8", TICKS_PER_QUARTER / 2),
    ("1/16", TICKS_PER_QUARTER / 4),
    ("1/32", TICKS_PER_QUARTER / 8),
    // Off. A tick is the finest position the document can hold, so snapping to one is not
    // snapping — and `Key::GridFree` has labelled this state since the button was written, for
    // a value the cycle could never reach.
    (GRID_OFF_LABEL, 1),
];

/// The non-numeric choice takes its label from the current language.
pub(super) const GRID_OFF_LABEL: &str = "";

pub(super) fn next_grid(current: i64) -> i64 {
    let index = GRID_CHOICES
        .iter()
        .position(|(_, ticks)| *ticks == current)
        .unwrap_or(2);
    GRID_CHOICES[(index + 1) % GRID_CHOICES.len()].1
}

pub(super) fn grid_label_for(current: i64, free: &'static str) -> &'static str {
    GRID_CHOICES
        .iter()
        .find(|(_, ticks)| *ticks == current)
        .map(|(label, _)| *label)
        .filter(|label| *label != GRID_OFF_LABEL)
        .unwrap_or(free)
}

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

pub(super) fn grid_label(choice: PianoRollGrid, language: Language) -> &'static str {
    let key = match choice {
        PianoRollGrid::Smart => Key::SnapSmart,
        PianoRollGrid::Bar => Key::SnapBar,
        PianoRollGrid::Beat => Key::SnapBeat,
        PianoRollGrid::Division => Key::SnapDivision,
        PianoRollGrid::Off => Key::GridFree,
        _ => return fixed_note_grid(choice).map_or("", |(label, _)| label),
    };
    key.get(language)
}

/// Grid spacing for both editing and drawing, including signature-aware bars and beats.
pub(crate) fn grid_step(
    view: &TimelineView,
    signature: TimeSignature,
    choice: PianoRollGrid,
    division: Ticks,
) -> Ticks {
    let whole = TICKS_PER_QUARTER * 4;
    match choice {
        Smart => [256, 128, 64, 32, 16, 8, 4, 2, 1]
            .into_iter()
            .map(|denominator| Ticks(whole / denominator))
            .find(|step| step.raw() as f32 * view.pixels_per_tick() >= 7.0)
            .unwrap_or_else(|| view.grid_step(signature, px(7.0))),
        Bar => signature.ticks_per_bar(),
        Beat => signature.ticks_per_beat(),
        Division => division.max(Ticks(1)),
        Off => Ticks(1),
        _ => fixed_note_grid(choice).expect("fixed note division").1,
    }
}

/// A song-relative snap grid. Its origin follows the current time-signature segment.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NoteSnap {
    /// Distance between adjacent grid positions; one tick means free editing.
    pub(crate) grid: Ticks,
    /// Song position from which grid positions are counted.
    pub(crate) origin: Ticks,
    /// Whether edits preserve the original edge's offset from the grid.
    pub(crate) relative: bool,
}

impl NoteSnap {
    /// An absolute song position on the grid, used when creating a note.
    pub(crate) fn position(self, tick: Ticks) -> Ticks {
        self.origin + (tick - self.origin).snap_nearest(self.grid)
    }

    /// Movement of the grabbed edge; the same delta is applied to the whole selection.
    pub(crate) fn delta(self, edge: Ticks, travel: Ticks) -> Ticks {
        if travel == Ticks::ZERO {
            return Ticks::ZERO;
        }
        if self.relative {
            travel.snap_nearest(self.grid)
        } else {
            self.position(edge + travel) - edge
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_choices_follow_meter_and_zoom_without_changing_fixed_lengths() {
        let mut view = TimelineView::default();
        let meter = TimeSignature::new(6, 8);
        let step = |view: &TimelineView, choice| grid_step(view, meter, choice, Ticks(240));
        assert_eq!(step(&view, Bar), Ticks(2880));
        assert_eq!(step(&view, Beat), Ticks(480));
        let smart = step(&view, Smart);
        view.pixels_per_beat *= 4.;
        assert!(step(&view, Smart) < smart);
        for (choice, label, length) in NOTE_GRIDS {
            assert_eq!(step(&view, choice), length);
            assert_eq!(fixed_note_grid(choice), Some((label, length)));
        }
        assert_eq!(step(&view, WholeTriplet), Ticks(2560));
        assert_eq!(step(&view, SixtyFourthTriplet), Ticks(40));
    }
}
