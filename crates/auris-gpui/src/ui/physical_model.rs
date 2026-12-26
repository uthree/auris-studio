//! The physical instrument's body, live, beside its parameter editor — and a body to touch.
//!
//! The piano projects its soundboard and partial decay onto a playable grand.
//! Each other body is drawn as what it is: a [`StringLane`] per plucked, struck or bowed string, a
//! circular [`Heatmap`] per drum head or cymbal, and for the rest the painters in
//! [`super::physical_bodies`] — a mallet bar on its
//! supports, a bell's rim as a ring, a bore or a vocal tract as a tube of air. What goes on
//! inside a physical instrument — its soundboard, its partials dying away, what excites it — is
//! [`super::physical_stage`]'s, under the bodies. Every body is also a surface. Pressing it excites the model at
//! that place, the way the instrument itself is played: a string is pulled and let go, a head or
//! a struck string is pressed, a bowed string, a bore or a tract sounds for as long as the press
//! is held. The note is the voice the lane is showing, or the audition note when the lane is at
//! rest, and nothing a touch does is written into the document.

use std::{cell::Cell, rc::Rc};

mod grand;
mod guitar;
mod harpsichord;
mod instrument;
mod kit;
mod organ;
mod strings;
mod struck;
pub(super) mod surface;
mod wind;
use super::physical_bodies::{BodyPlot, BoreEnd, LANE_INSET, Shape, ring_fraction};
use super::physical_stage::{DECAY_FRAMES, Resonance};
use super::plugin_window::PluginSubject;
use super::synth_view::{is_boom, is_electro_kit, is_oscillator_model};
use crate::{app::AurisApp, theme::Theme};
use atelier::plot::{LinePlot, Series};
use atelier::viz::{Heatmap, StringLane, Waveform};
use atelier::{
    Badge, Button, Card, ControlSize, IconName, Label, LevelMeter, PianoKeyboard, SectionHeader,
    StatusDot, TextColor, TextSize,
};
use auris_i18n::{Key, Language, messages};
use auris_session::{MotionFrame, MotionGeometry, MotionVoice, prelude::*};
use gpui::{
    AnyElement, Bounds, Context, DispatchPhase, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Pixels, Point, canvas, div, prelude::*, px,
};
use surface::Surface;

/// Lanes on screen, which is every voice a motion frame carries.
const LANES: usize = auris_session::MOTION_VOICES;

/// Where a model's selectors stand. A model is several instruments — a violin, a viola and a
/// cello are one — played more than one way, and the picture, the gesture and the trace are
/// all of the one chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Choice {
    /// Which of the model's instruments: its `instrument`, `bar`, `bell` or `registration`
    /// selector, whichever it has.
    pub(crate) instrument: u8,
    /// How it is played: its `technique` selector, whose meaning is the model's own.
    pub(crate) technique: u8,
    /// The mute in a brass instrument's bell.
    pub(crate) mute: u8,
}

#[derive(Debug)]
pub(crate) struct PhysicalView {
    source: Option<(TrackId, String)>,
    /// The selectors of the instrument being shown, read each time the view is polled.
    pub(crate) choice: Choice,
    pub(crate) frame: Option<MotionFrame>,
    pub(crate) frozen: bool,
    pub(crate) playing: bool,
    pub(crate) pitch: u8,
    drum_preview: bool,
    pub(super) gain: f32,
    effects_disabled: bool,
    /// Recent captured frames used for short, bounded motion trails.
    pub(super) history: Vec<MotionFrame>,
    /// A press on a body that has not been let go yet.
    pub(crate) touch: Option<Touch>,
    /// A plucked or struck note left ringing after its touch, released by the next one.
    pub(crate) ringing: Option<u8>,
    /// Where each body was laid out on the last frame, to turn a pointer into a place on it.
    surfaces: Rc<[Cell<Option<Bounds<Pixels>>>; LANES]>,
    swept: std::collections::BTreeSet<u8>,
    key_pointer: Option<(f32, f32)>,
    key_shift: i8,
    instrument_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    guitar: guitar::Playing,
    grand_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// Which picture of the instrument's inside is turning, and the angle it is seen from:
    /// azimuth and elevation, in degrees.
    pub(crate) resonance: Resonance,
    pub(crate) orbit: (f32, f32),
}
impl Default for PhysicalView {
    fn default() -> Self {
        Self {
            source: None,
            choice: Choice::default(),
            frame: None,
            frozen: false,
            playing: false,
            pitch: 60,
            drum_preview: false,
            gain: 24.0,
            effects_disabled: false,
            history: Vec::new(),
            touch: None,
            ringing: None,
            surfaces: Rc::default(),
            swept: Default::default(),
            key_pointer: None,
            key_shift: 0,
            instrument_bounds: Rc::default(),
            guitar: guitar::Playing::default(),
            grand_bounds: Rc::default(),
            resonance: Resonance::default(),
            // From above the near corner, low enough that a surface's height reads as height.
            orbit: (-32., 34.),
        }
    }
}

impl PhysicalView {
    /// As far back as any picture looks: the decay surface's whole depth.
    const HISTORY_LIMIT: usize = DECAY_FRAMES;
    /// As far back as a body's trails go.
    const TRAIL_FRAMES: usize = 6;

    fn accept_frame(&mut self, frame: MotionFrame) -> bool {
        if self.frozen || self.frame == Some(frame) {
            return false;
        }
        self.history.push(frame);
        if self.history.len() > Self::HISTORY_LIMIT {
            self.history.remove(0);
        }
        self.frame = Some(frame);
        true
    }
}

/// How a model is played, which is what a press on its body does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gesture {
    /// Pulled aside and let go: the note starts on release.
    Pluck,
    /// Struck where pressed: the note starts on the press and rings on.
    Strike,
    /// A key: struck on the press and damped on the release, as a piano's is.
    Key,
    /// Bowed, blown or sung for as long as the press is held.
    Sustain,
}

impl Gesture {
    fn of(id: &str, choice: Choice) -> Self {
        // The second technique of every model that has one of these: pizzicato, a roll, a
        // rubbed rim.
        let second = choice.technique == 1;
        match id {
            "auris.physical.guitar"
            | "auris.physical.electric_guitar"
            | "auris.physical.bass"
            | "auris.physical.harp"
            | "auris.physical.koto"
            | "auris.physical.sitar" => Self::Pluck,
            // A bowed string played pizzicato is pulled and let go like any other.
            "auris.physical.violin" | "auris.physical.erhu" if second => Self::Pluck,
            // A roll goes on striking and a rubbed rim goes on singing for as long as it is
            // held, and no longer: struck, either would ring on with nothing to stop it.
            "auris.physical.timpani"
            | "auris.physical.taiko"
            | "auris.physical.bell"
            | "auris.physical.handpan"
                if second =>
            {
                Self::Sustain
            }
            "auris.physical.piano"
            | "auris.physical.electric_piano"
            | "auris.physical.harpsichord" => Self::Key,
            "auris.physical.violin"
            | "auris.physical.erhu"
            | "auris.physical.clarinet"
            | "auris.physical.saxophone"
            | "auris.physical.bagpipe"
            | "auris.physical.tin_whistle"
            | "auris.physical.shakuhachi"
            | "auris.physical.ocarina"
            | "auris.physical.brass"
            | "auris.physical.choir" => Self::Sustain,
            // An electronic kit's pads are struck like any other drum's.
            id if is_electro_kit(id) => Self::Strike,
            // An oscillator is played like a key: it sounds while held and stops when let go.
            id if is_oscillator_model(id) => Self::Key,
            _ => Self::Strike,
        }
    }
}

