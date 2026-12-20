//! The notes a video draws, taken from the document once and kept in seconds.

use auris_core::project::{CURVE_STEP, ClipCurve, stretch_key};
use auris_core::{AudioBuffer, AudioClip, AudioSourceBank, Color, Project, Ticks, loop_passes};

/// Downsampled waveform peak resolution for scrolling audio clips, in buckets per second.
const AUDIO_PEAKS_PER_SECOND: f64 = 240.0;
/// Cap on peaks per clip so a corrupted or hours-long clip cannot allocate unbounded memory.
const MAX_CLIP_PEAKS: usize = 200_000;

/// One point of a track's pitch-bend curve, placed in seconds.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ScoreBendPoint {
    /// When the bend reads `semitones`, in seconds from the start of the song.
    pub at: f64,
    /// Pitch shift in semitones: positive shifts upward, negative downward.
    pub semitones: f32,
}

/// Pitch-bend curve over one clip on a track, in seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreBendSpan {
    /// When the clip starts, in seconds from the start of the song.
    pub start: f64,
    /// When the clip ends, in seconds from the start of the song.
    pub end: f64,
    /// Bend points inside `[start, end]`, sorted by [`ScoreBendPoint::at`].
    pub points: Vec<ScoreBendPoint>,
}

impl ScoreBendSpan {
    /// Evaluates the bend in semitones at `seconds`, linearly interpolating between points.
    pub fn value_at(&self, seconds: f64) -> f64 {
        let (Some(first), Some(last)) = (self.points.first(), self.points.last()) else {
            return 0.0;
        };
        if seconds <= first.at {
            return f64::from(first.semitones);
        }
        if seconds >= last.at {
            return f64::from(last.semitones);
        }
        let after = self.points.partition_point(|point| point.at <= seconds);
        let prev = self.points[after.saturating_sub(1)];
        let next = self.points[after.min(self.points.len() - 1)];
        let span = next.at - prev.at;
        if span <= 1e-12 {
            return f64::from(prev.semitones);
        }
        let t = (seconds - prev.at) / span;
        f64::from(prev.semitones) + (f64::from(next.semitones) - f64::from(prev.semitones)) * t
    }
}

/// An audio track that contributed scrolling waveforms.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreAudioTrack {
    /// The track's name in the arrangement.
    pub name: String,
    /// The track's colour in the arrangement.
    pub color: Color,
}

/// One audio clip placed in time, carrying a downsampled min/max peak envelope for drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreAudioClip {
    /// When the clip starts, in seconds from the start of the song.
    pub start: f64,
    /// When the clip ends, in seconds from the start of the song.
    pub end: f64,
    /// Index into [`NoteScore::audio_tracks`].
    pub track: usize,
    /// `(min, max)` sample peaks per time bucket across `[start, end]`, each in `-1.0..=1.0`.
    pub peaks: Vec<(f32, f32)>,
}

/// One sounding note, placed in time.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ScoreNote {
    /// When the note starts, in seconds from the start of the song.
    pub start: f64,
    /// When it stops.
    pub end: f64,
    /// MIDI pitch.
    pub pitch: u8,
    /// Strike strength, 0 to 1.
    pub velocity: f32,
    /// Index into [`NoteScore::tracks`].
    pub track: usize,
}

/// A track that contributed notes.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreTrack {
    /// The track's name in the arrangement.
    pub name: String,
    /// The track's colour in the arrangement.
    pub color: Color,
    /// Whether the track is a drum track, whose "pitches" are kit pieces.
    pub drum: bool,
    /// Pitch-bend spans contributed by this track's clips, sorted by start.
    pub bends: Vec<ScoreBendSpan>,
}

/// A chord sounding over a stretch of the song, named for the key it sits in.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreChord {
    /// When the chord starts, in seconds from the start of the song.
    pub start: f64,
    /// When the next chord, or silence, takes over.
    pub end: f64,
    /// The chord symbol as it is shown, such as `Am7` or `Eb/G`.
    pub name: String,
}

/// A line of the song's words, shown as a caption while it is sung.
#[derive(Clone, Debug, PartialEq)]
pub struct ScoreLyric {
    /// When the line starts, in seconds from the start of the song.
    pub start: f64,
    /// When it stops being shown.
    pub end: f64,
    /// The words, as written.
    pub text: String,
}

/// The tempo from a moment of the song onwards.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ScoreTempo {
    /// When the tempo takes over, in seconds from the start of the song.
    pub start: f64,
    /// Quarter notes per minute, as the tempo map holds it.
    pub bpm: f64,
}

/// One notated beat of one bar, placed in seconds.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ScoreBeat {
    /// When the beat falls, in seconds from the start of the song.
    pub start: f64,
    /// When the next beat falls.
    pub end: f64,
    /// The 1-based bar the beat belongs to.
    pub bar: u32,
    /// Which beat of its bar it is, from 1.
    pub beat: u32,
    /// How many beats its bar has: the upper number of the time signature in force.
    pub beats: u32,
}

