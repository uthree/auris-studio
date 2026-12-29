//! The traits that make Auris Studio extensible.
//!
//! A **sound source** implements [`Instrument`]; an **audio processor** implements [`Effect`].
//! Both are plain Rust traits with no macros or ABI concerns, so adding a new synth or effect
//! means writing one type and registering a factory with
//! [`PluginRegistry`](crate::registry::PluginRegistry) — no changes to the engine or UI.
//!
//! # Realtime contract
//!
//! [`Instrument::process`] and [`Effect::process`] run on the audio callback thread. They must
//! not allocate, lock, block, or perform I/O. Anything expensive belongs in
//! [`Instrument::prepare`] / [`Effect::prepare`], which the engine calls from a normal thread
//! before playback and whenever the sample rate or block size changes.
//!
//! The same `process` methods are also used by the offline renderer, where the realtime rules
//! do not apply but determinism does: a plugin must produce identical output for identical
//! input and state, so that an export matches what was heard.

use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::buffer::AudioBuffer;
use crate::param::{ParamDescriptor, ParamId};

/// Broad classification used to group plugins in the UI's browser.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PluginCategory {
    /// A tone generator driven by notes.
    Synth,
    /// A pitched or unpitched sample player.
    Sampler,
    /// A drum machine.
    Drum,
    /// Filters and equalisers.
    Equalizer,
    /// Compressors, limiters, gates.
    Dynamics,
    /// Echoes.
    Delay,
    /// Reverberation.
    Reverb,
    /// Saturation, overdrive, bitcrushing.
    Distortion,
    /// Chorus, flanger, phaser, tremolo.
    Modulation,
    /// Gain, pan, width, metering helpers.
    Utility,
    /// Anything that does not fit the buckets above.
    Other,
}

impl PluginCategory {
    /// Every category, in the order a browser should list them under.
    ///
    /// Deliberately not alphabetical, which would put Delay, Distortion and Dynamics together
    /// for no reason but a shared letter. Instruments first, then effects roughly along a mixing
    /// chain — tone, then level, then colour, then space — with the two catch-alls last.
    ///
    /// A browser groups by this, so a category missing here is a plugin nobody can find.
    pub const ALL: [PluginCategory; 11] = [
        PluginCategory::Synth,
        PluginCategory::Sampler,
        PluginCategory::Drum,
        PluginCategory::Equalizer,
        PluginCategory::Dynamics,
        PluginCategory::Distortion,
        PluginCategory::Modulation,
        PluginCategory::Delay,
        PluginCategory::Reverb,
        PluginCategory::Utility,
        PluginCategory::Other,
    ];

    /// Label shown in the plugin browser.
    pub fn label(self) -> &'static str {
        match self {
            PluginCategory::Synth => "Synth",
            PluginCategory::Sampler => "Sampler",
            PluginCategory::Drum => "Drum",
            PluginCategory::Equalizer => "Equalizer",
            PluginCategory::Dynamics => "Dynamics",
            PluginCategory::Delay => "Delay",
            PluginCategory::Reverb => "Reverb",
            PluginCategory::Distortion => "Distortion",
            PluginCategory::Modulation => "Modulation",
            PluginCategory::Utility => "Utility",
            PluginCategory::Other => "Other",
        }
    }
}

/// Whether a plugin generates audio or transforms it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PluginKind {
    /// Produces audio from note events.
    Instrument,
    /// Transforms audio in place.
    Effect,
}

/// Identity and presentation metadata for a plugin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PluginDescriptor {
    /// Globally unique, stable id — for example `auris.synth.pulse`. Project files store this,
    /// so it must never change once released.
    pub id: Cow<'static, str>,
    /// Name shown to the user.
    pub name: Cow<'static, str>,
    /// Who wrote it.
    pub vendor: Cow<'static, str>,
    /// One-line summary for the browser.
    pub description: Cow<'static, str>,
    /// Whether this is an instrument or an effect.
    pub kind: PluginKind,
    /// Browser grouping.
    pub category: PluginCategory,
}