/// One press on a body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Touch {
    lane: usize,
    pitch: u8,
    /// Normalized position along the body, or the last x in grand coordinates.
    at: f32,
    /// Normalized distance from the body, or the last y in grand coordinates.
    pull: f32,
    /// Whether the note has started, which a pluck's has not until it is let go.
    sounding: bool,
}

impl Touch {
    /// The string held aside under the pointer, until it is let go. A bowed string is never
    /// pulled, and nothing is once it sounds.
    fn pulled(&self) -> Option<Vec<f32>> {
        (!self.sounding).then(|| pulled_string(self.at, self.pull))
    }
}

/// The place along a lane and the distance from its rest line that a pointer marks.
fn lane_touch(bounds: Bounds<Pixels>, position: Point<Pixels>) -> (f32, f32) {
    let inset = px(LANE_INSET);
    let width = (bounds.size.width - inset * 2.).max(px(1.));
    let at = ((position.x - bounds.left() - inset) / width).clamp(0., 1.);
    let half = (bounds.size.height / 2.).max(px(1.));
    let pull = ((bounds.center().y - position.y) / half).clamp(-1., 1.);
    (at, pull)
}

/// The radius on a circular head that a pointer marks, matching how [`Heatmap`] fits its
/// circle into the square at the centre of its bounds. Outside the head, `None`.
fn head_touch(bounds: Bounds<Pixels>, position: Point<Pixels>) -> Option<f32> {
    let radius = bounds.size.width.min(bounds.size.height) / 2.;
    if radius <= px(0.) {
        return None;
    }
    let offset = position - bounds.center();
    let distance = (offset.x / radius).hypot(offset.y / radius);
    (distance <= 1.).then_some(distance)
}

/// How hard a touch plays: never silent, and as hard as the instrument goes at the lane's edge.
fn touch_velocity(pull: f32) -> f32 {
    (0.3 + 0.7 * pull.abs()).clamp(0.3, 1.)
}

/// A string held aside at `at`: two straight segments from the anchors to the pointer.
fn pulled_string(at: f32, pull: f32) -> Vec<f32> {
    let at = at.clamp(0.02, 0.98);
    (0..auris_session::MOTION_POINTS)
        .map(|index| {
            let x = index as f32 / (auris_session::MOTION_POINTS - 1) as f32;
            let shape = if x <= at {
                x / at
            } else {
                (1. - x) / (1. - at)
            };
            shape * pull * 0.8
        })
        .collect()
}

fn active(voice: &MotionVoice) -> bool {
    voice.level > 0. && voice.pitch.is_finite()
}

/// Which voice each lane shows: the sounding ones from the highest pitch down, so a chord keeps
/// its order however the instrument ranks its voices by recency, and then the silent slots.
pub(super) fn lane_voices(frame: &MotionFrame) -> [Option<usize>; LANES] {
    let mut order: Vec<usize> = (0..LANES).filter(|i| active(&frame.voices[*i])).collect();
    order.sort_by(|a, b| frame.voices[*b].pitch.total_cmp(&frame.voices[*a].pitch));
    std::array::from_fn(|lane| order.get(lane).copied())
}

/// Pitch and geometry are the available identity hints; never reuse a historical body.
fn match_history(current: &MotionFrame, past: &MotionFrame) -> [Option<usize>; LANES] {
    let mut used = [false; LANES];
    std::array::from_fn(|index| {
        let voice = &current.voices[index];
        if !active(voice) {
            return None;
        }
        let found = past
            .voices
            .iter()
            .enumerate()
            .filter(|(candidate, previous)| {
                !used[*candidate]
                    && previous.level > 0.
                    && previous.geometry.unwrap_or(past.geometry)
                        == voice.geometry.unwrap_or(current.geometry)
                    && (previous.pitch - voice.pitch).abs() <= 0.5
            })
            .min_by(|(_, a), (_, b)| {
                (a.pitch - voice.pitch)
                    .abs()
                    .total_cmp(&(b.pitch - voice.pitch).abs())
            })
            .map(|(candidate, _)| candidate);
        if let Some(candidate) = found {
            used[candidate] = true;
        }
        found
    })
}

fn is_surface(geometry: MotionGeometry) -> bool {
    matches!(geometry, MotionGeometry::Membrane | MotionGeometry::Plate)
}

/// The colour of a voice in every plot it appears in, from the pitch it plays.
pub(crate) fn voice_color(theme: &Theme, pitch: f32) -> Hsla {
    surface::color(theme, pitch)
}

