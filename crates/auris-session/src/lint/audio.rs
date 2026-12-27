//! The audio rules: render the song, then measure what actually came out.

use std::sync::atomic::AtomicBool;

use auris_core::project::{Project, TrackId, TrackKind};
use auris_core::time::{Seconds, Ticks};
use auris_core::{AudioBuffer, param::gain_to_db};
use auris_engine::{OfflineOptions, RenderProgress};

use super::{Diagnostic, Fix, Rule, Severity, SilenceCause, sort};
use crate::{RenderJob, Session, SessionError};

#[cfg(test)]
mod performance_tests;

/// Rate for isolated track probes. The final mix runs at the project's export rate:
/// a synthesizer or an effect may produce different audio at a lower rate.
pub const AUDIO_LINT_RATE: f64 = 24_000.0;
/// A track whose peak stays below this while its notes play is producing nothing.
pub const SILENCE_DB: f32 = -70.0;
/// Integrated loudness above which a mix is louder than any platform plays it.
pub const LOUD_LUFS: f32 = -8.0;
/// Integrated loudness below which a mix is far too quiet to deliver.
pub const QUIET_LUFS: f32 = -28.0;
/// A sample at or above this is full scale: clipped once it is encoded.
pub const CLIP_LEVEL: f32 = 0.999;
/// A fader at or below this is as good as off.
pub const FADER_OFF_DB: f32 = -60.0;

/// A note whose sound sits further than this from its written pitch, once octaves are set aside,
/// is out of tune: a quarter tone either way.
pub const PITCH_TOLERANCE_CENTS: f32 = 50.0;
/// A note with a pitch in fewer than this share of its frames has none to speak of.
pub const VOICED_SHARE: f32 = 0.3;
/// A note written over other notes whose clearest harmonic stays this far under the loudest
/// partial of its stretch is not sounding. `silent_notes` says how it was set.
pub const SILENT_NOTE_DB: f32 = -55.0;
/// Below this, a stretch of the mix loses this much level summed to mono that the left and
/// right channels are cancelling each other: a phone speaker plays it as a hole.
pub const MONO_LOSS_DB: f32 = -12.0;

/// The written notes measured: C2 to C6, where a period fits a short frame at the lint's rate.
const PITCH_NOTES: (u8, u8) = (36, 84);
/// The shortest note measured: Harvest needs a few periods past the attack.
const PITCH_SHORTEST: f64 = 0.15;
/// The most notes, and the most seconds of notes, measured per track.
const PITCH_MAX_NOTES: usize = 160;
const PITCH_MAX_SECONDS: f64 = 60.0;
/// The written notes asked whether they sound inside a chord: E1 to C8, every key with a
/// harmonic below the lint's Nyquist frequency.
const CHORD_NOTES: (u8, u8) = (28, 108);
/// Where a chord note's stretch begins, past its attack, and how long it lasts at most. Starting
/// a little late lets the previous chord's release die down, which is what most often fills a
/// dropped note's harmonics; stopping at 0.6 s reaches past a pad's slow attack without waiting
/// for a voice to be stolen.
const CHORD_SKIP: f64 = 0.12;
const CHORD_LONGEST: f64 = 0.6;
/// The shortest stretch read: a tenth of a second resolves ten hertz.
const CHORD_SHORTEST: f64 = 0.1;
/// The most chord notes asked about per track.
const CHORD_MAX_NOTES: usize = 256;
/// Mono-loss windows are longer than peak windows: cancellation is a property of a sustained
/// sound, not a transient chorus or Haas-delay dip.
const PHASE_WINDOW_SECONDS: f64 = 0.8;
/// Mono loss is judged only where the mix is loud enough to be heard.
const PHASE_LEVEL_DB: f32 = -40.0;

/// Measurement windows: short enough to place a click, long enough to stay cheap.
const WINDOW_SECONDS: f64 = 0.05;
/// No more tracks are rendered alone than this; each is a whole extra pass.
const MAX_TRACK_PASSES: usize = 24;
/// The most separate clipped or silent stretches reported, per track or for the mix.
const MAX_SPANS: usize = 8;

/// What the audio pass measured, beyond the problems it found.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct AudioSummary {
    /// The mix's integrated loudness; `None` for a silent mix.
    pub integrated_lufs: Option<f32>,
    /// Sample rate used for the whole mix, in Hz.
    pub sample_rate: f64,
    /// Estimated intersample peak of the whole mix, in dBTP.
    pub true_peak_db: f32,
    /// The mix's highest sample, in dBFS.
    pub peak_db: f32,
    /// How long the render was.
    pub seconds: f64,
    /// How many tracks were rendered alone to check that they sound.
    pub tracks_checked: usize,
}

/// A checked track, its fader in dB, and the merged stretches where its notes play.
type CheckedTrack = (TrackId, f32, Vec<(Ticks, Ticks)>);

/// A note played alone on its track, whose pitch the render can be held to.
#[derive(Clone, Debug)]
struct PitchNote {
    note: super::NoteRef,
    pitch: u8,
    start: Ticks,
    end: Ticks,
    /// Where it sounds, in frames of the render.
    frames: (usize, usize),
    /// Whether the track is a singer, whose every note must have a pitch.
    singer: bool,
}

/// A stretch of one track where several written notes sound together, and the notes asked
/// whether they are heard in it.
#[derive(Clone, Debug)]
struct ChordProbe {
    /// The stretch, in frames of the render.
    frames: (usize, usize),
    targets: Vec<ChordNote>,
}

/// One note of a [`ChordProbe`].
#[derive(Clone, Debug)]
struct ChordNote {
    note: super::NoteRef,
    pitch: u8,
    start: Ticks,
    end: Ticks,
    /// The track's other notes sounding over the stretch, which may account for any harmonic
    /// they share with this one.
    others: Vec<u8>,
}

/// What one probe measured: the stretch's peak, and each target's level (see
/// [`auris_analysis::presence::Window::presence`]).
#[derive(Clone, Debug, Default)]
struct ProbeLevels {
    peak: f32,
    levels: Vec<Option<f32>>,
}

/// A render of the mix and every sounding track, captured on the session thread.
///
/// `Send`: run it on a worker, then hand the result to the frontend, which keeps it only if
/// [`AudioLintResult::revision`] is still the document's revision.
pub struct AudioLintJob {
    revision: u64,
    mix: RenderJob,
    track_job: Option<RenderJob>,
    rate: f64,
    /// Each checked track, its fader, and the merged stretches where its notes play.
    tracks: Vec<CheckedTrack>,
    /// Whether any track holds notes, which is what makes a silent mix a problem.
    has_notes: bool,
    /// For each checked track, the notes it plays alone, by start.
    pitched: Vec<Vec<PitchNote>>,
    /// For each checked track, the stretches where it plays notes together, by start.
    chords: Vec<Vec<ChordProbe>>,
    /// The loudness range the document's style asks for, lowest and highest in LUFS.
    loudness: Option<(f32, f32)>,
    /// The tracks whose sound is not loaded, which is why they will measure as silent.
    unloaded: std::collections::HashMap<TrackId, SilenceCause>,
}