/// Every note a video draws, sorted by start, and the chords they make.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteScore {
    /// The tracks, in arrangement order.
    pub tracks: Vec<ScoreTrack>,
    /// The notes, sorted by [`ScoreNote::start`].
    pub notes: Vec<ScoreNote>,
    /// The audio tracks that contributed waveforms, in arrangement order.
    pub audio_tracks: Vec<ScoreAudioTrack>,
    /// The audio clips, sorted by [`ScoreAudioClip::start`].
    pub audio_clips: Vec<ScoreAudioClip>,
    /// The chord progression, sorted and never overlapping, with gaps where nothing is in force.
    ///
    /// [`Self::from_project`] fills it from the chords written into the project's harmony. A
    /// project with none written leaves it empty, and the session — which owns the recognition
    /// of chords from notes — may fill it with [`Self::set_chords`] instead.
    pub chords: Vec<ScoreChord>,
    /// The song-wide lyrics, sorted and never overlapping, from the project's lyric annotation.
    pub lyrics: Vec<ScoreLyric>,
    /// The tempo changes, sorted, the first at the start of the song.
    pub tempos: Vec<ScoreTempo>,
    /// Every beat from the start of the song to the end of the bar the music ends in, sorted.
    pub beats: Vec<ScoreBeat>,
}

impl NoteScore {
    /// The notes the project *plays*: loops written out, humanisation applied, muted clips and
    /// muted or un-soloed tracks left out — the same reading the renderer and the MIDI export
    /// take, so a bar lights up exactly when its note is heard.
    ///
    /// Singer tracks contribute their melody. Call [`Self::from_project_with_audio`] when decoded
    /// audio buffers are available so audio tracks also contribute scrolling waveforms.
    pub fn from_project(project: &Project) -> Self {
        Self::from_project_with_audio(project, &AudioSourceBank::new())
    }

    /// Like [`Self::from_project`], also extracting downsampled waveform peaks for every audible
    /// audio track whose decoded samples are present in `bank`.
    pub fn from_project_with_audio(project: &Project, bank: &AudioSourceBank) -> Self {
        let audible = project.solo_resolution();
        let mut score = Self::default();
        for (track, audible) in project.tracks.iter().zip(audible) {
            if track.mixer.mute || !audible {
                continue;
            }
            if let Some(audio_track) = track.kind.as_audio() {
                let index = score.audio_tracks.len();
                let before = score.audio_clips.len();
                let track_gain = db_to_gain(track.mixer.gain_db);
                for clip in audio_track.clips.iter().filter(|clip| !clip.muted) {
                    if let Some(extracted) =
                        extract_audio_clip(project, bank, clip, index, track_gain)
                    {
                        score.audio_clips.push(extracted);
                    }
                }
                if score.audio_clips.len() > before {
                    score.audio_tracks.push(ScoreAudioTrack {
                        name: track.name.clone(),
                        color: track.color,
                    });
                }
                continue;
            }
            let Some(played) = project.played_clips(track) else {
                continue;
            };
            let index = score.tracks.len();
            let before = score.notes.len();
            let mut bends = Vec::new();
            for clip in played.clips.iter().filter(|clip| !clip.muted) {
                let bpm = project.tempo_map.bpm_at(clip.start);
                for note in played.sounding_notes(clip, bpm, project.signatures.clone()) {
                    let start = clip.start + note.start;
                    let start_seconds = project.tempo_map.ticks_to_seconds(start).0;
                    let end_seconds = project.tempo_map.ticks_to_seconds(start + note.length).0;
                    if !(start_seconds.is_finite() && end_seconds.is_finite()) {
                        continue;
                    }
                    score.notes.push(ScoreNote {
                        start: start_seconds,
                        end: end_seconds.max(start_seconds),
                        pitch: note.pitch.min(127),
                        velocity: note.velocity.clamp(0.0, 1.0),
                        track: index,
                    });
                }
                if !clip.bend.is_empty() {
                    let clip_start = project.tempo_map.ticks_to_seconds(clip.start).0;
                    let clip_end = project.tempo_map.ticks_to_seconds(clip.sounding_end()).0;
                    if clip_start.is_finite() && clip_end.is_finite() && clip_end > clip_start {
                        let mut points: Vec<ScoreBendPoint> = Vec::new();
                        for (at_tick, semitones) in
                            clip.sounding_curve_events(ClipCurve::Bend, CURVE_STEP)
                        {
                            let at = project.tempo_map.ticks_to_seconds(clip.start + at_tick).0;
                            if !at.is_finite() || !semitones.is_finite() {
                                continue;
                            }
                            if let Some(last) = points.last_mut()
                                && (at - last.at).abs() <= 1e-9
                            {
                                last.semitones = semitones;
                            } else {
                                points.push(ScoreBendPoint { at, semitones });
                            }
                        }
                        if !points.is_empty() {
                            bends.push(ScoreBendSpan {
                                start: clip_start,
                                end: clip_end,
                                points,
                            });
                        }
                    }
                }
            }
            if score.notes.len() > before {
                bends.sort_by(|a, b| a.start.total_cmp(&b.start));
                score.tracks.push(ScoreTrack {
                    name: track.name.clone(),
                    color: track.color,
                    drum: track.kind.is_drum(),
                    bends,
                });
            }
        }
        score.notes.sort_by(|a, b| a.start.total_cmp(&b.start));
        score
            .audio_clips
            .sort_by(|a, b| a.start.total_cmp(&b.start));

        // The written harmony, from the start of the song until the last clip ends — or until
        // the last chord change, when the chart runs on past the music.
        let until = project.end_tick().max(project.harmony.chords.end());
        let events = project
            .harmony
            .events_in(Ticks::ZERO, until, &project.signatures);
        score.set_chords(
            project,
            events.iter().map(|event| {
                (
                    event.start,
                    event.start + event.length,
                    event.chord.name_in(event.key),
                )
            }),
        );

        let until = project.end_tick().max(project.lyrics.end()) + Ticks(1);
        for span in project.lyrics.spans_in(Ticks::ZERO, until) {
            let start = project.tempo_map.ticks_to_seconds(span.start).0;
            let end = project.tempo_map.ticks_to_seconds(span.end).0;
            if start.is_finite() && end.is_finite() && end > start {
                score.lyrics.push(ScoreLyric {
                    start,
                    end,
                    text: span.text,
                });
            }
        }

        // A glide reads out beat by beat, the way the ruler would be read along it.
        for point in project.tempo_map.stepped(auris_core::Ticks::QUARTER) {
            let start = project.tempo_map.ticks_to_seconds(point.tick).0;
            if start.is_finite() && point.bpm.is_finite() && point.bpm > 0.0 {
                score.tempos.push(ScoreTempo {
                    start,
                    bpm: point.bpm,
                });
            }
        }
        let until = project
            .end_tick()
            .max(project.harmony.chords.end())
            .max(project.lyrics.end());
        score.beats = beats(project, until);
        score
    }

