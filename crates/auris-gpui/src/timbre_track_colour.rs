//! Colours and menu eligibility shared by the desktop and touch editors.

#[cfg(target_os = "android")]
use crate::gpui::{Hsla, Rgba, hsla, rgb};
use auris_session::{
    Session, TimbreMap,
    prelude::{Color, Track, TrackId, TrackKind},
};
#[cfg(not(target_os = "android"))]
use gpui::{Hsla, Rgba, hsla, rgb};

pub(crate) const DEFAULT_ACCENT_HUE: f32 = 0.583_673_5;

pub(crate) fn may_colour(track: &Track) -> bool {
    matches!(&track.kind, TrackKind::Instrument(inner) if inner.file.is_none())
}

pub(crate) fn track_colors(
    session: &Session,
    map: &TimbreMap,
    only: Option<TrackId>,
    colour: impl Fn(usize) -> Color,
) -> Vec<(TrackId, Color)> {
    session
        .timbre_track_clusters(map)
        .into_iter()
        .filter(|(track, _)| only.is_none_or(|only| only == *track))
        .map(|(track, cluster)| (track, colour(cluster)))
        .collect()
}

/// Encodes a hue offset in the document palette's saturation and lightness.
pub(crate) fn track_color(hue_offset: f32) -> Color {
    let anchor: Hsla = rgb(Color::PALETTE[0].0).into();
    let tint = Rgba::from(hsla(
        (anchor.h + hue_offset).rem_euclid(1.0),
        anchor.s,
        anchor.l,
        1.0,
    ));
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u32;
    let packed = Color(channel(tint.r) << 16 | channel(tint.g) << 8 | channel(tint.b));
    if Color::PALETTE.contains(&packed) {
        Color(packed.0 ^ 1)
    } else {
        packed
    }
}

/// Atelier's categorical hue for the default Auris theme, where the agent and accent share
/// a hue. The touch frontend only needs this offset and uses the same stored palette.
#[cfg(any(target_os = "android", test))]
pub(crate) fn default_cluster_color(cluster: usize) -> Color {
    const GOLDEN_ANGLE: f32 = 0.618_034;
    const AGENT_GAP: f32 = 0.08;
    let step = ((-AGENT_GAP / 2.0f32).rem_euclid(1.0) / (1.0 - AGENT_GAP)
        + cluster as f32 * GOLDEN_ANGLE)
        .rem_euclid(1.0);
    let hue = (DEFAULT_ACCENT_HUE + AGENT_GAP / 2.0 + step * (1.0 - AGENT_GAP)).rem_euclid(1.0);
    track_color(hue - DEFAULT_ACCENT_HUE)
}
