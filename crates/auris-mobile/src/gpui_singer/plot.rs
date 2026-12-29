//! Project the voice-specific axes onto the shared touch surface.
use super::{Finder, PianoRoll, VoiceMap};
use crate::gpui::{Context, Div};
use crate::gpui_roll::timbre_finder::surface::SoundPlot;
use std::collections::BTreeSet;

pub(super) fn render(
    window: &crate::gpui::Window,
    map: &VoiceMap,
    finder: &Finder,
    highlighted: BTreeSet<usize>,
    cx: &Context<PianoRoll>,
) -> Div {
    let coordinates: Vec<_> = map
        .points()
        .iter()
        .map(|point| {
            [
                point.axes.brightness,
                point.axes.breathiness,
                point.axes.depth,
            ]
        })
        .collect();
    finder.plot.render(
        window,
        SoundPlot {
            positions: &coordinates,
            clusters: map.clusters(),
            selected: finder.selected,
            highlighted,
            active: |view| Some(&mut view.finder()?.plot),
            select: PianoRoll::select_mapped_voice,
        },
        cx,
    )
}