impl PluginDescriptor {
    /// Builds an instrument descriptor.
    pub fn instrument(
        id: &'static str,
        name: &'static str,
        description: &'static str,
        category: PluginCategory,
    ) -> Self {
        Self {
            id: Cow::Borrowed(id),
            name: Cow::Borrowed(name),
            vendor: Cow::Borrowed("Auris Studio"),
            description: Cow::Borrowed(description),
            kind: PluginKind::Instrument,
            category,
        }
    }

    /// Builds an effect descriptor.
    pub fn effect(
        id: &'static str,
        name: &'static str,
        description: &'static str,
        category: PluginCategory,
    ) -> Self {
        Self {
            id: Cow::Borrowed(id),
            name: Cow::Borrowed(name),
            vendor: Cow::Borrowed("Auris Studio"),
            description: Cow::Borrowed(description),
            kind: PluginKind::Effect,
            category,
        }
    }
}

/// Everything a plugin needs to size its internal buffers.
///
/// Delivered by [`Instrument::prepare`] / [`Effect::prepare`] away from the audio thread.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PrepareContext {
    /// Sample rate rendering will run at.
    pub sample_rate: f64,
    /// Largest block `process` will ever be handed. Size internal delay lines and scratch
    /// buffers for at least this many frames.
    pub max_block_frames: usize,
    /// Channel count of the buffers `process` will receive.
    pub channel_count: usize,
    /// Most note and parameter events one block will ever carry, where the host knows.
    ///
    /// Zero means "not stated", which is what every caller that is not the render graph says: an
    /// effect in isolation, a test, an offline pass over a buffer. A plugin that keeps an event
    /// buffer of its own sizes it from this and falls back to a guess of its own at zero, because
    /// growing that buffer is an allocation and the place it would happen is `process`.
    pub max_block_events: usize,
}

impl PrepareContext {
    /// Convenience constructor. Says nothing about the event load; see
    /// [`Self::with_max_block_events`].
    pub fn new(sample_rate: f64, max_block_frames: usize, channel_count: usize) -> Self {
        Self {
            sample_rate,
            max_block_frames,
            channel_count,
            max_block_events: 0,
        }
    }

    /// The same context, stating how many events one block can carry.
    pub fn with_max_block_events(self, max_block_events: usize) -> Self {
        Self {
            max_block_events,
            ..self
        }
    }
}

/// Tempo bounds for planning an effect's tail before any audio has been processed.
///
/// The host includes every tempo that may occur during the input and its ring-out. Bounds are
/// positive and finite, with `min_bpm <= max_bpm`; a constant-tempo render uses equal bounds.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct TailContext {
    /// Slowest quarter-note tempo the effect may encounter.
    pub min_bpm: f64,
    /// Fastest quarter-note tempo the effect may encounter.
    pub max_bpm: f64,
}

/// Per-block information handed to `process`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ProcessContext {
    /// Sample rate of this render pass.
    pub sample_rate: f64,
    /// Frames in this block. Always equal to the buffer's frame count.
    pub block_frames: usize,
    /// Sample position of the block's first frame on the project timeline.
    pub playhead_samples: u64,
    /// Tempo in effect at the start of the block, for tempo-synced effects.
    pub bpm: f64,
    /// `false` while the transport is stopped (plugins still process, so reverb tails ring out).
    pub is_playing: bool,
    /// `true` when rendering offline; plugins may trade latency for quality here.
    pub is_offline: bool,
}

impl ProcessContext {
    /// A context for a realtime block.
    pub fn realtime(
        sample_rate: f64,
        block_frames: usize,
        playhead_samples: u64,
        bpm: f64,
        is_playing: bool,
    ) -> Self {
        Self {
            sample_rate,
            block_frames,
            playhead_samples,
            bpm,
            is_playing,
            is_offline: false,
        }
    }

    /// Seconds elapsed at the start of this block.
    pub fn playhead_seconds(&self) -> f64 {
        self.playhead_samples as f64 / self.sample_rate
    }
}