    /// The tempo in force at `seconds`, if the score knows any.
    pub fn tempo_at(&self, seconds: f64) -> Option<f64> {
        let after = self.tempos.partition_point(|tempo| tempo.start <= seconds);
        self.tempos
            .get(after.saturating_sub(1))
            .map(|tempo| tempo.bpm)
    }

    /// The index into [`Self::beats`] of the beat sounding at `seconds`, if any: nothing before
    /// the first and nothing once the last bar is over.
    pub fn beat_at(&self, seconds: f64) -> Option<usize> {
        let after = self.beats.partition_point(|beat| beat.start <= seconds);
        let index = after.checked_sub(1)?;
        (seconds < self.beats[index].end).then_some(index)
    }

    /// The index into [`Self::lyrics`] of the line being sung at `seconds`, if any.
    pub fn lyric_at(&self, seconds: f64) -> Option<usize> {
        let after = self.lyrics.partition_point(|line| line.start <= seconds);
        let index = after.checked_sub(1)?;
        (seconds < self.lyrics[index].end).then_some(index)
    }

    /// Replaces the chord progression with `spans` — start and end in ticks, and the name to
    /// show — placed in seconds at the project's tempo.
    ///
    /// Spans out of order, empty or overlapping an earlier one are dropped, and neighbours with
    /// the same name are joined: a key change inside one chord, or a recogniser reading the same
    /// chord beat after beat, is still one chord to somebody watching.
    pub fn set_chords(
        &mut self,
        project: &Project,
        spans: impl IntoIterator<Item = (Ticks, Ticks, String)>,
    ) {
        self.chords.clear();
        for (start, end, name) in spans {
            let start = project.tempo_map.ticks_to_seconds(start.max_zero()).0;
            let end = project.tempo_map.ticks_to_seconds(end.max_zero()).0;
            if !(start.is_finite() && end.is_finite()) || end <= start || name.is_empty() {
                continue;
            }
            match self.chords.last_mut() {
                Some(last) if start < last.end - 1e-9 => continue,
                Some(last) if last.name == name && start - last.end < 1e-6 => last.end = end,
                _ => self.chords.push(ScoreChord { start, end, name }),
            }
        }
    }

    /// The index into [`Self::chords`] of the chord in force at `seconds`, if any.
    pub fn chord_at(&self, seconds: f64) -> Option<usize> {
        let after = self.chords.partition_point(|chord| chord.start <= seconds);
        let index = after.checked_sub(1)?;
        (seconds < self.chords[index].end).then_some(index)
    }

    /// The pitch bend in semitones active on `track` at `seconds`, or `0.0` outside any bent clip.
    pub fn bend_at(&self, track: usize, seconds: f64) -> f64 {
        let Some(track) = self.tracks.get(track) else {
            return 0.0;
        };
        if track.bends.is_empty() {
            return 0.0;
        }
        let after = track.bends.partition_point(|span| span.start <= seconds);
        let Some(index) = after.checked_sub(1) else {
            return 0.0;
        };
        let span = &track.bends[index];
        if seconds <= span.end {
            span.value_at(seconds)
        } else {
            0.0
        }
    }

