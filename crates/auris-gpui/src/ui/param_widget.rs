//! Plugin-control classification and slider presentation shared across GPUI backends.

use auris_i18n::{Key, Language, audio};
use auris_session::prelude::{AutomationCurve, ParamDescriptor, ParamTarget, ParamUnit, TrackId};
use std::collections::BTreeMap;

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Div, Hsla, Pixels, SharedString, div, prelude::*, px, relative};

/// A number typed into a parameter's own prompt.
///
/// Tolerant of the unit being typed after it, because the readout the prompt was opened from
/// shows one: somebody correcting `-6.0 dB` to `-3.0 dB` types the whole thing, and refusing it
/// would be refusing the text the application itself had just displayed. A leading `+` is taken
/// too — it is how a gain that has gone up is written everywhere else in this interface.
///
/// `None` for anything that is not a number at all, which the caller reports rather than
/// silently rounding to zero.
pub fn parse_param_value(text: &str) -> Option<f32> {
    let text = text.trim();
    // Everything up to the first character that could not be part of a number. That stops at the
    // space in `440 Hz` and at the `H` in `440Hz`, and keeps the `e` of `1e3` out of trouble by
    // not being clever about it: an exponent is not something anybody types into a fader.
    let number: String = text
        .chars()
        .take_while(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.'))
        .collect();
    number.parse::<f32>().ok().filter(|value| value.is_finite())
}

/// What a parameter's menu can offer about automating it.
///
/// Answered here rather than at the menu because the interesting part is which parameters have no
/// answer at all. The lane column has one row per track, so a curve is only drawable under the
/// track it belongs to — and the master strip is not a track. Its fader, its pan and the effects
/// on it are automatable in the document and audible from it, but there is nowhere in the
/// arrangement to draw them, so the menu says nothing rather than opening a lane that never
/// appears.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct AutomationOffer {
    /// The track whose lane would draw this curve, or `None` when no row could hold it.
    pub lane: Option<TrackId>,
    /// Whether that lane is open on this parameter already, so the row is also the way out.
    pub showing: bool,
    /// Whether there are points to throw away.
    pub written: bool,
}

/// What [`AutomationOffer`] should say about `target`.
///
/// `open` is the lane each track is showing, and `written` whether the document holds a curve for
/// this parameter — the session's answer, passed in so the rule can be asserted without one.
pub fn automation_offer(
    target: ParamTarget,
    open: &BTreeMap<TrackId, ParamTarget>,
    written: bool,
) -> AutomationOffer {
    let lane = target.track();
    AutomationOffer {
        lane,
        showing: lane.is_some_and(|track| open.get(&track) == Some(&target)),
        written,
    }
}

/// Localized text used on parameter controls and their entry prompts.
pub(crate) fn format_param(descriptor: &ParamDescriptor, value: f32, language: Language) -> String {
    match descriptor.unit {
        ParamUnit::Toggle => {
            let key = if value >= 0.5 {
                Key::ValueOn
            } else {
                Key::ValueOff
            };
            key.get(language).to_string()
        }
        ParamUnit::Choice => descriptor
            .choice_label(value)
            .map(|label| audio::choice(label, language).to_string())
            .unwrap_or_else(|| descriptor.format(value)),
        _ => descriptor.format(value),
    }
}

/// A command in a parameter's context menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ParamAction {
    /// Enter a numeric value.
    Set,
    /// Restore the plugin's default.
    Reset,
    /// Toggle the lane beneath this track.
    Lane(TrackId),
    /// Change interpolation between points.
    Curve(AutomationCurve),
    /// Remove the parameter's written points.
    Clear,
}

/// The command, translated label key and optional check mark for each visible row.
pub(crate) fn parameter_actions(
    offer: AutomationOffer,
    curve: Option<AutomationCurve>,
) -> impl Iterator<Item = (ParamAction, Key, Option<bool>)> {
    use AutomationCurve::*;
    use ParamAction::*;
    [
        Some((Set, Key::MenuSetValue, None)),
        Some((Reset, Key::MenuResetValue, None)),
        offer
            .lane
            .map(|track| (Lane(track), Key::MenuAutomate, Some(offer.showing))),
        curve.map(|shape| (Curve(Linear), Key::MenuCurveLine, Some(shape == Linear))),
        curve.map(|shape| (Curve(Hold), Key::MenuCurveStep, Some(shape == Hold))),
        offer
            .written
            .then_some((Clear, Key::MenuClearAutomation, None)),
    ]
    .into_iter()
    .flatten()
}

/// Which control shape suits a parameter.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ParamControl {
    /// A drag-to-edit bar; the common case.
    Slider,
    /// An on/off button.
    Toggle,
    /// A selection field naming the position in force, which opens a menu of the rest.
    Choice,
}

/// Chooses the control shape for a parameter.
pub fn control_for(descriptor: &ParamDescriptor) -> ParamControl {
    match descriptor.unit {
        ParamUnit::Toggle => ParamControl::Toggle,
        ParamUnit::Choice => ParamControl::Choice,
        _ => ParamControl::Slider,
    }
}