/// A note or controller event scheduled inside a block.
///
/// `frame` is the offset from the start of the block, which is what lets notes land on exact
/// sample positions instead of being quantised to the block grid.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum NoteEvent {
    /// Start a note.
    ///
    /// A note has two numbers because a tuning separates them. `key` is *which* note — what the
    /// matching [`NoteEvent::NoteOff`] names, and what a drum kit picks its sound by — and `pitch`
    /// is *where* it sounds. In the standard tuning `pitch` is `key` as a float; in any other it is
    /// whatever the [`Tuning`](crate::tuning::Tuning) says, and two keys may sound within a
    /// semitone of each other. So an instrument releases by `key` and sounds by `pitch`, and a
    /// sampler choosing among recordings chooses by `pitch` rounded, never by `key`.
    NoteOn {
        /// Offset within the block.
        frame: u32,
        /// Which key, 0..=127.
        key: u8,
        /// Where the note sounds, in semitones on the MIDI scale: 69.0 is A440, and a fraction
        /// lies between two equal-tempered keys.
        pitch: f32,
        /// Attack strength, 0..=1.
        velocity: f32,
    },
    /// Release a note.
    NoteOff {
        /// Offset within the block.
        frame: u32,
        /// The key of the note to release.
        key: u8,
    },
    /// Release every sounding note, letting them decay naturally.
    AllNotesOff {
        /// Offset within the block.
        frame: u32,
    },
    /// Silence everything immediately, without a release stage.
    AllSoundOff {
        /// Offset within the block.
        frame: u32,
    },
    /// Bend every sounding note.
    PitchBend {
        /// Offset within the block.
        frame: u32,
        /// Bend amount in semitones.
        semitones: f32,
    },
    /// Move a controller.
    ///
    /// A MIDI controller by its own number, and channel state like the bend: an instrument holds
    /// the last value it was given until it is given another. What an instrument *does* with one
    /// is the instrument's own business — the built-in synths open a vibrato on controller 1, the
    /// sampler hands it to the font, which may have been authored to do something else entirely
    /// with it, and every instrument ignores the controllers it has no reading for.
    Controller {
        /// Offset within the block.
        frame: u32,
        /// Which controller, 0 to 127. 1 is the modulation wheel.
        number: u8,
        /// How far it is up, 0 to 1. The seven bits MIDI spends on this stop at the file layer.
        value: f32,
    },
}

impl NoteEvent {
    /// A note-on sounding `key` where the standard tuning has it.
    ///
    /// What every caller outside the render graph wants: an analysis probe, a test, a preview. The
    /// graph retunes it on the way to the instrument with [`Self::retuned`].
    pub fn note_on(frame: u32, key: u8, velocity: f32) -> Self {
        NoteEvent::NoteOn {
            frame,
            key,
            pitch: f32::from(key),
            velocity,
        }
    }

    /// This event with a note-on's pitch moved by `offsets[key]` semitones; anything else, and a
    /// key past the end of the table, unchanged.
    ///
    /// `offsets` is [`Tuning::pitch_offsets`](crate::tuning::Tuning::pitch_offsets), built off the
    /// audio thread. Adding rather than replacing keeps whatever the pitch already carried — a
    /// note bent off its key on its own account is still bent once the scale is applied.
    pub fn retuned(self, offsets: &[f32]) -> Self {
        match self {
            NoteEvent::NoteOn {
                frame,
                key,
                pitch,
                velocity,
            } => NoteEvent::NoteOn {
                frame,
                key,
                pitch: pitch + offsets.get(usize::from(key)).copied().unwrap_or(0.0),
                velocity,
            },
            other => other,
        }
    }

    /// Offset of this event within its block.
    pub fn frame(&self) -> u32 {
        match *self {
            NoteEvent::NoteOn { frame, .. }
            | NoteEvent::NoteOff { frame, .. }
            | NoteEvent::AllNotesOff { frame }
            | NoteEvent::AllSoundOff { frame }
            | NoteEvent::PitchBend { frame, .. }
            | NoteEvent::Controller { frame, .. } => frame,
        }
    }

