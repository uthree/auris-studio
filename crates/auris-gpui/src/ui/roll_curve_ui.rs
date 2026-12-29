//! Clip-curve labels and geometry used by both piano rolls.

use auris_i18n::{Key, Language};
use auris_session::prelude::{CONTROLLER_MAX, ClipCurve, CurvePoint, Ticks};

/// A number that tells one strip's elements from another's.
///
/// gpui needs an id per interactive element, and two strips sharing one would share their scroll
/// state and their hover. Bend and tension use the first two IDs above the MIDI range.
pub(super) fn lane_id(which: ClipCurve) -> usize {
    match which {
        ClipCurve::Bend => usize::from(CONTROLLER_MAX) + 1,
        ClipCurve::Tension => usize::from(CONTROLLER_MAX) + 2,
        ClipCurve::Controller(number) => usize::from(number),
    }
}

#[test]
fn bend_tension_and_all_controller_strips_have_distinct_widget_ids() {
    let ids = [ClipCurve::Bend, ClipCurve::Tension]
        .into_iter()
        .chain((0..=CONTROLLER_MAX).map(ClipCurve::Controller))
        .map(lane_id)
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(ids.len(), usize::from(CONTROLLER_MAX) + 3);
}

/// What a strip is called, in the gutter and in the menu that opens it.
///
/// A controller is named where MIDI has a name for it and numbered where it does not — see
/// `auris_i18n::controller`. The bend is not a controller and never was: it is fourteen bits of
/// its own message, and calling it CC anything would be wrong in a way somebody would act on.
pub fn curve_label(which: ClipCurve, language: Language) -> String {
    match which {
        ClipCurve::Bend => Key::BendLane.get(language).to_string(),
        ClipCurve::Tension => Key::TensionLane.get(language).to_string(),
        ClipCurve::Controller(number) => auris_i18n::controller::controller_label(number, language),
    }
}

/// A dot marks recorded points independently of whether the strip is visible.
pub(super) fn curve_menu_label(
    which: ClipCurve,
    carried: &[ClipCurve],
    language: Language,
) -> String {
    let mut label = curve_label(which, language);
    if carried.contains(&which) {
        label.push_str(" •");
    }
    label
}

#[test]
fn curve_menu_marks_only_material_in_the_clip() {
    use ClipCurve::{Bend, Controller, Tension};
    let carried = [Bend, Tension, Controller(85)];
    for lang in [Language::Japanese, Language::English] {
        for which in carried {
            assert_eq!(
                curve_menu_label(which, &carried, lang),
                format!("{} •", curve_label(which, lang))
            );
        }
        let empty = Controller(11);
        assert_eq!(
            curve_menu_label(empty, &carried, lang),
            curve_label(empty, lang)
        );
    }
}

/// What a strip is called in its own gutter, which is a keyboard wide and no wider.
///
/// The number rather than the name, for everything but the bend and tension. Fifty-six pixels does
/// not hold "エクスプレッション", and a name cut off after three characters says less than `CC11`
/// does — the menu that opened the lane is where the names are, and it is one click away.
pub fn curve_tag(which: ClipCurve, language: Language) -> String {
    match which {
        ClipCurve::Bend => Key::BendLane.get(language).to_string(),
        ClipCurve::Tension => Key::TensionLane.get(language).to_string(),
        ClipCurve::Controller(number) => format!("CC{number}"),
    }
}

/// The rows the lane menu offers, in the order it offers them.
///
/// The bend, then the controllers a keyboard actually has, then anything else this clip is
/// already carrying or already showing. That last group is what makes an imported file usable: a
/// part shaped by controller 85 has a lane to open, and it is the one lane somebody is looking
/// for — a menu of eight fixed rows would leave that curve audible and undrawable.
#[cfg(test)]
pub fn curve_lane_choices(open: &[ClipCurve], carried: &[ClipCurve]) -> Vec<ClipCurve> {
    curve_lane_choices_for(open, carried, false)
}

