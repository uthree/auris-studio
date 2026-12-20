//! Score overlays and section buttons shared by Workshop audition players.
#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Div, IntoElement, canvas, div, prelude::*, relative};

fn note_rect(
    note: &auris_session::AuditionNote,
    low: u8,
    high: u8,
    duration: f64,
) -> (f32, f32, f32, f32) {
    let rows = f32::from(high - low) + 1.0;
    (
        (note.start_seconds / duration) as f32,
        f32::from(high.saturating_sub(note.pitch)) / rows,
        ((note.end_seconds - note.start_seconds) / duration) as f32,
        1.0 / rows,
    )
}

// Keep authored colors when they identify a track, then use themed categorical fallbacks.
pub(super) fn track_colors(
    timeline: &auris_session::AuditionTimeline,
    track_color: impl Fn(u32) -> gpui::Hsla,
    categorical: impl Fn(usize) -> gpui::Hsla,
) -> Vec<gpui::Hsla> {
    let mut colors = Vec::with_capacity(timeline.tracks.len());
    let palette = auris_session::prelude::Color::PALETTE;
    for (index, track) in timeline.tracks.iter().enumerate() {
        let authored = track_color(track.color);
        let color = if colors.contains(&authored) {
            palette
                .iter()
                .cycle()
                .skip(index % palette.len())
                .take(palette.len())
                .map(|color| track_color(color.0))
                .chain((index..index + timeline.tracks.len() + 1).map(&categorical))
                .find(|color| !colors.contains(color))
                .unwrap_or(authored)
        } else {
            authored
        };
        colors.push(color);
    }
    colors
}

/// Lay out section hit targets on the same clock as the audio.
pub(super) fn sections<E: IntoElement>(
    timeline: &auris_session::AuditionTimeline,
    position: f64,
    mut button: impl FnMut(usize, String, f64, f64, bool) -> E,
) -> Div {
    let duration = timeline.duration_seconds;
    let mut sections = div()
        .relative()
        .h_8()
        .w_full()
        .border_1()
        .border_color(gpui::transparent_black());
    let mut occurrences = std::collections::HashMap::new();
    for section in &timeline.sections {
        *occurrences.entry(&section.label).or_insert(0usize) += 1;
    }
    for (index, section) in timeline.sections.iter().enumerate() {
        let start = section.start_seconds;
        let end = section.end_seconds;
        let current = position >= start && position < end;
        let repeated = occurrences[&section.label] > 1;
        let label = if repeated {
            format!("{} {}", section.label, section.instance)
        } else {
            section.label.clone()
        };
        sections = sections.child(
            div()
                .absolute()
                .left(relative((start / duration) as f32))
                .w(relative(((end - start) / duration) as f32))
                .h_full()
                .pr_1()
                .child(button(index, label, start, end, current)),
        );
    }
    sections
}

/// Draw the exact immutable score being heard, including its playhead.
pub(super) fn notes(
    timeline: &std::sync::Arc<auris_session::AuditionTimeline>,
    position: f64,
    colors: Vec<gpui::Hsla>,
    playhead: gpui::Hsla,
    background: gpui::Hsla,
) -> Option<Div> {
    let duration = timeline.duration_seconds;
    // The audition's notes, one colour per track, on the same time axis as the scrubber
    // below: the player draws the waveform, and this strip says which part is which.
    (!timeline.tracks.is_empty() && duration > 0.0).then(|| {
        let score = std::sync::Arc::clone(timeline);

        div()
            .relative()
            .h_10()
            .w_full()
            .rounded_sm()
            .overflow_hidden()
            .bg(background)
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        let pitches =
                            || score.tracks.iter().flat_map(|t| &t.notes).map(|n| n.pitch);
                        let low = pitches().min().unwrap_or(60).saturating_sub(2);
                        let high = pitches().max().unwrap_or(72).saturating_add(2).min(127);
                        for (track, color) in score.tracks.iter().zip(&colors) {
                            let color = color.opacity(0.72);
                            for note in &track.notes {
                                let (x, y, width, height) = note_rect(note, low, high, duration);
                                // Keep short notes visible at the strip's raster resolution.
                                let rect = gpui::Bounds::new(
                                    bounds.origin
                                        + gpui::point(
                                            bounds.size.width * x,
                                            bounds.size.height * y,
                                        ),
                                    gpui::size(
                                        (bounds.size.width * width).max(gpui::px(1.0)),
                                        (bounds.size.height * height).max(gpui::px(1.0)),
                                    ),
                                );
                                window.paint_quad(gpui::fill(rect, color));
                            }
                        }
                        // Where playback is, so the strip and the scrubber read as one.
                        let x = bounds.origin.x
                            + bounds.size.width * (position / duration).clamp(0.0, 1.0) as f32;
                        window.paint_quad(gpui::fill(
                            gpui::Bounds::new(
                                gpui::point(x, bounds.origin.y),
                                gpui::size(gpui::px(1.0), bounds.size.height),
                            ),
                            playhead,
                        ));
                    },
                )
                .size_full(),
            )
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn repeated_sections_seek_to_their_own_start_and_exclude_the_tail() {
        let timeline = auris_session::AuditionTimeline {
            duration_seconds: 10.,
            sections: [("A", 1, 0., 3.), ("B", 1, 3., 6.), ("A", 2, 6., 9.)]
                .into_iter()
                .map(|(label, instance, start_seconds, end_seconds)| {
                    auris_session::AuditionSection {
                        label: label.into(),
                        instance,
                        start_seconds,
                        end_seconds,
                    }
                })
                .collect(),
            ..Default::default()
        };
        let buttons = |position| {
            let mut buttons = Vec::new();
            let _ = super::sections(&timeline, position, |_, label, start, _, current| {
                buttons.push((label, start, current));
                gpui::div()
            });
            buttons
        };
        assert_eq!(
            buttons(6.),
            [
                ("A 1".to_string(), 0., false),
                ("B".to_string(), 3., false),
                ("A 2".to_string(), 6., true)
            ]
        );
        assert!(buttons(4.)[1].2);
        assert!(buttons(9.).iter().all(|(_, _, active)| !active));
    }

    #[test]
    fn overlaid_notes_share_one_time_and_pitch_scale() {
        let note = auris_session::AuditionNote {
            pitch: 72,
            start_seconds: 2.0,
            end_seconds: 3.0,
        };
        assert_eq!(
            super::note_rect(&note, 36, 83, 8.0),
            (0.25, 11.0 / 48.0, 0.125, 1.0 / 48.0)
        );
        let bass = auris_session::AuditionNote { pitch: 36, ..note };
        let (_, y, _, _) = super::note_rect(&bass, 36, 83, 8.0);
        assert_eq!(y, 47.0 / 48.0);
    }
}