/// The audio pass's findings, tagged with the revision they describe.
#[derive(Clone, Debug)]
pub struct AudioLintResult {
    /// The revision the render was captured at.
    pub revision: u64,
    /// Problems found in the audio, with fixes where they are obvious.
    pub diagnostics: Vec<Diagnostic>,
    /// The measurements behind them.
    pub summary: AudioSummary,
}

impl Session {
    /// Captures the render the audio rules measure. Cheap here; the work is in
    /// [`AudioLintJob::run`].
    pub fn audio_lint_job(&mut self) -> AudioLintJob {
        let project = self.project();
        let events = super::score::events(project);
        let tracks = checked_tracks(project, &events);
        let has_notes = !events.is_empty();
        let loudness = crate::session::style_checks::style_checks(project.style).loudness;
        let (pitched, chords) = tracks
            .iter()
            .map(|(track, _, _)| {
                if self.unpitched_instrument(*track) {
                    (Vec::new(), Vec::new())
                } else {
                    let chords = if self.effect_sound(*track) {
                        Vec::new()
                    } else {
                        chord_probes(project, &events, *track, AUDIO_LINT_RATE)
                    };
                    (
                        pitch_notes(project, &events, *track, AUDIO_LINT_RATE),
                        chords,
                    )
                }
            })
            .unzip();
        let unloaded = self
            .silent_tracks()
            .into_iter()
            .map(|silent| (silent.track, silent.cause))
            .collect();
        AudioLintJob {
            revision: self.revision(),
            mix: self.render_job(),
            track_job: (!tracks.is_empty()).then(|| self.render_job_at(Some(AUDIO_LINT_RATE))),
            rate: AUDIO_LINT_RATE,
            tracks,
            has_notes,
            pitched,
            chords,
            loudness,
            unloaded,
        }
    }

    /// Whether rendering the document instantiates third-party plugins, which is slow enough
    /// that a background pass should wait to be asked.
    pub fn has_hosted_plugins(&self) -> bool {
        let project = self.project();
        project.tracks.iter().any(|track| {
            track.kind.as_instrument().is_some_and(|i| i.is_hosted())
                || track.mixer.effects.iter().any(|slot| slot.is_hosted())
        }) || project.master.effects.iter().any(|slot| slot.is_hosted())
    }
}

impl Session {
    /// Whether a track's instrument is percussion played from an instrument track, whose notes
    /// choose sounds rather than pitches. The same exclusions the chord reader makes.
    fn unpitched_instrument(&self, track: TrackId) -> bool {
        self.track_preset(track)
            .is_some_and(|preset| preset.bank == 128)
            || self
                .project()
                .track(track)
                .and_then(|t| t.kind.as_instrument())
                .is_some_and(|i| auris_synth::is_drum_kit(&i.instrument_id))
    }
}

impl Session {
    /// Whether a track plays one of General MIDI's percussive or sound-effect programs (113 to
    /// 128), whose notes choose a hit or a noise more than a pitch. Their spectra put no energy
    /// where a written note's harmonics are, sounding or not, so their chords are not asked
    /// whether every note is heard.
    fn effect_sound(&self, track: TrackId) -> bool {
        self.track_preset(track)
            .is_some_and(|preset| preset.bank == 0 && preset.patch >= 112)
    }
}

/// The notes `track` plays with nothing else of its own sounding, long enough and in a range
/// where a pitch can be measured.
fn pitch_notes(
    project: &Project,
    events: &[super::score::Event],
    track: TrackId,
    rate: f64,
) -> Vec<PitchNote> {
    let Some(kind) = project.track(track).map(|t| &t.kind) else {
        return Vec::new();
    };
    let singer = matches!(kind, TrackKind::Singer(_));
    if !singer && !matches!(kind, TrackKind::Instrument(_)) {
        return Vec::new();
    }
    let own: Vec<_> = events
        .iter()
        .filter(|event| event.track == track && !event.drum)
        .collect();
    let tempo = &project.tempo_map;
    let alone = alone_flags(&own);
    let mut notes = Vec::new();
    let mut seconds = 0.0;
    for (index, event) in own.iter().enumerate() {
        if !alone[index] || !(PITCH_NOTES.0..=PITCH_NOTES.1).contains(&event.pitch) {
            continue;
        }
        let from = tempo.ticks_to_seconds(event.start).0;
        let to = tempo.ticks_to_seconds(event.end).0;
        if to - from < PITCH_SHORTEST {
            continue;
        }
        seconds += to - from;
        if notes.len() >= PITCH_MAX_NOTES || seconds > PITCH_MAX_SECONDS {
            break;
        }
        notes.push(PitchNote {
            note: event.note,
            pitch: event.pitch,
            start: event.start,
            end: event.end,
            frames: ((from * rate) as usize, (to * rate) as usize),
            singer,
        });
    }
    notes
}

/// The stretches where `track`, an instrument, plays a note while others of its own sound, each
/// with the notes that begin it.
///
/// A note alone is [`pitch_notes`]'s, and a stretch with nothing in it is the silent-track
/// rule's; this is the case neither reaches, where something sounds but not everything written.
fn chord_probes(
    project: &Project,
    events: &[super::score::Event],
    track: TrackId,
    rate: f64,
) -> Vec<ChordProbe> {
    if !matches!(
        project.track(track).map(|t| &t.kind),
        Some(TrackKind::Instrument(_))
    ) {
        return Vec::new();
    }
    let tempo = &project.tempo_map;
    let own: Vec<(&super::score::Event, f64, f64)> = events
        .iter()
        .filter(|event| event.track == track && !event.drum)
        .map(|event| {
            (
                event,
                tempo.ticks_to_seconds(event.start).0,
                tempo.ticks_to_seconds(event.end).0,
            )
        })
        .collect();
    let mut probes: Vec<ChordProbe> = Vec::new();
    let mut asked = 0usize;
    // Notes that may still be sounding, by index into `own`; events come in start order, so a
    // note whose end has passed one stretch's beginning has passed every later one's.
    let mut active: Vec<usize> = Vec::new();
    for (index, (event, start, end)) in own.iter().enumerate() {
        let from = start + CHORD_SKIP;
        let to = end.min(start + CHORD_LONGEST);
        active.retain(|other| own[*other].2 > from);
        active.push(index);
        if to - from < CHORD_SHORTEST || !(CHORD_NOTES.0..=CHORD_NOTES.1).contains(&event.pitch) {
            continue;
        }
        let others: Vec<u8> = active
            .iter()
            .copied()
            .chain((index + 1..own.len()).take_while(|later| own[*later].1 < to))
            .filter(|other| *other != index && own[*other].2 > from && own[*other].1 < to)
            .map(|other| own[other].0.pitch)
            .collect();
        if others.is_empty() {
            continue;
        }
        let frames = ((from * rate) as usize, (to * rate) as usize);
        let target = ChordNote {
            note: event.note,
            pitch: event.pitch,
            start: event.start,
            end: event.end,
            others,
        };
        match probes
            .iter_mut()
            .rev()
            .take(8)
            .find(|probe| probe.frames == frames)
        {
            Some(probe) => probe.targets.push(target),
            None => probes.push(ChordProbe {
                frames,
                targets: vec![target],
            }),
        }
        asked += 1;
        if asked >= CHORD_MAX_NOTES {
            break;
        }
    }
    probes
}