    /// Returns a copy of this event moved to a different offset.
    pub fn with_frame(mut self, new_frame: u32) -> Self {
        match &mut self {
            NoteEvent::NoteOn { frame, .. }
            | NoteEvent::NoteOff { frame, .. }
            | NoteEvent::AllNotesOff { frame }
            | NoteEvent::AllSoundOff { frame }
            | NoteEvent::PitchBend { frame, .. }
            | NoteEvent::Controller { frame, .. } => *frame = new_frame,
        }
        self
    }
}

/// Controller 1: the modulation wheel.
///
/// Here rather than with the document's curves because it is a fact about the wire, and the code
/// that needs it by number is the code that answers [`NoteEvent::Controller`] — an instrument, not
/// an editor. An editor says [`ClipCurve::MODULATION`](crate::project::ClipCurve::MODULATION).
pub const CC_MODULATION: u8 = 1;

/// Controller 74: brightness, General MIDI 2's sound controller 5.
///
/// Rests at the middle, 0.5, where a sound plays as it was sampled; lower is darker. Named for
/// the reason [`CC_MODULATION`] is: the SoundFont sampler answers it on its own account, with a
/// filter of its own, since a font's modulators cannot follow a controller that moves.
pub const CC_BRIGHTNESS: u8 = 74;

/// The highest controller number MIDI has.
pub const CONTROLLER_MAX: u8 = 127;

/// The expression pedal: controller 11.
///
/// Spelt out for the same reason [`CC_MODULATION`] is: it is a controller the application reads
/// by number on its own account — a singer track's energy follows it — and a bare
/// `Controller(11)` at those sites would be a magic number where a name was available.
pub const CC_EXPRESSION: u8 = 11;

/// Converts a MIDI note number to frequency in Hz using equal temperament with A4 = 440 Hz.
pub fn pitch_to_hz(pitch: f32) -> f32 {
    440.0 * ((pitch - 69.0) / 12.0).exp2()
}

/// Saved plugin state: parameter values keyed by their stable string keys, plus an optional
/// blob for anything a plugin cannot express as a flat parameter list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginState {
    /// Parameter values by [`ParamDescriptor::key`](crate::param::ParamDescriptor::key).
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    /// Free-form extra state; `null` when unused.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub extra: serde_json::Value,
}

impl PluginState {
    /// Where a hosted plugin's own state lives inside [`Self::extra`].
    const HOSTED_KEY: &'static str = "hosted";

    /// An empty state — the plugin keeps its defaults.
    pub fn empty() -> Self {
        Self::default()
    }

    /// `true` when nothing has been saved: no parameters and no extra blob.
    ///
    /// This is what `skip_serializing_if` asks so that a track holding only defaults does not
    /// write an empty object into every saved document.
    pub fn is_empty(&self) -> bool {
        self.params.is_empty() && self.extra.is_null()
    }

    /// Stores a hosted plugin's opaque state.
    ///
    /// This is what [`Self::extra`] was for. A CLAP plugin's state is a byte stream it defines
    /// and the host may not interpret — Surge XT's is fifty kilobytes of its own patch format —
    /// so there is no question of unpacking it into [`Self::params`]. It is base64 rather than an
    /// array of numbers because a project file is JSON, where a byte costs four characters as a
    /// number and one and a third as base64.
    ///
    /// The parameter map is still written beside it, and is still what automation reads. The two
    /// do not fight: the bytes are restored first and the map second, so a value the user
    /// automated wins over the one baked into the patch.
    pub fn set_hosted_bytes(&mut self, bytes: &[u8]) {
        use base64::Engine;
        let text = base64::engine::general_purpose::STANDARD.encode(bytes);
        match self.extra.as_object_mut() {
            Some(map) => {
                map.insert(Self::HOSTED_KEY.into(), serde_json::Value::String(text));
            }
            None => {
                self.extra = serde_json::json!({ Self::HOSTED_KEY: text });
            }
        }
    }