/// Where a slider's fill grows from.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SliderFill {
    /// Fill grows from the left edge, for a value with a natural floor such as a level.
    FromStart,
    /// Fill grows outward from the centre, for a value centred on zero such as pan or detune.
    ///
    /// A left-anchored bar shows a centred pan as half full, which reads as "half of
    /// something" rather than "no offset"; growing from the middle shows nothing at all,
    /// which is what centred means.
    FromCentre,
}

/// Which way a parameter's bar should fill.
///
/// A range *symmetric* about zero is an offset from a neutral centre — pan, detune, an EQ
/// band's gain — so its bar grows outward from the middle. Merely straddling zero is not
/// enough: a fader runs -60 to +6 dB and is still a fader, and drawing it from the middle
/// would put unity gain two thirds along a bar that reads as half empty.
pub fn slider_fill_for(descriptor: &ParamDescriptor) -> SliderFill {
    let span = descriptor.max - descriptor.min;
    let symmetric = (descriptor.min + descriptor.max).abs() <= span * 0.2;
    if descriptor.min < 0.0 && descriptor.max > 0.0 && symmetric {
        SliderFill::FromCentre
    } else {
        SliderFill::FromStart
    }
}

/// Supplies theme colors for the slider face.
pub(super) struct SliderLook {
    pub(super) radius: Pixels,
    pub(super) background: Hsla,
    pub(super) border: Hsla,
    pub(super) edge: Hsla,
    pub(super) accent: Hsla,
    pub(super) ink: Hsla,
}

/// Draws the filled range, thumb marks and readout inside a labelled slider.
pub(super) fn slider_face(
    fraction: f32,
    origin: SliderFill,
    value_text: SharedString,
    look: SliderLook,
) -> Div {
    slider_face_with_scale(fraction, origin, value_text, look, None)
}

/// Graph nodes scale their readouts with the canvas. Other sliders use the theme.
pub(super) fn slider_face_with_scale(
    fraction: f32,
    origin: SliderFill,
    value_text: SharedString,
    look: SliderLook,
    scale: Option<f32>,
) -> Div {
    let fraction = fraction.clamp(0.0, 1.0);
    let (fill_start, fill_width) = match origin {
        SliderFill::FromStart => (0.0, fraction),
        SliderFill::FromCentre => (fraction.min(0.5), (fraction - 0.5).abs()),
    };

    div()
        .relative()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .h_full()
        .rounded(look.radius)
        .overflow_hidden()
        .bg(look.background)
        .border_1()
        .border_color(look.border)
        .hover(|this| this.border_color(look.edge))
        .child(
            div()
                .absolute()
                .left(relative(fill_start))
                .top_0()
                .bottom_0()
                .w(relative(fill_width))
                .bg(Hsla {
                    a: 0.28,
                    ..look.accent
                }),
        )
        // A hairline at the centre, so "how far from zero" is readable at a glance.
        .when(origin == SliderFill::FromCentre, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(0.5))
                    .w(px(1.0))
                    .bg(look.edge),
            )
        })
        // Two ticks rather than a full-height line: the value sits in the middle of
        // this bar, and a line through it turned "-6.0 dB" into "-6.0|dB". Marking
        // only the top and bottom edges reads just as precisely and never crosses text.
        .when(fraction > 0.004, |this| {
            this.child(
                div()
                    .absolute()
                    .top_0()
                    .h(px(5.0))
                    .left(relative(fraction))
                    .w(px(2.0))
                    .bg(look.accent),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .h(px(5.0))
                    .left(relative(fraction))
                    .w(px(2.0))
                    .bg(look.accent),
            )
        })
        .child(
            div()
                .relative()
                .flex()
                .justify_end()
                .w_full()
                .px_1p5()
                .text_xs()
                .when_some(scale, |label, scale| {
                    label.px(px(6. * scale)).text_size(px(12. * scale))
                })
                .text_color(look.ink)
                .child(value_text),
        )
}

#[cfg(test)]
mod action_tests {
    use super::*;

    #[test]
    fn parameter_actions_follow_track_visibility_and_written_curve() {
        use ParamAction::*;
        let track = TrackId(1);
        let gain = ParamTarget::TrackGain(track);
        let open = BTreeMap::from([(track, gain)]);
        let menu = |target, curve: Option<AutomationCurve>| {
            parameter_actions(automation_offer(target, &open, curve.is_some()), curve)
                .map(|(action, _, checked)| (action, checked))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            menu(ParamTarget::MasterGain, None),
            [(Set, None), (Reset, None)]
        );
        assert_eq!(
            menu(gain, Some(AutomationCurve::Hold)),
            [
                (Set, None),
                (Reset, None),
                (Lane(track), Some(true)),
                (Curve(AutomationCurve::Linear), Some(false)),
                (Curve(AutomationCurve::Hold), Some(true)),
                (Clear, None),
            ]
        );
        assert_eq!(
            menu(ParamTarget::TrackGain(TrackId(2)), None),
            [(Set, None), (Reset, None), (Lane(TrackId(2)), Some(false))]
        );
    }
}