impl AurisApp {
    pub(crate) fn close_physical_view(&mut self) {
        self.release_physical_preview();
        self.session.watch_instrument_motion(None);
        self.physical_view = PhysicalView {
            pitch: self.physical_view.pitch,
            drum_preview: self.physical_view.drum_preview,
            gain: self.physical_view.gain,
            effects_disabled: self.physical_view.effects_disabled,
            resonance: self.physical_view.resonance,
            orbit: self.physical_view.orbit,
            ..Default::default()
        };
    }
    pub(crate) fn release_physical_preview(&mut self) {
        self.physical_view.key_pointer = None;
        let Some((track, _)) = self.physical_view.source.as_ref().map(|(t, id)| (*t, id)) else {
            self.physical_view.playing = false;
            self.physical_view.touch = None;
            self.physical_view.ringing = None;
            return;
        };
        for pitch in std::mem::take(&mut self.physical_view.swept) {
            self.session.note_off(track, pitch);
        }
        for pitch in self
            .physical_view
            .guitar
            .ringing
            .iter_mut()
            .filter_map(Option::take)
        {
            self.session.note_off(track, pitch);
        }
        if self.physical_view.playing {
            self.session.note_off(track, self.physical_view.pitch);
            self.physical_view.playing = false;
        }
        if let Some(touch) = self.physical_view.touch.take()
            && touch.sounding
        {
            self.session.note_off(track, touch.pitch);
        }
        if let Some(pitch) = self.physical_view.ringing.take() {
            self.session.note_off(track, pitch);
        }
    }
    pub(crate) fn poll_physical_view(&mut self) {
        let source = self.plugin_window.and_then(|editor| {
            let PluginSubject::Instrument(track) = editor.subject else {
                return None;
            };
            let (id, _) = self.resolve_plugin(editor.subject)?;
            self.session
                .has_instrument_motion(track)
                .then_some((track, id))
        });
        if source != self.physical_view.source {
            self.close_physical_view();
            if let Some((_, id)) = &source {
                let drums = is_pad_kit(id);
                if is_boom(id) {
                    // A kick bass is auditioned where it is played, two octaves down.
                    self.physical_view.pitch = 36;
                } else if drums != self.physical_view.drum_preview {
                    self.physical_view.pitch = if drums { 36 } else { 60 };
                }
                self.physical_view.drum_preview = drums;
            }
            self.physical_view.source = source;
        }
        // Read every time: the selector is a parameter like any other, and the editor beside
        // the picture is where it is changed. A frozen frame stays the picture of the
        // instrument it was taken from, and catches up when it is let go.
        if !self.physical_view.frozen
            && let Some((track, id)) = self.physical_view.source.take()
        {
            let choice = self.instrument_choice(track, &id);
            let kind = instrument::Kind::of(&id, choice);
            self.physical_view.source = Some((track, id));
            self.adopt_physical_choice(choice, kind);
        }
        let track = self.physical_view.source.as_ref().map(|(track, _)| *track);
        self.session
            .watch_instrument_motion(track.filter(|_| !self.physical_view.frozen));
        if let Some(frame) = track.and_then(|track| self.session.instrument_motion(track)) {
            self.physical_view.accept_frame(frame);
        }
    }
    /// Turns the picture to the instrument and technique `choice` names, drawn as `kind`. What
    /// was sounding was played on the old one, so it is let go, and the keyboard moves to the
    /// nearest octave the new one reaches.
    fn adopt_physical_choice(&mut self, choice: Choice, kind: Option<instrument::Kind>) {
        let previous = self.physical_view.choice;
        if choice == previous {
            return;
        }
        self.release_physical_preview();
        let view = &mut self.physical_view;
        view.choice = choice;
        if choice.instrument != previous.instrument {
            // Another instrument's motion is not this one's.
            view.frame = None;
            view.history.clear();
        }
        let shift = kind.map_or(0, |kind| kind.nearest_shift(view.key_shift));
        let moved = i16::from(shift) - i16::from(view.key_shift);
        view.key_shift = shift;
        view.pitch = (i16::from(view.pitch) + moved).clamp(0, 127) as u8;
    }
    /// Where the selectors of `track`'s instrument `id` stand. Only the built-in models have
    /// any, and nothing else is asked: a hosted plugin's parameters are a round trip to the
    /// plugin, which a picture polled every frame has no business making. The descriptors are
    /// the registry's own for `id`, which it builds once and keeps.
    pub(crate) fn instrument_choice(&mut self, track: TrackId, id: &str) -> Choice {
        let mut choice = Choice::default();
        if !id.starts_with("auris.physical.") {
            return choice;
        }
        for descriptor in self.session.param_descriptors(id).iter() {
            if descriptor.choices.is_empty() {
                continue;
            }
            let selector = match descriptor.key.as_ref() {
                "instrument" | "bar" | "bell" | "registration" => &mut choice.instrument,
                "technique" => &mut choice.technique,
                "mute" => &mut choice.mute,
                _ => continue,
            };
            let value = self.session.param_value(
                ParamTarget::Instrument {
                    track,
                    param: descriptor.id,
                },
                descriptor,
            );
            // A cast from a float saturates, and takes a value that is not a number as zero.
            *selector = value.round() as u8;
        }
        choice
    }
    pub(crate) fn toggle_physical_freeze(&mut self) {
        if self
            .physical_view
            .frame
            .is_some_and(|frame| frame.active > 0)
        {
            self.physical_view.frozen = !self.physical_view.frozen;
            self.poll_physical_view();
        }
    }
    fn toggle_physical_preview(&mut self, cx: &mut Context<Self>) {
        if self.physical_view.playing {
            self.release_physical_preview();
        } else if self.acquire_audio(cx)
            && let Some((track, _)) = &self.physical_view.source
        {
            let track = *track;
            self.release_physical_preview();
            self.session.note_on(track, self.physical_view.pitch, 0.75);
            if self.physical_view.drum_preview {
                // A drum preview is a strike, so the same button can immediately strike again.
                self.session.note_off(track, self.physical_view.pitch);
            } else {
                self.physical_view.playing = true;
            }
        }
    }
    fn transpose_physical_preview(&mut self, delta: i16, cx: &mut Context<Self>) {
        let playing = self.physical_view.playing;
        self.release_physical_preview();
        self.physical_view.pitch = if self.physical_view.drum_preview {
            let kit = self
                .physical_view
                .source
                .as_ref()
                .map_or("", |(_, id)| id.as_str());
            next_drum_preview(kit, self.physical_view.pitch, delta > 0)
        } else {
            (i16::from(self.physical_view.pitch) + delta).clamp(24, 96) as u8
        };
        if playing {
            self.toggle_physical_preview(cx);
        }
    }
    /// A key on the audition keyboard: the note a touch plays from now on, sounded once.
    fn audition_physical_key(&mut self, pitch: u8, cx: &mut Context<Self>) {
        self.release_physical_preview();
        self.physical_view.pitch = pitch;
        self.toggle_physical_preview(cx);
    }

    /// The note a press on `lane` plays: the voice it shows, or the audition note at rest.
    fn lane_pitch(&self, lane: usize) -> u8 {
        let frame = self.physical_view.frame.unwrap_or_default();
        lane_voices(&frame)[lane]
            .map(|index| frame.voices[index].pitch.round().clamp(0., 127.) as u8)
            .unwrap_or(self.physical_view.pitch)
    }

    /// The geometry `lane` is drawn as, which decides how a pointer on it is read.
    fn lane_geometry(&self, lane: usize) -> MotionGeometry {
        let frame = self.physical_view.frame.unwrap_or_default();
        let id = self
            .physical_view
            .source
            .as_ref()
            .map_or("", |(_, id)| id.as_str());
        match lane_voices(&frame)[lane] {
            Some(index) => frame.voices[index].geometry.unwrap_or(frame.geometry),
            None if is_drum_model(id) => drum_geometry(id, self.physical_view.pitch),
            None => resting_geometry(id, frame.geometry),
        }
    }

    /// A press on a body. Everything but a pluck sounds at once.
    pub(crate) fn touch_physical_body(
        &mut self,
        lane: usize,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let Some((track, id)) = self.physical_view.source.clone() else {
            return;
        };
        let Some(bounds) = self.physical_view.surfaces.get(lane).and_then(Cell::get) else {
            return;
        };
        let geometry = self.lane_geometry(lane);
        let (at, pull) = if is_surface(geometry) {
            let Some(radius) = head_touch(bounds, position) else {
                return;
            };
            // A stick lands as hard wherever it lands on the head; how hard is the audition's.
            (radius, 0.65)
        } else if geometry == MotionGeometry::Shell {
            // A bell is struck around its rim, as hard wherever it is struck.
            (ring_fraction(bounds.center(), position), 0.65)
        } else {
            lane_touch(bounds, position)
        };
        if !self.acquire_audio(cx) {
            return;
        }
        let pitch = self.lane_pitch(lane);
        self.release_physical_preview();
        let gesture = Gesture::of(&id, self.physical_view.choice);
        let sounding = gesture != Gesture::Pluck;
        if sounding {
            self.session
                .touch_instrument(track, pitch, at, touch_velocity(pull));
        }
        self.physical_view.touch = Some(Touch {
            lane,
            pitch,
            at,
            pull,
            sounding,
        });
        cx.notify();
    }

    /// The pointer moving with the press held: a pulled string follows it.
    pub(crate) fn drag_physical_body(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some((track, id)) = &self.physical_view.source
            && guitar::matches(id)
        {
            guitar::drag(self, *track, position, cx);
            return;
        }
        let choice = self.physical_view.choice;
        if let Some((track, id)) = &self.physical_view.source
            && grand::Style::of(id, choice.instrument).is_some()
        {
            grand::drag(self, *track, position, cx);
            return;
        }
        if let Some((track, id)) = &self.physical_view.source
            && let Some(kind) = instrument::Kind::of(id, choice)
        {
            instrument::drag(self, *track, kind, position, cx);
            return;
        }
        let Some(touch) = self.physical_view.touch.as_mut() else {
            return;
        };
        if touch.sounding {
            return;
        }
        let Some(bounds) = self
            .physical_view
            .surfaces
            .get(touch.lane)
            .and_then(Cell::get)
        else {
            return;
        };
        (touch.at, touch.pull) = lane_touch(bounds, position);
        cx.notify();
    }