/// Returns whether each interval has no overlap with any other interval.
///
/// `score::events` normally produces positive, start-sorted spans, but keeping this helper valid
/// for arbitrary input makes the optimization safe for malformed/synthetic event lists too. The
/// strict comparisons mirror the original pairwise predicate exactly, including zero and negative
/// spans.
fn alone_flags(events: &[&super::score::Event]) -> Vec<bool> {
    if events.iter().all(|event| event.start < event.end)
        && events.windows(2).all(|pair| pair[0].start <= pair[1].start)
    {
        // Normal score events are positive and start-sorted. Only the maximum previous end and
        // the next start can overlap each note, so this common path needs one linear scan.
        let mut previous_end = i64::MIN;
        return events
            .iter()
            .enumerate()
            .map(|(index, event)| {
                let alone = previous_end <= event.start.raw()
                    && events
                        .get(index + 1)
                        .is_none_or(|next| next.start >= event.end);
                previous_end = previous_end.max(event.end.raw());
                alone
            })
            .collect();
    }
    let mut order: Vec<usize> = (0..events.len()).collect();
    order.sort_unstable_by_key(|&index| (events[index].start.raw(), index));

    // Keep the two largest ends in every prefix. A query must exclude the current event, which
    // is itself in the prefix for a positive span; retaining the runner-up avoids a scan while
    // preserving the original pairwise predicate exactly.
    let mut prefix = vec![[(i64::MIN, usize::MAX); 2]; order.len() + 1];
    for (sorted, &index) in order.iter().enumerate() {
        prefix[sorted + 1] = prefix[sorted];
        let end = events[index].end.raw();
        if end >= prefix[sorted + 1][0].0 {
            prefix[sorted + 1][1] = prefix[sorted + 1][0];
            prefix[sorted + 1][0] = (end, index);
        } else if end > prefix[sorted + 1][1].0 {
            prefix[sorted + 1][1] = (end, index);
        }
    }

    events
        .iter()
        .enumerate()
        .map(|(index, event)| {
            let limit = order.partition_point(|&other| events[other].start.raw() < event.end.raw());
            let candidates = prefix[limit];
            let max_end = if candidates[0].1 == index {
                candidates[1].0
            } else {
                candidates[0].0
            };
            max_end <= event.start.raw()
        })
        .collect()
}

/// Unmuted note tracks that can make a sound at all, with where their notes play.
fn checked_tracks(project: &Project, events: &[super::score::Event]) -> Vec<CheckedTrack> {
    let mut tracks = Vec::new();
    for track in &project.tracks {
        if track.mixer.mute {
            continue;
        }
        // A singer with no take is the singer panel's business: it says so, and offers to sing.
        if matches!(&track.kind, TrackKind::Singer(singer) if singer.take.is_none()) {
            continue;
        }
        let mut spans: Vec<(Ticks, Ticks)> = Vec::new();
        for event in events.iter().filter(|event| event.track == track.id) {
            match spans.last_mut() {
                Some(last) if event.start <= last.1 => last.1 = last.1.max(event.end),
                _ => spans.push((event.start, event.end)),
            }
        }
        if !spans.is_empty() {
            tracks.push((track.id, track.mixer.gain_db, spans));
        }
        if tracks.len() >= MAX_TRACK_PASSES {
            break;
        }
    }
    tracks
}

/// Peak per window for one pass.
struct Windows {
    size: usize,
    filled: usize,
    peaks: Vec<f32>,
}

impl Windows {
    fn new(rate: f64) -> Self {
        Self {
            size: ((rate * WINDOW_SECONDS) as usize).max(1),
            filled: 0,
            peaks: Vec::new(),
        }
    }

    fn feed(&mut self, block: &AudioBuffer) {
        for frame in 0..block.frame_count() {
            if self.filled == 0 {
                self.peaks.push(0.0);
            }
            let peak = self.peaks.last_mut().expect("pushed above");
            for channel in 0..block.channel_count() {
                *peak = peak.max(block.channel(channel)[frame].abs());
            }
            self.filled = (self.filled + 1) % self.size;
        }
    }

    /// The loudest window touching `from..to` seconds; `None` when the range lies past the end.
    fn peak_between(&self, from: f64, to: f64) -> Option<f32> {
        let first = (from / WINDOW_SECONDS).floor().max(0.0) as usize;
        let last = ((to / WINDOW_SECONDS).ceil() as usize).min(self.peaks.len());
        (first < last).then(|| {
            self.peaks[first..last]
                .iter()
                .fold(0.0f32, |a, b| a.max(*b))
        })
    }
}

