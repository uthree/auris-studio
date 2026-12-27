//! What a built-in effect draws beside its parameters, and when what it draws is happening.
//!
//! Every built-in effect has a picture, and [`EffectPicture::of`] knows which by the effect's id.
//! The id is the one thing about an effect that says what it is: a parameter called `cabinet`
//! belongs to an amplifier as well as to a cabinet. The equalizer is the exception, because its
//! picture is a curve that can be dragged over the analyser (see [`super::analyser`]), and so is
//! a hosted plugin, which has a window of its own.
//!
//! A picture is a function of one [`ResonanceFrame`], the theme and the language. While the
//! audio thread runs the effect, the frame is the one it published last. While nothing does —
//! the effect is bypassed, its track is muted, the engine is asleep — it is worked out from the
//! parameters by [`EffectPicture::at_rest`], with the arithmetic the effect itself runs, so a
//! knob turned in silence still draws the curve it sets. [`Activity`] is which of the two it is,
//! and the picture always says it in words.
//!
//! The pictures of the resonators, which ring and turn rather than follow a curve, are drawn by
//! [`super::resonance_view`]; so is the card every picture sits in.

mod cabinet;
mod dynamics;
mod frequency;
mod plot;
mod shape;
mod stereo;
mod time;

use std::borrow::Cow;

use atelier::{Badge, Colors, Label, Stat, TextColor, TextSize, Tone};
use auris_i18n::{Key, Language};
use auris_session::{HarmonySpan, ResonanceFrame, ResonanceKind, history_seconds};
use gpui::{AnyElement, Div, Hsla, div, prelude::*, px, rems};

use super::resonance_view::{springs_at_rest, strings_at_rest};
use crate::theme::Theme;
use plot::{Axis, Graph, Place, hertz_text};

/// Level under which an effect counts as hearing nothing.
const AUDIBLE: f32 = 1.0e-4;

/// What the effects publish for the level of silence, in dBFS.
use dynamics::transfer::SILENT_DB;

/// Which picture an effect's window draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EffectPicture {
    Strings,
    Body,
    Plate,
    Springs,
    Tape,
    Valve,
    Rotary,
    Cabinet,
    Compressor,
    Limiter,
    Gate,
    TranceGate,
    Transient,
    Delay,
    Reverb,
    Chorus,
    Granular,
    PitchShift,
    RingMod,
    Distortion,
    GuitarAmp,
    Filter,
    Stereo,
}

impl EffectPicture {
    /// Every effect with a picture, by its id.
    const ALL: [(&'static str, Self); 23] = [
        ("auris.fx.sympathetic", Self::Strings),
        ("auris.fx.body", Self::Body),
        ("auris.fx.plate", Self::Plate),
        ("auris.fx.spring", Self::Springs),
        ("auris.fx.tape", Self::Tape),
        ("auris.fx.tube", Self::Valve),
        ("auris.fx.rotary", Self::Rotary),
        ("auris.fx.cabinet", Self::Cabinet),
        ("auris.fx.compressor", Self::Compressor),
        ("auris.fx.limiter", Self::Limiter),
        ("auris.fx.gate", Self::Gate),
        ("auris.fx.trance_gate", Self::TranceGate),
        ("auris.fx.transient", Self::Transient),
        ("auris.fx.delay", Self::Delay),
        ("auris.fx.reverb", Self::Reverb),
        ("auris.fx.chorus", Self::Chorus),
        ("auris.fx.granular", Self::Granular),
        ("auris.fx.pitch_shift", Self::PitchShift),
        ("auris.fx.ring_mod", Self::RingMod),
        ("auris.fx.distortion", Self::Distortion),
        ("auris.fx.guitar_amp", Self::GuitarAmp),
        ("auris.fx.filter", Self::Filter),
        ("auris.fx.gain", Self::Stereo),
    ];

    /// The picture of the effect called `id`, or `None` for one that has none here.
    pub(crate) fn of(id: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(effect, _)| *effect == id)
            .map(|(_, picture)| *picture)
    }