    /// The press let go: a pulled string is released into its note, a key is damped, a bow
    /// lifts, and a struck body rings on until the next touch.
    pub(crate) fn release_physical_body(&mut self, cx: &mut Context<Self>) {
        self.physical_view.key_pointer = None;
        let Some(touch) = self.physical_view.touch.take() else {
            return;
        };
        let Some((track, id)) = self.physical_view.source.clone() else {
            return;
        };
        match Gesture::of(&id, self.physical_view.choice) {
            Gesture::Pluck if guitar::matches(&id) => guitar::pluck(self, track, touch),
            Gesture::Pluck => {
                self.session.touch_instrument(
                    track,
                    touch.pitch,
                    touch.at,
                    touch_velocity(touch.pull),
                );
                self.physical_view.ringing = Some(touch.pitch);
            }
            Gesture::Strike => self.physical_view.ringing = Some(touch.pitch),
            Gesture::Key | Gesture::Sustain => {
                if touch.sounding {
                    self.session.note_off(track, touch.pitch);
                }
            }
        }
        cx.notify();
    }

    pub(crate) fn physical_model_display(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.poll_physical_view();
        let (track, id) = self.physical_view.source.clone()?;
        let choice = self.physical_view.choice;
        let grand = grand::Style::of(&id, choice.instrument);
        let has_pedal = id == "auris.physical.piano";
        let guitar = guitar::matches(&id);
        let instrument = instrument::Kind::of(&id, choice);
        let drums = is_drum_model(&id);
        let pads = is_pad_kit(&id);
        let oscillator = is_oscillator_model(&id);
        let gesture = Gesture::of(&id, choice);
        let frame = self.physical_view.frame.unwrap_or_default();
        let theme = self.theme.clone();
        let tokens = &theme.atelier;
        let spacing = tokens.spacing;
        let frozen = self.physical_view.frozen;
        let playing = self.physical_view.playing;
        let effects_disabled = self.physical_view.effects_disabled;
        let gain = self.physical_view.gain;
        let language = self.language;
        let caption = if frame.active == 0 {
            self.t(Key::PhysicalWaiting).to_owned()
        } else {
            messages::physical_activity(
                language,
                frame.active,
                frame.expression,
                matches!(id.as_str(), "auris.physical.violin" | "auris.physical.erhu")
                    .then_some(frame.pressure),
                has_pedal.then_some(frame.pedal),
            )
        };
        // Each button in any of its states, so that the room it is given is the widest one's.
        let gain_button = |id: gpui::ElementId, gain: f32| {
            let label = Key::VisualizerDisplayGain.get(language);
            Button::new(id, format!("{label}: {gain:.0}×"))
                .ghost()
                .size(ControlSize::Small)
        };
        let effects_button = |id: gpui::ElementId, on: bool| {
            Button::new(id, Key::VisualizerEffects.get(language))
                .ghost()
                .size(ControlSize::Small)
                .selected(on)
        };
        let freeze_button = |id: gpui::ElementId, frozen: bool| {
            let label = if frozen {
                Key::PhysicalResume
            } else {
                Key::VisualizerFreeze
            };
            Button::new(id, label.get(language))
                .icon(IconName::Pause)
                .size(ControlSize::Small)
                .selected(frozen)
        };
        let toolbar =
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(spacing.sm)
                // A waveform is drawn at the size it is played, and has no trails to switch.
                .when(!oscillator, |toolbar| {
                    toolbar
                        .child(steady_button(
                            gain_button("physical-gain".into(), gain).on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.physical_view.gain = match this.physical_view.gain as u32 {
                                        6 => 24.,
                                        24 => 96.,
                                        _ => 6.,
                                    };
                                    cx.notify();
                                },
                            )),
                            [6., 24., 96.].into_iter().enumerate().map(|(n, gain)| {
                                gain_button(("physical-gain-room", n).into(), gain)
                            }),
                        ))
                        .child(steady_button(
                            effects_button("physical-effects".into(), !effects_disabled).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.physical_view.effects_disabled =
                                        !this.physical_view.effects_disabled;
                                    cx.notify();
                                }),
                            ),
                            // Latched, a ghost button gains a border.
                            [effects_button("physical-effects-room".into(), true)],
                        ))
                })
                .child(steady_button(
                    freeze_button("physical-freeze".into(), frozen)
                        .disabled(frame.active == 0)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_physical_freeze();
                            if this
                                .physical_view
                                .frame
                                .is_none_or(|frame| frame.active == 0)
                            {
                                window.focus(&this.focus);
                            }
                            cx.notify();
                        })),
                    [false, true].into_iter().enumerate().map(|(n, frozen)| {
                        freeze_button(("physical-freeze-room", n).into(), frozen)
                    }),
                ));
        let motion_card = Card::new()
            .id("physical-model")
            .debug_selector(|| "physical-model".into())
            .w_full()
            .flex_shrink_0()
            .p(spacing.lg)
            .gap(spacing.md)
            .child(
                SectionHeader::new(self.t(if pads && oscillator {
                    Key::SynthPadWaveforms
                } else if oscillator {
                    Key::SynthWaveforms
                } else {
                    Key::PhysicalMotion
                }))
                .description(self.t(if pads && oscillator {
                    Key::SynthPadObserved
                } else if oscillator {
                    Key::SynthObserved
                } else {
                    Key::PhysicalObserved
                }))
                .action(Badge::new(self.t(if frozen {
                    Key::PhysicalFrozen
                } else if frame.active > 0 {
                    Key::PhysicalLive
                } else {
                    Key::VisualizerWaiting
                }))),
            )
            .child(
                toolbar.when(super::physical_stage::body_plate(&id).is_some(), |bar| {
                    bar.child(
                        div()
                            .debug_selector(|| "physical-toolbar-resonance".into())
                            .child(self.resonance_control(cx)),
                    )
                }),
            );
        if grand.is_some() || guitar {
            let aspect = super::physical_stage::body_plate(&id);
            let surface = Surface::new(&self.physical_view, &frame, aspect);
            let picture = if let Some(style) = grand {
                grand::view(style, frame, &self.physical_view, surface, &theme, cx)
            } else {
                guitar::view(
                    frame,
                    &self.physical_view,
                    surface,
                    &theme,
                    aspect.is_none(),
                    cx,
                )
            };
            return Some(
                div()
                    .id("physical-view")
                    .w_full()
                    .child(
                        motion_card
                            .child(self.touch_tracker(cx))
                            .child(picture)
                            .children(guitar.then(|| {
                                Label::new(self.t(Key::PhysicalTouchPluck))
                                    .size(TextSize::XSmall)
                                    .color(TextColor::Faint)
                            }))
                            .child(
                                Label::new(
                                    self.t(
                                        match aspect
                                            .map(|_| self.physical_view.resonance)
                                            .unwrap_or(Resonance::Decay)
                                        {
                                            Resonance::Body => Key::PhysicalBodyCaption,
                                            Resonance::Decay => Key::PhysicalDecayCaption,
                                        },
                                    ),
                                )
                                .size(TextSize::XSmall)
                                .color(TextColor::Muted),
                            )
                            .child(self.motion_plots(&id, &frame, &theme))
                            .child(caption_line(caption)),
                    )
                    .into_any_element(),
            );
        }
        let note = if pads {
            drum_name(&id, self.physical_view.pitch, language).to_owned()
        } else {
            midi_name(i32::from(self.physical_view.pitch))
        };
        let resting_contact = self
            .session
            .instrument_descriptors(track)
            .iter()
            .find(|descriptor| descriptor.key == "position")
            .map(|descriptor| {
                self.session.param_value(
                    ParamTarget::Instrument {
                        track,
                        param: descriptor.id,
                    },
                    descriptor,
                )
            });
        let hint = self.t(touch_hint(&id, gesture));
        if let Some(kind) = instrument {
            let cycle = if oscillator {
                self.oscillator_resting_cycle(track, &id)
            } else {
                Vec::new()
            };
            // An organ's stops are drawn where the track has them.
            let mut dials = instrument::DIALS;
            if matches!(kind, instrument::Kind::Organ(_)) {
                let keys = ["sub_drawbars", "foundation", "upper_drawbars", "mixture"];
                for (dial, key) in dials.iter_mut().zip(keys) {
                    if let Some(value) = self.instrument_param(track, key) {
                        *dial = value;
                    }
                }
            }
            let picture = instrument::view(
                kind,
                frame,
                &self.physical_view,
                &theme,
                cycle,
                dials,
                language,
                cx,
            );
            let analysis = if oscillator {
                Some(self.oscillator_analysis(track, &id, &frame, &theme, cx))
            } else {
                self.physical_analysis(&id, &frame, &theme)
            };
            let card = motion_card
                .children(kind.has_octaves().then(|| {
                    let shift = self.physical_view.key_shift;
                    let key = |delta: i8| {
                        if delta < 0 {
                            Key::PhysicalLower
                        } else {
                            Key::PhysicalHigher
                        }
                    };
                    let mut controls = div().flex().items_center().gap(spacing.sm);
                    for delta in [-12i8, 12] {
                        let next = shift.saturating_add(delta);
                        controls = controls.child(
                            Button::new(
                                if delta < 0 {
                                    "physical-octave-down"
                                } else {
                                    "physical-octave-up"
                                },
                                self.t(key(delta)),
                            )
                            .ghost()
                            .size(ControlSize::Small)
                            .disabled(!kind.reaches(next))
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    app.release_physical_preview();
                                    app.physical_view.key_shift = next;
                                    app.physical_view.pitch = (i16::from(app.physical_view.pitch)
                                        + i16::from(delta))
                                    .clamp(0, 127)
                                        as u8;
                                    cx.notify();
                                },
                            )),
                        );
                    }
                    controls.child(
                        Label::new(note)
                            .size(TextSize::Small)
                            .color(TextColor::Muted),
                    )
                }))
                .child(self.touch_tracker(cx))
                .child(picture)
                .child(
                    Label::new(hint)
                        .size(TextSize::XSmall)
                        .color(TextColor::Faint),
                )
                .when(analysis.is_none(), |card| {
                    card.child(self.motion_plots(&id, &frame, &theme))
                })
                .child(caption_line(caption));
            return Some(
                div()
                    .id("physical-view")
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(spacing.lg)
                    .child(card)
                    .children(analysis)
                    .into_any_element(),
            );
        }
        let bodies = Bodies {
            frame,
            history: if effects_disabled {
                Vec::new()
            } else {
                let history = &self.physical_view.history;
                history[history.len().saturating_sub(PhysicalView::TRAIL_FRAMES)..].to_vec()
            },
            gain,
            touch: self.physical_view.touch,
            resting: if drums {
                drum_geometry(&id, self.physical_view.pitch)
            } else {
                resting_geometry(&id, frame.geometry)
            },
            resting_contact,
            resting_pitch: self.physical_view.pitch,
            resting_cycle: if oscillator {
                self.oscillator_resting_cycle(track, &id)
            } else {
                Vec::new()
            },
            drums,
            pads,
            instrument: id.clone(),
            language,
        };

        let motion_card = motion_card
            .child(self.physical_bodies(&bodies, &theme, cx))
            .child(
                Label::new(hint)
                    .size(TextSize::XSmall)
                    .color(TextColor::Faint),
            )
            .child(caption_line(caption));
        let analysis = if oscillator {
            Some(self.oscillator_analysis(track, &id, &frame, &theme, cx))
        } else {
            self.physical_analysis(&id, &frame, &theme)
        };
        let audition = self.physical_audition(pads, playing, &note, cx);
        // What is touched stays together: the bodies, then the keys that choose their note.
        // The inside of the instrument is for looking at, and comes after.
        let inside = self.physical_resonance(&id, &frame, &theme, cx);
        Some(
            div()
                .id("physical-view")
                .flex()
                .flex_col()
                .w_full()
                .gap(spacing.lg)
                .child(motion_card)
                .children(analysis)
                .child(audition)
                .children(inside)
                .into_any_element(),
        )
    }

    /// The bodies themselves: a lane per string-like body, a row of heads for a kit.
    fn physical_bodies(
        &mut self,
        bodies: &Bodies,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = &theme.atelier;
        let spacing = tokens.spacing;
        let lanes = lane_voices(&bodies.frame);
        let mut container = div()
            .id("physical-motion")
            .debug_selector(|| "physical-motion".into())
            .w_full()
            .flex()
            .gap(spacing.sm)
            .child(self.touch_tracker(cx));
        container = if bodies.cells() {
            container.flex_row().flex_wrap()
        } else {
            container.flex_col()
        };
        for (lane, voice) in lanes.iter().enumerate() {
            let shown = voice.map(|index| bodies.frame.voices[index]);
            let geometry = shown.map_or(bodies.resting, |voice| {
                voice.geometry.unwrap_or(bodies.frame.geometry)
            });
            let plot = bodies.plot(lane, *voice, geometry, theme);
            let surface = self.touch_surface(lane, plot, cx);
            let (label, state) = match shown {
                Some(voice) => (
                    if bodies.pads {
                        drum_name(
                            &bodies.instrument,
                            voice.pitch.round() as u8,
                            bodies.language,
                        )
                        .to_owned()
                    } else {
                        let cents = (voice.pitch - voice.pitch.round()) * 100.;
                        let name = midi_name(voice.pitch.round().clamp(0., 127.) as i32);
                        if cents.abs() >= 1. {
                            format!("{name} {cents:+.0}¢")
                        } else {
                            name
                        }
                    },
                    if voice.held {
                        Key::PhysicalHeld
                    } else {
                        Key::PhysicalReleased
                    }
                    .get(bodies.language),
                ),
                None if lane == 0 => (
                    if bodies.pads {
                        drum_name(&bodies.instrument, bodies.resting_pitch, bodies.language)
                            .to_owned()
                    } else {
                        midi_name(i32::from(bodies.resting_pitch))
                    },
                    "",
                ),
                None => ("—".to_owned(), ""),
            };
            let color = shown.map_or(tokens.colors.text_faint, |voice| {
                voice_color(theme, voice.pitch)
            });
            let caption = div()
                .flex()
                .flex_col()
                .gap(spacing.xxs)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(spacing.xs)
                        .child(StatusDot::new(color))
                        .child(Label::new(label).mono()),
                )
                .child(
                    Label::new(state)
                        .size(TextSize::XSmall)
                        .color(TextColor::Faint),
                );
            let level = shown.map_or(0., |voice| voice.level.clamp(0., 1.));
            container = container.child(if bodies.cells() {
                div()
                    .flex()
                    .flex_col()
                    .gap(spacing.xs)
                    .flex_1()
                    .min_w(gpui::rems(7.))
                    .child(
                        div()
                            .h(gpui::rems(8.))
                            .rounded(tokens.shape.radius_sm)
                            .bg(tokens.colors.sunken)
                            .p(spacing.xs)
                            .child(surface),
                    )
                    .child(caption)
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .items_center()
                    .gap(spacing.md)
                    .h(gpui::rems(4.))
                    .child(div().w(gpui::rems(5.)).flex_shrink_0().child(caption))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded(tokens.shape.radius_sm)
                            .bg(tokens.colors.sunken)
                            .child(surface),
                    )
                    .child(
                        div()
                            .h_full()
                            .py(spacing.sm)
                            .child(LevelMeter::new(level).thickness(px(4.))),
                    )
                    .into_any_element()
            });
        }
        container.into_any_element()
    }

    /// A body that answers a press, and remembers where it was laid out so the press can be
    /// read as a place on it.
    fn touch_surface(&self, lane: usize, plot: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let surfaces = Rc::clone(&self.physical_view.surfaces);
        div()
            .id(("physical-body", lane))
            .debug_selector(move || format!("physical-body-{lane}"))
            .relative()
            .size_full()
            .child(plot)
            .child(
                canvas(
                    move |bounds, _, _| {
                        if let Some(cell) = surfaces.get(lane) {
                            cell.set(Some(bounds));
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.touch_physical_body(lane, event.position, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.release_physical_body(cx)),
            )
            .into_any_element()
    }

    /// While a press is held, follows the pointer wherever it goes in the window and catches
    /// the release even off the body, so a string pulled past its lane still lets go. A button
    /// let go outside the window is never reported, so a pointer that comes back without it
    /// held is a release too.
    fn touch_tracker(&self, cx: &mut Context<Self>) -> AnyElement {
        let held = self.physical_view.touch.is_some();
        let entity = cx.entity().downgrade();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                if !held {
                    return;
                }
                let moved = entity.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let held = event.pressed_button == Some(MouseButton::Left);
                    moved
                        .update(cx, |this, cx| {
                            if held {
                                this.drag_physical_body(event.position, cx);
                            } else {
                                this.release_physical_body(cx);
                            }
                        })
                        .ok();
                });
                let released = entity.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Bubble && event.button == MouseButton::Left {
                        released
                            .update(cx, |this, cx| this.release_physical_body(cx))
                            .ok();
                    }
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element()
    }

    /// The modes a drum's head rings in, or the shape of a singer's tract.
    fn physical_analysis(
        &self,
        id: &str,
        frame: &MotionFrame,
        theme: &Theme,
    ) -> Option<AnyElement> {
        let tokens = &theme.atelier;
        let spacing = tokens.spacing;
        let tract = id == "auris.physical.choir";
        let modal = is_drum_model(id);
        if !tract && !modal {
            return None;
        }
        let gain = self.physical_view.gain;
        let mut plot = LinePlot::new().x_range(1., 8.).y_range(0., 1.);
        if tract && lane_voices(frame).iter().all(Option::is_none) {
            // Nobody is singing, but the tract still has a shape: the neutral one a lane at rest
            // is drawn with, faintly, rather than an empty plot.
            plot = plot.series(
                Series::line(
                    tract_areas(None)
                        .iter()
                        .enumerate()
                        .map(|(n, area)| (n as f32 + 1., *area))
                        .collect(),
                )
                .color(tokens.colors.text_faint)
                .faint(),
            );
        }
        for index in lane_voices(frame).into_iter().flatten() {
            let voice = &frame.voices[index];
            let color = voice_color(theme, voice.pitch);
            let values = voice.modes.iter().enumerate().map(|(n, value)| {
                let value = if tract {
                    value.clamp(0., 1.)
                } else {
                    displayed_motion(*value, gain).abs()
                };
                (n as f32 + 1., value)
            });
            plot = plot.series(if tract {
                Series::line(values.collect()).color(color)
            } else {
                Series::stems(values.collect()).color(color)
            });
            if tract {
                // Every singer of a note shares the vowel; one profile says it.
                break;
            }
        }
        Some(
            Card::new()
                .id("physical-analysis")
                .debug_selector(|| "physical-analysis".into())
                .w_full()
                .flex_shrink_0()
                .p(spacing.lg)
                .gap(spacing.md)
                .child(SectionHeader::new(self.t(if tract {
                    Key::PhysicalTract
                } else {
                    Key::PhysicalModes
                })))
                .child(
                    div()
                        .h(gpui::rems(7.))
                        .rounded(tokens.shape.radius_sm)
                        .bg(tokens.colors.sunken)
                        .overflow_hidden()
                        .p(spacing.xs)
                        .child(plot),
                )
                .into_any_element(),
        )
    }

    /// The note a touch plays, chosen on a keyboard or, for a kit, by pad.
    fn physical_audition(
        &self,
        drums: bool,
        playing: bool,
        note: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tokens = &self.theme.atelier;
        let spacing = tokens.spacing;
        let pitch = self.physical_view.pitch;
        let controls = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(spacing.sm)
            .child(
                Button::new(
                    "physical-octave-down",
                    self.t(if drums {
                        Key::PhysicalPreviousPad
                    } else {
                        Key::PhysicalLower
                    }),
                )
                .ghost()
                .size(ControlSize::Small)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.transpose_physical_preview(-12, cx);
                    cx.notify();
                })),
            )
            .child(
                Button::new(
                    "physical-play",
                    messages::physical_preview(self.language, note, playing),
                )
                .icon(if playing {
                    IconName::Pause
                } else {
                    IconName::Play
                })
                .size(ControlSize::Small)
                .selected(playing)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.toggle_physical_preview(cx);
                    cx.notify();
                })),
            )
            .child(
                Button::new(
                    "physical-octave-up",
                    self.t(if drums {
                        Key::PhysicalNextPad
                    } else {
                        Key::PhysicalHigher
                    }),
                )
                .ghost()
                .size(ControlSize::Small)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.transpose_physical_preview(12, cx);
                    cx.notify();
                })),
            );
        let low = (pitch / 12 * 12).clamp(24, 84);
        Card::new()
            .id("physical-audition")
            .debug_selector(|| "physical-audition".into())
            .w_full()
            .flex_shrink_0()
            .p(spacing.lg)
            .gap(spacing.md)
            .child(
                SectionHeader::new(self.t(Key::PhysicalAudition))
                    .description(self.t(Key::PhysicalAuditionHint)),
            )
            .child(controls)
            .children((!drums).then(|| {
                PianoKeyboard::new("physical-keys", low, low + 24)
                    .pressed(playing.then_some(pitch))
                    .on_press(cx.listener(|this, pitch: &u8, _, cx| {
                        this.audition_physical_key(*pitch, cx);
                        cx.notify();
                    }))
            }))
            .into_any_element()
    }
}