    /// Reads back what [`Self::set_hosted_bytes`] stored.
    ///
    /// `None` covers both "there is none" and "what is there is not base64", because the two call
    /// for the same thing: build the plugin from its defaults and let the parameter map correct
    /// it. A project that has been hand-edited into nonsense should still open.
    pub fn hosted_bytes(&self) -> Option<Vec<u8>> {
        use base64::Engine;
        let text = self.extra.get(Self::HOSTED_KEY)?.as_str()?;
        base64::engine::general_purpose::STANDARD.decode(text).ok()
    }
}

/// Common parameter access shared by instruments and effects.
///
/// Implementors only need the first three methods; the rest have working defaults.
pub trait Parameterized {
    /// The plugin's parameters. Position in the slice must match each descriptor's `id`.
    fn parameters(&self) -> &[ParamDescriptor];

    /// Reads a parameter's current value. Out-of-range ids return `0.0`.
    fn param(&self, id: ParamId) -> f32;

    /// Writes a parameter. Implementors should clamp with the matching descriptor and may
    /// recompute cached coefficients here — this is called from the audio thread, so keep it
    /// allocation-free.
    fn set_param(&mut self, id: ParamId, value: f32);

    /// Looks up a descriptor by its stable key.
    fn descriptor_for_key(&self, key: &str) -> Option<&ParamDescriptor> {
        self.parameters().iter().find(|p| p.key == key)
    }

    /// Reads a parameter by its stable key.
    fn param_by_key(&self, key: &str) -> Option<f32> {
        self.descriptor_for_key(key)
            .map(|p| p.id)
            .map(|id| self.param(id))
    }

    /// Writes a parameter by its stable key, returning `false` when the key is unknown.
    fn set_param_by_key(&mut self, key: &str, value: f32) -> bool {
        match self.descriptor_for_key(key).map(|p| p.id) {
            Some(id) => {
                self.set_param(id, value);
                true
            }
            None => false,
        }
    }

    /// Resets every parameter to its default.
    fn reset_params(&mut self) {
        let defaults: Vec<(ParamId, f32)> = self
            .parameters()
            .iter()
            .map(|p| (p.id, p.default))
            .collect();
        for (id, value) in defaults {
            self.set_param(id, value);
        }
    }

    /// Captures the current parameter values for saving.
    fn save_state(&self) -> PluginState {
        PluginState {
            params: self
                .parameters()
                .iter()
                .map(|p| (p.key.to_string(), self.param(p.id)))
                .collect(),
            extra: serde_json::Value::Null,
        }
    }

    /// Applies a previously saved state. Unknown keys are ignored, which keeps old project
    /// files loadable after a plugin gains or drops parameters.
    fn load_state(&mut self, state: &PluginState) {
        for (key, value) in &state.params {
            self.set_param_by_key(key, *value);
        }
    }
}

/// Type-erased, immutable structural patch payload built off the audio thread and handed to an
/// [`Instrument`] via [`Instrument::apply_runtime_patch`].
///
/// Instruments that store rich non-parameter state in [`PluginState::extra`] — modulation
/// matrices, custom MSEG/LFO curves or wavetable selections — compile that state into an `Arc`
/// snapshot on the UI thread and swap it atomically onto the audio thread without rebuilding the
/// render graph or dropping memory inside the audio callback.
pub type RuntimePatch = std::sync::Arc<dyn std::any::Any + Send + Sync>;

/// A sound source driven by note events.
///
/// Implement this to add a new software instrument. See `auris-synth` for worked examples.
pub trait Instrument: Parameterized + Send {
    /// Optional reader for internal mechanical state, obtained before audio rendering.
    /// Returning `None` leaves instruments without physical models unchanged.
    fn motion_monitor(&self) -> Option<std::sync::Arc<crate::motion::MotionMonitor>> {
        None
    }
    /// Optional reader for live synthesiser modulation telemetry, obtained before audio rendering.
    /// Returning `None` leaves instruments without modular telemetry unchanged.
    fn synth_monitor(&self) -> Option<std::sync::Arc<crate::synth_monitor::SynthMonitor>> {
        None
    }
    /// Compiles `extra` (from [`PluginState::extra`]) into an immutable [`RuntimePatch`] off the
    /// audio thread so it can be applied to a running instance without rebuilding the graph.
    ///
    /// Returns `None` when the instrument does not support live structural patches.
    fn build_runtime_patch(&self, _extra: &serde_json::Value) -> Option<RuntimePatch> {
        None
    }
    /// Swaps a pre-built [`RuntimePatch`] into the live instrument on the audio thread.
    ///
    /// Implementations must not allocate or drop the replaced patch here; return the previous
    /// patch (or `patch` itself if incompatible) so the engine retires it off the audio thread.
    #[must_use]
    fn apply_runtime_patch(&mut self, patch: RuntimePatch) -> Option<RuntimePatch> {
        Some(patch)
    }
    /// Identity and presentation metadata.
    fn descriptor(&self) -> PluginDescriptor;