impl AudioLintJob {
    /// The revision the job was captured at.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Renders and measures. Seconds of work; never call it on a UI thread.
    pub fn run(mut self, cancelled: &AtomicBool) -> Result<AudioLintResult, SessionError> {
        let project = self.mix.project().clone();
        let passes: Vec<_> = self
            .tracks
            .iter()
            .map(|(track, _, _)| Some(*track))
            .collect();
        let options = OfflineOptions {
            sample_rate: Some(self.rate),
            include_tail: false,
            block_frames: 2_048,
            ..OfflineOptions::whole_project()
        };
        let mut windows: Vec<Windows> = passes.iter().map(|_| Windows::new(self.rate)).collect();
        // Ignore monitoring solos as before. Activate the whole chain at the export
        // rate and include the release tail, just as normalize_mix does.
        let rate = project.sample_rate;
        let mut mix_windows = Windows::new(rate);
        let mut mix = vec![Vec::new(), Vec::new()];
        let mut progress = RenderProgress::default().cancelled_by(cancelled);
        self.mix.render_passes(
            &[None],
            &OfflineOptions::whole_project(),
            &mut progress,
            |_, block| {
                mix_windows.feed(block);
                for (channel, out) in mix.iter_mut().enumerate() {
                    out.extend_from_slice(block.channel(channel.min(block.channel_count() - 1)));
                }
            },
        )?;
        if progress.is_cancelled() {
            return Err(SessionError::Engine(
                auris_engine::EngineError::RenderCancelled,
            ));
        }
        // Each pitched note's samples, mono, captured as its track's pass goes by.
        let mut captured: Vec<Vec<Vec<f32>>> = self
            .pitched
            .iter()
            .map(|notes| notes.iter().map(|_| Vec::new()).collect())
            .collect();
        // Each chord stretch's samples, mono, measured and let go as soon as the pass is past it.
        let mut chord_samples: Vec<Vec<Vec<f32>>> = self
            .chords
            .iter()
            .map(|probes| probes.iter().map(|_| Vec::new()).collect())
            .collect();
        let mut chord_levels: Vec<Vec<Option<ProbeLevels>>> = self
            .chords
            .iter()
            .map(|probes| probes.iter().map(|_| None).collect())
            .collect();
        let mut position = vec![0usize; passes.len()];
        let pitched = &self.pitched;
        let chords = &self.chords;
        let lint_rate = self.rate;
        if let Some(job) = &mut self.track_job {
            job.render_passes(&passes, &options, &mut progress, |pass, block| {
                windows[pass].feed(block);
                let at = position[pass];
                position[pass] += block.frame_count();
                let channels = block.channel_count().max(1);
                for (note, out) in pitched[pass].iter().zip(&mut captured[pass]) {
                    let from = note.frames.0.max(at);
                    let to = note.frames.1.min(at + block.frame_count());
                    for frame in from..to {
                        let sum: f32 = (0..block.channel_count())
                            .map(|channel| block.channel(channel)[frame - at])
                            .sum();
                        out.push(sum / channels as f32);
                    }
                }
                let end = at + block.frame_count();
                let probes = chords[pass].iter().zip(&mut chord_samples[pass]);
                for ((probe, out), levels) in probes.zip(&mut chord_levels[pass]) {
                    if levels.is_some() || probe.frames.0 >= end {
                        continue;
                    }
                    let from = probe.frames.0.max(at);
                    let to = probe.frames.1.min(end);
                    for frame in from..to {
                        let sum: f32 = (0..block.channel_count())
                            .map(|channel| block.channel(channel)[frame - at])
                            .sum();
                        out.push(sum / channels as f32);
                    }
                    if probe.frames.1 <= end {
                        *levels = Some(probe_levels(probe, &std::mem::take(out), lint_rate));
                    }
                }
            })?;
        }
        if progress.is_cancelled() {
            return Err(SessionError::Engine(
                auris_engine::EngineError::RenderCancelled,
            ));
        }
        let mix = AudioBuffer::from_planar(mix, rate).map_err(auris_engine::EngineError::from)?;
        let seconds = mix.frame_count() as f64 / rate;
        let peak = mix_windows.peaks.iter().fold(0.0f32, |a, b| a.max(*b));
        let integrated_lufs = auris_dsp::integrated_lufs(&mix);
        let true_peak_db = auris_gpu::analysis::analyze_loudness_cpu(&mix).true_peak_db();
        let tempo = &project.tempo_map;
        let to_ticks = |seconds: f64| tempo.seconds_to_ticks(Seconds(seconds));

        let mut diagnostics = Vec::new();

        // Clipping: merge clipped windows closer than half a second into one stretch.
        let mut clipped: Vec<(usize, usize)> = Vec::new();
        for (index, window) in mix_windows.peaks.iter().enumerate() {
            if *window < CLIP_LEVEL {
                continue;
            }
            match clipped.last_mut() {
                Some(last) if index - last.1 <= (0.5 / WINDOW_SECONDS) as usize => last.1 = index,
                _ => clipped.push((index, index)),
            }
        }
        for (first, last) in clipped.into_iter().take(MAX_SPANS) {
            let local = mix_windows.peaks[first..=last]
                .iter()
                .fold(0.0f32, |a, b| a.max(*b));
            let mut diagnostic = Diagnostic::new(
                Rule::Clipping,
                Severity::Error,
                to_ticks(first as f64 * WINDOW_SECONDS),
                to_ticks((last + 1) as f64 * WINDOW_SECONDS),
            );
            diagnostic.value = Some(gain_to_db(local));
            diagnostic.limit = Some(gain_to_db(CLIP_LEVEL));
            diagnostic.fix = Some(Fix::NormalizeMix);
            diagnostics.push(diagnostic);
        }

        // Loudness of the whole song.
        let song_end = to_ticks(seconds).max(Ticks(1));
        match integrated_lufs {
            Some(lufs) if lufs > LOUD_LUFS => {
                let mut diagnostic =
                    Diagnostic::new(Rule::TooLoud, Severity::Warning, Ticks::ZERO, song_end);
                diagnostic.value = Some(lufs);
                diagnostic.limit = Some(LOUD_LUFS);
                diagnostic.fix = Some(Fix::NormalizeMix);
                diagnostics.push(diagnostic);
            }
            Some(lufs) if lufs < QUIET_LUFS && self.has_notes => {
                let mut diagnostic =
                    Diagnostic::new(Rule::TooQuiet, Severity::Warning, Ticks::ZERO, song_end);
                diagnostic.value = Some(lufs);
                diagnostic.limit = Some(QUIET_LUFS);
                diagnostic.fix = Some(Fix::NormalizeMix);
                diagnostics.push(diagnostic);
            }
            Some(lufs) if self.has_notes => {
                if let Some(limit) = self.loudness.and_then(|range| off_target(lufs, range)) {
                    let mut diagnostic = Diagnostic::new(
                        Rule::OffTargetLoudness,
                        Severity::Warning,
                        Ticks::ZERO,
                        song_end,
                    );
                    diagnostic.value = Some(lufs);
                    diagnostic.limit = Some(limit);
                    diagnostic.fix = Some(Fix::NormalizeMix);
                    diagnostics.push(diagnostic);
                }
            }
            _ => {}
        }

        // Tracks that play but make no sound.
        let silent = silent_gain();
        for (pass, (track, fader, spans)) in self.tracks.iter().enumerate() {
            let windows = &windows[pass];
            let mut quiet = Vec::new();
            let mut heard = false;
            for (start, end) in spans {
                let from = tempo.ticks_to_seconds(*start).0;
                // A little past the end, for an instrument that speaks late.
                let to = tempo.ticks_to_seconds(*end).0 + 0.1;
                match windows.peak_between(from, to) {
                    Some(level) if level >= silent => heard = true,
                    Some(_) => quiet.push((*start, *end)),
                    None => {}
                }
            }
            if quiet.is_empty() {
                continue;
            }
            let fix = (*fader <= FADER_OFF_DB).then_some(Fix::ResetFader { track: *track });
            if !heard {
                // Nothing at all: one problem, across everything the track plays.
                let mut diagnostic = Diagnostic::new(
                    Rule::SilentTrack,
                    Severity::Error,
                    quiet[0].0,
                    quiet[quiet.len() - 1].1,
                );
                diagnostic.track = Some(*track);
                diagnostic.limit = Some(SILENCE_DB);
                diagnostic.fix = fix;
                diagnostic.cause = self.unloaded.get(track).copied();
                diagnostics.push(diagnostic);
                continue;
            }
            for (start, end) in quiet.into_iter().take(MAX_SPANS) {
                let mut diagnostic =
                    Diagnostic::new(Rule::SilentTrack, Severity::Warning, start, end);
                diagnostic.track = Some(*track);
                diagnostic.limit = Some(SILENCE_DB);
                diagnostics.push(diagnostic);
            }
        }
        diagnostics.extend(mono_loss(&mix, rate, &to_ticks));
        for (((track, _, _), probes), (levels, samples)) in self
            .tracks
            .iter()
            .zip(&self.chords)
            .zip(chord_levels.iter_mut().zip(&chord_samples))
        {
            // A stretch the render ended inside is measured on what it got.
            for ((probe, level), samples) in probes.iter().zip(levels.iter_mut()).zip(samples) {
                if level.is_none() {
                    *level = Some(probe_levels(probe, samples, lint_rate));
                }
            }
            let levels: Vec<ProbeLevels> = levels
                .iter_mut()
                .map(|l| l.take().unwrap_or_default())
                .collect();
            diagnostics.extend(silent_notes(*track, probes, &levels, silent_gain()));
        }
        for ((track, _, _), (notes, samples)) in
            self.tracks.iter().zip(self.pitched.iter().zip(&captured))
        {
            diagnostics.extend(pitch_problems(
                *track,
                notes,
                samples,
                lint_rate,
                silent_gain(),
            ));
        }
        sort(&mut diagnostics);
        Ok(AudioLintResult {
            revision: self.revision,
            diagnostics,
            summary: AudioSummary {
                integrated_lufs,
                sample_rate: rate,
                true_peak_db,
                peak_db: gain_to_db(peak),
                seconds,
                tracks_checked: self.tracks.len(),
            },
        })
    }
}

