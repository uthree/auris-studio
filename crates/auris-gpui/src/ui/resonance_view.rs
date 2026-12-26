//! An effect at work, live, beside its parameters.
//!
//! [`super::effect_view`] says which picture an effect has. This follows the effect the open
//! window holds, draws the card every picture sits in, and draws the effects that are modelled
//! as a moving thing: the strings one hangs beside a track, the box or the plate it puts the
//! track through, the springs, the tape, the valve or the rotors.
//!
//! What an effect published last is not always what it is doing. Nothing runs a bypassed effect
//! or one on a muted track, so its last frame stays where it was, as loud as it was;
//! [`ResonanceView::follow`] is what lets go of it, and [`Activity`] what the card says instead.
//!
//! The moving things are the same pictures as a physical instrument's. Sympathetic
//! strings are a [`StringLane`] each, labelled with the note they are tuned to and lit by how
//! strongly they ring, under the chord or scale they are following and over a stem per string of
//! how loud it is. A body is the plate [`super::physical_stage`] draws for an instrument's
//! soundboard, turning under the pointer, over the curve of what it does to a signal. A plate
//! reverb's sheet is drawn the same way, rippling; a spring tank's coils are lanes like
//! strings. The tape, the valve and the rotary speaker have no surface to show, so they show
//! the curve their physics runs along — the oxide's hysteresis loop, the valve's load line —
//! and where on it they are, or the cabinet from above.
//!
//! Nothing here can be touched: an effect has no note to play. What it shows is what the track
//! going through it is doing to it. Everything a picture decides is a free function, because the
//! view cannot be asserted on and those can.

use std::time::{Duration, Instant};

use atelier::plot::{LinePlot, Plot3d, Series, Shading};
use atelier::viz::StringLane;
use atelier::{
    Badge, Button, Card, ControlSize, Label, LevelMeter, SectionHeader, StatusDot, TextColor,
    TextSize, Tone,
};
use auris_i18n::Key;
use auris_session::prelude::*;
use auris_session::{
    RESONANCE_CURVE, RESONANCE_HIGH_HZ, RESONANCE_LOW_HZ, RESONANCE_MODES, RESONANCE_POINTS,
    RESONANCE_RESPONSE, RESONANCE_STRINGS, ResonanceFrame, response_hz,
};
use gpui::{AnyElement, Context, div, prelude::*, px};

use super::effect_view::{Activity, EffectPicture, Knobs, Scene};
use super::physical_model::voice_color;
use super::physical_stage::{PLATE, body_surface};
use super::plugin_window::PluginSubject;
use crate::{app::AurisApp, theme::Theme};

/// The quietest a string's level is drawn, in decibels re unity.
const FLOOR_DB: f32 = -72.0;
/// How far above and below the body's average its response curve is drawn, in decibels.
const RESPONSE_RANGE: (f32, f32) = (-30.0, 18.0);

/// How long an effect may publish nothing before the last thing it published is not what it is
/// doing any more. It publishes thirty times a second, and a graph being rebuilt around it is
/// quiet for less than this.
const STILL: Duration = Duration::from_millis(500);

/// What the window is showing of an effect.
#[derive(Debug)]
pub(crate) struct ResonanceView {
    /// The effect being drawn and its picture, if the open window holds one that has a picture.
    pub(crate) shown: Option<(EffectSlotId, EffectPicture)>,
    /// What it is doing now, or `None` while nothing is running it.
    pub(crate) frame: Option<ResonanceFrame>,
    /// How many frames it had published when last looked at.
    published: u32,
    /// When it was last found to have published another.
    heard: Option<Instant>,
    /// How much the motion is enlarged to be seen.
    pub(crate) gain: f32,
    /// The angle the body is seen from: azimuth and elevation, in degrees.
    pub(crate) orbit: (f32, f32),
}

impl Default for ResonanceView {
    fn default() -> Self {
        Self {
            shown: None,
            frame: None,
            published: 0,
            heard: None,
            gain: 24.0,
            orbit: (-32., 34.),
        }
    }
}

impl ResonanceView {
    /// Takes in how many frames the effect has published by `now`, and the newest of them.
    ///
    /// A frame is what the effect is doing for as long as others keep coming after it. Once none
    /// has come for [`STILL`] nothing runs the effect, and what it was doing when it was last run
    /// is over however loud it was.
    fn follow(&mut self, published: u32, newest: Option<ResonanceFrame>, now: Instant) {
        if published != self.published {
            self.published = published;
            // A rebuilt effect starts counting again, and has nothing to say at first.
            if newest.is_some() {
                self.frame = newest;
                self.heard = Some(now);
            }
        }
        if self
            .heard
            .is_none_or(|heard| now.duration_since(heard) >= STILL)
        {
            self.frame = None;
        }
    }

    /// Lets go of what is shown, and leaves out the frames `published` up to now.
    fn forget(&mut self, published: u32) {
        self.published = published;
        self.frame = None;
        self.heard = None;
    }
}

/// A value as it is drawn, from -1 to 1, at the display's `gain`.
fn shown(value: f32, gain: f32) -> f32 {
    if value.is_finite() {
        (value * gain).clamp(-1., 1.)
    } else {
        0.
    }
}

/// One string's shape along its length, as a lane draws it.
pub(crate) fn string_points(points: &[f32], gain: f32) -> Vec<f32> {
    points.iter().map(|point| shown(*point, gain)).collect()
}

/// A string's level as a height from zero at [`FLOOR_DB`] to one at unity.
pub(crate) fn level_height(level: f32) -> f32 {
    if level.partial_cmp(&0.) != Some(std::cmp::Ordering::Greater) || !level.is_finite() {
        return 0.;
    }
    (1. - 20. * level.log10() / FLOOR_DB).clamp(0., 1.)
}

/// How much wider than deep the plate a body is drawn as, by its choice on the effect.
pub(crate) fn body_aspect(choice: f32) -> f32 {
    match choice.round() as i32 {
        // A guitar's waist, a violin's and a cello's longer corpus, a grand's harp shape, a
        // dulcimer's trapezoid and a cabinet's square front.
        0 => 1.25,
        1 | 2 => 1.7,
        3 => 1.6,
        4 => 2.2,
        _ => 1.0,
    }
}

/// The response curve on a logarithmic frequency axis, as `(log10 Hz, dB)`.
pub(crate) fn response_points(response: &[f32; RESONANCE_RESPONSE]) -> Vec<(f32, f32)> {
    response
        .iter()
        .enumerate()
        .map(|(index, db)| {
            let db = if db.is_finite() {
                *db
            } else {
                RESPONSE_RANGE.0
            };
            (
                response_hz(index).log10(),
                db.clamp(RESPONSE_RANGE.0, RESPONSE_RANGE.1),
            )
        })
        .collect()
}

/// The pitch classes a bank is tuned to, root first and then upwards: "D · D F# A".
pub(crate) fn tuning_text(root: i32, classes: u16) -> Option<String> {
    if !(0..12).contains(&root) || classes & 0x0FFF == 0 {
        return None;
    }
    let names: Vec<&str> = (0..12)
        .map(|step| (root + step) % 12)
        .filter(|class| classes & (1 << class) != 0)
        .map(|class| PitchClass::new(class).sharp_name())
        .collect();
    Some(format!(
        "{} · {}",
        PitchClass::new(root).sharp_name(),
        names.join(" ")
    ))
}

