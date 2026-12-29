//! One track, ready to render: what it plays, where its output goes, and the scratch it needs.
//!
//! Its own file because a track is the graph's *node* — the thing the routing joins up and the
//! renderer walks — while what a track sounds like is [`RenderStrip`]'s business and when it
//! sounds is `schedule`'s. Everything here is either a wire or a pre-sized buffer, which is what
//! keeps the render loop free of the allocator.

use std::sync::Arc;

use auris_core::plugin::{Instrument, NoteEvent};
use auris_core::project::TrackId;
use auris_core::{AudioBuffer, ParamId};

use super::latency::LatencyDelay;
use super::schedule::{RenderAudioClip, ScheduledEvent};
use super::strip::{RenderStrip, SmoothedGain};

/// Where a track's audio comes from.
pub enum RenderSource {
    /// A software instrument driven by a pre-flattened, frame-sorted event list.
    Instrument {
        /// The live plugin instance.
        instrument: Box<dyn Instrument>,
        /// Every note on the track, in absolute timeline frames, sorted by frame.
        events: Vec<ScheduledEvent>,
    },
    /// Audio clips read straight out of the sample bank.
    Audio {
        /// Clips in timeline order.
        clips: Vec<RenderAudioClip>,
    },
    /// A singer track's rendered take, with its preview instrument standing by for auditions.
    ///
    /// The take is the performance — one clip covering the timeline from frame zero — and the
    /// instrument is fed nothing but the audition queue, so a note clicked in the piano roll
    /// still sounds while the voice model's audio carries the song. Scheduling the track's
    /// notes as events too would sing every phrase twice.
    Sung {
        /// The preview instrument, driven only by auditioned notes.
        instrument: Box<dyn Instrument>,
        /// The rendered take, in timeline order.
        clips: Vec<RenderAudioClip>,
    },
    /// Whatever the rest of the graph has routed here.
    ///
    /// A bus plays nothing of its own; its material is the sum sitting in the graph's bus input
    /// buffer at this slot, which every track feeding it has already written into by the time the
    /// routing order reaches the bus.
    Bus {
        /// Which of the graph's bus input buffers this reads.
        input: usize,
    },
    /// Nothing to play.
    ///
    /// Used when a track's instrument id is missing from the registry: the track keeps its slot
    /// so that command indices still line up with the project's track order, but it is silent.
    Silence,
}

/// A short pre-rendered voice, playing once over whatever the track renders.
///
/// The singer's audition: a dragged note is sung by the model off the audio thread, and this
/// is where the result lands. The `Arc` is never dropped here — a finished or silenced
/// one-shot keeps its buffer, silent, until [`RenderTrack::play_one_shot`] swaps it out and
/// the engine retires it up the return channel.
pub(crate) struct OneShot {
    /// The audio, at the graph's sample rate.
    pub(crate) buffer: Arc<AudioBuffer>,
    /// Frames of it already played. At or past the end, the slot is silent.
    pub(crate) cursor: usize,
}

/// One copy of a track's signal, on its way to a bus or the master at a level of its own.
///
/// The gain is smoothed for the same reason a fader is: a level moved during playback would
/// otherwise step, and a step is a click.
pub(crate) struct RenderOutput {
    /// Prepared slot in the graph's optional connection meters.
    pub(crate) meter: Option<usize>,
    /// Bus input slot, or the master when absent.
    pub(crate) target: Option<usize>,
    /// Output level as a linear gain, ramped across the block it changes in.
    pub(crate) gain: SmoothedGain,
    /// Whether the copy is taken before the fader rather than after it.
    pub(crate) pre_fader: bool,
    /// Holds this copy back so it reaches its destination in step with everything else there.
    pub(crate) delay: LatencyDelay,
    /// Somewhere to hold the delayed copy. Empty, and never touched, when the delay is zero —
    /// which it is for every output in a graph where nothing looks ahead.
    pub(crate) scratch: AudioBuffer,
}