/// The edge of `range` a mix at `lufs` falls past, or `None` inside it. Half a unit either side
/// is allowed so small differences around a boundary do not trigger repeated corrections.
pub(crate) fn off_target(lufs: f32, (low, high): (f32, f32)) -> Option<f32> {
    const SLACK: f32 = 0.5;
    if lufs < low - SLACK {
        Some(low)
    } else if lufs > high + SLACK {
        Some(high)
    } else {
        None
    }
}

fn silent_gain() -> f32 {
    auris_core::param::db_to_gain(SILENCE_DB)
}

/// Stretches where the mix, summed to mono, loses [`MONO_LOSS_DB`] or more against its stereo
/// level: the left and right channels are out of phase.
fn mono_loss(mix: &AudioBuffer, rate: f64, to_ticks: &dyn Fn(f64) -> Ticks) -> Vec<Diagnostic> {
    if mix.channel_count() < 2 {
        return Vec::new();
    }
    let (left, right) = (mix.channel(0), mix.channel(1));
    let size = ((rate * PHASE_WINDOW_SECONDS) as usize).max(1);
    let audible = auris_core::param::db_to_gain(PHASE_LEVEL_DB);
    let mut spans: Vec<(usize, usize, f32)> = Vec::new();
    for (index, (l, r)) in left.chunks(size).zip(right.chunks(size)).enumerate() {
        let stereo = l
            .iter()
            .zip(r)
            .map(|(a, b)| (a * a + b * b) / 2.0)
            .sum::<f32>()
            / l.len() as f32;
        let mono = l
            .iter()
            .zip(r)
            .map(|(a, b)| ((a + b) / 2.0).powi(2))
            .sum::<f32>()
            / l.len() as f32;
        if stereo.sqrt() < audible {
            continue;
        }
        let loss = 10.0 * (mono.max(1e-12) / stereo).log10();
        if loss > MONO_LOSS_DB {
            continue;
        }
        match spans.last_mut() {
            Some(last) if last.1 + 1 == index => {
                last.1 = index;
                last.2 = last.2.min(loss);
            }
            _ => spans.push((index, index, loss)),
        }
    }
    spans
        .into_iter()
        .take(MAX_SPANS)
        .map(|(first, last, loss)| {
            let mut diagnostic = Diagnostic::new(
                Rule::PhaseCancellation,
                Severity::Warning,
                to_ticks(first as f64 * PHASE_WINDOW_SECONDS),
                to_ticks((last + 1) as f64 * PHASE_WINDOW_SECONDS),
            );
            diagnostic.value = Some(loss);
            diagnostic.limit = Some(MONO_LOSS_DB);
            diagnostic
        })
        .collect()
}

/// Measures one chord stretch: its peak, and how strongly each of its notes shows.
fn probe_levels(probe: &ChordProbe, samples: &[f32], rate: f64) -> ProbeLevels {
    let peak = samples.iter().fold(0.0f32, |a, b| a.max(b.abs()));
    let window = auris_analysis::presence::Window::new(samples, rate);
    let levels = probe
        .targets
        .iter()
        .map(|target| {
            let others: Vec<f32> = target.others.iter().map(|other| hertz(*other)).collect();
            window
                .as_ref()
                .and_then(|window| window.presence(hertz(target.pitch), &others))
        })
        .collect();
    ProbeLevels { peak, levels }
}

/// Notes written into a chord that the render leaves out: one finding per moment, naming every
/// note missing from it.
///
/// A stretch quieter than the silence threshold is left to [`Rule::SilentTrack`], and a note
/// whose first two harmonics other notes can account for is not judged at all.
///
/// [`SILENT_NOTE_DB`] was set for precision, by rendering random chords through every built-in
/// instrument and two General MIDI fonts with one note of each left out of the render but not
/// the score (`chord_note_levels` in the tests). At -55 dB the only notes that sounded and
/// still measured under it came from tubular bells, whose partials are not harmonic, and from
/// the guitar-harmonics preset, which does not play the written pitch; every other note under it
/// was really missing — the monophonic instruments' chords, and a tuba or baritone saxophone
/// preset asked for notes above its samples. Three in five of the left-out notes measure above it,
/// almost all because the previous chord's release or the preset's reverb puts energy where
/// their harmonics would be; a note left out entirely, with nothing ringing, measures far below.
fn silent_notes(
    track: TrackId,
    probes: &[ChordProbe],
    levels: &[ProbeLevels],
    silent: f32,
) -> Vec<Diagnostic> {
    let mut found: Vec<Diagnostic> = Vec::new();
    for (probe, measured) in probes.iter().zip(levels) {
        if measured.peak < silent {
            continue;
        }
        for (target, level) in probe.targets.iter().zip(&measured.levels) {
            let Some(level) = level.filter(|level| *level < SILENT_NOTE_DB) else {
                continue;
            };
            let full = found.len() >= MAX_SPANS * 2;
            match found.iter_mut().find(|found| found.start == target.start) {
                Some(diagnostic) => {
                    diagnostic.end = diagnostic.end.max(target.end);
                    diagnostic.notes.push(target.note);
                    diagnostic.pitches.push(target.pitch);
                    diagnostic.value = diagnostic.value.map(|value| value.max(level));
                }
                None if !full => {
                    let mut diagnostic = Diagnostic::new(
                        Rule::SilentNote,
                        Severity::Warning,
                        target.start,
                        target.end,
                    );
                    diagnostic.track = Some(track);
                    diagnostic.notes = vec![target.note];
                    diagnostic.pitches = vec![target.pitch];
                    diagnostic.value = Some(level);
                    diagnostic.limit = Some(SILENT_NOTE_DB);
                    found.push(diagnostic);
                }
                None => {}
            }
        }
    }
    for diagnostic in &mut found {
        diagnostic.pitches.sort_unstable();
    }
    found
}

/// The written pitch of MIDI note `pitch`, in hertz.
fn hertz(pitch: u8) -> f32 {
    440.0 * 2f32.powf((f32::from(pitch) - 69.0) / 12.0)
}