    /// The kind of frame it is drawn from.
    pub(crate) fn kind(self) -> ResonanceKind {
        match self {
            Self::Strings => ResonanceKind::Strings,
            Self::Body => ResonanceKind::Body,
            Self::Plate => ResonanceKind::Plate,
            Self::Springs => ResonanceKind::Spring,
            Self::Tape => ResonanceKind::Tape,
            Self::Valve => ResonanceKind::Tube,
            Self::Rotary => ResonanceKind::Rotary,
            Self::Cabinet => ResonanceKind::Cabinet,
            Self::Compressor | Self::Limiter | Self::Gate | Self::TranceGate | Self::Transient => {
                ResonanceKind::Dynamics
            }
            Self::Delay => ResonanceKind::Echo,
            Self::Reverb => ResonanceKind::Space,
            Self::Chorus => ResonanceKind::Modulation,
            Self::Granular => ResonanceKind::Grains,
            Self::PitchShift => ResonanceKind::Heads,
            Self::RingMod => ResonanceKind::Carrier,
            Self::Distortion | Self::GuitarAmp => ResonanceKind::Shaper,
            Self::Filter => ResonanceKind::Filter,
            Self::Stereo => ResonanceKind::Stereo,
        }
    }

    /// Whether it goes on by itself once the track has set it ringing.
    pub(crate) fn rings(self) -> bool {
        matches!(
            self,
            Self::Strings | Self::Body | Self::Plate | Self::Springs
        )
    }

    /// The card it is drawn in: its element id, its heading and the line under that.
    pub(crate) fn card(self) -> (&'static str, Key, Key) {
        match self {
            Self::Strings => (
                "resonance-strings-card",
                Key::ResonanceStrings,
                Key::ResonanceStringsHint,
            ),
            Self::Body => (
                "resonance-body-card",
                Key::ResonanceBody,
                Key::PhysicalResonanceHint,
            ),
            Self::Plate => (
                "resonance-plate-card",
                Key::ResonancePlate,
                Key::PhysicalResonanceHint,
            ),
            Self::Springs => (
                "resonance-springs-card",
                Key::ResonanceSprings,
                Key::ResonanceSpringsHint,
            ),
            Self::Tape => (
                "resonance-tape-card",
                Key::ResonanceTape,
                Key::ResonanceTapeHint,
            ),
            Self::Valve => (
                "resonance-tube-card",
                Key::ResonanceTube,
                Key::ResonanceTubeHint,
            ),
            Self::Rotary => (
                "resonance-rotary-card",
                Key::ResonanceRotary,
                Key::ResonanceRotaryHint,
            ),
            Self::Cabinet => (
                "effect-cabinet-card",
                Key::EffectCabinet,
                Key::EffectCabinetHint,
            ),
            Self::Compressor => (
                "effect-compressor-card",
                Key::EffectCompressor,
                Key::EffectCompressorHint,
            ),
            Self::Limiter => (
                "effect-limiter-card",
                Key::EffectLimiter,
                Key::EffectLimiterHint,
            ),
            Self::Gate => ("effect-gate-card", Key::EffectGate, Key::EffectGateHint),
            Self::TranceGate => (
                "effect-trance-gate-card",
                Key::EffectTranceGate,
                Key::EffectTranceGateHint,
            ),
            Self::Transient => (
                "effect-transient-card",
                Key::EffectTransient,
                Key::EffectTransientHint,
            ),
            Self::Delay => ("effect-delay-card", Key::EffectDelay, Key::EffectDelayHint),
            Self::Reverb => (
                "effect-reverb-card",
                Key::EffectReverb,
                Key::EffectReverbHint,
            ),
            Self::Chorus => (
                "effect-chorus-card",
                Key::EffectChorus,
                Key::EffectChorusHint,
            ),
            Self::Granular => (
                "effect-granular-card",
                Key::EffectGranular,
                Key::EffectGranularHint,
            ),
            Self::PitchShift => (
                "effect-pitch-shift-card",
                Key::EffectPitchShift,
                Key::EffectPitchShiftHint,
            ),
            Self::RingMod => (
                "effect-ring-mod-card",
                Key::EffectRingMod,
                Key::EffectRingModHint,
            ),
            Self::Distortion => (
                "effect-distortion-card",
                Key::EffectDistortion,
                Key::EffectDistortionHint,
            ),
            Self::GuitarAmp => (
                "effect-guitar-amp-card",
                Key::EffectGuitarAmp,
                Key::EffectGuitarAmpHint,
            ),
            Self::Filter => (
                "effect-filter-card",
                Key::EffectFilter,
                Key::EffectFilterHint,
            ),
            Self::Stereo => (
                "effect-stereo-card",
                Key::EffectStereo,
                Key::EffectStereoHint,
            ),
        }
    }