    /// Whether the score has neither MIDI notes nor audio clips to draw.
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty() && self.audio_clips.is_empty()
    }

    /// The same score without its drum tracks.
    pub fn without_drums(&self) -> Self {
        let mut kept = Vec::new();
        let mut remap = vec![None; self.tracks.len()];
        for (index, track) in self.tracks.iter().enumerate() {
            if !track.drum {
                remap[index] = Some(kept.len());
                kept.push(track.clone());
            }
        }
        Self {
            tracks: kept,
            notes: self
                .notes
                .iter()
                .filter_map(|note| remap[note.track].map(|track| ScoreNote { track, ..*note }))
                .collect(),
            audio_tracks: self.audio_tracks.clone(),
            audio_clips: self.audio_clips.clone(),
            chords: self.chords.clone(),
            lyrics: self.lyrics.clone(),
            tempos: self.tempos.clone(),
            beats: self.beats.clone(),
        }
    }

    /// Lowest and highest pitch, when there are notes.
    pub fn pitch_range(&self) -> Option<(u8, u8)> {
        let low = self.notes.iter().map(|note| note.pitch).min()?;
        let high = self.notes.iter().map(|note| note.pitch).max()?;
        Some((low, high))
    }

    /// When the last note or audio clip ends, in seconds.
    pub fn end(&self) -> f64 {
        let notes_end = self.notes.iter().map(|note| note.end).fold(0.0, f64::max);
        let audio_end = self
            .audio_clips
            .iter()
            .map(|clip| clip.end)
            .fold(0.0, f64::max);
        notes_end.max(audio_end)
    }

    /// The longest note, which bounds how far back a frame has to look for one still sounding.
    pub fn longest(&self) -> f64 {
        self.notes
            .iter()
            .map(|note| note.end - note.start)
            .fold(0.0, f64::max)
    }

    /// The longest audio clip, which bounds how far back a frame has to look for one in view.
    pub fn longest_audio(&self) -> f64 {
        self.audio_clips
            .iter()
            .map(|clip| clip.end - clip.start)
            .fold(0.0, f64::max)
    }
}

/// Linear amplitude multiplier from decibels.
fn db_to_gain(db: f32) -> f32 {
    if !db.is_finite() || db <= -120.0 {
        0.0
    } else {
        10.0f32.powf(db / 20.0)
    }
}

/// Extracts a downsampled `(min, max)` peak envelope for one audio clip, with loops, stretch,
/// trim, gain and fades applied.
fn extract_audio_clip(
    project: &Project,
    bank: &AudioSourceBank,
    clip: &AudioClip,
    track: usize,
    track_gain: f32,
) -> Option<ScoreAudioClip> {
    let stretch = clip.stretch_in(&project.tempo_map);
    let stretched_key = stretch_key(stretch);
    let (buffer, effective_stretch): (&AudioBuffer, f64) =
        if let Some(buf) = bank.stretched(clip.source, stretched_key) {
            (buf.as_ref(), stretch)
        } else {
            (bank.get(clip.source)?.as_ref(), 1.0)
        };
    if buffer.channel_count() == 0 || buffer.frame_count() == 0 || clip.length_frames == 0 {
        return None;
    }

    let content_ticks = project.audio_clip_length_ticks(clip);
    let sounding_ticks = project.audio_clip_sounding_ticks(clip);
    let start = project.tempo_map.ticks_to_seconds(clip.start).0;
    let end = project
        .tempo_map
        .ticks_to_seconds(clip.start + sounding_ticks)
        .0;
    if !(start.is_finite() && end.is_finite()) || end <= start {
        return None;
    }

    let duration = end - start;
    let bucket_count =
        ((duration * AUDIO_PEAKS_PER_SECOND).ceil() as usize).clamp(1, MAX_CLIP_PEAKS);
    let mut peaks = vec![(0.0f32, 0.0f32); bucket_count];
    let gain = db_to_gain(clip.gain_db) * track_gain;
    let sample_rate = project.sample_rate.max(1.0);
    let source_offset = (clip.offset_frames as f64 * effective_stretch).round() as usize;
    let pass_frames = ((clip.length_frames as f64 * effective_stretch).round() as usize).max(1);
    let total_frames = buffer.frame_count();
    let channels = buffer.channels();

    for (pass_offset, pass_span) in loop_passes(content_ticks, clip.loop_end) {
        let pass_start = project
            .tempo_map
            .ticks_to_seconds(clip.start + pass_offset)
            .0;
        let pass_end = project
            .tempo_map
            .ticks_to_seconds(clip.start + pass_offset + pass_span)
            .0;
        if !(pass_start.is_finite() && pass_end.is_finite()) || pass_end <= pass_start {
            continue;
        }
        let b0 = (((pass_start - start) / duration) * bucket_count as f64)
            .floor()
            .max(0.0) as usize;
        let b1 = (((pass_end - start) / duration) * bucket_count as f64)
            .ceil()
            .clamp(0.0, bucket_count as f64) as usize;
        for (bucket, peak) in peaks
            .iter_mut()
            .enumerate()
            .take(b1.min(bucket_count))
            .skip(b0)
        {
            let t0 = start + (bucket as f64 / bucket_count as f64) * duration;
            let t1 = start + ((bucket + 1) as f64 / bucket_count as f64) * duration;
            let rel0 = (t0 - pass_start).max(0.0);
            let rel1 = (t1 - pass_start).min(pass_end - pass_start);
            if rel1 <= rel0 {
                continue;
            }
            let f0 = ((rel0 * sample_rate).floor() as usize).min(pass_frames);
            let f1 = (((rel1 * sample_rate).ceil() as usize).max(f0 + 1)).min(pass_frames);
            let (mut lo, mut hi) = *peak;
            let mid_pos = ((f0 + f1) / 2) as f64 / effective_stretch;
            let fade = clip.fade_gain_at(mid_pos.round() as u64);
            let scale = gain * fade;
            if scale <= 0.0 {
                continue;
            }
            let s0 = (source_offset + f0).min(total_frames);
            let s1 = (source_offset + f1).min(total_frames);
            if s0 >= s1 {
                continue;
            }
            for channel in channels {
                for &sample in &channel[s0..s1] {
                    let v = (sample * scale).clamp(-1.0, 1.0);
                    if v < lo {
                        lo = v;
                    }
                    if v > hi {
                        hi = v;
                    }
                }
            }
            *peak = (lo, hi);
        }
    }

    Some(ScoreAudioClip {
        start,
        end,
        track,
        peaks,
    })
}