    /// Called before rendering starts and whenever the sample rate or block size changes.
    /// Allocate here, never in [`Self::process`].
    fn prepare(&mut self, ctx: &PrepareContext);

    /// Drops all sounding voices and clears internal state without changing parameters.
    fn reset(&mut self);

    /// Renders one block.
    ///
    /// `events` is sorted by [`NoteEvent::frame`] and every frame is `< ctx.block_frames`.
    /// The implementation **overwrites** `out` — it does not add to whatever was there.
    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext);

    /// Number of voices currently sounding, for the UI's activity indicator.
    fn active_voices(&self) -> usize {
        0
    }

    /// Whether every block must be processed on the same OS thread.
    ///
    /// An offline render spreads independent tracks over worker threads, so one track's blocks
    /// may each run on a different thread, though never two at once. Code written for this
    /// trait is fine with that; a hosted plugin is fine only if its format allows it, and a
    /// format that has not been checked answers `true` and stays on the rendering caller's
    /// thread.
    fn bound_to_one_thread(&self) -> bool {
        false
    }
}

/// An audio processor placed in a track's or the master bus's effect chain.
///
/// Implement this to add a new effect.
pub trait Effect: Parameterized + Send {
    /// Identity and presentation metadata.
    fn descriptor(&self) -> PluginDescriptor;

    /// Called before rendering starts and whenever the sample rate or block size changes.
    fn prepare(&mut self, ctx: &PrepareContext);

    /// Clears delay lines and filter memory without changing parameters.
    fn reset(&mut self);

    /// Transforms `buffer` in place.
    fn process(&mut self, buffer: &mut AudioBuffer, ctx: &ProcessContext);

    /// Whether every block must be processed on the same OS thread.
    ///
    /// An offline render spreads independent tracks over worker threads, so one track's blocks
    /// may each run on a different thread, though never two at once. Code written for this
    /// trait is fine with that; a hosted plugin is fine only if its format allows it, and a
    /// format that has not been checked answers `true` and stays on the rendering caller's
    /// thread.
    fn bound_to_one_thread(&self) -> bool {
        false
    }

    /// Whether this effect listens to a second input as well as the one it is placed in.
    ///
    /// A compressor keyed from the kick drum answers `true`, and so does a hosted plugin that
    /// declares a sidechain port. It is what decides whether a frontend offers a source to key
    /// from at all: an effect that would ignore one should not be asked.
    ///
    /// The answer must not change while the effect is in a graph — the engine reads it when the
    /// graph is built and not again.
    fn wants_sidechain(&self) -> bool {
        false
    }

    /// Transforms `buffer` in place with a second input to key off.
    ///
    /// Called instead of [`Self::process`] when the slot names a track to key from, and only
    /// then; the default forwards, so an effect with no reading for a key is unaffected by one.
    /// `sidechain` holds the same number of frames as `buffer` and is not to be written to.
    ///
    /// The key is *what the source track puts into the mix* — its own chain, fader and pan
    /// applied, and silence while it is muted or a solo elsewhere has closed it. This runs on the
    /// audio thread under the same rules as [`Self::process`].
    fn process_with_sidechain(
        &mut self,
        buffer: &mut AudioBuffer,
        sidechain: &AudioBuffer,
        ctx: &ProcessContext,
    ) {
        let _ = sidechain;
        self.process(buffer, ctx);
    }