/// A frame's curve or trace as plot points, leaving out what is not a number.
pub(crate) fn curve_points(points: &[[f32; 2]], len: usize) -> Vec<(f32, f32)> {
    points[..len.min(points.len())]
        .iter()
        .filter(|[x, y]| x.is_finite() && y.is_finite())
        .map(|[x, y]| (*x, *y))
        .collect()
}

/// A bank of strings nothing is ringing: as many as there are, each on the note it is tuned to.
pub(super) fn strings_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let setting = ["tuning", "root", "scale"].map(|key| knobs.get(key));
    (frame.root, frame.classes) = sympathetic_tuning(setting, knobs.harmony.as_ref());
    let notes = sympathetic_notes(frame.classes, knobs.get("octave"));
    frame.string_count = (knobs.get("strings").round() as usize).min(notes.len());
    for (string, note) in frame.strings[..frame.string_count].iter_mut().zip(notes) {
        string.pitch = note;
    }
}

/// A tank of springs nothing is shaking.
pub(super) fn springs_at_rest(frame: &mut ResonanceFrame, knobs: &Knobs) {
    let [length, dispersion, drive] =
        ["length", "dispersion", "drive_db"].map(|key| knobs.get(key));
    let transits = spring_transits(length);
    frame.string_count = transits.len();
    for (spring, seconds) in frame.strings.iter_mut().zip(transits) {
        spring.pitch = seconds;
    }
    frame.curve = spring_delay(length, dispersion, knobs.sample_rate);
    frame.curve_len = RESONANCE_CURVE;
    // The curve goes as far as the springs carry anything.
    frame.values[..2].copy_from_slice(&[frame.curve[RESONANCE_CURVE - 1][0], drive]);
}

/// The smallest range holding every `y`, and at least `floor` either side of the middle.
pub(crate) fn span_of(points: &[(f32, f32)], floor: f32) -> (f32, f32) {
    let (low, high) = points
        .iter()
        .fold((f32::MAX, f32::MIN), |(low, high), (_, y)| {
            (low.min(*y), high.max(*y))
        });
    if low > high {
        return (-floor, floor);
    }
    let middle = 0.5 * (low + high);
    let half = (0.5 * (high - low) * 1.1).max(floor);
    (middle - half, middle + half)
}

/// The plate's sheet as a surface over [`RESONANCE_POINTS`] by [`RESONANCE_STRINGS`], row by
/// row from the near edge.
pub(crate) fn plate_surface(frame: &ResonanceFrame, gain: f32) -> Vec<f32> {
    let rows = frame.string_count.min(RESONANCE_STRINGS);
    frame.strings[..rows]
        .iter()
        .flat_map(|row| row.points.iter().map(|point| shown(*point, gain)))
        .collect()
}

/// How much wider than deep a plate reverb's sheet is: two metres by one.
const PLATE_ASPECT: f32 = 2.0;

/// The rotary cabinet from above, listener at the bottom: the horn as a line through the
/// centre, the drum as a shorter one with its opening at one end, and the two microphones.
/// An angle of zero faces the listener.
pub(crate) fn rotary_top(values: &[f32]) -> [Vec<(f32, f32)>; 3] {
    let at = |angle: f32, radius: f32| (radius * angle.sin(), -radius * angle.cos());
    let (horn, drum) = (values[0], values[1]);
    let spread = values[6].to_radians();
    let horn_line = vec![
        at(horn + std::f32::consts::PI, 0.75),
        (0., 0.),
        at(horn, 1.),
    ];
    let drum_line = vec![(0., 0.), at(drum, 0.6)];
    let mics = vec![at(-0.5 * spread, 1.45), at(0.5 * spread, 1.45)];
    [horn_line, drum_line, mics]
}

/// The outline of a circle of `radius` about the centre, as a closed line.
fn circle(radius: f32) -> Vec<(f32, f32)> {
    (0..=48)
        .map(|step| {
            let angle = std::f32::consts::TAU * step as f32 / 48.;
            (radius * angle.cos(), radius * angle.sin())
        })
        .collect()
}

/// A number for a status line: one decimal place, and nothing if it is not a number.
fn number(value: f32, places: usize) -> String {
    if value.is_finite() {
        format!("{value:.places$}")
    } else {
        "–".into()
    }
}

impl AurisApp {
    /// The effect `subject` names, its picture and whether it is switched on, or `None` when it
    /// is not an effect or has no picture.
    pub(crate) fn effect_picture(
        &self,
        subject: PluginSubject,
    ) -> Option<(EffectSlotId, EffectPicture, bool)> {
        let PluginSubject::Insert { slot, .. } = subject else {
            return None;
        };
        let (id, enabled) = self.resolve_plugin(subject)?;
        Some((slot, EffectPicture::of(&id)?, enabled))
    }

    /// Follows the open plugin window: watches the effect it holds, if that has a picture, and
    /// takes its newest frame. Asked on every tick, like the physical view.
    pub(crate) fn poll_resonance_view(&mut self) {
        let effect = self
            .plugin_window
            .and_then(|window| self.effect_picture(window.subject));
        let shown = effect.map(|(slot, picture, _)| (slot, picture));
        let changed = shown != self.resonance_view.shown;
        if changed {
            self.resonance_view.shown = shown;
            self.session
                .watch_effect_resonance(shown.map(|(slot, _)| slot));
        }
        let Some((slot, _, enabled)) = effect else {
            self.resonance_view.forget(0);
            return;
        };
        let published = self.session.effect_resonance_count(slot);
        if changed || !enabled {
            self.resonance_view.forget(published);
        } else {
            let newest = self.session.effect_resonance(slot);
            self.resonance_view
                .follow(published, newest, Instant::now());
        }
    }

    /// Where the parameters of the effect in `slot` are, for a picture drawn while nothing runs
    /// it.
    fn effect_knobs(
        &mut self,
        subject: PluginSubject,
        slot: EffectSlotId,
        picture: EffectPicture,
    ) -> Knobs {
        let descriptors = self.session.effect_descriptors(slot);
        let values = descriptors
            .iter()
            .map(|descriptor| {
                let target = subject.param_target(descriptor.id);
                let value = self.session.param_value(target, descriptor);
                (descriptor.key.clone(), value)
            })
            .collect();
        Knobs {
            values,
            bpm: self.project().tempo_map.bpm_at(self.session.playhead()),
            sample_rate: self.session.sample_rate(),
            // Laid out afresh each time it is asked for, so only for what is tuned to it.
            harmony: (picture == EffectPicture::Strings)
                .then(|| self.session.harmony_at_playhead())
                .flatten(),
        }
    }