    /// The frame to draw while nothing runs the effect: its parameters where they are, and
    /// silence.
    ///
    /// A plain effect's curves follow from its parameters, and are here. What a resonator is
    /// doing follows from what it has heard, so its frame at rest is an empty one: a machine
    /// that is switched off. The strings and the springs are there all the same, tuned and laid
    /// out as they are set, with nothing moving on them.
    pub(crate) fn at_rest(self, knobs: &Knobs) -> ResonanceFrame {
        let mut frame = ResonanceFrame {
            kind: self.kind(),
            ..ResonanceFrame::default()
        };
        match self {
            Self::Strings => strings_at_rest(&mut frame, knobs),
            Self::Springs => springs_at_rest(&mut frame, knobs),
            Self::Body | Self::Plate | Self::Tape | Self::Valve | Self::Rotary => {}
            Self::Cabinet => cabinet::at_rest(&mut frame, knobs),
            Self::Compressor => {
                dynamics::transfer::Transfer::Compressor.at_rest(&mut frame, |key| knobs.get(key))
            }
            Self::Limiter => {
                dynamics::transfer::Transfer::Limiter.at_rest(&mut frame, |key| knobs.get(key))
            }
            Self::Gate => {
                dynamics::transfer::Transfer::Gate.at_rest(&mut frame, |key| knobs.get(key))
            }
            Self::TranceGate => {
                dynamics::transfer::trance_gate_at_rest(&mut frame, |key| knobs.get(key))
            }
            Self::Transient => {
                dynamics::transfer::transient_at_rest(&mut frame, |key| knobs.get(key))
            }
            Self::Delay => time::delay_at_rest(&mut frame, knobs),
            Self::Reverb => time::reverb_at_rest(&mut frame, knobs),
            Self::Chorus => time::chorus_at_rest(&mut frame, knobs),
            Self::Granular => time::granular_at_rest(&mut frame, knobs),
            Self::PitchShift => time::pitch_shift_at_rest(&mut frame, knobs),
            Self::RingMod => shape::ring_mod_at_rest(&mut frame, knobs),
            Self::Distortion => shape::distortion_at_rest(&mut frame, knobs),
            Self::GuitarAmp => shape::guitar_amp_at_rest(&mut frame, knobs),
            Self::Filter => shape::filter_at_rest(&mut frame, knobs),
            Self::Stereo => stereo::at_rest(&mut frame, knobs),
        }
        frame
    }

    /// What goes in the card, or nothing for a resonator, which `resonance_view` draws.
    pub(crate) fn draw(self, scene: &Scene) -> Vec<AnyElement> {
        match self {
            Self::Strings
            | Self::Body
            | Self::Plate
            | Self::Springs
            | Self::Tape
            | Self::Valve
            | Self::Rotary => Vec::new(),
            Self::Cabinet => scene.cabinet(),
            Self::Compressor => scene.compressor(),
            Self::Limiter => scene.limiter(),
            Self::Gate => scene.gate(),
            Self::TranceGate => scene.trance_gate(),
            Self::Transient => scene.transient(),
            Self::Delay => scene.delay(),
            Self::Reverb => scene.reverb(),
            Self::Chorus => scene.chorus(),
            Self::Granular => scene.granular(),
            Self::PitchShift => scene.pitch_shift(),
            Self::RingMod => scene.ring_mod(),
            Self::Distortion => scene.distortion(),
            Self::GuitarAmp => scene.guitar_amp(),
            Self::Filter => scene.filter(),
            Self::Stereo => scene.stereo(),
        }
    }
}