/// Notes that sound off their written pitch, or with no pitch at all.
///
/// Octaves are set aside: an instrument an octave up or down is a register choice, and Harvest
/// can be an octave out on a bright sound. A pitched instrument with most of its notes unvoiced
/// is one finding for the track; a singer's unvoiced note is a finding of its own, because a
/// sung note is nothing but its pitch.
fn pitch_problems(
    track: TrackId,
    notes: &[PitchNote],
    samples: &[Vec<f32>],
    rate: f64,
    silent: f32,
) -> Vec<Diagnostic> {
    let mut found = Vec::new();
    let mut unvoiced = Vec::new();
    let mut measured = 0usize;
    for (note, samples) in notes.iter().zip(samples) {
        let peak = samples.iter().fold(0.0f32, |a, b| a.max(b.abs()));
        if peak < silent {
            continue;
        }
        measured += 1;
        let heard = auris_analysis::pitch::note_pitch(samples, rate, hertz(note.pitch));
        let Some(hz) = heard.hz.filter(|_| heard.voiced >= VOICED_SHARE) else {
            unvoiced.push(note);
            continue;
        };
        let cents = 1200.0 * (hz / hertz(note.pitch)).log2();
        let off = cents - 1200.0 * (cents / 1200.0).round();
        if off.abs() <= PITCH_TOLERANCE_CENTS || found.len() >= MAX_SPANS * 2 {
            continue;
        }
        let mut diagnostic =
            Diagnostic::new(Rule::PitchMismatch, Severity::Warning, note.start, note.end);
        diagnostic.track = Some(track);
        diagnostic.notes = vec![note.note];
        diagnostic.pitches = vec![note.pitch];
        diagnostic.value = Some(off);
        diagnostic.limit = Some(PITCH_TOLERANCE_CENTS);
        found.push(diagnostic);
    }
    let singer = notes.first().is_some_and(|note| note.singer);
    if singer {
        for note in unvoiced.iter().take(MAX_SPANS * 2) {
            let mut diagnostic =
                Diagnostic::new(Rule::Unpitched, Severity::Warning, note.start, note.end);
            diagnostic.track = Some(track);
            diagnostic.notes = vec![note.note];
            diagnostic.pitches = vec![note.pitch];
            found.push(diagnostic);
        }
    } else if measured >= 4 && unvoiced.len() * 2 >= measured {
        let mut diagnostic = Diagnostic::new(
            Rule::Unpitched,
            Severity::Info,
            unvoiced[0].start,
            unvoiced[unvoiced.len() - 1].end,
        );
        diagnostic.track = Some(track);
        diagnostic.value = Some(unvoiced.len() as f32 / measured as f32 * 100.0);
        found.push(diagnostic);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SessionOptions;
    use auris_core::param::ParamTarget;
    use auris_core::project::Note;
    use std::sync::atomic::AtomicBool;

    fn session_with_a_phrase() -> (Session, TrackId) {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks(3840))
            .unwrap();
        session
            .replace_notes(
                clip,
                (0..4)
                    .map(|i| Note::new(60 + i * 2, Ticks(i as i64 * 960), Ticks(900)))
                    .collect(),
            )
            .unwrap();
        (session, track)
    }

    fn run(session: &mut Session) -> AudioLintResult {
        session
            .audio_lint_job()
            .run(&AtomicBool::new(false))
            .unwrap()
    }

    #[test]
    fn mix_matches_whole_export_including_tail_at_project_rate() {
        let (mut session, track) = session_with_a_phrase();
        session
            .set_track_instrument(track, "auris.physical.tin_whistle")
            .unwrap();
        let mix = session
            .render_job()
            .render(
                &OfflineOptions::whole_project(),
                &mut RenderProgress::default(),
            )
            .unwrap();
        let lint = run(&mut session).summary;
        assert_ne!(mix.sample_rate(), AUDIO_LINT_RATE);
        assert_eq!(lint.sample_rate, mix.sample_rate());
        assert_eq!(lint.seconds, mix.frame_count() as f64 / mix.sample_rate());
        let expected = auris_gpu::analysis::analyze_loudness_cpu(&mix);
        assert!((lint.true_peak_db - expected.true_peak_db()).abs() < 0.01);
        assert!(
            (lint.integrated_lufs.unwrap() - auris_dsp::integrated_lufs(&mix).unwrap()).abs()
                < 0.01
        );
    }

    #[test]
    fn a_sounding_phrase_is_measured_and_reports_no_silence() {
        let (mut session, _) = session_with_a_phrase();
        let result = run(&mut session);
        assert!(result.summary.tracks_checked == 1);
        assert!(result.summary.integrated_lufs.is_some());
        assert!(result.summary.seconds > 1.5);
        // The built-in voice plays in tune, and the measurement agrees.
        assert!(
            !result.diagnostics.iter().any(|d| matches!(
                d.rule,
                Rule::SilentTrack | Rule::PitchMismatch | Rule::Unpitched | Rule::PhaseCancellation
            )),
            "{:?}",
            result.diagnostics
        );
    }

    #[test]
    fn a_mix_is_held_to_its_styles_loudness_and_only_when_it_has_one() {
        let (mut session, _) = session_with_a_phrase();
        let plain = run(&mut session);
        let lufs = plain.summary.integrated_lufs.unwrap();
        let off = |result: &AudioLintResult| {
            result
                .diagnostics
                .iter()
                .find(|d| d.rule == Rule::OffTargetLoudness)
                .cloned()
        };
        assert_eq!(off(&plain), None, "no style, no target");
        // One soft phrase on the default voice is nowhere near a dance mix's level.
        assert!(lufs < -12.0 && lufs > QUIET_LUFS, "{lufs}");
        session.set_style(auris_core::style::Style {
            genre: Some(auris_core::style::Genre::DanceElectronic),
            usage: None,
        });
        let dance = off(&run(&mut session)).expect("a quiet dance mix is reported");
        assert_eq!(dance.limit, Some(-11.0));
        assert_eq!(dance.fix, Some(Fix::NormalizeMix));
        assert!(
            dance
                .describe()
                .contains("quieter than this style's -11 LUFS")
        );
    }

    #[test]
    fn half_a_unit_past_the_range_is_still_on_target() {
        assert_eq!(off_target(-14.4, (-15.0, -13.0)), None);
        assert_eq!(off_target(-15.4, (-15.0, -13.0)), None);
        assert_eq!(off_target(-15.6, (-15.0, -13.0)), Some(-15.0));
        assert_eq!(off_target(-12.4, (-15.0, -13.0)), Some(-13.0));
    }

    fn sawtooth(hz: f32, seconds: f64) -> Vec<f32> {
        (0..(AUDIO_LINT_RATE * seconds) as usize)
            .map(|i| ((i as f32 * hz / AUDIO_LINT_RATE as f32).fract() * 2.0 - 1.0) * 0.3)
            .collect()
    }

    fn note(pitch: u8, index: usize) -> PitchNote {
        PitchNote {
            note: super::super::NoteRef {
                clip: auris_core::project::ClipId(1),
                index,
            },
            pitch,
            start: Ticks(index as i64 * 960),
            end: Ticks(index as i64 * 960 + 960),
            frames: (0, 0),
            singer: false,
        }
    }

    #[test]
    fn a_note_a_semitone_sharp_is_off_pitch_and_one_an_octave_up_is_not() {
        let a3 = hertz(57);
        let notes = [note(57, 0), note(57, 1), note(57, 2)];
        let samples = [
            sawtooth(a3, 0.5),
            sawtooth(a3 * 2f32.powf(1.0 / 12.0), 0.5),
            sawtooth(a3 * 2.0, 0.5),
        ];
        let found = pitch_problems(TrackId(1), &notes, &samples, AUDIO_LINT_RATE, silent_gain());
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].rule, Rule::PitchMismatch);
        assert_eq!(found[0].notes[0].index, 1);
        assert!((found[0].value.unwrap() - 100.0).abs() < 15.0, "{found:?}");
    }

    #[test]
    fn a_mix_whose_channels_are_opposite_cancels_in_mono() {
        let left = sawtooth(220.0, 2.0);
        let right: Vec<f32> = left.iter().map(|s| -s).collect();
        let mix = AudioBuffer::from_planar(vec![left.clone(), right], AUDIO_LINT_RATE).unwrap();
        let tempo = auris_core::time::TempoMap::default();
        let to_ticks = |seconds: f64| tempo.seconds_to_ticks(Seconds(seconds));
        let found = mono_loss(&mix, AUDIO_LINT_RATE, &to_ticks);
        assert_eq!(found.len(), 1);
        assert!(found[0].value.unwrap() < -40.0);

        let mix = AudioBuffer::from_planar(vec![left.clone(), left], AUDIO_LINT_RATE).unwrap();
        assert!(mono_loss(&mix, AUDIO_LINT_RATE, &to_ticks).is_empty());
    }

    #[test]
    fn a_track_with_its_fader_off_is_silent_and_offers_the_fader_back() {
        let (mut session, track) = session_with_a_phrase();
        session.set_param(ParamTarget::TrackGain(track), -120.0);
        let result = run(&mut session);
        let silent: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| d.rule == Rule::SilentTrack)
            .collect();
        assert_eq!(silent.len(), 1, "{:?}", result.diagnostics);
        assert_eq!(silent[0].severity, Severity::Error);
        assert_eq!(silent[0].fix, Some(Fix::ResetFader { track }));
        // The mix is silent too, but an empty-sounding mix is not "too quiet": it has no level.
        assert!(result.summary.integrated_lufs.is_none());

        let revision = session.revision();
        session.apply_lint_fix(silent[0], revision).unwrap();
        assert_eq!(session.project().track(track).unwrap().mixer.gain_db, 0.0);
        let after = run(&mut session);
        assert!(
            !after
                .diagnostics
                .iter()
                .any(|d| d.rule == Rule::SilentTrack)
        );
    }

    #[test]
    fn a_track_whose_font_is_not_loaded_is_silent_and_says_why() {
        // The sampler playing a SoundFont with no font behind it: what a track is left with when
        // its file has gone. Added on the sampler rather than switched to it, because a sampler
        // chosen by itself waits for recordings instead.
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session
            .add_instrument_track("Lead", auris_sampler::SAMPLER_ID)
            .unwrap();
        let clip = session
            .add_midi_clip(track, "Phrase", Ticks::ZERO, Ticks(3840))
            .unwrap();
        session
            .replace_notes(clip, vec![Note::new(60, Ticks::ZERO, Ticks(900))])
            .unwrap();
        let result = run(&mut session);
        let silent: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| d.rule == Rule::SilentTrack)
            .collect();
        assert_eq!(silent.len(), 1, "{:?}", result.diagnostics);
        assert_eq!(silent[0].severity, Severity::Error);
        assert_eq!(silent[0].track, Some(track));
        assert_eq!(silent[0].cause, Some(SilenceCause::MissingSoundfont));
        assert_eq!(silent[0].fix, None, "no fader will bring a font back");
        assert!(
            silent[0].describe().contains("SoundFont is not loaded"),
            "{}",
            silent[0].describe()
        );
    }

    #[test]
    fn a_hot_mix_is_clipping_where_it_clips() {
        let (mut session, track) = session_with_a_phrase();
        // The headless session has no master limiter, so this much gain reaches full scale.
        session.set_param(ParamTarget::TrackGain(track), 24.0);
        session.set_param(ParamTarget::MasterGain, 12.0);
        let result = run(&mut session);
        let clipping: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| d.rule == Rule::Clipping)
            .collect();
        assert!(!clipping.is_empty(), "{:?}", result.summary);
        assert!(clipping[0].start < Ticks(3840));
        assert!(result.summary.peak_db >= -0.01);
    }

    fn chords_on(instrument: &str) -> (Session, TrackId) {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_instrument_track("Chords", instrument).unwrap();
        let clip = session
            .add_midi_clip(track, "Chords", Ticks::ZERO, Ticks(1920 * 4))
            .unwrap();
        let notes = [[48, 52, 55], [53, 57, 60], [55, 59, 62], [48, 52, 55]]
            .iter()
            .enumerate()
            .flat_map(|(bar, chord)| {
                chord
                    .iter()
                    .map(move |pitch| Note::new(*pitch, Ticks(bar as i64 * 1920), Ticks(1800)))
            })
            .collect();
        session.replace_notes(clip, notes).unwrap();
        (session, track)
    }

    #[test]
    fn a_one_note_instrument_asked_for_chords_drops_notes_and_says_which() {
        // The sub-bass is monophonic on purpose: of each triad it plays one note.
        let (mut session, track) = chords_on("auris.synth.sub_bass");
        let result = run(&mut session);
        let dropped: Vec<_> = result
            .diagnostics
            .iter()
            .filter(|d| d.rule == Rule::SilentNote)
            .collect();
        assert_eq!(dropped.len(), 4, "{:#?}", result.diagnostics);
        for diagnostic in dropped {
            assert_eq!(diagnostic.track, Some(track));
            assert_eq!(diagnostic.severity, Severity::Warning);
            assert_eq!(diagnostic.notes.len(), diagnostic.pitches.len());
            assert!(
                diagnostic.pitches.len() == 2,
                "one note of three sounds: {diagnostic:?}"
            );
            assert!(diagnostic.value.unwrap() < SILENT_NOTE_DB);
        }
        // The track as a whole sounds, so it is not a silent track.
        assert!(
            !result
                .diagnostics
                .iter()
                .any(|d| d.rule == Rule::SilentTrack),
            "{:#?}",
            result.diagnostics
        );
    }

    #[test]
    fn the_same_chords_on_polyphonic_instruments_drop_nothing() {
        for instrument in [
            "auris.synth.lead",
            "auris.synth.chiptune",
            "auris.physical.piano",
        ] {
            let (mut session, _) = chords_on(instrument);
            let result = run(&mut session);
            assert!(
                !result
                    .diagnostics
                    .iter()
                    .any(|d| d.rule == Rule::SilentNote),
                "{instrument}: {:#?}",
                result.diagnostics
            );
        }
    }

    /// Chords on one track, each with one note written but left out of what is rendered.
    struct DroppedChords {
        full: Vec<Note>,
        rendered: Vec<Note>,
        dropped: std::collections::HashSet<(Ticks, u8)>,
    }

    fn dropped_chords(count: usize, seed: u64) -> DroppedChords {
        const SHAPES: [&[i32]; 10] = [
            &[0, 4, 7],
            &[0, 3, 7],
            &[0, 4, 7, 10],
            &[0, 4, 7, 11],
            &[0, 3, 7, 10],
            &[0, 5, 7],
            &[0, 4, 7, 14],
            &[0, 7, 16],
            &[-12, 0, 4, 7],
            &[0, 4, 7, 12],
        ];
        let mut state = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let mut next = move |range: u64| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % range
        };
        let (mut full, mut rendered) = (Vec::new(), Vec::new());
        let mut dropped = std::collections::HashSet::new();
        for chord in 0..count {
            let shape = SHAPES[next(SHAPES.len() as u64) as usize];
            let root = 40 + next(36) as i32;
            let start = Ticks(chord as i64 * 1920);
            let leave_out = chord % shape.len();
            for (index, interval) in shape.iter().enumerate() {
                let pitch = (root + interval).clamp(28, 108) as u8;
                let mut note = Note::new(pitch, start, Ticks(1800));
                note.velocity = 0.35 + next(66) as f32 / 100.0;
                full.push(note.clone());
                if index == leave_out {
                    dropped.insert((start, pitch));
                } else {
                    rendered.push(note);
                }
            }
        }
        DroppedChords {
            full,
            rendered,
            dropped,
        }
    }

    /// Every chord note's level on `track`, split into the notes that were rendered and the ones
    /// that were left out: `(sounding, dropped, unjudged)`.
    fn chord_note_levels_on(
        session: &mut Session,
        track: TrackId,
        chords: &DroppedChords,
    ) -> (Vec<f32>, Vec<f32>, usize) {
        let clip = session
            .add_midi_clip(
                track,
                "Chords",
                Ticks::ZERO,
                Ticks(1920 * chords.full.len() as i64),
            )
            .unwrap();
        session.replace_notes(clip, chords.full.clone()).unwrap();
        let project = session.project().clone();
        let events = super::super::score::events(&project);
        let probes = chord_probes(&project, &events, track, AUDIO_LINT_RATE);
        session
            .replace_notes(clip, chords.rendered.clone())
            .unwrap();
        let mut job = session.render_job_at(Some(AUDIO_LINT_RATE));
        let options = OfflineOptions {
            sample_rate: Some(AUDIO_LINT_RATE),
            include_tail: false,
            block_frames: 2_048,
            ..OfflineOptions::whole_project()
        };
        let mut mono = Vec::new();
        let mut progress = RenderProgress::default();
        job.render_passes(&[Some(track)], &options, &mut progress, |_, block| {
            let channels = block.channel_count().max(1) as f32;
            for frame in 0..block.frame_count() {
                mono.push(
                    (0..block.channel_count())
                        .map(|channel| block.channel(channel)[frame])
                        .sum::<f32>()
                        / channels,
                );
            }
        })
        .unwrap();
        let (mut sounding, mut dropped, mut unjudged) = (Vec::new(), Vec::new(), 0);
        for probe in &probes {
            let from = probe.frames.0.min(mono.len());
            let to = probe.frames.1.min(mono.len());
            let measured = probe_levels(probe, &mono[from..to], AUDIO_LINT_RATE);
            if measured.peak < silent_gain() {
                continue;
            }
            for (target, level) in probe.targets.iter().zip(measured.levels) {
                match level {
                    None => unjudged += 1,
                    Some(level) if chords.dropped.contains(&(target.start, target.pitch)) => {
                        dropped.push(level)
                    }
                    Some(level) => sounding.push(level),
                }
            }
        }
        (sounding, dropped, unjudged)
    }

    /// How [`SILENT_NOTE_DB`] was set: chords through every built-in instrument, and through
    /// every melodic preset of the fonts named in `AURIS_CHORD_FONTS` (paths split by `;`), with
    /// one note of each chord left out of the render. Prints, per sound, the quietest note that
    /// sounded and the loudest that did not.
    ///
    /// `cargo test -p auris-session --release chord_note_levels -- --ignored --nocapture`
    #[test]
    #[ignore = "calibration: renders every instrument"]
    fn chord_note_levels() {
        let chords = dropped_chords(40, 7);
        let mut rows: Vec<(String, Vec<f32>, Vec<f32>, usize)> = Vec::new();
        let ids: Vec<String> = Session::new(SessionOptions::headless())
            .unwrap()
            .registry()
            .instruments()
            .map(|descriptor| descriptor.id.to_string())
            .collect();
        for id in ids {
            if auris_synth::is_drum_kit(&id) {
                continue;
            }
            let mut session = Session::new(SessionOptions::headless()).unwrap();
            let track = session.add_instrument_track("Chords", &id).unwrap();
            let (sounding, dropped, unjudged) = chord_note_levels_on(&mut session, track, &chords);
            rows.push((id, sounding, dropped, unjudged));
        }
        let fonts = std::env::var("AURIS_CHORD_FONTS").unwrap_or_default();
        for path in fonts.split(';').filter(|path| !path.is_empty()) {
            let chords = dropped_chords(16, 11);
            // The percussive and sound-effect programs are not asked; see `effect_sound`.
            for patch in 0..112 {
                let mut session = Session::new(SessionOptions::headless()).unwrap();
                let font = session
                    .import_soundfont(std::path::Path::new(path))
                    .unwrap();
                let track = session.add_default_instrument_track("Chords").unwrap();
                if session
                    .set_track_preset(
                        track,
                        auris_core::project::PresetRef {
                            font,
                            bank: 0,
                            patch,
                        },
                    )
                    .is_err()
                {
                    continue;
                }
                let (sounding, dropped, unjudged) =
                    chord_note_levels_on(&mut session, track, &chords);
                let name = std::path::Path::new(path)
                    .file_stem()
                    .map(|stem| stem.to_string_lossy().into_owned())
                    .unwrap_or_default();
                rows.push((format!("{name} #{patch}"), sounding, dropped, unjudged));
            }
        }
        let low = |levels: &[f32]| levels.iter().copied().fold(f32::INFINITY, f32::min);
        let high = |levels: &[f32]| levels.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let (mut false_alarms, mut misses, mut sounding_all, mut dropped_all) = (0, 0, 0, 0);
        for (name, sounding, dropped, unjudged) in &rows {
            let alarms = sounding.iter().filter(|l| **l < SILENT_NOTE_DB).count();
            let missed = dropped.iter().filter(|l| **l >= SILENT_NOTE_DB).count();
            false_alarms += alarms;
            misses += missed;
            sounding_all += sounding.len();
            dropped_all += dropped.len();
            println!(
                "{name:40} sounding {:4} min {:7.1} | dropped {:3} max {:7.1} | unjudged {:3} | false {alarms} missed {missed}",
                sounding.len(),
                low(sounding),
                dropped.len(),
                high(dropped),
                unjudged,
            );
        }
        let sounding: Vec<f32> = rows.iter().flat_map(|row| row.1.clone()).collect();
        let dropped: Vec<f32> = rows.iter().flat_map(|row| row.2.clone()).collect();
        for edge in (-80..=-20).step_by(5) {
            println!(
                "{edge:4} dB: sounding below {:5}  dropped at or above {:5}",
                sounding.iter().filter(|l| **l < edge as f32).count(),
                dropped.iter().filter(|l| **l >= edge as f32).count(),
            );
        }
        println!(
            "false alarms {false_alarms} of {sounding_all}; dropped notes missed {misses} of {dropped_all}"
        );
    }
}