    /// The picture of the effect `subject` names, or `None` when it has none.
    pub(crate) fn resonance_display(
        &mut self,
        subject: PluginSubject,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.poll_resonance_view();
        let (slot, picture, enabled) = self.effect_picture(subject)?;
        let knobs = self.effect_knobs(subject, slot, picture);
        let live = self
            .resonance_view
            .frame
            .filter(|frame| frame.kind == picture.kind());
        let activity = Activity::of(enabled, live.as_ref());
        let frame = live.unwrap_or_else(|| picture.at_rest(&knobs));
        let theme = self.theme.clone();
        let inside = match picture {
            EffectPicture::Strings => self.resonance_strings(&frame, &theme, cx),
            EffectPicture::Body => self.resonance_body(&frame, knobs.get("body"), &theme, cx),
            EffectPicture::Plate => self.resonance_plate(&frame, &theme, cx),
            EffectPicture::Springs => self.resonance_springs(&frame, &theme, cx),
            EffectPicture::Tape => self.resonance_tape(&frame, &theme),
            EffectPicture::Valve => self.resonance_tube(&frame, &theme),
            EffectPicture::Rotary => self.resonance_rotary(&frame, &theme),
            plain => plain.draw(&Scene {
                frame: &frame,
                theme: &theme,
                language: self.language,
            }),
        };
        let card = self.resonance_card(picture, activity, &frame, &theme, inside);
        Some(
            div()
                .id("resonance-view")
                .debug_selector(|| "resonance-view".into())
                .flex()
                .flex_col()
                .w_full()
                .gap(theme.atelier.spacing.lg)
                .child(card)
                .into_any_element(),
        )
    }

    fn resonance_gain_button(&self, cx: &mut Context<Self>) -> Button {
        Button::new(
            "resonance-gain",
            format!(
                "{}: {:.0}×",
                self.t(Key::VisualizerDisplayGain),
                self.resonance_view.gain
            ),
        )
        .ghost()
        .size(ControlSize::Small)
        .on_click(cx.listener(|this, _, _, cx| {
            this.resonance_view.gain = match this.resonance_view.gain as u32 {
                6 => 24.,
                24 => 96.,
                _ => 6.,
            };
            cx.notify();
        }))
    }