/// Whether what a picture shows is happening.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Activity {
    /// The effect is at work on a signal.
    Live,
    /// It is on, and there is nothing to work on.
    Waiting,
    /// It is switched off, and the signal goes past it.
    Bypassed,
}

impl Activity {
    /// What an effect is doing, from whether it is on and the last frame known to be current.
    pub(crate) fn of(enabled: bool, frame: Option<&ResonanceFrame>) -> Self {
        match frame {
            _ if !enabled => Self::Bypassed,
            Some(frame) if frame.input > AUDIBLE || frame.output > AUDIBLE => Self::Live,
            _ => Self::Waiting,
        }
    }

    /// The word for it, in the corner of the card. It takes the same room whichever it is, so
    /// that the line beside it is never broken in another place.
    pub(crate) fn badge(self, language: Language) -> AnyElement {
        let selector = match self {
            Self::Live => "resonance-live",
            Self::Waiting => "resonance-waiting",
            Self::Bypassed => "resonance-bypassed",
        };
        let shown = div()
            .debug_selector(|| selector.into())
            .flex_none()
            .child(self.word(language));
        let words = [Self::Live, Self::Waiting, Self::Bypassed].map(|one| one.word(language));
        steady(shown, words).items_end().into_any_element()
    }

    fn word(self, language: Language) -> Badge {
        let (key, tone) = match self {
            Self::Live => (Key::PhysicalLive, Tone::Success),
            Self::Waiting => (Key::VisualizerWaiting, Tone::Neutral),
            Self::Bypassed => (Key::PluginBypassed, Tone::Warning),
        };
        let badge = Badge::new(key.get(language)).tone(tone);
        if self == Self::Live {
            badge.dot()
        } else {
            badge
        }
    }
}

/// `shown`, in a place as wide as the widest of everything that `could` be shown there: what
/// changes many times a second must not push what is beside it about.
fn steady(shown: impl IntoElement, could: impl IntoIterator<Item = Badge>) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .items_start()
        .child(shown)
        .children(
            could
                .into_iter()
                .map(|other| div().h_0().invisible().child(other)),
        )
}

/// Where an effect's parameters are, and what else its curves depend on.
pub(crate) struct Knobs {
    /// Every parameter's value, by its key.
    pub(crate) values: Vec<(Cow<'static, str>, f32)>,
    /// The song's tempo where it is now.
    pub(crate) bpm: f64,
    /// The rate the engine runs at, in hertz.
    pub(crate) sample_rate: f64,
    /// The song's key and chord where it is now, for an effect that is tuned to them.
    pub(crate) harmony: Option<HarmonySpan>,
}

impl Knobs {
    /// The value of the parameter called `key`.
    pub(crate) fn get(&self, key: &str) -> f32 {
        let found = self.values.iter().find(|(name, _)| name == key);
        debug_assert!(found.is_some(), "no parameter is called {key}");
        found.map_or(0.0, |(_, value)| *value)
    }
}

/// What a picture is drawn from, and the parts all of them are put together out of.
pub(crate) struct Scene<'a> {
    pub(crate) frame: &'a ResonanceFrame,
    pub(crate) theme: &'a Theme,
    pub(crate) language: Language,
}