/// `button`, in the room its widest state takes, so that changing its label moves nothing beside
/// it. The `states` are laid out in no height and never drawn or focused.
fn steady_button(button: Button, states: impl IntoIterator<Item = Button>) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .child(button.full_width())
        .children(states.into_iter().map(|state| {
            div()
                .h_0()
                .overflow_hidden()
                .invisible()
                .child(state.disabled(true))
        }))
}

/// What is sounding, on one line however narrow the card is: a caption that wrapped would move
/// the picture's card every time a note started. What is cut off is in the tooltip.
fn caption_line(caption: String) -> AnyElement {
    div()
        .id("physical-caption")
        .debug_selector(|| "physical-caption".into())
        .w_full()
        .min_w_0()
        .tooltip(super::tooltip::text_tip(caption.clone()))
        .child(
            Label::new(caption)
                .size(TextSize::Small)
                .color(TextColor::Muted)
                .truncate(),
        )
        .into_any_element()
}

/// What the bodies are drawn from, gathered once per frame.
struct Bodies {
    frame: MotionFrame,
    history: Vec<MotionFrame>,
    gain: f32,
    touch: Option<Touch>,
    /// What an empty lane is drawn as.
    resting: MotionGeometry,
    /// Where the instrument's own position control excites it, shown on the resting body.
    resting_contact: Option<f32>,
    resting_pitch: u8,
    /// One cycle of an oscillator's patch, drawn faintly on its first lane at rest.
    resting_cycle: Vec<f32>,
    /// Whether the bodies are drawn as a kit's heads and cymbals.
    drums: bool,
    /// Whether the lanes are a kit's pads, named by pad rather than by note.
    pads: bool,
    /// The instrument's id, which tells one string-like body from another.
    instrument: String,
    language: Language,
}