/// The rows the lane menu offers, in the order it offers them, also offering vocal tension when
/// the selected track is a singer.
pub fn curve_lane_choices_for(
    open: &[ClipCurve],
    carried: &[ClipCurve],
    include_tension: bool,
) -> Vec<ClipCurve> {
    let mut rows = vec![ClipCurve::Bend];
    if include_tension
        || open.contains(&ClipCurve::Tension)
        || carried.contains(&ClipCurve::Tension)
    {
        rows.push(ClipCurve::Tension);
    }
    rows.extend(
        auris_i18n::controller::NOTABLE
            .into_iter()
            .map(ClipCurve::Controller),
    );
    let mut extra: Vec<ClipCurve> = open
        .iter()
        .chain(carried)
        .copied()
        .filter(|which| which.controller().is_some() && !rows.contains(which))
        .collect();
    extra.sort_unstable();
    extra.dedup();
    rows.extend(extra);
    rows
}

/// Where `value` sits in the strip, from 0 at the top to 1 at the bottom.
///
/// A bend gets the whole of its limit either way with nothing at the middle — not the two
/// semitones MIDI assumes, because the document works in semitones and can hold an octave, and a
/// strip that only reached a tone would make a dive of a fifth undrawable and, worse, unreadable
/// once written. The wheel gets the bottom of the strip for nothing and the top for all the way
/// up, because that is the whole of its travel: half a strip drawn under a control that cannot go
/// there would be half a strip of nothing.
pub fn curve_row(which: ClipCurve, value: f32) -> f32 {
    let (low, high) = which.range();
    let value = value.clamp(low, high);
    match which.is_bipolar() {
        true => 0.5 - (value / high) * 0.5,
        false => 1.0 - value / high,
    }
}

/// The value a row in the strip stands for. The inverse of [`curve_row`].
pub fn curve_of_row(which: ClipCurve, row: f32) -> f32 {
    let (_, high) = which.range();
    let row = row.clamp(0.0, 1.0);
    match which.is_bipolar() {
        true => (0.5 - row) * 2.0 * high,
        false => (1.0 - row) * high,
    }
}

/// The two numbers written down the side of a curve lane: the top of the scale, then the bottom.
///
/// Both ends, and not just the top. A single number in a corner reads as a *value*: the wheel's
/// lane carried "127" alone, over a zero line that sits on the floor where there is nothing to
/// mark it out as a line, and it was taken for a wheel that had come up full. Two numbers, one at
/// each end, can only be a scale.
///
/// The bend is written signed for the same reason — a lane labelled `12` and `-12` says at a
/// glance that zero is between them.
pub fn curve_scale(which: ClipCurve) -> (String, String) {
    let (low, high) = which.range();
    match which {
        ClipCurve::Bend | ClipCurve::Tension => (format!("{high:+.0}"), format!("{low:+.0}")),
        // Stored as a fraction, but read as a MIDI controller: 127 is what somebody who has seen
        // a mod wheel before expects the top of its travel to be called.
        ClipCurve::Controller(_) => ("127".to_string(), format!("{low:.0}")),
    }
}

/// The point within `radius` ticks of `at`, nearest first.
///
/// In ticks rather than pixels so the answer does not change with the zoom in a way the caller has
/// to compensate for; the caller turns its pixels into ticks, which it has to do anyway.
pub fn curve_point_at(
    points: &[CurvePoint],
    clip_length: Ticks,
    at: Ticks,
    radius: Ticks,
) -> Option<Ticks> {
    points
        .iter()
        .filter(|point| point.at <= clip_length)
        .map(|point| (point.at, (point.at - at).raw().abs()))
        .filter(|(_, distance)| *distance <= radius.raw().abs())
        .min_by_key(|(_, distance)| *distance)
        .map(|(at, _)| at)
}

/// The line holds the first and last written values to the edges of the clip.
pub fn curve_line(points: &[CurvePoint], length: Ticks) -> impl Iterator<Item = CurvePoint> + '_ {
    let visible = points
        .iter()
        .copied()
        .filter(move |point| point.at <= length);
    let first = visible.clone().next().map(|point| CurvePoint {
        at: Ticks::ZERO,
        value: point.value,
    });
    let last = visible
        .clone()
        .next_back()
        .filter(|point| point.at < length)
        .map(|point| CurvePoint {
            at: length,
            value: point.value,
        });
    first.into_iter().chain(visible).chain(last)
}