impl Scene<'_> {
    fn t(&self, key: Key) -> &'static str {
        key.get(self.language)
    }

    fn colors(&self) -> &Colors {
        &self.theme.atelier.colors
    }

    /// The colours of the left side and of the right.
    fn sides(&self) -> [Hsla; 2] {
        let [left, right, ..] = self.colors().series;
        [left, right]
    }

    /// A figure to be read at a glance, or a dash when there is none.
    fn figure(&self, caption: Key, value: Option<String>, unit: &'static str) -> AnyElement {
        let digits = self.theme.atelier.typography.size_lg;
        let stat = Stat::maybe(self.t(caption), value.clone())
            .size(TextSize::Large)
            .min_width(digits * 5.0);
        if value.is_some() && !unit.is_empty() {
            stat.unit(unit).into_any_element()
        } else {
            stat.into_any_element()
        }
    }

    /// A row of figures and badges, over as many lines as it takes.
    fn figures(&self, figures: impl IntoIterator<Item = AnyElement>) -> AnyElement {
        let spacing = self.theme.atelier.spacing;
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(spacing.lg)
            .gap_y(spacing.sm)
            .children(figures)
            .into_any_element()
    }

    /// A graph `height` rems tall under its caption, with the names of its colours beside that.
    fn panel(&self, caption: Key, names: &[(Key, Hsla)], height: f32, graph: Graph) -> AnyElement {
        self.panel_of(self.t(caption), names, height, graph.element())
    }

    fn panel_of(
        &self,
        caption: impl Into<gpui::SharedString>,
        names: &[(Key, Hsla)],
        height: f32,
        inside: AnyElement,
    ) -> AnyElement {
        let tokens = &self.theme.atelier;
        let spacing = tokens.spacing;
        let names = names.iter().map(|(name, color)| {
            div()
                .flex()
                .items_center()
                .gap(spacing.xs)
                .child(div().w(px(10.0)).h(px(3.0)).rounded(px(1.5)).bg(*color))
                .child(
                    Label::new(self.t(*name))
                        .size(TextSize::XSmall)
                        .color(TextColor::Muted),
                )
        });
        div()
            .flex()
            .flex_col()
            .flex_1()
            // Two of them stand side by side where there is room for both, and one above the
            // other where there is not.
            .min_w(rems(15.0))
            .gap(spacing.xs)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(spacing.md)
                    .child(
                        Label::new(caption)
                            .size(TextSize::XSmall)
                            .color(TextColor::Muted),
                    )
                    .children(names),
            )
            .child(
                div()
                    .h(rems(height))
                    .rounded(tokens.shape.radius_sm)
                    .bg(tokens.colors.sunken)
                    .overflow_hidden()
                    .p(spacing.xs)
                    .child(inside),
            )
            .into_any_element()
    }

    /// Panels side by side, or one above the other in a narrow window.
    fn beside(&self, panels: impl IntoIterator<Item = AnyElement>) -> AnyElement {
        let spacing = self.theme.atelier.spacing;
        div()
            .flex()
            .flex_wrap()
            .gap(spacing.md)
            .children(panels)
            .into_any_element()
    }

    /// A graph of the last few seconds, ending now.
    fn over_time(&self, up: Axis) -> Graph {
        Graph::new(self.theme, Axis::even(-4.0, 0.0, 1.0, "s"), up)
    }
}

/// The points in use of a frame's curve or trace.
fn used(points: &[[f32; 2]], len: usize) -> &[[f32; 2]] {
    &points[..len.min(points.len())]
}

/// Those points as places on a graph.
fn places(points: &[[f32; 2]], len: usize) -> impl Iterator<Item = Place> + '_ {
    used(points, len).iter().map(|[x, y]| (*x, *y))
}

/// One of the two readings of a history, against when it was taken.
fn history(points: &[[f32; 2]], len: usize, reading: usize) -> impl Iterator<Item = Place> + '_ {
    let points = used(points, len);
    points
        .iter()
        .enumerate()
        .map(move |(index, point)| (history_seconds(index, points.len()), point[reading]))
}

/// A number with a minus that is as wide as a plus, to so many decimal places.
fn number(value: f32, places: usize) -> String {
    let text = format!("{value:.places$}");
    // Nought is not negative, however little was rounded off to reach it.
    match text.strip_prefix('-') {
        Some(rest) if rest.chars().any(|digit| ('1'..='9').contains(&digit)) => {
            format!("−{rest}")
        }
        Some(rest) => rest.into(),
        None => text,
    }
}