impl Bodies {
    /// One body: a lane for anything with a length, a head for a surface.
    fn plot(
        &self,
        lane: usize,
        voice: Option<usize>,
        geometry: MotionGeometry,
        theme: &Theme,
    ) -> AnyElement {
        let shown = voice.map(|index| &self.frame.voices[index]);
        if is_surface(geometry) {
            let values = shown.map_or_else(
                || vec![0.; auris_session::MOTION_POINTS],
                |voice| {
                    voice
                        .points
                        .iter()
                        .map(|value| displayed_motion(*value, self.gain))
                        .collect()
                },
            );
            return Heatmap::new(8, 8, values)
                .signed()
                .circular()
                .into_any_element();
        }
        let touch = self.touch.filter(|touch| touch.lane == lane);
        let color = match (shown, touch) {
            (Some(voice), _) => voice_color(theme, voice.pitch),
            (None, Some(touch)) => voice_color(theme, f32::from(touch.pitch)),
            (None, None) => theme.atelier.colors.text_faint,
        };
        let points = match (touch, shown) {
            // A string held aside shows where it is held, until it is let go.
            (Some(touch), _) if !touch.sounding => pulled_string(touch.at, touch.pull),
            (_, Some(voice)) => body_points(voice, geometry, self.gain),
            (_, None) => vec![0.; auris_session::MOTION_POINTS],
        };
        let contact = match (touch, shown) {
            (Some(touch), _) => Some(touch.at),
            (_, Some(voice)) => Some(voice.contact),
            (_, None) => self.resting_contact,
        }
        .filter(|contact| contact.is_finite());
        let trails = match (voice, shown) {
            (Some(index), Some(_)) => self
                .history
                .iter()
                .rev()
                .skip(1)
                .take(5)
                .rev()
                .filter_map(|past| {
                    let matched = match_history(&self.frame, past)[index]?;
                    Some(body_points(&past.voices[matched], geometry, self.gain))
                })
                .collect(),
            _ => Vec::new(),
        };
        // Drawn at full strength while a note is held or a press is on the body.
        let active = match shown {
            Some(voice) => voice.held,
            None => touch.is_some(),
        };
        if geometry == MotionGeometry::Oscillator {
            let cycle: Vec<f32> = match (touch, shown) {
                (_, Some(voice)) => voice.points.to_vec(),
                // Pressed and not yet heard from: the patch, at the strength of the press.
                (Some(touch), None) => self
                    .resting_cycle
                    .iter()
                    .map(|sample| sample * touch_velocity(touch.pull))
                    .collect(),
                (None, None) if lane == 0 => self
                    .resting_cycle
                    .iter()
                    .map(|sample| sample * 0.6)
                    .collect(),
                (None, None) => vec![0.; auris_session::MOTION_POINTS],
            };
            // Two periods, so the join between one cycle and the next is seen as well. A pad's
            // trace is a stretch of its hit, not a cycle, and is drawn once.
            let samples = if self.pads {
                cycle
            } else {
                cycle.iter().chain(cycle.iter()).copied().collect()
            };
            let color = if active { color } else { color.opacity(0.55) };
            return Waveform::new(samples)
                .color(color)
                .filled()
                .into_any_element();
        }
        let shape = match geometry {
            MotionGeometry::Bar => Some(Shape::Bar { mallet: contact }),
            MotionGeometry::Shell => Some(Shape::Ring { contact }),
            MotionGeometry::Bore => Some(Shape::Bore(match self.instrument.as_str() {
                "auris.physical.tin_whistle"
                | "auris.physical.shakuhachi"
                | "auris.physical.ocarina" => BoreEnd::Fipple,
                "auris.physical.brass" => BoreEnd::Bell,
                _ => BoreEnd::Reed,
            })),
            MotionGeometry::Tract => Some(Shape::Tract(tract_areas(shown))),
            _ => None,
        };
        if let Some(shape) = shape {
            let plot = BodyPlot::new(shape, points, color, theme).trails(trails);
            return if active { plot } else { plot.inactive() }.into_any_element();
        }
        let mut plot = StringLane::new(points).color(color).trails(trails);
        if let Some(contact) = contact {
            plot = plot.contact(contact);
        }
        if !active {
            plot = plot.inactive();
        }
        plot.into_any_element()
    }