    /// How many frames of audio keep coming out after the input goes silent.
    ///
    /// The offline renderer keeps rendering for this long past the end of the project so that
    /// reverb and delay tails are not cut off in the exported file.
    fn tail_frames(&self) -> usize {
        0
    }

    /// Bounds the tail for a planned render without processing audio or changing plugin state.
    ///
    /// Tempo-dependent effects override this so a fresh graph can size an export or cycle
    /// warm-up before its first block supplies a tempo. The result must cover every tempo in
    /// `context`; narrowing those bounds must not increase the result. Parameters and the
    /// prepared sample rate are unchanged. The default preserves existing and hosted effects'
    /// [`Self::tail_frames`] reports.
    fn tail_frames_with_context(&self, _context: &TailContext) -> usize {
        self.tail_frames()
    }

    /// Latency this effect introduces, in frames. Reported for future delay compensation;
    /// every built-in effect is currently zero-latency.
    fn latency_frames(&self) -> usize {
        0
    }

    /// Reader for this effect's live observation, for a window that draws what it is doing.
    ///
    /// Asked on the thread that builds the graph, before it is handed to audio. An effect that
    /// answers publishes only while the reader is watched, and what it publishes must not change
    /// a sample of what it plays. The default is `None`, an effect with nothing to show but its
    /// parameters.
    fn resonance_monitor(&self) -> Option<std::sync::Arc<crate::resonance::ResonanceMonitor>> {
        None
    }

    /// Whether this effect wants the song's key and chords — a string bank tuned to the song,
    /// say. Read when the graph is built, like [`Self::wants_sidechain`].
    fn follows_harmony(&self) -> bool {
        false
    }