/// The most beats a score lists: hours of music at any sensible tempo, and a bound on what a
/// hand-edited file with a tempo of thousands could ask for.
const MAX_BEATS: usize = 200_000;

/// Every notated beat from the start of the song until the bar holding `until` is over.
///
/// The beat is the one the lower number of the signature names — a quarter in 3/4, an eighth in
/// 6/8 — so a counter shows the upper number's worth of beats, which is what is written.
fn beats(project: &Project, until: Ticks) -> Vec<ScoreBeat> {
    let mut beats = Vec::new();
    if until <= Ticks::ZERO {
        return beats;
    }
    let seconds = |tick: Ticks| project.tempo_map.ticks_to_seconds(tick).0;
    'spans: for span in project.signatures.spans() {
        let per_beat = span.signature.ticks_per_beat().raw().max(1);
        let count = span.signature.numerator.max(1);
        let stop = span.end.unwrap_or(until).min(until);
        let mut bar_start = span.start;
        let mut bar = span.first_bar;
        while bar_start < stop {
            for beat in 0..count {
                let start = bar_start + Ticks(per_beat * i64::from(beat));
                let (from, to) = (seconds(start), seconds(start + Ticks(per_beat)));
                if !(from.is_finite() && to.is_finite()) || to <= from {
                    continue;
                }
                beats.push(ScoreBeat {
                    start: from,
                    end: to,
                    bar,
                    beat: beat + 1,
                    beats: count,
                });
                if beats.len() >= MAX_BEATS {
                    break 'spans;
                }
            }
            bar_start += Ticks(per_beat * i64::from(count));
            bar = bar.saturating_add(1);
        }
    }
    beats
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_core::{
        ClipId, Destination, MidiClip, Note, NoteTransform, Output, TICKS_PER_QUARTER, Tap, Ticks,
        TrackId,
    };

    fn note(pitch: u8, start: i64, length: i64) -> Note {
        Note {
            velocity: 0.8,
            ..Note::new(pitch, Ticks(start), Ticks(length))
        }
    }

    fn project_with(notes: Vec<Note>, drums: Vec<Note>) -> Project {
        let mut project = Project::default();
        for (name, notes, drum) in [("Keys", notes, false), ("Kit", drums, true)] {
            let id = if drum {
                project.add_drum_track(name, "test")
            } else {
                project.add_instrument_track(name, "test")
            };
            let mut clip = MidiClip::new(
                ClipId(900 + id.0),
                name,
                Ticks::ZERO,
                Ticks(TICKS_PER_QUARTER * 8),
            );
            clip.notes = notes;
            let track = project
                .tracks
                .iter_mut()
                .find(|track| track.id == id)
                .unwrap();
            track.kind.as_instrument_mut().unwrap().clips.push(clip);
        }
        project
    }

    fn add_part(project: &mut Project, name: &str, pitch: u8) -> TrackId {
        let track = project.add_instrument_track(name, "test");
        let clip = project
            .add_midi_clip(track, name, Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        project.midi_clip_mut(clip).unwrap().notes = vec![note(pitch, 0, TICKS_PER_QUARTER)];
        track
    }

    #[test]
    fn a_layer_shows_its_performed_notes_independently_of_the_sources_mute_and_solo() {
        let mut project = Project::default();
        let source = add_part(&mut project, "Source", 60);
        let clip = project.track(source).unwrap().kind.note_clips().unwrap()[0].id;
        project
            .midi_clip_mut(clip)
            .unwrap()
            .push_transform(NoteTransform::Gate { amount: 0.5 });
        let layer = project.add_layer_track(source, "Octave", "test").unwrap();
        let shape = &mut project
            .track_mut(layer)
            .unwrap()
            .kind
            .layer_mut()
            .unwrap()
            .shape;
        shape.lowest = 60;
        shape.transpose = 12;
        shape.offset = Ticks::QUARTER;
        shape.length = 0.5;
        shape.velocity = 0.5;
        project.track_mut(source).unwrap().mixer.mute = true;
        project.track_mut(layer).unwrap().mixer.solo = true;

        let score = NoteScore::from_project(&project);
        assert_eq!(score.tracks.len(), 1);
        assert_eq!(score.tracks[0].name, "Octave");
        assert_eq!(score.notes.len(), 1);
        assert_eq!(
            score.notes[0].pitch, 72,
            "source performance precedes layer shape"
        );
        assert_eq!(score.notes[0].track, 0);
        assert!((score.notes[0].velocity - 0.4).abs() < 1e-6);
        let beat = 60.0 / project.tempo_map.bpm_at(Ticks::ZERO);
        assert!((score.notes[0].start - beat).abs() < 1e-9);
        assert!(
            (score.notes[0].end - beat * 1.25).abs() < 1e-9,
            "source gate precedes layer length"
        );

        project.track_mut(layer).unwrap().mixer.mute = true;
        assert!(NoteScore::from_project(&project).notes.is_empty());
        project.track_mut(layer).unwrap().mixer.mute = false;
        project.track_mut(layer).unwrap().mixer.solo = false;
        project.track_mut(source).unwrap().mixer.solo = true;
        assert!(
            NoteScore::from_project(&project).notes.is_empty(),
            "following notes does not make a layer an audio feeder of its soloed source"
        );
        project.track_mut(source).unwrap().mixer.solo = false;
        project.midi_clip_mut(clip).unwrap().muted = true;
        assert!(
            NoteScore::from_project(&project).notes.is_empty(),
            "muted clips stay muted on layers"
        );
    }

    #[test]
    fn solo_buses_include_their_feeders_but_a_soloed_feeder_does_not_include_its_siblings() {
        let mut project = Project::default();
        let lead = add_part(&mut project, "Lead", 60);
        let backing = add_part(&mut project, "Backing", 48);
        add_part(&mut project, "Unrelated", 90);
        let bus = project.add_bus_track("Music");
        for track in [lead, backing] {
            project.track_mut(track).unwrap().outputs = vec![Output::to_bus(bus)];
        }
        project.track_mut(bus).unwrap().mixer.solo = true;
        let score = NoteScore::from_project(&project);
        assert_eq!(
            score.notes.iter().map(|n| n.pitch).collect::<Vec<_>>(),
            [60, 48]
        );
        assert_eq!(
            score.notes.iter().map(|n| n.track).collect::<Vec<_>>(),
            [0, 1]
        );
        assert_eq!(
            score
                .tracks
                .iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>(),
            ["Lead", "Backing"]
        );

        project.track_mut(backing).unwrap().mixer.mute = true;
        assert_eq!(NoteScore::from_project(&project).notes.len(), 1);
        project.track_mut(backing).unwrap().mixer.mute = false;
        project.track_mut(bus).unwrap().mixer.solo = false;
        project.track_mut(lead).unwrap().mixer.solo = true;
        let score = NoteScore::from_project(&project);
        assert_eq!(score.notes.len(), 1);
        assert_eq!(score.notes[0].pitch, 60);
    }

    #[test]
    fn extra_outputs_share_audio_solo_resolution_and_keep_muted_sources_out() {
        let mut project = Project::default();
        let sent = add_part(&mut project, "Sent", 60);
        let sibling = add_part(&mut project, "Sibling", 65);
        let bus = project.add_bus_track("Aux");
        for track in [sent, sibling] {
            project.track_mut(track).unwrap().outputs.push(Output {
                to: Destination::Bus(bus),
                gain_db: 0.0,
                tap: Tap::PreFader,
            });
        }
        project.track_mut(bus).unwrap().mixer.solo = true;
        assert_eq!(NoteScore::from_project(&project).notes.len(), 2);
        project.track_mut(sent).unwrap().mixer.mute = true;
        let score = NoteScore::from_project(&project);
        assert_eq!(score.notes.len(), 1);
        assert_eq!(score.notes[0].pitch, 65);
        assert_eq!(score.notes[0].track, 0);
        project.track_mut(sent).unwrap().mixer.mute = false;
        project.track_mut(bus).unwrap().mixer.solo = false;
        project.track_mut(sent).unwrap().mixer.solo = true;
        let score = NoteScore::from_project(&project);
        assert_eq!(score.notes.len(), 1);
        assert_eq!(score.notes[0].pitch, 60);
    }

    #[test]
    fn dropping_drums_remaps_the_layer_track_index() {
        let q = TICKS_PER_QUARTER;
        let mut project = project_with(vec![note(60, 0, q)], vec![note(36, 0, q)]);
        let source = project.tracks[0].id;
        let kit = project.tracks[1].id;
        project.add_layer_track(source, "Layer", "test").unwrap();
        project.move_track(kit, 0);
        project.track_mut(source).unwrap().mixer.mute = true;
        let score = NoteScore::from_project(&project);
        assert_eq!(
            score.notes.iter().map(|n| n.track).collect::<Vec<_>>(),
            [0, 1]
        );
        let pitched = score.without_drums();
        assert_eq!(pitched.tracks.len(), 1);
        assert_eq!(pitched.tracks[0].name, "Layer");
        assert_eq!(pitched.notes.len(), 1);
        assert_eq!(pitched.notes[0].pitch, 60);
        assert_eq!(pitched.notes[0].track, 0);
    }

    #[test]
    fn notes_are_placed_in_seconds_at_the_project_tempo() {
        let q = TICKS_PER_QUARTER;
        let project = project_with(vec![note(64, q, q), note(60, 0, q * 2)], vec![]);
        let score = NoteScore::from_project(&project);
        let bpm = project.tempo_map.bpm_at(Ticks::ZERO);
        let beat = 60.0 / bpm;
        assert_eq!(score.tracks.len(), 1, "a track with no notes is not listed");
        assert_eq!(score.notes.len(), 2);
        assert_eq!(score.notes[0].pitch, 60, "sorted by start");
        assert!((score.notes[0].end - 2.0 * beat).abs() < 1e-9);
        assert!((score.notes[1].start - beat).abs() < 1e-9);
        assert_eq!(score.pitch_range(), Some((60, 64)));
    }

    #[test]
    fn muted_tracks_are_left_out_and_drums_can_be_dropped() {
        let q = TICKS_PER_QUARTER;
        let mut project = project_with(vec![note(60, 0, q)], vec![note(36, 0, q)]);
        let score = NoteScore::from_project(&project);
        assert_eq!(score.tracks.len(), 2);
        let pitched = score.without_drums();
        assert_eq!(pitched.tracks.len(), 1);
        assert_eq!(pitched.notes.len(), 1);
        assert_eq!(pitched.notes[0].pitch, 60);

        project.tracks[0].mixer.mute = true;
        let score = NoteScore::from_project(&project);
        assert_eq!(score.notes.len(), 1);
        assert_eq!(score.notes[0].pitch, 36);
        assert_eq!(score.notes[0].track, 0, "indices follow the kept tracks");
    }

    #[test]
    fn written_chords_are_placed_in_seconds_and_spelled_for_the_key() {
        use auris_core::theory::key::Key;
        use auris_core::theory::numeral::Numeral;
        let q = TICKS_PER_QUARTER;
        let mut project = project_with(vec![note(60, 0, q * 8)], vec![]);
        assert!(
            NoteScore::from_project(&project).chords.is_empty(),
            "no chords written, none shown"
        );
        project.harmony.keys.set_initial(Key::parse("Eb").unwrap());
        let numeral = |text: &str| Numeral::parse(text).unwrap();
        project
            .harmony
            .chords
            .set_point(Ticks::ZERO, Some(numeral("I")));
        project
            .harmony
            .chords
            .set_point(Ticks(q * 2), Some(numeral("IV")));
        project.harmony.chords.set_point(Ticks(q * 4), None);
        project
            .harmony
            .chords
            .set_point(Ticks(q * 6), Some(numeral("V7")));
        let score = NoteScore::from_project(&project);
        let beat = 60.0 / project.tempo_map.bpm_at(Ticks::ZERO);
        let names: Vec<_> = score
            .chords
            .iter()
            .map(|chord| chord.name.as_str())
            .collect();
        assert_eq!(
            names,
            ["Eb", "Ab", "Bb7"],
            "flats, as E flat major spells them"
        );
        assert!((score.chords[1].start - 2.0 * beat).abs() < 1e-9);
        assert!(
            (score.chords[1].end - 4.0 * beat).abs() < 1e-9,
            "cleared at beat 4"
        );
        assert!(
            (score.chords[2].end - 8.0 * beat).abs() < 1e-9,
            "the last chord lasts until the music ends"
        );
        assert_eq!(score.chord_at(beat), Some(0));
        assert_eq!(score.chord_at(5.0 * beat), None, "the gap shows no chord");
        assert_eq!(score.chord_at(7.0 * beat), Some(2));
        assert_eq!(score.without_drums().chords, score.chords);
    }

    #[test]
    fn beats_follow_the_signature_and_tempo_changes() {
        use auris_core::TimeSignature;
        let q = TICKS_PER_QUARTER;
        // A clip of eight quarters: a bar of 4/4 at 120, then 3/4 at 60 from bar 2.
        let mut project = project_with(vec![note(60, 0, q * 7)], vec![]);
        project.tempo_map = auris_core::TempoMap::constant(120.0);
        project.tempo_map.set_point(Ticks(q * 4), 60.0);
        project
            .signatures
            .set_point(Ticks(q * 4), TimeSignature::new(3, 4));
        let score = NoteScore::from_project(&project);
        let counted: Vec<_> = score
            .beats
            .iter()
            .map(|beat| (beat.bar, beat.beat, beat.beats))
            .collect();
        assert_eq!(
            counted,
            [
                (1, 1, 4),
                (1, 2, 4),
                (1, 3, 4),
                (1, 4, 4),
                (2, 1, 3),
                (2, 2, 3),
                (2, 3, 3),
                (3, 1, 3),
                (3, 2, 3),
                (3, 3, 3),
            ],
            "the bar the clip ends in is counted out to its end"
        );
        assert!(
            (score.beats[1].start - 0.5).abs() < 1e-9,
            "half a second at 120"
        );
        assert!(
            (score.beats[5].start - 3.0).abs() < 1e-9,
            "a whole second at 60"
        );
        assert_eq!(score.beat_at(2.1), Some(4));
        assert_eq!(score.beat_at(5.0), Some(7));
        assert_eq!(score.beat_at(8.5), None, "nothing once the song is over");
        assert_eq!(score.tempo_at(1.0), Some(120.0));
        assert_eq!(score.tempo_at(2.5), Some(60.0));
        assert_eq!(score.without_drums().beats, score.beats);
    }

    #[test]
    fn compound_time_counts_the_written_eighths() {
        use auris_core::TimeSignature;
        let q = TICKS_PER_QUARTER;
        let mut project = project_with(vec![note(60, 0, q * 3)], vec![]);
        project.signatures.set_initial(TimeSignature::new(6, 8));
        let score = NoteScore::from_project(&project);
        assert_eq!(score.beats.len(), 18, "eight quarters end in the third bar");
        assert!(score.beats.iter().all(|beat| beat.beats == 6));
        let eighth = 30.0 / project.tempo_map.bpm_at(Ticks::ZERO);
        assert!((score.beats[1].start - eighth).abs() < 1e-9);
    }

    #[test]
    fn an_empty_song_has_no_beats() {
        let score = NoteScore::from_project(&Project::default());
        assert!(score.beats.is_empty());
        assert!(score.tempo_at(0.0).is_some(), "but it still has a tempo");
    }

    #[test]
    fn neighbouring_spans_of_one_chord_are_joined() {
        let project = Project::default();
        let q = TICKS_PER_QUARTER;
        let mut score = NoteScore::default();
        score.set_chords(
            &project,
            [
                (Ticks(0), Ticks(q), "C".to_string()),
                (Ticks(q), Ticks(q * 2), "C".to_string()),
                (Ticks(q), Ticks(q * 3), "Dm".to_string()),
                (Ticks(q * 2), Ticks(q * 3), "G".to_string()),
                (Ticks(q * 4), Ticks(q * 4), "F".to_string()),
            ],
        );
        let names: Vec<_> = score
            .chords
            .iter()
            .map(|chord| chord.name.as_str())
            .collect();
        assert_eq!(names, ["C", "G"], "overlapping and empty spans are dropped");
        let beat = 60.0 / project.tempo_map.bpm_at(Ticks::ZERO);
        assert!((score.chords[0].end - 2.0 * beat).abs() < 1e-9);
    }

    #[test]
    fn pitch_bend_and_audio_clips_are_extracted_into_score() {
        use auris_core::project::CurvePoint;
        use auris_core::{AssetPath, AudioBuffer, AudioSourceBank};
        use std::sync::Arc;

        let mut project = Project::default();
        let q = TICKS_PER_QUARTER;
        let inst = project.add_instrument_track("Lead", "test");
        let clip_id = project
            .add_midi_clip(inst, "Lead", Ticks::ZERO, Ticks(q * 2))
            .unwrap();
        let clip = project.midi_clip_mut(clip_id).unwrap();
        clip.notes.push(note(60, 0, q * 2));
        clip.bend = vec![
            CurvePoint {
                at: Ticks::ZERO,
                value: 0.0,
            },
            CurvePoint {
                at: Ticks(q),
                value: 2.0,
            },
            CurvePoint {
                at: Ticks(q * 2),
                value: 0.0,
            },
        ];

        let audio_track = project.add_audio_track("Vox");
        let frames = (project.sample_rate as usize) / 2;
        let mut buf = AudioBuffer::new(2, frames, project.sample_rate);
        for i in 0..frames {
            buf.channel_mut(0)[i] = 0.6;
            buf.channel_mut(1)[i] = -0.4;
        }
        let source_id = project.add_audio_source(
            "vox",
            AssetPath::inside("Audio/vox.wav"),
            frames as u64,
            project.sample_rate,
            2,
        );
        project
            .add_audio_clip(audio_track, source_id, Ticks::ZERO)
            .unwrap();
        let mut bank = AudioSourceBank::new();
        bank.insert(source_id, Arc::new(buf));

        let score = NoteScore::from_project_with_audio(&project, &bank);
        let beat = 60.0 / project.tempo_map.bpm_at(Ticks::ZERO);
        assert!((score.bend_at(0, beat) - 2.0).abs() < 0.05);
        assert!((score.bend_at(0, beat * 0.5) - 1.0).abs() < 0.05);
        assert_eq!(score.bend_at(0, beat * 3.0), 0.0);

        assert_eq!(score.audio_tracks.len(), 1);
        assert_eq!(score.audio_clips.len(), 1);
        assert!(!score.audio_clips[0].peaks.is_empty());
        let (lo, hi) = score.audio_clips[0].peaks[score.audio_clips[0].peaks.len() / 2];
        assert!((lo - (-0.4)).abs() < 1e-4, "lo={lo}");
        assert!((hi - 0.6).abs() < 1e-4, "hi={hi}");
    }
}