    /// Whether the bodies sit side by side in square cells, as heads and bells do, rather
    /// than one lane under another.
    fn cells(&self) -> bool {
        self.drums
            || matches!(
                self.resting,
                MotionGeometry::Shell | MotionGeometry::Membrane
            )
    }
}

/// The eight tubes a voice's tract is made of, or a neutral vowel's while nobody sings.
fn tract_areas(voice: Option<&MotionVoice>) -> [f32; 8] {
    match voice {
        Some(voice) if voice.modes.iter().any(|area| *area > 0.) => voice.modes,
        _ => [0.45, 0.4, 0.45, 0.55, 0.65, 0.7, 0.65, 0.55],
    }
}

fn is_drum_model(id: &str) -> bool {
    matches!(
        id,
        "auris.synth.drumkit" | "auris.synth.percussion" | "auris.synth.botanical_kit"
    )
}

/// Whether `id` is played by pad rather than by note: the modelled kit or an electronic one.
fn is_pad_kit(id: &str) -> bool {
    is_drum_model(id) || is_electro_kit(id)
}

/// What a model's body is when nothing is sounding, before any frame has said so.
fn resting_geometry(id: &str, observed: MotionGeometry) -> MotionGeometry {
    match id {
        "auris.physical.bell" | "auris.physical.handpan" => MotionGeometry::Shell,
        "auris.physical.mallet" => MotionGeometry::Bar,
        "auris.physical.clarinet"
        | "auris.physical.saxophone"
        | "auris.physical.bagpipe"
        | "auris.physical.tin_whistle"
        | "auris.physical.shakuhachi"
        | "auris.physical.ocarina"
        | "auris.physical.brass" => MotionGeometry::Bore,
        "auris.physical.choir" => MotionGeometry::Tract,
        "auris.synth.drumkit"
        | "auris.synth.percussion"
        | "auris.synth.botanical_kit"
        | "auris.physical.timpani"
        | "auris.physical.taiko" => MotionGeometry::Membrane,
        id if is_oscillator_model(id) => MotionGeometry::Oscillator,
        id if id.starts_with("auris.physical.") => MotionGeometry::String,
        _ => observed,
    }
}