/// A change: a number that says which way it goes.
fn change(value: f32, places: usize) -> String {
    let text = number(value, places);
    if text.starts_with('−') || !text.chars().any(|digit| ('1'..='9').contains(&digit)) {
        text
    } else {
        format!("+{text}")
    }
}

/// A level in decibels as a figure, and nothing for silence.
fn level(db: f32) -> Option<String> {
    (db.is_finite() && db > SILENT_DB).then(|| number(db, 1))
}

/// A frequency as a figure, and nothing where there is none to say.
fn frequency(hz: f32) -> Option<String> {
    (hz.is_finite() && hz > 0.0).then(|| hertz_text(hz))
}

/// How tall a level is drawn where there is no axis to read it on: nought sixty decibels down,
/// one at full scale.
fn height(level: f32) -> f32 {
    if level > 0.0 {
        (1.0 + level.log10() / 3.0).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// The smallest of one, two and five times a power of ten that is no smaller than `wanted`: the
/// end of an axis that has to move with a parameter, and does it in steps so that the parameter
/// is seen to move.
fn round_up(wanted: f32) -> f32 {
    if !(wanted.is_finite() && wanted > 0.0) {
        return 1.0;
    }
    let decade = 10f32.powf(wanted.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .map(|digit| digit * decade)
        .into_iter()
        .find(|round| *round >= wanted * 0.999)
        .unwrap_or(10.0 * decade)
}

/// An even axis from nought to at least `wanted`, with four or five lines across it.
fn up_to(wanted: f32, unit: &str) -> Axis {
    let end = round_up(wanted);
    // Two goes into four parts of a round number each, and one and five go into five.
    let digit = (end / 10f32.powf(end.log10().floor())).round();
    let parts = if digit == 2.0 { 4.0 } else { 5.0 };
    Axis::even(0.0, end, end / parts, unit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::testkit::watched_effect;
    use auris_session::{RESONANCE_CURVE, plugin_catalogue, prelude::*};

    const RATE: f64 = 48_000.0;
    const BPM: f64 = 96.0;

    /// The knobs of `id`, each turned `along` the way from its lowest to its highest.
    fn knobs(id: &str, along: f32) -> Knobs {
        let effect = plugin_catalogue().create_effect(id).unwrap();
        Knobs {
            values: effect
                .parameters()
                .iter()
                .map(|parameter| {
                    (
                        parameter.key.clone(),
                        parameter.clamp(parameter.denormalize(along)),
                    )
                })
                .collect(),
            bpm: BPM,
            sample_rate: RATE,
            harmony: None,
        }
    }

    fn published(id: &str, knobs: &Knobs, audio: &AudioBuffer) -> ResonanceFrame {
        let params: Vec<(&str, f32)> = knobs
            .values
            .iter()
            .map(|(key, value)| (key.as_ref(), *value))
            .collect();
        watched_effect(id, &params, audio, BPM).unwrap()
    }

    #[test]
    fn a_picture_is_chosen_by_the_effect_and_not_by_what_its_parameters_are_called() {
        assert_eq!(
            EffectPicture::of("auris.fx.cabinet"),
            Some(EffectPicture::Cabinet)
        );
        // An amplifier has a parameter called `cabinet`, and is not one.
        assert_eq!(
            EffectPicture::of("auris.fx.guitar_amp"),
            Some(EffectPicture::GuitarAmp)
        );
        assert_eq!(EffectPicture::Cabinet.kind(), ResonanceKind::Cabinet);
        assert_eq!(EffectPicture::GuitarAmp.kind(), ResonanceKind::Shaper);
        assert_eq!(EffectPicture::of("auris.fx.eq"), None);
        assert_eq!(EffectPicture::of("clap:com.example.reverb"), None);
    }

    #[test]
    fn every_picture_is_drawn_from_the_kind_of_frame_its_effect_publishes() {
        let silence = AudioBuffer::new(2, 4_800, RATE);
        for (id, picture) in EffectPicture::ALL {
            let frame = watched_effect(id, &[], &silence, BPM);
            assert_eq!(frame.map(|frame| frame.kind), Some(picture.kind()), "{id}");
        }
    }

    /// The readings in two different crates are matched up by their place in an array, so this is
    /// what notices when one of them moves.
    #[test]
    fn at_rest_an_effect_is_drawn_as_it_would_draw_itself_in_silence() {
        let silence = AudioBuffer::new(2, RATE as usize, RATE);
        let near = |one: f32, other: f32| (one - other).abs() <= 1.0e-3 * other.abs().max(1.0);
        for (id, picture) in EffectPicture::ALL {
            // The readings that are where the effect has got to, and not what it was told.
            let moving: &[usize] = match picture {
                EffectPicture::Body
                | EffectPicture::Plate
                | EffectPicture::Tape
                | EffectPicture::Valve
                | EffectPicture::Rotary => continue,
                EffectPicture::Chorus => &[0, 1, 2],
                EffectPicture::TranceGate => &[1, 2],
                EffectPicture::Granular => &[4],
                EffectPicture::PitchShift => &[4, 5],
                EffectPicture::RingMod => &[1, 2],
                _ => &[],
            };
            for along in [0.31, 0.77] {
                let knobs = knobs(id, along);
                let (ours, theirs) = (picture.at_rest(&knobs), published(id, &knobs, &silence));
                assert_eq!(ours.kind, theirs.kind);
                for (index, (ours, theirs)) in ours.values.iter().zip(theirs.values).enumerate() {
                    assert!(
                        moving.contains(&index) || near(*ours, theirs),
                        "reading {index} of {id} is {theirs}, and drawn at rest as {ours}"
                    );
                }
                let tuned = |frame: &ResonanceFrame| (frame.root, frame.classes);
                assert_eq!(tuned(&ours), tuned(&theirs), "{id}");
                assert_eq!(ours.string_count, theirs.string_count, "{id}");
                for (ours, theirs) in ours.strings.iter().zip(theirs.strings) {
                    assert!(
                        (ours.pitch - theirs.pitch).abs() <= 1.0e-4 * theirs.pitch.abs(),
                        "a string of {id} is at {}, and drawn at rest at {}",
                        theirs.pitch,
                        ours.pitch
                    );
                }
                // A curve is left out at rest when it is of what has been heard, and is
                // otherwise the effect's own.
                let curves = (
                    used(&ours.curve, ours.curve_len),
                    used(&theirs.curve, theirs.curve_len),
                );
                let traces = (
                    used(&ours.trace, ours.trace_len),
                    used(&theirs.trace, theirs.trace_len),
                );
                // The heads of a pitch shifter are somewhere else by now.
                let moving = picture == EffectPicture::PitchShift;
                for (ours, theirs) in [Some(curves), (!moving).then_some(traces)]
                    .into_iter()
                    .flatten()
                    .filter(|(ours, _)| !ours.is_empty())
                {
                    assert_eq!(ours.len(), theirs.len(), "{id}");
                    for (ours, theirs) in ours.iter().zip(theirs) {
                        assert!(
                            near(ours[0], theirs[0]) && near(ours[1], theirs[1]),
                            "{id} draws {theirs:?}, and at rest {ours:?}"
                        );
                    }
                }
                if picture == EffectPicture::GuitarAmp {
                    let pairs = ours.response.iter().zip(theirs.response);
                    assert!(pairs.into_iter().all(|(ours, theirs)| near(*ours, theirs)));
                }
            }
        }
    }

    #[test]
    fn every_plain_effect_has_something_to_draw_with_and_without_a_signal() {
        let theme = Theme::default();
        let tone: Vec<f32> = (0..RATE as usize / 2)
            .map(|frame| 0.5 * (frame as f32 * 440.0 / RATE as f32 * std::f32::consts::TAU).sin())
            .collect();
        let tone = AudioBuffer::from_planar(vec![tone.clone(), tone], RATE).unwrap();
        for (id, picture) in EffectPicture::ALL {
            let resonator = matches!(
                picture.kind(),
                ResonanceKind::Strings
                    | ResonanceKind::Body
                    | ResonanceKind::Plate
                    | ResonanceKind::Spring
                    | ResonanceKind::Tape
                    | ResonanceKind::Tube
                    | ResonanceKind::Rotary
            );
            let knobs = knobs(id, 0.5);
            let mut broken = published(id, &knobs, &tone);
            broken.values = [f32::NAN; 8];
            broken.curve = [[f32::INFINITY, f32::NAN]; RESONANCE_CURVE];
            broken.response.fill(f32::NEG_INFINITY);
            for frame in [
                picture.at_rest(&knobs),
                published(id, &knobs, &tone),
                // Whatever a frame says, a picture comes of it and not a panic.
                broken,
                ResonanceFrame::default(),
            ] {
                for language in [Language::English, Language::Japanese] {
                    let drawn = picture.draw(&Scene {
                        frame: &frame,
                        theme: &theme,
                        language,
                    });
                    assert_eq!(drawn.is_empty(), resonator, "{id}");
                }
            }
        }
    }

    #[test]
    fn what_an_effect_is_doing_is_told_from_its_switch_and_then_from_its_levels() {
        let loud = ResonanceFrame {
            input: 0.5,
            output: 0.5,
            ..ResonanceFrame::default()
        };
        assert_eq!(Activity::of(true, Some(&loud)), Activity::Live);
        // However loud the last thing it heard was, a bypassed effect is not at work.
        assert_eq!(Activity::of(false, Some(&loud)), Activity::Bypassed);
        assert_eq!(Activity::of(false, None), Activity::Bypassed);
        assert_eq!(Activity::of(true, None), Activity::Waiting);
        let silent = ResonanceFrame::default();
        assert_eq!(Activity::of(true, Some(&silent)), Activity::Waiting);
        // A tail with nothing going in is still something happening.
        let tail = ResonanceFrame {
            output: 0.01,
            ..silent
        };
        assert_eq!(Activity::of(true, Some(&tail)), Activity::Live);
    }

    #[test]
    fn numbers_are_written_with_a_real_minus_and_never_a_negative_nought() {
        assert_eq!(number(-12.34, 1), "−12.3");
        assert_eq!(number(-0.04, 1), "0.0");
        assert_eq!(number(3.0, 0), "3");
        assert_eq!(change(3.0, 1), "+3.0");
        assert_eq!(change(-3.0, 1), "−3.0");
        assert_eq!(change(0.04, 1), "0.0");
        assert_eq!(level(-18.04).as_deref(), Some("−18.0"));
        // The floor of the effects' levels is silence and not a reading.
        assert_eq!(level(SILENT_DB), None);
        assert_eq!(level(f32::NAN), None);
        assert_eq!(height(1.0), 1.0);
        assert!((height(0.001_f32.sqrt()) - 0.5).abs() < 1.0e-5);
        assert_eq!(
            [height(0.0), height(f32::NAN), height(9.0)],
            [0.0, 0.0, 1.0]
        );
    }

    #[test]
    fn an_axis_that_moves_with_a_parameter_does_it_in_steps() {
        for (wanted, end) in [
            (0.03, 0.05),
            (0.9, 1.0),
            (1.0, 1.0),
            (1.01, 2.0),
            (4.2, 5.0),
            (7.0, 10.0),
            (26.0, 50.0),
        ] {
            let found = round_up(wanted);
            assert!((found - end).abs() < 1.0e-4 * end, "{wanted}: {found}");
        }
        assert_eq!([round_up(0.0), round_up(f32::NAN)], [1.0, 1.0]);
        assert_eq!(up_to(1.7, "s"), Axis::even(0.0, 2.0, 0.5, "s"));
        assert_eq!(up_to(5.0, "s"), Axis::even(0.0, 5.0, 1.0, "s"));
        assert_eq!(up_to(0.4, "s"), Axis::even(0.0, 0.5, 0.1, "s"));
    }
}