/// One track, ready to render.
pub struct RenderTrack {
    /// Project id of the track this came from.
    pub id: TrackId,
    /// Track name, kept for logging and for the meter tooltips.
    pub name: String,
    pub(crate) source: RenderSource,
    /// Whether the track is a mono channel: one signal through its chain, placed in the stereo
    /// field by its pan alone.
    ///
    /// A singer track is one, because a voice is one point in the room. The graph still carries
    /// two channels — the pan has to put the voice somewhere — so the strip folds the sides back
    /// into one signal after the chain and before the outputs and the pan. A stereo take, or an
    /// insert that widens, therefore cannot spread the voice; width comes from an output to a
    /// stereo bus, the way it would on a mono channel in any mixer.
    pub(crate) mono: bool,
    pub(crate) strip: RenderStrip,
    /// Caller-placed plugins stay on the rendering caller's thread. Their native thread
    /// migration contracts have not been established for a work-stealing pool.
    pub(crate) parallel_safe: bool,
    /// Every copy of this track's signal, in the order of the document's output list.
    pub(crate) outputs: Vec<RenderOutput>,
    /// Holds this track back to the longest path through the graph, so the sources line up.
    pub(crate) delay: LatencyDelay,
    /// Prepared working buffer shared by the strip and its outgoing copies.
    pub(crate) scratch: AudioBuffer,
    /// Events handed to the instrument for the current block, block-relative and sorted.
    pub(crate) block_events: Vec<NoteEvent>,
    /// Notes triggered from the UI, consumed at the start of the next block.
    pub(crate) audition: Vec<NoteEvent>,
    /// Semitones each key's note-on is moved by before the instrument hears it, or `None` when
    /// the track plays the standard tuning.
    ///
    /// Applied in one place, to the block's events as a whole, so the song, the chase after a
    /// seek, a note clicked in the piano roll and a key played on a MIDI keyboard are all retuned
    /// alike. Built with the graph, so the audio thread only reads it.
    pub(crate) pitch_offsets: Option<Box<[f32; auris_core::tuning::KEY_COUNT]>>,
    /// A pre-rendered voice playing once, mixed over the source whatever the transport does.
    pub(crate) one_shot: Option<OneShot>,
    /// Frame the previous rendered block ended on. A mismatch with the next block's start means
    /// the playhead jumped — a seek, a loop wrap or a fresh start — and the notes that should be
    /// sounding there have to be chased.
    pub(crate) continued_from: Option<u64>,
    /// Post-fader peak of each channel over the last block, published to the meters by the
    /// engine.
    pub(crate) peaks: [f32; 2],
    /// Whether the two channels of the last block carried different signals; see
    /// `renderer::sides_differ`.
    pub(crate) sides_differ: bool,
    /// Which of the graph's sidechain taps this track's output is copied into, if any chain in
    /// the project keys from it.
    ///
    /// `None` for a track nobody listens to, which is nearly all of them — so a project with no
    /// sidechain in it does not copy a single buffer for this.
    pub(crate) tap: Option<usize>,
    pub(crate) overview_scope: Option<Arc<crate::Scope>>,
}

impl RenderTrack {
    /// Attaches an optional post-fader reader for a simultaneous track overview.
    /// Attach on the building thread, before handing the graph to audio.
    pub fn set_overview_scope(&mut self, scope: Arc<crate::Scope>) {
        self.overview_scope = Some(scope);
    }

    /// Reader for the live instrument's optional mechanical observation.
    /// Call while the graph is owned by the building thread, before handing it to audio.
    pub fn motion_monitor(&self) -> Option<Arc<auris_core::motion::MotionMonitor>> {
        match &self.source {
            RenderSource::Instrument { instrument, .. } | RenderSource::Sung { instrument, .. } => {
                instrument.motion_monitor()
            }
            _ => None,
        }
    }

    /// Reader for the live instrument's optional synthesiser modulation telemetry.
    /// Call while the graph is owned by the building thread, before handing it to audio.
    pub fn synth_monitor(&self) -> Option<Arc<auris_core::synth_monitor::SynthMonitor>> {
        match &self.source {
            RenderSource::Instrument { instrument, .. } | RenderSource::Sung { instrument, .. } => {
                instrument.synth_monitor()
            }
            _ => None,
        }
    }
    /// The track's mixer strip.
    pub fn strip(&self) -> &RenderStrip {
        &self.strip
    }

    /// Frames this track is held back by to match the longest chain in the graph.
    pub fn compensation_frames(&self) -> usize {
        self.delay.frames()
    }

    /// The track's mixer strip, mutably.
    pub fn strip_mut(&mut self) -> &mut RenderStrip {
        &mut self.strip
    }

    /// Whether the track is a mono channel, placed in the stereo field by its pan alone.
    pub fn is_mono(&self) -> bool {
        self.mono
    }

    /// What the track plays.
    pub fn source(&self) -> &RenderSource {
        &self.source
    }

    /// Post-fader peak of the most recently rendered block, over both channels.
    pub fn peak(&self) -> f32 {
        self.peaks[0].max(self.peaks[1])
    }

    /// Post-fader peak of one channel of the most recently rendered block.
    pub fn channel_peak(&self, channel: usize) -> f32 {
        self.peaks.get(channel).copied().unwrap_or(0.0)
    }

    /// Whether the two channels of the last block carried different signals.
    pub fn sides_differ(&self) -> bool {
        self.sides_differ
    }

    /// Number of scheduled note events, or 0 for a track with no instrument.
    pub fn event_count(&self) -> usize {
        match &self.source {
            RenderSource::Instrument { events, .. } => events.len(),
            _ => 0,
        }
    }