/// A read-only instrument overview, or the loudest body for lane-based models. `choice` is
/// where the instrument's selectors stand, so the tile is of the same instrument as the editor.
pub(crate) fn model_thumbnail(
    id: String,
    choice: Choice,
    frame: Option<MotionFrame>,
    language: Language,
    theme: Theme,
) -> AnyElement {
    let frame = frame.unwrap_or_default();
    if let Some(style) = grand::Style::of(&id, choice.instrument) {
        return grand::thumbnail(style, frame, theme);
    }
    if guitar::matches(&id) {
        return guitar::thumbnail(frame, theme, id == "auris.physical.electric_guitar");
    }
    if let Some(kind) = instrument::Kind::of(&id, choice) {
        return instrument::thumbnail(kind, frame, theme, language);
    }
    let loudest = (0..LANES)
        .filter(|index| active(&frame.voices[*index]))
        .max_by(|a, b| frame.voices[*a].level.total_cmp(&frame.voices[*b].level));
    let geometry = loudest.map_or_else(
        || resting_geometry(&id, frame.geometry),
        |index| frame.voices[index].geometry.unwrap_or(frame.geometry),
    );
    Bodies {
        frame,
        history: Vec::new(),
        gain: 24.,
        touch: None,
        resting: geometry,
        resting_contact: None,
        resting_pitch: 60,
        resting_cycle: Vec::new(),
        drums: is_drum_model(&id),
        pads: is_pad_kit(&id),
        instrument: id,
        language: Language::English,
    }
    .plot(0, loudest, geometry, &theme)
}

/// The pad the audition moves to from the one `pitch` plays, on the kit `id`: the next in the
/// order the kit lays its pads out, or the one before, round and round. A modelled kit says
/// what its pads are; an electronic kit's are the same on every one of them.
fn next_drum_preview(id: &str, pitch: u8, forward: bool) -> u8 {
    // A boom kick, a clap, a rim and a cowbell beside what a drum kit has.
    const ELECTRO_KEYS: [u8; 13] = [36, 35, 38, 39, 37, 42, 46, 49, 51, 56, 41, 45, 50];
    let pads = auris_session::kit_pads(id);
    let step =
        |count: usize, current: usize| (current + if forward { 1 } else { count - 1 }) % count;
    if pads.is_empty() {
        let current = ELECTRO_KEYS.iter().position(|key| *key == pitch);
        return ELECTRO_KEYS[step(ELECTRO_KEYS.len(), current.unwrap_or(0))];
    }
    let current = pads.iter().position(|pad| pad.answers(pitch));
    pads[step(pads.len(), current.unwrap_or(0))].key()
}

/// The kind of body key `pitch` of the modelled kit `id` strikes, which is how its pad is
/// drawn before it has sounded. A key the kit does not play is drawn as a head.
fn drum_geometry(id: &str, pitch: u8) -> MotionGeometry {
    kit::pad_of(id, pitch).map_or(MotionGeometry::Membrane, |pad| pad.geometry)
}

/// What key `pitch` of the kit `id` strikes: the pad's own name on a modelled kit.
fn drum_name(id: &str, pitch: u8, language: Language) -> &'static str {
    match kit::pad_of(id, pitch) {
        Some(pad) => kit::pad_label(pad, language),
        None => pad_name(pitch, is_electro_kit(id), language),
    }
}

/// What a key strikes on a kit with no table of pads. The electronic kits give some keys a
/// pad of their own that a drum kit plays as a neighbour.
fn pad_name(pitch: u8, electro: bool, language: Language) -> &'static str {
    let key = match pitch {
        35 if electro => Key::DrumBoomKick,
        37 if electro => Key::DrumRim,
        39 if electro => Key::DrumClap,
        56 if electro => Key::DrumCowbell,
        35 | 36 => Key::RoleKick,
        37..=40 => Key::RoleSnare,
        42 | 44 => Key::DrumClosedHat,
        46 => Key::DrumOpenHat,
        49 | 52 | 55 | 57 => Key::RoleCrash,
        51 | 53 | 59 => Key::DrumRide,
        _ => Key::DrumTom,
    };
    key.get(language)
}

/// What a press on the picture of `id` does when it is played by `gesture`: the line under it.
fn touch_hint(id: &str, gesture: Gesture) -> Key {
    match (id, gesture) {
        ("auris.synth.drumkit", _) => Key::PhysicalTouchHead,
        (id, _) if is_drum_model(id) => Key::PhysicalTouchPad,
        (id, _) if is_electro_kit(id) => Key::SynthTouchPad,
        (id, _) if is_oscillator_model(id) => Key::SynthTouchKey,
        (_, Gesture::Pluck) => Key::PhysicalTouchPluck,
        ("auris.physical.timpani" | "auris.physical.taiko", Gesture::Sustain) => {
            Key::PhysicalTouchRoll
        }
        ("auris.physical.timpani" | "auris.physical.taiko", _) => Key::PhysicalTouchHead,
        ("auris.physical.bell" | "auris.physical.handpan", Gesture::Sustain) => {
            Key::PhysicalTouchRub
        }
        ("auris.physical.bell", _) => Key::PhysicalTouchRim,
        ("auris.physical.handpan", _) => Key::PhysicalTouchField,
        ("auris.physical.violin" | "auris.physical.erhu", Gesture::Sustain) => {
            Key::PhysicalTouchBow
        }
        ("auris.physical.choir", Gesture::Sustain) => Key::PhysicalTouchSing,
        (_, Gesture::Sustain) => Key::PhysicalTouchBlow,
        ("auris.physical.electric_piano", _) => Key::PhysicalTouchElectric,
        (_, Gesture::Key) => Key::PhysicalTouchKey,
        ("auris.physical.mallet", _) => Key::PhysicalTouchBar,
        _ => Key::PhysicalTouchStrike,
    }
}

fn displayed_motion(value: f32, gain: f32) -> f32 {
    if value.is_finite() {
        (value * gain).clamp(-1., 1.)
    } else {
        0.0
    }
}

/// A body's motion as a lane draws it, from -1 to 1. A string's ends are fixed and drawn so.
fn body_points(voice: &MotionVoice, geometry: MotionGeometry, gain: f32) -> Vec<f32> {
    let last = voice.points.len() - 1;
    voice
        .points
        .iter()
        .enumerate()
        .map(|(index, value)| {
            if geometry == MotionGeometry::String && (index == 0 || index == last) {
                0.0
            } else {
                displayed_motion(*value, gain)
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "physical_model_tests.rs"]
mod tests;