    /// The meters for what goes in and what comes out, or what a thing that rings gives back.
    fn resonance_meters(
        &self,
        picture: EffectPicture,
        frame: &ResonanceFrame,
        theme: &Theme,
    ) -> AnyElement {
        let spacing = theme.atelier.spacing;
        let meter = |label: &'static str, level: f32| {
            div()
                .flex()
                .items_center()
                .gap(spacing.sm)
                .flex_1()
                .child(
                    Label::new(label)
                        .size(TextSize::XSmall)
                        .color(TextColor::Muted),
                )
                .child(
                    div().flex_1().min_w_0().child(
                        LevelMeter::db(gain_to_db(level))
                            .horizontal()
                            .thickness(px(6.)),
                    ),
                )
        };
        let output = if picture.rings() {
            Key::ResonanceOutput
        } else {
            Key::EffectOutput
        };
        div()
            .flex()
            .gap(spacing.lg)
            .child(meter(self.t(Key::ResonanceInput), frame.input))
            .child(meter(self.t(output), frame.output))
            .into_any_element()
    }

    fn resonance_strings(
        &self,
        frame: &ResonanceFrame,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tokens = &theme.atelier;
        let spacing = tokens.spacing;
        let gain = self.resonance_view.gain;
        let count = frame.string_count.min(frame.strings.len());
        let loudest = frame.strings[..count]
            .iter()
            .map(|string| string.level)
            .fold(0., f32::max);
        let tuning = tuning_text(frame.root, frame.classes)
            .unwrap_or_else(|| self.t(Key::ResonanceNoTuning).to_owned());
        let mut lanes = div()
            .id("resonance-strings")
            .debug_selector(|| "resonance-strings".into())
            .flex()
            .flex_col()
            .gap(spacing.xxs);
        for string in &frame.strings[..count] {
            let color = voice_color(theme, string.pitch);
            let ringing = string.level > 1.0e-4;
            let mut lane = StringLane::new(string_points(&string.points, gain)).color(color);
            if !ringing {
                lane = lane.inactive();
            }
            lanes = lanes.child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing.md)
                    .h(gpui::rems(1.75))
                    .child(
                        div()
                            .w(gpui::rems(3.5))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(spacing.xs)
                            .child(StatusDot::new(if ringing {
                                color
                            } else {
                                tokens.colors.text_faint
                            }))
                            .child(
                                Label::new(midi_name(string.pitch.round().clamp(0., 127.) as i32))
                                    .mono()
                                    .size(TextSize::XSmall),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded(tokens.shape.radius_sm)
                            .bg(tokens.colors.sunken)
                            .child(lane),
                    )
                    .child(
                        div().h_full().py(spacing.xxs).child(
                            LevelMeter::new(if loudest > 0. {
                                (string.level / loudest).clamp(0., 1.)
                            } else {
                                0.
                            })
                            .thickness(px(4.)),
                        ),
                    ),
            );
        }
        let (low, high) = frame.strings[..count]
            .iter()
            .fold((f32::MAX, f32::MIN), |(low, high), string| {
                (low.min(string.pitch), high.max(string.pitch))
            });
        let (low, high) = if count == 0 {
            (36., 84.)
        } else {
            (low - 1., high + 1.)
        };
        let mut levels = LinePlot::new().x_range(low, high).y_range(0., 1.);
        for string in &frame.strings[..count] {
            levels = levels.series(
                Series::stems(vec![(string.pitch, level_height(string.level))])
                    .color(voice_color(theme, string.pitch)),
            );
        }
        vec![
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(spacing.sm)
                .child(self.resonance_gain_button(cx))
                .child(
                    Label::new(format!("{}: {tuning}", self.t(Key::ResonanceTunedTo)))
                        .size(TextSize::Small)
                        .mono(),
                )
                .into_any_element(),
            lanes.into_any_element(),
            self.resonance_caption(self.t(Key::ResonanceStringLevels), true),
            self.resonance_well(theme, 6., levels.into_any_element()),
        ]
    }

    fn resonance_body(
        &self,
        frame: &ResonanceFrame,
        choice: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tokens = &theme.atelier;
        let aspect = body_aspect(choice);
        let (columns, rows) = PLATE;
        let modes: [f32; RESONANCE_MODES] = frame.modes;
        let plate = Plot3d::new()
            .id("resonance-body-plot")
            .shading(Shading::Smooth)
            .surface(
                columns,
                rows,
                body_surface(&modes, aspect, self.resonance_view.gain),
                (0., aspect),
                (0., 1.),
            )
            .z_range(-1., 1.);
        let plate = self.resonance_orbiting_plot(plate, cx);
        let response = LinePlot::new()
            .x_range(RESONANCE_LOW_HZ.log10(), RESONANCE_HIGH_HZ.log10())
            .y_range(RESPONSE_RANGE.0, RESPONSE_RANGE.1)
            .series(
                Series::line(vec![
                    (RESONANCE_LOW_HZ.log10(), 0.),
                    (RESONANCE_HIGH_HZ.log10(), 0.),
                ])
                .color(tokens.colors.text_faint)
                .faint(),
            )
            .series(Series::line(response_points(&frame.response)).color(tokens.colors.accent));
        vec![
            div()
                .flex()
                .items_center()
                .gap(tokens.spacing.sm)
                .child(self.resonance_gain_button(cx))
                .into_any_element(),
            self.resonance_well(
                theme,
                15.,
                div()
                    .size_full()
                    .cursor_grab()
                    .child(plate)
                    .into_any_element(),
            ),
            self.resonance_caption(self.t(Key::ResonanceBodyCaption), false),
            self.resonance_caption(self.t(Key::ResonanceResponse), true),
            self.resonance_well(theme, 7., response.into_any_element()),
        ]
    }

    /// A sunken well of `height` rems around a plot.
    fn resonance_well(&self, theme: &Theme, height: f32, plot: AnyElement) -> AnyElement {
        let tokens = &theme.atelier;
        div()
            .h(gpui::rems(height))
            .rounded(tokens.shape.radius_sm)
            .bg(tokens.colors.sunken)
            .overflow_hidden()
            .p(tokens.spacing.xs)
            .child(plot)
            .into_any_element()
    }

    /// The card an effect's picture sits in: what it is and whether it is happening, what is
    /// `inside` it, and the levels on either side of the effect.
    fn resonance_card(
        &self,
        picture: EffectPicture,
        activity: Activity,
        frame: &ResonanceFrame,
        theme: &Theme,
        inside: Vec<AnyElement>,
    ) -> AnyElement {
        let spacing = theme.atelier.spacing;
        let (id, title, hint) = picture.card();
        let note = match activity {
            Activity::Bypassed => Key::EffectBypassedHint,
            _ if picture.rings() => Key::ResonanceWaiting,
            _ => Key::EffectWaiting,
        };
        // One line whatever it says, and there while it has nothing to say: in a narrow window
        // the parameters are under the card, and must not move whenever the music stops.
        let note = div()
            .w_full()
            .min_w_0()
            .when(activity == Activity::Live, |note| note.invisible())
            .child(
                Label::new(self.t(note))
                    .size(TextSize::XSmall)
                    .color(TextColor::Faint)
                    .truncate(),
            );
        Card::new()
            .id(id)
            .debug_selector(move || id.into())
            .w_full()
            .flex_shrink_0()
            .p(spacing.lg)
            .gap(spacing.md)
            .child(
                SectionHeader::new(self.t(title))
                    .description(self.t(hint))
                    .action(activity.badge(self.language)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(spacing.md)
                    // It is still what the effect is set to, and nothing the track goes through.
                    .when(activity == Activity::Bypassed, |inside| {
                        inside.opacity(0.55)
                    })
                    .children(inside)
                    .child(self.resonance_meters(picture, frame, theme)),
            )
            .child(note)
            .into_any_element()
    }

    fn resonance_caption(&self, text: impl Into<gpui::SharedString>, muted: bool) -> AnyElement {
        Label::new(text)
            .size(TextSize::XSmall)
            .color(if muted {
                TextColor::Muted
            } else {
                TextColor::Faint
            })
            .into_any_element()
    }

    fn resonance_orbiting_plot(&self, plot: Plot3d, cx: &mut Context<Self>) -> Plot3d {
        let (azimuth, elevation) = self.resonance_view.orbit;
        let app = cx.entity().downgrade();
        plot.view(azimuth, elevation)
            .on_orbit(move |angles, _, cx| {
                if let Some(app) = app.upgrade() {
                    app.update(cx, |this, cx| {
                        this.resonance_view.orbit = *angles;
                        cx.notify();
                    });
                }
            })
    }

    fn resonance_plate(
        &self,
        frame: &ResonanceFrame,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tokens = &theme.atelier;
        let rows = frame.string_count.min(RESONANCE_STRINGS);
        let mut sheet = Plot3d::new()
            .id("resonance-plate-plot")
            .shading(Shading::Smooth)
            .z_range(-1., 1.);
        if rows >= 2 {
            sheet = sheet.surface(
                RESONANCE_POINTS,
                rows,
                plate_surface(frame, self.resonance_view.gain),
                (0., PLATE_ASPECT),
                (0., 1.),
            );
        }
        let marks = [(2, 3), (4, 5), (6, 7)]
            .iter()
            .map(|(x, y)| [frame.values[*x] * PLATE_ASPECT, frame.values[*y], 0.])
            .collect();
        sheet = sheet.scatter(marks, Some(tokens.colors.accent));
        let sheet = self.resonance_orbiting_plot(sheet, cx);
        let decay = curve_points(&frame.curve, frame.curve_len);
        let top = decay
            .iter()
            .map(|(_, seconds)| *seconds)
            .filter(|seconds| seconds.is_finite())
            .fold(1., f32::max);
        let decay_plot = LinePlot::new()
            .x_range(50f32.log10(), 16_000f32.log10())
            .y_range(0., top * 1.1)
            .series(Series::line(decay).color(tokens.colors.accent));
        vec![
            div()
                .flex()
                .items_center()
                .gap(tokens.spacing.sm)
                .child(self.resonance_gain_button(cx))
                .into_any_element(),
            self.resonance_well(
                theme,
                14.,
                div()
                    .size_full()
                    .cursor_grab()
                    .child(sheet)
                    .into_any_element(),
            ),
            self.resonance_caption(self.t(Key::ResonancePlateCaption), false),
            self.resonance_caption(self.t(Key::ResonancePlateDecay), true),
            self.resonance_well(theme, 6., decay_plot.into_any_element()),
        ]
    }

    fn resonance_springs(
        &self,
        frame: &ResonanceFrame,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let tokens = &theme.atelier;
        let spacing = tokens.spacing;
        let gain = self.resonance_view.gain;
        let count = frame.string_count.min(frame.strings.len());
        let mut lanes = div()
            .id("resonance-springs")
            .debug_selector(|| "resonance-springs".into())
            .flex()
            .flex_col()
            .gap(spacing.xxs);
        for (index, spring) in frame.strings[..count].iter().enumerate() {
            let ringing = spring.level > 1.0e-4;
            let mut lane =
                StringLane::new(string_points(&spring.points, gain)).color(tokens.colors.accent);
            if !ringing {
                lane = lane.inactive();
            }
            lanes = lanes.child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing.md)
                    .h(gpui::rems(2.25))
                    .child(
                        div()
                            .w(gpui::rems(4.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(spacing.xs)
                            .child(StatusDot::new(if ringing {
                                tokens.colors.accent
                            } else {
                                tokens.colors.text_faint
                            }))
                            .child(
                                Label::new(format!(
                                    "{} · {} ms",
                                    index + 1,
                                    number(spring.pitch * 1_000., 0)
                                ))
                                .mono()
                                .size(TextSize::XSmall),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded(tokens.shape.radius_sm)
                            .bg(tokens.colors.sunken)
                            .child(lane),
                    ),
            );
        }
        let delay = curve_points(&frame.curve, frame.curve_len);
        let (low, high) = span_of(&delay, 1.);
        let delay_plot = LinePlot::new()
            .x_range(0., frame.values[0].max(1.))
            .y_range(low.max(0.), high)
            .series(Series::line(delay).color(tokens.colors.accent));
        vec![
            div()
                .flex()
                .items_center()
                .gap(spacing.sm)
                .child(self.resonance_gain_button(cx))
                .into_any_element(),
            lanes.into_any_element(),
            self.resonance_caption(self.t(Key::ResonanceSpringDelay), true),
            self.resonance_well(theme, 6., delay_plot.into_any_element()),
        ]
    }

    fn resonance_tape(&self, frame: &ResonanceFrame, theme: &Theme) -> Vec<AnyElement> {
        let tokens = &theme.atelier;
        let trace = curve_points(&frame.trace, frame.trace_len);
        let field = trace.iter().map(|(h, _)| h.abs()).fold(0.5, f32::max) * 1.1;
        let faint = tokens.colors.text_faint;
        let loop_plot = LinePlot::new()
            .x_range(-field, field)
            .y_range(-1., 1.)
            .series(
                Series::line(vec![(-field, 0.), (field, 0.)])
                    .color(faint)
                    .faint(),
            )
            .series(Series::line(vec![(0., -1.), (0., 1.)]).color(faint).faint())
            .series(Series::line(trace).color(tokens.colors.accent))
            .series(
                Series::markers(vec![(frame.values[7], frame.values[6])])
                    .color(tokens.colors.accent),
            );
        let speed = curve_points(&frame.curve, frame.curve_len);
        let (low, high) = span_of(&speed, 0.2);
        let speed_plot = LinePlot::new()
            .x_range(-2., 0.)
            .y_range(low, high)
            .series(Series::line(vec![(-2., 0.), (0., 0.)]).color(faint).faint())
            .series(Series::line(speed).color(tokens.colors.accent));
        let status = self
            .t(Key::ResonanceTapeStatus)
            .replace("{speed}", &number(frame.values[3], 1))
            .replace("{offset}", &format!("{:+.2}", frame.values[0]));
        vec![
            Label::new(status)
                .size(TextSize::Small)
                .mono()
                .into_any_element(),
            self.resonance_caption(self.t(Key::ResonanceTapeLoop), true),
            self.resonance_well(theme, 12., loop_plot.into_any_element()),
            self.resonance_caption(self.t(Key::ResonanceTapeSpeed), true),
            self.resonance_well(theme, 5., speed_plot.into_any_element()),
        ]
    }

    fn resonance_tube(&self, frame: &ResonanceFrame, theme: &Theme) -> Vec<AnyElement> {
        let tokens = &theme.atelier;
        let curve = curve_points(&frame.curve, frame.curve_len);
        let trace = curve_points(&frame.trace, frame.trace_len);
        let supply = if frame.values[4] > 0. {
            frame.values[4]
        } else {
            300.
        };
        let (bias, rest) = (frame.values[0], frame.values[1]);
        let plot = LinePlot::new()
            .x_range(-8., 2.)
            .y_range(0., supply)
            .series(
                Series::line(vec![(0., 0.), (0., supply)])
                    .color(tokens.colors.text_faint)
                    .faint(),
            )
            .series(Series::line(curve).color(tokens.colors.text_muted))
            .series(Series::markers(trace).color(tokens.colors.accent))
            .series(Series::markers(vec![(bias, rest)]).color(tokens.colors.text_faint));
        // Every number as wide as it gets, so that what is after them stays where it is.
        let status = self
            .t(Key::ResonanceTubeStatus)
            .replace("{bias}", &format!("{:>5}", number(bias, 2)))
            .replace("{plate}", &format!("{:>3}", number(rest, 0)))
            .replace("{cathode}", &format!("{:>4}", number(frame.values[2], 2)));
        // The grid conducts for parts of a cycle, so this lights up and goes out in its place.
        let conducting = frame.values[6] > 0.5;
        let line = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(tokens.spacing.sm)
            .child(Label::new(status).size(TextSize::Small).mono())
            .child(
                div()
                    .debug_selector(|| "resonance-grid-conducting".into())
                    .flex_none()
                    .when(!conducting, |badge| badge.opacity(0.35))
                    .child(
                        Badge::new(self.t(Key::ResonanceGridConducting)).tone(if conducting {
                            Tone::Accent
                        } else {
                            Tone::Neutral
                        }),
                    ),
            );
        vec![
            line.into_any_element(),
            self.resonance_caption(self.t(Key::ResonanceTubeCurve), true),
            self.resonance_well(theme, 13., plot.into_any_element()),
        ]
    }

    fn resonance_rotary(&self, frame: &ResonanceFrame, theme: &Theme) -> Vec<AnyElement> {
        let tokens = &theme.atelier;
        let faint = tokens.colors.text_faint;
        let [horn, drum, mics] = rotary_top(&frame.values);
        let top = LinePlot::new()
            .x_range(-1.7, 1.7)
            .y_range(-1.7, 1.7)
            .grid(false)
            .series(Series::line(circle(1.)).color(faint).faint())
            .series(Series::line(circle(0.6)).color(faint).faint())
            .series(Series::line(drum).color(tokens.colors.text_muted))
            .series(Series::line(horn).color(tokens.colors.accent))
            .series(Series::markers(mics).color(tokens.colors.text_muted));
        let horn_speeds = curve_points(&frame.curve, frame.curve_len);
        let drum_speeds = curve_points(&frame.trace, frame.trace_len);
        let start = horn_speeds.first().map_or(-6., |(time, _)| *time);
        let speeds = LinePlot::new()
            .x_range(start.min(-0.1), 0.)
            .y_range(0., 7.5)
            .legend(true)
            .series(
                Series::line(horn_speeds)
                    .color(tokens.colors.accent)
                    .name(self.t(Key::ResonanceHorn)),
            )
            .series(
                Series::line(drum_speeds)
                    .color(tokens.colors.text_muted)
                    .name(self.t(Key::ResonanceDrum)),
            );
        let status = self
            .t(Key::ResonanceRotaryStatus)
            .replace("{horn}", &number(frame.values[2], 2))
            .replace("{horn_target}", &number(frame.values[4], 2))
            .replace("{drum}", &number(frame.values[3], 2))
            .replace("{drum_target}", &number(frame.values[5], 2));
        let spacing = tokens.spacing;
        vec![
            Label::new(status)
                .size(TextSize::Small)
                .mono()
                .into_any_element(),
            div()
                .flex()
                .gap(spacing.md)
                .child(
                    div()
                        .w(gpui::rems(12.))
                        .flex_shrink_0()
                        .child(self.resonance_well(theme, 12., top.into_any_element())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(spacing.xs)
                        .children([
                            self.resonance_caption(self.t(Key::ResonanceRotarySpeeds), true),
                            self.resonance_well(theme, 10.5, speeds.into_any_element()),
                        ]),
                )
                .into_any_element(),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{auxiliary_window::Surface, harness};
    use auris_i18n::Language;
    use auris_session::testkit::watched_effect;
    use auris_session::{ResonanceKind, plugin_catalogue};
    use gpui::{Entity, TestAppContext, VisualTestContext, size};

    /// Puts `effect` on the master bus and opens it with room for its picture beside its
    /// parameters.
    fn open_effect(
        app: &Entity<AurisApp>,
        cx: &mut VisualTestContext,
        effect: &str,
    ) -> (EffectSlotId, VisualTestContext) {
        let slot = app.update(cx, |app, cx| {
            app.close_plugin_window();
            let slot = app.session.add_effect(None, effect).unwrap();
            app.open_plugin_window(PluginSubject::Insert { track: None, slot });
            cx.notify();
            slot
        });
        harness::paint(app, cx);
        let handle = app.read_with(cx, |app, _| app.auxiliary_windows[&Surface::Plugin]);
        let mut utility = VisualTestContext::from_window(handle.into(), cx);
        harness::resize(app, &mut utility, WIDE);
        (slot, utility)
    }

    /// A window with room for a picture beside its parameters, and a slightly narrower one.
    const WIDE: gpui::Size<gpui::Pixels> = size(px(1080.), px(760.));
    const NARROWER: gpui::Size<gpui::Pixels> = size(px(1040.), px(760.));

    /// Which of the three things a card can say of what is in it is being said now.
    ///
    /// A test window never forgets where it drew a thing it no longer draws. What is still there
    /// is what moves when the right edge of the window does.
    fn says(app: &Entity<AurisApp>, cx: &mut VisualTestContext) -> Vec<Activity> {
        const BADGES: [(Activity, &str); 3] = [
            (Activity::Live, "resonance-live"),
            (Activity::Waiting, "resonance-waiting"),
            (Activity::Bypassed, "resonance-bypassed"),
        ];
        let mut places = |size| {
            harness::resize(app, cx, size);
            BADGES.map(|(_, badge)| cx.debug_bounds(badge))
        };
        let (narrower, wide) = (places(NARROWER), places(WIDE));
        BADGES
            .into_iter()
            .zip(narrower.into_iter().zip(wide))
            .filter(|(_, (narrower, wide))| narrower != wide)
            .map(|((activity, _), _)| activity)
            .collect()
    }

    /// A window too narrow for the parameters to be beside the picture: they are under it.
    const STACKED: gpui::Size<gpui::Pixels> = size(px(700.), px(760.));

    /// Where a thing that was drawn is.
    fn place(cx: &mut VisualTestContext, name: &'static str) -> gpui::Bounds<gpui::Pixels> {
        cx.debug_bounds(name)
            .unwrap_or_else(|| panic!("nothing called `{name}` was drawn"))
    }

    /// Where `names` are with the parameters beside the picture, and with them under it.
    fn places<const N: usize>(
        app: &Entity<AurisApp>,
        cx: &mut VisualTestContext,
        names: [&'static str; N],
    ) -> [[gpui::Bounds<gpui::Pixels>; N]; 2] {
        [WIDE, STACKED].map(|window| {
            harness::resize(app, cx, window);
            names.map(|name| place(cx, name))
        })
    }

    /// Takes in what was just published, and holds on to it: with nobody to publish another
    /// frame it would be over in half a second, and measuring takes a slow machine longer.
    fn take_in(app: &Entity<AurisApp>, cx: &mut VisualTestContext) {
        app.update(cx, |app, _| {
            app.poll_resonance_view();
            assert!(app.resonance_view.frame.is_some());
            app.resonance_view.heard = Some(Instant::now() + Duration::from_secs(600));
        });
        harness::paint(app, cx);
    }

    /// The music stops and starts and the switch is thrown with a hand on the parameters.
    #[gpui::test]
    fn an_effect_is_as_tall_live_as_waiting_or_bypassed(cx: &mut TestAppContext) {
        const RATE: f64 = 48_000.0;
        let tone: Vec<f32> = (0..RATE as usize / 4)
            .map(|frame| 0.4 * (frame as f32 / RATE as f32 * 330.0 * std::f32::consts::TAU).sin())
            .collect();
        let tone = AudioBuffer::from_planar(vec![tone.clone(), tone], RATE).unwrap();
        let (app, cx) = harness::open(cx);
        for language in [Language::English, Language::Japanese] {
            app.update(cx, |app, _| app.language = language);
            // Those with rows, badges or a bar of their own, and one that has only graphs.
            for effect in [
                "auris.fx.sympathetic",
                "auris.fx.spring",
                "auris.fx.tube",
                "auris.fx.gate",
                "auris.fx.pitch_shift",
                "auris.fx.body",
            ] {
                let (slot, mut utility) = open_effect(&app, cx, effect);
                let cx = &mut utility;
                let (card, ..) = EffectPicture::of(effect).unwrap().card();
                let names = [card, "pw-physical-parameters"];
                let waiting = places(&app, cx, names);

                let mut writer = app.update(cx, |app, _| app.session.stand_in_for_effect(slot));
                writer.publish(&watched_effect(effect, &[], &tone, 120.0).unwrap());
                take_in(&app, cx);
                assert_eq!(says(&app, cx), [Activity::Live], "{effect}");
                assert_eq!(places(&app, cx, names), waiting, "{effect}, {language:?}");

                harness::resize(&app, cx, WIDE);
                harness::click("pw-fx-bypass", cx);
                harness::paint(&app, cx);
                assert_eq!(says(&app, cx), [Activity::Bypassed], "{effect}");
                assert_eq!(places(&app, cx, names), waiting, "{effect}, {language:?}");
            }
        }
    }

    #[gpui::test]
    fn a_valve_whose_grid_conducts_now_and_then_moves_nothing(cx: &mut TestAppContext) {
        let (app, cx) = harness::open(cx);
        let (slot, mut utility) = open_effect(&app, cx, "auris.fx.tube");
        let cx = &mut utility;
        let mut writer = app.update(cx, |app, _| app.session.stand_in_for_effect(slot));
        let names = ["resonance-grid-conducting", "resonance-tube-card"];
        let mut found = Vec::new();
        for (conducting, cathode, plate) in [(0., 1.5, 187.), (1., 0.97, 187.), (0., 2., 96.)] {
            let mut values = [0.; 8];
            values[..5].copy_from_slice(&[-1.5, plate, cathode, 0., 300.]);
            values[6] = conducting;
            writer.publish(&ResonanceFrame {
                kind: ResonanceKind::Tube,
                input: 0.5,
                output: 0.5,
                values,
                ..ResonanceFrame::default()
            });
            take_in(&app, cx);
            found.push(places(&app, cx, names));
        }
        assert_eq!(found[1], found[0]);
        assert_eq!(found[2], found[0]);
    }

    #[gpui::test]
    fn strings_and_springs_are_still_there_when_nothing_rings(cx: &mut TestAppContext) {
        const RATE: f64 = 48_000.0;
        let tone = AudioBuffer::from_planar(vec![vec![0.2; 12_000]; 2], RATE).unwrap();
        let (app, cx) = harness::open(cx);
        for (effect, rows, count) in [
            ("auris.fx.sympathetic", "resonance-strings", 11),
            ("auris.fx.spring", "resonance-springs", 3),
        ] {
            let (slot, mut utility) = open_effect(&app, cx, effect);
            let cx = &mut utility;
            let at_rest = app.update(cx, |app, _| {
                let subject = PluginSubject::Insert { track: None, slot };
                let picture = EffectPicture::of(effect).unwrap();
                picture.at_rest(&app.effect_knobs(subject, slot, picture))
            });
            assert_eq!(at_rest.string_count, count, "{effect}");
            let strings = &at_rest.strings[..count];
            assert!(strings.iter().all(|string| string.level == 0.));
            assert!(
                strings
                    .windows(2)
                    .all(|pair| 0. < pair[0].pitch && pair[0].pitch < pair[1].pitch),
                "{effect}"
            );

            // Waiting, ringing, and then switched off with the last of it still to be read.
            let waiting = place(cx, rows);
            assert!(waiting.size.height > px(16. * count as f32), "{effect}");
            let mut writer = app.update(cx, |app, _| app.session.stand_in_for_effect(slot));
            writer.publish(&watched_effect(effect, &[], &tone, 120.0).unwrap());
            take_in(&app, cx);
            assert_eq!(place(cx, rows), waiting, "{effect}");
            harness::click("pw-fx-bypass", cx);
            harness::paint(&app, cx);
            app.read_with(cx, |app, _| assert!(app.resonance_view.frame.is_none()));
            assert_eq!(place(cx, rows), waiting, "{effect}");
        }
    }

    /// What an effect with nothing running it is drawn with is tuned to the song all the same.
    #[gpui::test]
    fn strings_at_rest_are_tuned_to_the_chord_at_the_playhead(cx: &mut TestAppContext) {
        let (app, cx) = harness::open(cx);
        let (slot, mut utility) = open_effect(&app, cx, "auris.fx.sympathetic");
        app.update(&mut utility, |app, _| {
            app.session
                .stamp_named_progression("axis", Ticks::ZERO, 4)
                .unwrap();
            let subject = PluginSubject::Insert { track: None, slot };
            let picture = EffectPicture::Strings;
            let at_rest = picture.at_rest(&app.effect_knobs(subject, slot, picture));
            let song = app.session.harmony_at_playhead().unwrap();
            assert_eq!(Some(at_rest.root), song.chord_root.map(i32::from));
            assert_eq!(at_rest.classes, song.chord_classes);
            assert!(
                at_rest.strings[..at_rest.string_count]
                    .iter()
                    .all(|string| {
                        song.chord_classes & (1 << (string.pitch as i32).rem_euclid(12)) != 0
                    })
            );
        });
    }

    #[gpui::test]
    fn what_a_gate_and_a_crossfade_say_takes_the_same_room_whatever_it_is(cx: &mut TestAppContext) {
        let (app, cx) = harness::open(cx);
        // The state a gate publishes with how much of its hold is left, and how loud a head is.
        let gate: &[[f32; 2]] = &[[0., 0.], [1., 0.], [2., 0.04], [2., 1.], [3., 0.]];
        let heads: &[[f32; 2]] = &[[0.25, 0.], [0.25, 0.09], [0.25, 0.5], [0.25, 1.]];
        for language in [Language::English, Language::Japanese] {
            app.update(cx, |app, _| app.language = language);
            for (effect, steady, readings) in [
                ("auris.fx.gate", "effect-gate-state", gate),
                ("auris.fx.pitch_shift", "effect-crossfade-bar", heads),
            ] {
                let (slot, mut utility) = open_effect(&app, cx, effect);
                let cx = &mut utility;
                let kind = EffectPicture::of(effect).unwrap().kind();
                let mut writer = app.update(cx, |app, _| app.session.stand_in_for_effect(slot));
                let mut first = None;
                for reading in readings {
                    let mut frame = ResonanceFrame {
                        kind,
                        input: 0.5,
                        output: 0.5,
                        ..ResonanceFrame::default()
                    };
                    if kind == ResonanceKind::Heads {
                        frame.values[2] = 50.;
                        frame.trace[..2].copy_from_slice(&[*reading, [0.75, 1. - reading[1]]]);
                        frame.trace_len = 2;
                    } else {
                        frame.values[4..6].copy_from_slice(reading);
                    }
                    writer.publish(&frame);
                    take_in(&app, cx);
                    let found = places(&app, cx, [steady]);
                    assert_eq!(
                        found,
                        *first.get_or_insert(found),
                        "{effect} at {reading:?}, {language:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_tuning_is_named_from_its_root_upwards() {
        assert_eq!(
            tuning_text(2, 0b0000_0010_0000_0100 | (1 << 6)).as_deref(),
            Some("D · D F# A")
        );
        assert_eq!(tuning_text(-1, 0b1), None);
        assert_eq!(tuning_text(0, 0), None);
    }

    #[test]
    fn levels_are_drawn_in_decibels_down_to_a_floor() {
        assert_eq!(level_height(1.), 1.);
        assert_eq!(level_height(0.), 0.);
        assert!((level_height(10f32.powf(FLOOR_DB / 40.)) - 0.5).abs() < 1.0e-4);
        assert_eq!(level_height(f32::NAN), 0.);
    }

    #[test]
    fn a_string_and_a_response_are_drawn_inside_their_wells() {
        assert_eq!(
            string_points(&[0.5, -0.01, f32::NAN], 24.),
            vec![1., -0.24, 0.]
        );
        let mut response = [0.; RESONANCE_RESPONSE];
        response[0] = -90.;
        response[1] = f32::INFINITY;
        let points = response_points(&response);
        assert_eq!(points.len(), RESONANCE_RESPONSE);
        assert_eq!(points[0].1, RESPONSE_RANGE.0);
        assert_eq!(points[1].1, RESPONSE_RANGE.0);
        assert!((points[0].0 - RESONANCE_LOW_HZ.log10()).abs() < 1.0e-4);
        assert!(points.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }

    #[gpui::test]
    fn every_resonator_opens_beside_its_parameters_and_stops_being_watched_on_close(
        cx: &mut TestAppContext,
    ) {
        let (app, cx) = harness::open(cx);
        for (effect, card) in [
            ("auris.fx.sympathetic", "resonance-strings-card"),
            ("auris.fx.body", "resonance-body-card"),
            ("auris.fx.cabinet", "effect-cabinet-card"),
            ("auris.fx.plate", "resonance-plate-card"),
            ("auris.fx.spring", "resonance-springs-card"),
            ("auris.fx.tape", "resonance-tape-card"),
            ("auris.fx.tube", "resonance-tube-card"),
            ("auris.fx.rotary", "resonance-rotary-card"),
        ] {
            let (slot, mut utility) = open_effect(&app, cx, effect);
            assert!(utility.debug_bounds("resonance-view").is_some(), "{effect}");
            assert!(utility.debug_bounds(card).is_some(), "{effect}");
            assert!(
                utility.debug_bounds("pw-physical-parameters").is_some(),
                "{effect}"
            );
            app.read_with(&utility, |app, _| {
                let picture = EffectPicture::of(effect).unwrap();
                assert_eq!(app.resonance_view.shown, Some((slot, picture)));
                assert!(app.session.has_effect_resonance(slot), "{effect}");
            });
        }
        app.update(cx, |app, cx| {
            app.close_plugin_window();
            app.poll_resonance_view();
            cx.notify();
        });
        app.read_with(cx, |app, _| assert_eq!(app.resonance_view.shown, None));
    }

    #[gpui::test]
    fn every_built_in_effect_has_a_picture(cx: &mut TestAppContext) {
        const RATE: f64 = 48_000.0;
        let tone: Vec<f32> = (0..RATE as usize / 4)
            .map(|frame| 0.4 * (frame as f32 / RATE as f32 * 330.0 * std::f32::consts::TAU).sin())
            .collect();
        let tone = AudioBuffer::from_planar(vec![tone.clone(), tone], RATE).unwrap();
        let catalogue = plugin_catalogue();
        let effects: Vec<&str> = catalogue
            .effects()
            .map(|effect| effect.id.as_ref())
            .collect();
        assert!(effects.len() >= 23, "{effects:?}");

        let (app, cx) = harness::open(cx);
        for effect in effects {
            let (slot, mut utility) = open_effect(&app, cx, effect);
            let Some(picture) = EffectPicture::of(effect) else {
                // The equalizer's is the curve that is dragged about over the analyser.
                assert_eq!(effect, EQUALIZER_ID);
                app.read_with(&utility, |app, _| {
                    assert!(app.canvas.analyser.get().is_some());
                });
                continue;
            };
            let (card, ..) = picture.card();
            // Before anything has gone through it, and with something going through.
            for expected in [Activity::Waiting, Activity::Live] {
                if expected == Activity::Live {
                    let mut writer =
                        app.update(&mut utility, |app, _| app.session.stand_in_for_effect(slot));
                    writer.publish(&watched_effect(effect, &[], &tone, 120.0).unwrap());
                    take_in(&app, &mut utility);
                }
                assert_eq!(says(&app, &mut utility), [expected], "{effect}");
                let drawn = utility.debug_bounds(card);
                let drawn = drawn.unwrap_or_else(|| panic!("{effect} has no {card}"));
                let beside = utility.debug_bounds("pw-physical-parameters").unwrap();
                assert!(drawn.right() <= beside.left(), "{effect}");
            }
        }
    }

    #[gpui::test]
    fn a_bypassed_effect_is_not_shown_live(cx: &mut TestAppContext) {
        let (app, cx) = harness::open(cx);
        // One that is drawn here, and one that is drawn by `effect_view`.
        for effect in ["auris.fx.body", "auris.fx.compressor"] {
            let (slot, mut utility) = open_effect(&app, cx, effect);
            let cx = &mut utility;
            assert_eq!(says(&app, cx), [Activity::Waiting], "{effect}");

            // There is no audio thread here, so the test publishes in its place.
            let mut writer = app.update(cx, |app, _| app.session.stand_in_for_effect(slot));
            writer.publish(&ResonanceFrame {
                kind: EffectPicture::of(effect).unwrap().kind(),
                input: 0.5,
                output: 0.5,
                ..ResonanceFrame::default()
            });
            take_in(&app, cx);
            assert_eq!(says(&app, cx), [Activity::Live], "{effect}");

            // Loud as the last thing it did was, it is not doing it any more.
            harness::click("pw-fx-bypass", cx);
            harness::paint(&app, cx);
            app.read_with(cx, |app, _| {
                assert_eq!(app.session.effect_enabled(None, slot), Some(false));
                assert!(app.resonance_view.frame.is_none(), "{effect}");
            });
            assert_eq!(says(&app, cx), [Activity::Bypassed], "{effect}");

            harness::click("pw-fx-bypass", cx);
            harness::paint(&app, cx);
            assert_eq!(says(&app, cx), [Activity::Waiting], "{effect}");
        }
    }

    /// A muted track runs none of its effects, and nothing is rebuilt when it is muted.
    #[test]
    fn what_an_effect_did_last_is_over_once_nothing_runs_it() {
        let loud = |input| {
            Some(ResonanceFrame {
                input,
                ..ResonanceFrame::default()
            })
        };
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let shown = |view: &ResonanceView| view.frame.map(|frame| frame.input);
        let mut view = ResonanceView::default();
        view.follow(0, None, at(0));
        assert_eq!(shown(&view), None);
        view.follow(1, loud(0.2), at(33));
        view.follow(2, loud(0.5), at(66));
        assert_eq!(shown(&view), Some(0.5));
        // The graph is rebuilt around it: the count starts again, with nothing to read yet.
        view.follow(0, None, at(100));
        assert_eq!(shown(&view), Some(0.5));
        view.follow(1, loud(0.3), at(133));
        assert_eq!(shown(&view), Some(0.3));
        // Then nothing more comes, and the last of it stays where it was to be read.
        view.follow(1, loud(0.3), at(400));
        assert_eq!(shown(&view), Some(0.3));
        view.follow(1, loud(0.3), at(633));
        assert_eq!(shown(&view), None);
        view.follow(2, loud(0.1), at(700));
        assert_eq!(shown(&view), Some(0.1));
        // What it had published by the time it was switched off is no news afterwards.
        view.forget(2);
        view.follow(2, loud(0.1), at(710));
        assert_eq!(shown(&view), None);
    }

    #[test]
    fn curves_drop_what_is_not_a_number_and_ranges_hold_them() {
        let mut curve = [[0.; 2]; RESONANCE_CURVE];
        curve[0] = [1., 2.];
        curve[1] = [f32::NAN, 3.];
        curve[2] = [2., -4.];
        let points = curve_points(&curve, 3);
        assert_eq!(points, vec![(1., 2.), (2., -4.)]);
        let (low, high) = span_of(&points, 0.5);
        assert!(low < -4. && high > 2.);
        assert_eq!(span_of(&[], 0.5), (-0.5, 0.5));
        assert_eq!(span_of(&[(0., 1.)], 0.5), (0.5, 1.5));
    }

    #[test]
    fn the_rotary_cabinet_is_drawn_from_above_with_the_listener_below() {
        let mut values = [0.; 8];
        values[6] = 120.;
        let [horn, drum, mics] = rotary_top(&values);
        // A horn facing the listener points straight down.
        let mouth = horn[2];
        assert!(mouth.0.abs() < 1.0e-5 && (mouth.1 + 1.).abs() < 1.0e-5);
        assert_eq!(drum.len(), 2);
        // The microphones stand either side, below the cabinet.
        assert!(mics[0].0 < 0. && mics[1].0 > 0.);
        assert!(mics.iter().all(|(_, y)| *y < 0.));
    }

    #[test]
    fn a_plate_is_drawn_row_by_row() {
        let mut frame = ResonanceFrame {
            kind: ResonanceKind::Plate,
            string_count: RESONANCE_STRINGS,
            ..ResonanceFrame::default()
        };
        frame.strings[1].points[0] = 0.5;
        let surface = plate_surface(&frame, 4.);
        assert_eq!(surface.len(), RESONANCE_STRINGS * RESONANCE_POINTS);
        assert_eq!(surface[RESONANCE_POINTS], 1.);
    }

    #[test]
    fn every_body_has_a_plate_shape() {
        for choice in 0..6 {
            assert!(body_aspect(choice as f32) >= 1.0);
        }
    }
}