    /// Queues a note to sound at the start of the next block, for piano-roll auditioning.
    ///
    /// Dropped when the queue is full, because growing it would allocate on the audio thread.
    pub fn note_on(&mut self, pitch: u8, velocity: f32) {
        self.push_audition(NoteEvent::note_on(0, pitch, velocity.clamp(0.0, 1.0)));
    }

    /// Queues a note release for the start of the next block.
    pub fn note_off(&mut self, pitch: u8) {
        self.push_audition(NoteEvent::NoteOff {
            frame: 0,
            key: pitch,
        });
    }

    /// Queues a bend of the whole instrument for the start of the next block.
    ///
    /// Clamped to [`BEND_LIMIT`](auris_core::project::BEND_LIMIT) either way, which is what the
    /// document allows a written curve — a live wheel and a drawn one must not be able to reach
    /// pitches the other cannot.
    pub fn pitch_bend(&mut self, semitones: f32) {
        self.push_audition(NoteEvent::PitchBend {
            frame: 0,
            semitones: semitones.clamp(
                -auris_core::project::BEND_LIMIT,
                auris_core::project::BEND_LIMIT,
            ),
        });
    }

    /// Queues a move of one of the instrument's controllers for the start of the next block.
    pub fn controller(&mut self, number: u8, value: f32) {
        self.push_audition(NoteEvent::Controller {
            frame: 0,
            number,
            value: value.clamp(0.0, auris_core::project::CONTROLLER_LIMIT),
        });
    }

    fn push_audition(&mut self, event: NoteEvent) {
        if self.audition.len() < self.audition.capacity() {
            self.audition.push(event);
        }
    }

    /// Starts a one-shot from its top, answering with the buffer it replaced.
    ///
    /// The answer must leave the audio thread: dropping the last `Arc` to a buffer here
    /// would free audio inside the callback, which is what the retired-data channel exists
    /// to prevent.
    #[must_use]
    pub fn play_one_shot(&mut self, buffer: Arc<AudioBuffer>) -> Option<Arc<AudioBuffer>> {
        self.one_shot
            .replace(OneShot { buffer, cursor: 0 })
            .map(|shot| shot.buffer)
    }

    /// Silences the one-shot without freeing it; the buffer waits for the next swap.
    pub fn stop_one_shot(&mut self) {
        if let Some(shot) = &mut self.one_shot {
            shot.cursor = shot.buffer.frame_count();
        }
    }

    /// Writes a parameter on the track's instrument.
    pub fn set_instrument_param(&mut self, param: ParamId, value: f32) {
        if let RenderSource::Instrument { instrument, .. } | RenderSource::Sung { instrument, .. } =
            &mut self.source
        {
            instrument.set_param(param, value);
        }
    }

    /// Swaps a compiled structural patch into the track's instrument, returning whatever needs
    /// to be retired off the audio thread.
    #[must_use]
    pub fn apply_runtime_patch(
        &mut self,
        patch: auris_core::RuntimePatch,
    ) -> Option<auris_core::RuntimePatch> {
        match &mut self.source {
            RenderSource::Instrument { instrument, .. } | RenderSource::Sung { instrument, .. } => {
                instrument.apply_runtime_patch(patch)
            }
            _ => Some(patch),
        }
    }

    /// Silences the instrument and clears the pending audition queue.
    ///
    /// Playback continuity is left alone, so nothing is chased back in: this is what a panic
    /// wants, where the point is that everything shuts up until the next note begins.
    pub fn silence_voices(&mut self) {
        self.audition.clear();
        self.stop_one_shot();
        if let RenderSource::Instrument { instrument, .. } | RenderSource::Sung { instrument, .. } =
            &mut self.source
        {
            instrument.reset();
        }
    }

    /// Silences the instrument and marks the next block as a jump.
    ///
    /// This is what a stop or a seek wants: any note spanning the new position is chased back in
    /// rather than staying silent until its successor.
    pub fn reset_voices(&mut self) {
        self.silence_voices();
        self.continued_from = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::RenderGraph;
    use crate::testkit;
    use auris_core::project::{AudioSourceBank, Project};

    #[test]
    fn an_unknown_instrument_keeps_the_track_slot() {
        let mut project = Project::new("Graph", 48_000.0);
        project.add_instrument_track("Ghost", "does.not.exist");
        project.add_instrument_track("Real", testkit::TONE_ID);
        let graph =
            RenderGraph::build(&project, &AudioSourceBank::new(), &testkit::registry(), 512);
        assert_eq!(graph.track_count(), 2);
        assert!(matches!(graph.tracks()[0].source, RenderSource::Silence));
        assert!(matches!(
            graph.tracks()[1].source,
            RenderSource::Instrument { .. }
        ));
    }
}