    /// Hands over the song's harmony laid out in frames, on the building thread, after
    /// [`Self::prepare`]. Called only on an effect that [`Self::follows_harmony`]; the default
    /// ignores it.
    fn set_harmony(&mut self, harmony: crate::resonance::SharedHarmony) {
        let _ = harmony;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::param::ParamDescriptor;

    #[test]
    fn every_category_has_a_place_in_the_browser_order() {
        // The match is exhaustive and has no wildcard, so adding a category without adding it to
        // `ALL` stops compiling here — which is the point. A browser groups by `ALL`, and a
        // category left out of it would take its plugins off the list without saying so.
        for category in PluginCategory::ALL {
            let listed = match category {
                PluginCategory::Synth
                | PluginCategory::Sampler
                | PluginCategory::Drum
                | PluginCategory::Equalizer
                | PluginCategory::Dynamics
                | PluginCategory::Distortion
                | PluginCategory::Modulation
                | PluginCategory::Delay
                | PluginCategory::Reverb
                | PluginCategory::Utility
                | PluginCategory::Other => true,
            };
            assert!(listed);
        }

        let mut seen: Vec<&str> = PluginCategory::ALL.iter().map(|c| c.label()).collect();
        let listed = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(listed, seen.len(), "a category is listed twice");
    }

    struct Dummy {
        params: Vec<ParamDescriptor>,
        values: Vec<f32>,
    }

    impl Dummy {
        fn new() -> Self {
            let params = vec![
                ParamDescriptor::new(0u32, "alpha", "Alpha", 0.0, 1.0, 0.25),
                ParamDescriptor::new(1u32, "beta", "Beta", -1.0, 1.0, 0.0),
            ];
            let values = params.iter().map(|p| p.default).collect();
            Self { params, values }
        }
    }

    impl Parameterized for Dummy {
        fn parameters(&self) -> &[ParamDescriptor] {
            &self.params
        }
        fn param(&self, id: ParamId) -> f32 {
            self.values.get(id.index()).copied().unwrap_or(0.0)
        }
        fn set_param(&mut self, id: ParamId, value: f32) {
            if let Some(descriptor) = self.params.get(id.index()) {
                self.values[id.index()] = descriptor.clamp(value);
            }
        }
    }

    #[test]
    fn state_round_trips_through_keys() {
        let mut plugin = Dummy::new();
        plugin.set_param_by_key("alpha", 0.75);
        plugin.set_param_by_key("beta", -0.5);
        let state = plugin.save_state();

        let mut restored = Dummy::new();
        restored.load_state(&state);
        assert_eq!(restored.param_by_key("alpha"), Some(0.75));
        assert_eq!(restored.param_by_key("beta"), Some(-0.5));
    }

    #[test]
    fn a_hosted_plugins_own_state_round_trips_beside_the_parameter_map() {
        let mut state = PluginState::empty();
        state.params.insert("clap.4242".into(), 1.5);
        // Not valid UTF-8, not JSON, not anything: a patch format the host may not read.
        let patch = [0x00u8, 0xff, 0x10, 0x80, 0x7f];
        state.set_hosted_bytes(&patch);

        let json = serde_json::to_string(&state).unwrap();
        let back: PluginState = serde_json::from_str(&json).unwrap();
        assert_eq!(back.hosted_bytes().as_deref(), Some(&patch[..]));
        assert_eq!(back.params.get("clap.4242"), Some(&1.5));
    }

    #[test]
    fn a_state_with_nothing_hosted_in_it_says_so_rather_than_guessing() {
        assert_eq!(PluginState::empty().hosted_bytes(), None);

        // Hand-edited into nonsense. Opening the project matters more than the patch.
        let mut broken = PluginState::empty();
        broken.extra = serde_json::json!({ "hosted": "not base64!!" });
        assert_eq!(broken.hosted_bytes(), None);

        let mut wrong_shape = PluginState::empty();
        wrong_shape.extra = serde_json::json!(["hosted"]);
        assert_eq!(wrong_shape.hosted_bytes(), None);
    }

    #[test]
    fn unknown_keys_are_ignored_on_load() {
        let mut plugin = Dummy::new();
        let mut state = PluginState::empty();
        state.params.insert("gamma".into(), 1.0);
        state.params.insert("alpha".into(), 0.9);
        plugin.load_state(&state);
        assert_eq!(plugin.param_by_key("alpha"), Some(0.9));
        assert_eq!(plugin.param_by_key("gamma"), None);
    }

    #[test]
    fn set_param_clamps_to_the_descriptor_range() {
        let mut plugin = Dummy::new();
        plugin.set_param_by_key("alpha", 5.0);
        assert_eq!(plugin.param_by_key("alpha"), Some(1.0));
    }

    #[test]
    fn a440_is_midi_note_69() {
        assert!((pitch_to_hz(69.0) - 440.0).abs() < 1e-3);
        assert!((pitch_to_hz(81.0) - 880.0).abs() < 1e-3);
    }

    #[test]
    fn events_report_and_move_their_frame() {
        let event = NoteEvent::note_on(10, 60, 1.0);
        assert_eq!(event.frame(), 10);
        assert_eq!(event.with_frame(3).frame(), 3);
    }

    #[test]
    fn retuning_moves_a_note_on_by_its_key_and_leaves_the_rest() {
        let mut offsets = [0.0; 128];
        offsets[60] = 0.5;
        offsets[61] = -0.25;
        let NoteEvent::NoteOn { key, pitch, .. } = NoteEvent::note_on(0, 60, 1.0).retuned(&offsets)
        else {
            panic!("a note-on stays a note-on");
        };
        assert_eq!((key, pitch), (60, 60.5));
        // Added to what the pitch already held, not written over it.
        let bent = NoteEvent::NoteOn {
            frame: 0,
            key: 61,
            pitch: 61.1,
            velocity: 1.0,
        };
        let NoteEvent::NoteOn { pitch, .. } = bent.retuned(&offsets) else {
            unreachable!()
        };
        assert!((pitch - 60.85).abs() < 1e-5);
        let off = NoteEvent::NoteOff { frame: 0, key: 60 };
        assert_eq!(off.retuned(&offsets), off);
        // A table too short for the key leaves it where it was.
        assert_eq!(
            NoteEvent::note_on(0, 100, 1.0).retuned(&offsets[..10]),
            NoteEvent::note_on(0, 100, 1.0)
        );
    }
}
