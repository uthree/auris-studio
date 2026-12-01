//! Where things fall in a song on a video's clock: sections, bars, tempo and words in seconds.
//!
//! A video editor, or the program cutting a music video, works in seconds and frames, and the
//! document is written in bars. Every conversion here goes through the document's own tempo map,
//! so a song that speeds up is still cut on the beat, and every time is measured from the start
//! of the song — which is the start of a whole-song render.
//!
//! The times are the *score's*. What a sound does after its note begins — a slow attack, a sung
//! consonant leading its vowel — is not in them; only [`SongTimeline::attach_audio`] looks at
//! rendered sound, to say how long the finished file is, how strong it is from moment to moment
//! and where it is heard to change, and which file that was.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use auris_core::time::Ticks;
use auris_video::NoteScore;
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::error::SessionError;

use super::Session;
use super::lyric_lines::continues_word;

mod cuts;
mod markers;
mod performance;
mod sound;

pub use cuts::CutReason;
pub(crate) use markers::MARKED_CUT;
pub use performance::{Mouth, TimelineHit, TimelineMouth};

/// The level below which the end of a file counts as silence, in dBFS.
const AUDIBLE_FLOOR_DB: f32 = -60.0;

/// The frame rates a timeline can be counted in.
const FRAME_RATES: std::ops::RangeInclusive<f64> = 1.0..=240.0;

/// How much shorter than the score a file may be before it is taken for an excerpt, in seconds.
const SHORT_AUDIO: f64 = 0.05;

/// How far a change in the sound may be from a cut to be that cut heard, in seconds.
const HEARD_WITHIN: f64 = 0.2;

/// How many bars around a section's start are searched for the change it is heard as.
const SECTION_REACH_BARS: f64 = 1.25;

/// How many times the change on the spot one further off must be to be the section's instead.
const FAR_FACTOR: f64 = 1.5;

/// The smallest change, in dB, that is a cut where the score has none.
const SOUND_CUT_DB: f64 = 5.0;

/// The shortest time a caption can be read in, in seconds; a line shown for less is reported.
const SHORT_LINE: f64 = 0.5;

/// What kind of file a timeline is written as.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum TimelineFormat {
    /// Everything, for a program to read.
    Json,
    /// The lyric lines as SubRip subtitles.
    Srt,
    /// The lyric lines as an LRC lyric sheet.
    Lrc,
    /// The markers as a spreadsheet.
    Csv,
    /// The markers as an edit list for DaVinci Resolve.
    Edl,
    /// The markers as a Final Cut Pro 7 XML sequence, which Premiere Pro imports.
    Xml,
}

impl TimelineFormat {
    /// The format a file's extension names.
    pub fn from_path(path: &Path) -> Result<Self, SessionError> {
        let extension = path
            .extension()
            .map(|extension| extension.to_string_lossy().to_ascii_lowercase());
        match extension.as_deref() {
            Some("json") => Ok(Self::Json),
            Some("srt") => Ok(Self::Srt),
            Some("lrc") => Ok(Self::Lrc),
            Some("csv") => Ok(Self::Csv),
            Some("edl") => Ok(Self::Edl),
            Some("xml") => Ok(Self::Xml),
            _ => Err(SessionError::Timeline(
                "name a .json, .srt, .lrc, .csv, .edl or .xml file".into(),
            )),
        }
    }
}

/// A moment, in seconds and — when a frame rate was asked for — as the nearest frame.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct Moment {
    /// Seconds from the start of the song.
    pub seconds: f64,
    /// The frame nearest to it, counting from 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<u64>,
}

/// A stretch of time, from its first moment up to the moment the next thing may begin.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct TimelineSpan {
    /// Where it starts.
    pub start: Moment,
    /// Where it ends, exclusive.
    pub end: Moment,
}

/// One named section of the song.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineSection {
    /// The section's name, as written.
    pub label: String,
    /// Which occurrence of that name it is, counting from one.
    pub instance: usize,
    /// When it is played.
    #[serde(flatten)]
    pub span: TimelineSpan,
    /// The 1-based bar it starts in.
    pub bar: u32,
    /// The 1-based beat of that bar, fractional when it starts between beats.
    pub beat: f64,
    /// The clearest change in the sound around its start, when there is audio and a change. It
    /// can be a bar away: a chorus whose band comes in late is heard to start late.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heard: Option<TimelineChange>,
}

/// A change heard in the rendered sound.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct TimelineChange {
    /// When it is heard, to about a hundredth of a second, on the score's clock: a shifted file's
    /// shift is taken off.
    pub at: Moment,
    /// How much later it is than the score has it, in seconds; negative is earlier.
    pub offset_seconds: f64,
    /// How different the two bars after are from the two before, in dB across the spectrum.
    pub change_db: f64,
    /// How much louder the two bars after are, in dB; negative is softer.
    pub louder_db: f64,
}

/// A moment a picture could change at.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineCut {
    /// When, by the score; by the sound where [`CutReason::Sound`] is the reason.
    pub at: Moment,
    /// The 1-based bar it is in.
    pub bar: u32,
    /// The 1-based beat of that bar, fractional between beats.
    pub beat: f64,
    /// How much the score turns here, 0 to 1. A ranking within one song and nothing more.
    pub strength: f64,
    /// What happens.
    pub reasons: Vec<CutReason>,
    /// The change in the sound at this moment, when there is audio and it is heard to change.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heard: Option<TimelineChange>,
}

/// How strong the sound is over time, for pictures that move with it.
///
/// Point `n` of every curve is centred on `n` times `interval_seconds` of the file, which is not
/// the score's clock when the file is shifted.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineLevels {
    /// Seconds between two points.
    pub interval_seconds: f64,
    /// Momentary loudness in LUFS; null where it is silent.
    pub loudness_lufs: Vec<Option<f32>>,
    /// Up to about 250 Hz: 1 is this curve's loudest point and 0 is 30 dB under it or less.
    pub low: Vec<f32>,
    /// From about 250 Hz to 2.5 kHz, likewise.
    pub mid: Vec<f32>,
    /// Above about 2.5 kHz, likewise.
    pub high: Vec<f32>,
}

/// A change of tempo.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct TimelineTempo {
    /// When the tempo takes over.
    pub at: Moment,
    /// Quarter notes per minute.
    pub bpm: f64,
}

/// A change of meter.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineMeter {
    /// When the meter takes over.
    pub at: Moment,
    /// The 1-based bar it takes over in.
    pub bar: u32,
    /// The signature, such as `4/4`.
    pub signature: String,
}

/// One bar and the beats in it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineBar {
    /// The 1-based bar number.
    pub bar: u32,
    /// When it is played.
    #[serde(flatten)]
    pub span: TimelineSpan,
    /// When each of its notated beats falls.
    pub beats: Vec<Moment>,
}

/// One line of the lyrics.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineLine {
    /// When a caption shows it.
    #[serde(flatten)]
    pub span: TimelineSpan,
    /// The words, as written.
    pub text: String,
    /// From the first note sung in it to the last, when the notes are in the document.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sung: Option<TimelineSpan>,
}

/// One sung note.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineSyllable {
    /// When the note sounds. A consonant may be heard just before it.
    #[serde(flatten)]
    pub span: TimelineSpan,
    /// The text on the note: a mora or a word, and empty where the word before it runs on.
    pub text: String,
    /// Whether this note carries on the word the note before it began.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub continues: bool,
    /// What the note is sung as, in IPA.
    pub phonemes: Vec<String>,
    /// The singer track.
    pub track: String,
    /// Index into the lyric lines of the line it belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
}

/// Where the lyric lines were read from.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LineSource {
    /// The song-wide lyrics, which keep the words as a person writes them.
    Lyrics,
    /// The notes of a singer track, split at the rests: their spelling, usually kana.
    Notes,
    /// There are no words.
    None,
}

/// The words of the song.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineLyrics {
    /// Where the lines came from.
    pub line_source: LineSource,
    /// The lines, in order.
    pub lines: Vec<TimelineLine>,
    /// Every sung note, in order.
    pub syllables: Vec<TimelineSyllable>,
    /// The shapes of the singers' mouths, in the order of the notes.
    pub mouths: Vec<TimelineMouth>,
}

/// A comment pinned to a moment of the song.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineNote {
    /// When.
    #[serde(flatten)]
    pub at: Moment,
    /// Whether it was written for the video: a comment that begins with `MV:`.
    pub direction: bool,
    /// What it says, without that beginning.
    pub text: String,
    /// The track it is pinned to.
    pub track: String,
}

/// The ends a song has: they are rarely the same moment.
#[derive(Copy, Clone, Debug, PartialEq, Serialize)]
pub struct TimelineEnds {
    /// When the last note lets go.
    pub last_note: Moment,
    /// When the last clip ends. A render without its effect tail stops here.
    pub score: Moment,
    /// When the bar the score ends in is over.
    pub last_bar: Moment,
}

/// A rendered file the timeline was made to go with.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TimelineAudio {
    /// The file, as it was named.
    pub path: PathBuf,
    /// SHA-256 of its bytes: a video whose soundtrack has another hash has another mix.
    pub sha256: String,
    /// Where the file ends, effect tail included.
    pub end: Moment,
    /// Where it was last louder than -60 dBFS.
    pub audible_end: Moment,
    /// How much later the file plays the notes than the times here say, in seconds, to about a
    /// hundredth; null when the notes could not be matched to it. A soundtrack behind a title
    /// card is shifted: add this to every time of the score.
    pub shift_seconds: Option<f64>,
}

/// The song's structure on a video's clock.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SongTimeline {
    /// `auris-timeline`, so the file can be told for what it is.
    pub format: &'static str,
    /// The version of this layout.
    pub version: u32,
    /// The project's name.
    pub project: String,
    /// The document's revision, as the agent tools report it. It changes with any edit, so a
    /// timeline whose revision is not the document's was made before that edit.
    pub document_revision: String,
    /// The frame rate the frame numbers count in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<f64>,
    /// Where the song ends.
    pub ends: TimelineEnds,
    /// The cycle region, when the song loops.
    #[serde(rename = "loop", skip_serializing_if = "Option::is_none")]
    pub cycle: Option<TimelineSpan>,
    /// The rendered file, when one was named.
    pub audio: Option<TimelineAudio>,
    /// What to know before relying on this.
    pub warnings: Vec<String>,
    /// The named sections, in order.
    pub sections: Vec<TimelineSection>,
    /// The moments a picture could change at, in order.
    pub cuts: Vec<TimelineCut>,
    /// The comments with a moment, in order.
    pub notes: Vec<TimelineNote>,
    /// The tempo changes, the first at the start. A glide is listed a beat at a time.
    pub tempos: Vec<TimelineTempo>,
    /// The meter changes, the first at the start.
    pub meters: Vec<TimelineMeter>,
    /// Every bar to the end of the one the music ends in.
    pub bars: Vec<TimelineBar>,
    /// The words.
    pub lyrics: TimelineLyrics,
    /// Every drum heard, in order.
    pub hits: Vec<TimelineHit>,
    /// How strong the rendered file is over time, when one was named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub levels: Option<TimelineLevels>,
    /// When the notes begin, for matching a file to them.
    #[serde(skip)]
    onsets: Vec<f64>,
}

/// Turns seconds into [`Moment`]s at one frame rate.
#[derive(Copy, Clone)]
struct Clock {
    fps: Option<f64>,
}

impl Clock {
    /// Times before the song — a note humanised ahead of its first beat — are its start, and
    /// the microsecond is the last digit kept: finer is the noise of adding doubles.
    fn at(self, seconds: f64) -> Moment {
        let seconds = if seconds.is_finite() {
            seconds.max(0.0)
        } else {
            0.0
        };
        Moment {
            seconds: (seconds * 1e6).round() / 1e6,
            frame: self.fps.map(|fps| (seconds * fps).round() as u64),
        }
    }

    fn span(self, start: f64, end: f64) -> TimelineSpan {
        TimelineSpan {
            start: self.at(start),
            end: self.at(end.max(start)),
        }
    }
}

impl Session {
    /// The open document's structure and words on a video's clock.
    ///
    /// `fps` adds frame numbers. Muted and un-soloed tracks and muted clips are left out of the
    /// sung notes, as they are left out of the render. The lyric lines are the song-wide ones;
    /// a song without any gets the lines its first singer sings instead, and
    /// [`TimelineLyrics::line_source`] says which.
    pub fn song_timeline(&self, fps: Option<f64>) -> Result<SongTimeline, SessionError> {
        if fps.is_some_and(|fps| !FRAME_RATES.contains(&fps)) {
            return Err(SessionError::Timeline(
                "the frame rate must be between 1 and 240".into(),
            ));
        }
        let clock = Clock { fps };
        let project = &self.project;
        let meter = &project.signatures;
        let seconds = |tick: Ticks| project.tempo_map.ticks_to_seconds(tick).0;
        let score = NoteScore::from_project(project);
        let end = project.end_tick();

        let sections: Vec<TimelineSection> = project
            .sections
            .spans_in(Ticks::ZERO, end)
            .into_iter()
            .map(|span| {
                let beat = meter.signature_at(span.start).ticks_per_beat().raw().max(1);
                let into = span.start - meter.bar_floor(span.start);
                TimelineSection {
                    label: span.label,
                    instance: span.instance,
                    span: clock.span(seconds(span.start), seconds(span.end)),
                    bar: meter.bar_of(span.start),
                    beat: 1.0 + into.raw() as f64 / beat as f64,
                    heard: None,
                }
            })
            .collect();
        let cuts = cuts::score_cuts(project, &sections, clock)
            .into_iter()
            .map(|cut| {
                let beat = meter.signature_at(cut.tick).ticks_per_beat().raw().max(1);
                let into = cut.tick - meter.bar_floor(cut.tick);
                TimelineCut {
                    at: clock.at(seconds(cut.tick)),
                    bar: meter.bar_of(cut.tick),
                    beat: 1.0 + into.raw() as f64 / beat as f64,
                    strength: cut.strength,
                    reasons: cut.reasons,
                    heard: None,
                }
            })
            .collect();

        let mut bars: Vec<TimelineBar> = Vec::new();
        for beat in &score.beats {
            let moment = clock.at(beat.start);
            match bars.last_mut() {
                Some(bar) if bar.bar == beat.bar => {
                    bar.span.end = clock.at(beat.end);
                    bar.beats.push(moment);
                }
                _ => bars.push(TimelineBar {
                    bar: beat.bar,
                    span: clock.span(beat.start, beat.end),
                    beats: vec![moment],
                }),
            }
        }

        let lyrics = self.timeline_lyrics(clock);
        let mut warnings = Vec::new();
        if sections.is_empty() {
            warnings.push("The song has no named sections.".to_owned());
        }
        if lyrics.line_source == LineSource::Notes {
            warnings.push(
                "The song has no lyric lines, so the lines were read off the notes of a singer \
                 track and split at its rests."
                    .to_owned(),
            );
        }
        warnings.extend(lyrics.lines.iter().filter_map(|line| {
            let (start, end) = (line.span.start.seconds, line.span.end.seconds);
            (end - start < SHORT_LINE).then(|| {
                format!(
                    "The lyric line \"{}\" at {start:.3} s is shown for only {:.3} s.",
                    line.text,
                    end - start
                )
            })
        }));
        let floor = meter.bar_floor(end);
        let last_bar = if floor == end {
            end
        } else {
            meter.bar_start(meter.bar_of(end) + 1)
        };
        Ok(SongTimeline {
            format: "auris-timeline",
            version: 3,
            project: project.name.clone(),
            document_revision: self
                .agent_document_revision()
                .map_err(SessionError::Timeline)?,
            fps,
            ends: TimelineEnds {
                last_note: clock.at(score.end()),
                score: clock.at(seconds(end)),
                last_bar: clock.at(seconds(last_bar)),
            },
            cycle: project
                .loop_region
                .filter(|_| project.loop_enabled)
                .map(|(from, to)| clock.span(seconds(from), seconds(to))),
            audio: None,
            warnings,
            sections,
            cuts,
            notes: self.timeline_notes(clock),
            tempos: score
                .tempos
                .iter()
                .map(|tempo| TimelineTempo {
                    at: clock.at(tempo.start),
                    bpm: tempo.bpm,
                })
                .collect(),
            meters: meter
                .points()
                .iter()
                .map(|point| TimelineMeter {
                    at: clock.at(seconds(point.tick)),
                    bar: meter.bar_of(point.tick),
                    signature: point.signature.to_string(),
                })
                .collect(),
            bars,
            lyrics,
            hits: self.timeline_hits(clock),
            levels: None,
            onsets: score.notes.iter().map(|note| note.start).collect(),
        })
    }

    fn timeline_lyrics(&self, clock: Clock) -> TimelineLyrics {
        let project = &self.project;
        let seconds = |tick: Ticks| project.tempo_map.ticks_to_seconds(tick).0;
        let mut sung = Vec::new();
        for (track, audible) in project.tracks.iter().zip(project.solo_resolution()) {
            if !track.kind.is_singer() || track.mixer.mute || !audible {
                continue;
            }
            let Some(played) = project.played_clips(track) else {
                continue;
            };
            for clip in played.clips.iter().filter(|clip| !clip.muted) {
                let bpm = project.tempo_map.bpm_at(clip.start);
                for note in played.sounding_notes(clip, bpm, project.signatures.clone()) {
                    if note.lyric.trim().is_empty() && note.phonemes.is_empty() {
                        continue;
                    }
                    let start = clip.start + note.start;
                    sung.push((start, start + note.length, note, track));
                }
            }
        }
        sung.sort_by_key(|(start, ..)| *start);

        let until = project.end_tick().max(project.lyrics.end()) + Ticks(1);
        let mut spans: Vec<(Ticks, Ticks, String)> = project
            .lyrics
            .spans_in(Ticks::ZERO, until)
            .into_iter()
            .map(|span| (span.start, span.end, span.text))
            .collect();
        let mut line_source = LineSource::Lyrics;
        if spans.is_empty() {
            spans = self
                .sung_lyric_lines(None)
                .into_iter()
                .map(|line| (line.start, line.end, line.text))
                .collect();
            line_source = if spans.is_empty() {
                LineSource::None
            } else {
                LineSource::Notes
            };
        }

        let mut lines: Vec<TimelineLine> = spans
            .iter()
            .map(|(start, end, text)| TimelineLine {
                span: clock.span(seconds(*start), seconds(*end)),
                text: text.clone(),
                sung: None,
            })
            .collect();
        let notes: Vec<performance::SungNote> = sung
            .iter()
            .map(|(start, end, note, track)| performance::SungNote {
                start: seconds(*start).max(0.0),
                end: seconds(*end),
                phonemes: note.phonemes.clone(),
                pinned: note.phoneme_seconds.clone(),
                track,
            })
            .collect();
        let mouths = performance::mouths(&notes, clock);
        let syllables = sung
            .into_iter()
            .map(|(start, end, note, track)| {
                // The middle of the note decides, so one humanised a few ticks ahead of its
                // line still belongs to it.
                let middle = Ticks((start.raw() + end.raw()) / 2);
                let line = spans
                    .iter()
                    .position(|(from, to, _)| (*from..*to).contains(&middle));
                let span = clock.span(seconds(start), seconds(end));
                if let Some(line) = line {
                    let sung = lines[line].sung.get_or_insert(span);
                    if span.end.seconds > sung.end.seconds {
                        sung.end = span.end;
                    }
                }
                let continues = continues_word(&note.lyric);
                TimelineSyllable {
                    span,
                    text: if continues {
                        String::new()
                    } else {
                        note.lyric.trim().to_owned()
                    },
                    continues,
                    phonemes: note.phonemes,
                    track: track.name.clone(),
                    line,
                }
            })
            .collect();
        TimelineLyrics {
            line_source,
            lines,
            syllables,
            mouths,
        }
    }

    fn timeline_notes(&self, clock: Clock) -> Vec<TimelineNote> {
        let project = &self.project;
        let mut placed = Vec::new();
        for track in &project.tracks {
            placed.extend(track.comments.iter().map(|note| (note.at, note, track)));
            for clip in track.kind.note_clips().into_iter().flatten() {
                let inside = clip.comments.iter();
                placed.extend(inside.map(|note| (clip.start + note.at, note, track)));
            }
        }
        placed.sort_by_key(|(at, ..)| *at);
        placed
            .into_iter()
            .map(|(at, note, track)| TimelineNote {
                at: clock.at(project.tempo_map.ticks_to_seconds(at).0),
                direction: note.direction().is_some(),
                text: note.direction().unwrap_or(&note.text).to_owned(),
                track: track.name.clone(),
            })
            .collect()
    }

    /// Writes a timeline of the open document, replacing `path` only when `replace` says so.
    ///
    /// The project's own document and assets are never replaced, whatever it says.
    pub fn export_timeline(
        &self,
        timeline: &SongTimeline,
        path: &Path,
        replace: bool,
    ) -> Result<(), SessionError> {
        self.export_guard().check_file(path)?;
        timeline.stage(path)?.publish(replace)
    }
}

impl SongTimeline {
    /// Measures the rendered file this timeline goes with, and records which file it was.
    ///
    /// Decodes the whole file, so it belongs on a worker. A file shorter than the score is
    /// recorded with a warning: it is an excerpt, and the times here are not its times.
    pub fn attach_audio(&mut self, path: &Path) -> Result<(), SessionError> {
        let failed = |error: std::io::Error| {
            SessionError::Timeline(format!("cannot read {}: {error}", path.display()))
        };
        let mut hasher = Sha256::new();
        std::io::copy(
            &mut std::fs::File::open(path).map_err(failed)?,
            &mut HashWriter(&mut hasher),
        )
        .map_err(failed)?;
        let decoded = auris_io::decode_audio_file(path)?;
        let buffer = &decoded.buffer;
        let floor = 10f32.powf(AUDIBLE_FLOOR_DB / 20.0);
        let audible = buffer
            .iter_channels()
            .filter_map(|channel| channel.iter().rposition(|sample| sample.abs() > floor))
            .max()
            .map_or(0, |frame| frame + 1);
        let clock = Clock { fps: self.fps };
        let end = clock.at(buffer.duration_seconds());
        let measured = sound::measure(buffer, self.usual_bar(), &self.onsets);
        let shift = measured.shift.unwrap_or(0.0);
        if end.seconds - shift + SHORT_AUDIO < self.ends.score.seconds {
            self.warnings.push(format!(
                "The audio ends at {:.3} s, before the score does at {:.3} s: it is an excerpt, \
                 or a render of an earlier version.",
                end.seconds, self.ends.score.seconds
            ));
        }
        if shift != 0.0 {
            self.warnings.push(format!(
                "The audio plays the song {:.2} s {} than the times here: move every time of the \
                 score by that much to cut to this file.",
                shift.abs(),
                if shift > 0.0 { "later" } else { "earlier" }
            ));
        }
        if measured.shift.is_none() {
            self.warnings.push(
                "The notes could not be matched to the audio, so a file that starts early or late \
                 goes unnoticed."
                    .to_owned(),
            );
        }
        let changes: Vec<sound::Change> = measured
            .changes
            .iter()
            .map(|change| sound::Change {
                seconds: change.seconds - shift,
                ..*change
            })
            .collect();
        self.hear(&changes);
        let [low, mid, high] = measured.bands;
        self.audio = Some(TimelineAudio {
            path: path.to_path_buf(),
            sha256: hex::encode(hasher.finalize()),
            end,
            audible_end: clock.at(audible as f64 / buffer.sample_rate()),
            shift_seconds: measured.shift,
        });
        self.levels = Some(TimelineLevels {
            interval_seconds: sound::CURVE_SECONDS,
            loudness_lufs: measured.loudness,
            low,
            mid,
            high,
        });
        Ok(())
    }

    /// The length of the song's middling bar, in seconds.
    fn usual_bar(&self) -> f64 {
        let mut lengths: Vec<f64> = self
            .bars
            .iter()
            .map(|bar| bar.span.end.seconds - bar.span.start.seconds)
            .collect();
        lengths.sort_by(f64::total_cmp);
        lengths.get(lengths.len() / 2).copied().unwrap_or(0.0)
    }

    /// Says where the sections and the cuts are heard, and adds the cuts only the sound makes.
    fn hear(&mut self, changes: &[sound::Change]) {
        let clock = Clock { fps: self.fps };
        let heard = |change: &sound::Change, score: f64| TimelineChange {
            at: clock.at(change.seconds),
            offset_seconds: ((change.seconds - score) * 1e3).round() / 1e3,
            change_db: change.change_db,
            louder_db: change.louder_db,
        };
        let distance = |change: &sound::Change, score: f64| (change.seconds - score).abs();
        let starts: Vec<f64> = self
            .sections
            .iter()
            .map(|section| section.span.start.seconds)
            .collect();
        for section in &mut self.sections {
            let start = section.span.start.seconds;
            let anothers = |change: &sound::Change| {
                starts
                    .iter()
                    .any(|other| *other != start && distance(change, *other) <= HEARD_WITHIN)
            };
            let bar = self
                .bars
                .iter()
                .find(|bar| bar.bar == section.bar)
                .map_or(0.0, |bar| bar.span.end.seconds - bar.span.start.seconds);
            let reach = (bar * SECTION_REACH_BARS).max(HEARD_WITHIN);
            let strongest = |within: f64| {
                changes
                    .iter()
                    .filter(|change| distance(change, start) <= within && !anothers(change))
                    .filter(|change| change.stands_out || distance(change, start) <= HEARD_WITHIN)
                    .max_by(|a, b| a.change_db.total_cmp(&b.change_db))
            };
            let near = strongest(HEARD_WITHIN);
            section.heard = strongest(reach)
                .filter(|far| near.is_none_or(|near| far.change_db >= near.change_db * FAR_FACTOR))
                .or(near)
                .map(|change| heard(change, start));
        }
        self.cuts
            .retain(|cut| !cut.reasons.contains(&CutReason::Sound));
        for cut in &mut self.cuts {
            let at = cut.at.seconds;
            cut.heard = changes
                .iter()
                .filter(|change| distance(change, at) <= HEARD_WITHIN)
                .min_by(|a, b| distance(a, at).total_cmp(&distance(b, at)))
                .map(|change| heard(change, at));
        }
        let mut found = Vec::new();
        for change in changes {
            let explained = self
                .cuts
                .iter()
                .any(|cut| distance(change, cut.at.seconds) <= HEARD_WITHIN);
            if explained || !change.stands_out || change.change_db < SOUND_CUT_DB {
                continue;
            }
            let Some(bar) = self.bars.iter().find(|bar| {
                (bar.span.start.seconds..bar.span.end.seconds).contains(&change.seconds)
            }) else {
                continue;
            };
            // Between two beats, how far along: the tempo may be moving, but not that fast.
            let index = bar
                .beats
                .iter()
                .rposition(|beat| beat.seconds <= change.seconds)
                .unwrap_or(0);
            let from = bar.beats[index].seconds;
            let to = bar.beats.get(index + 1).unwrap_or(&bar.span.end).seconds;
            let beat = 1.0 + index as f64 + (change.seconds - from) / (to - from).max(1e-6);
            found.push(TimelineCut {
                at: clock.at(change.seconds),
                bar: bar.bar,
                beat: (beat * 100.0).round() / 100.0,
                strength: 0.0,
                reasons: vec![CutReason::Sound],
                heard: Some(heard(change, change.seconds)),
            });
        }
        self.cuts.extend(found);
        self.cuts
            .sort_by(|a, b| a.at.seconds.total_cmp(&b.at.seconds));
    }

    /// The timeline as the text of a file.
    ///
    /// Subtitles and lyric sheets are refused for a song with no words, rather than written
    /// empty.
    pub fn to_text(&self, format: TimelineFormat) -> Result<String, SessionError> {
        let lines = &self.lyrics.lines;
        if matches!(format, TimelineFormat::Srt | TimelineFormat::Lrc) && lines.is_empty() {
            return Err(SessionError::Timeline(
                "the song has no lyric lines to write".into(),
            ));
        }
        let mut text = String::new();
        match format {
            TimelineFormat::Json => {
                let mut bytes = Vec::new();
                let mut writer =
                    serde_json::Serializer::with_formatter(&mut bytes, Rows::default());
                self.serialize(&mut writer)
                    .map_err(|error| SessionError::Timeline(error.to_string()))?;
                text = String::from_utf8(bytes)
                    .map_err(|error| SessionError::Timeline(error.to_string()))?;
                text.push('\n');
            }
            TimelineFormat::Csv => text = markers::csv(self),
            TimelineFormat::Edl => text = markers::edl(self)?,
            TimelineFormat::Xml => text = markers::xml(self)?,
            TimelineFormat::Srt => {
                for (index, line) in lines.iter().enumerate() {
                    let _ = write!(
                        text,
                        "{}\n{} --> {}\n{}\n\n",
                        index + 1,
                        srt_time(line.span.start.seconds),
                        srt_time(line.span.end.seconds),
                        line.text
                    );
                }
            }
            TimelineFormat::Lrc => {
                for (index, line) in lines.iter().enumerate() {
                    let (start, end) = (line.span.start.seconds, line.span.end.seconds);
                    let _ = writeln!(text, "{}{}", lrc_time(start), line.text);
                    // An empty line takes the words down where the next one does not follow.
                    if lines
                        .get(index + 1)
                        .is_none_or(|next| next.span.start.seconds - end > 0.01)
                    {
                        let _ = writeln!(text, "{}", lrc_time(end));
                    }
                }
            }
        }
        Ok(text)
    }

    /// Writes the file beside its destination, in the format the extension names.
    pub(crate) fn stage(&self, path: &Path) -> Result<StagedTimeline, SessionError> {
        let text = self.to_text(TimelineFormat::from_path(path)?)?;
        let failed = |error: std::io::Error| {
            SessionError::Timeline(format!("cannot write {}: {error}", path.display()))
        };
        let path = std::path::absolute(path).map_err(failed)?;
        let parent = path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(parent).map_err(failed)?;
        let mut file = tempfile::NamedTempFile::new_in(parent).map_err(failed)?;
        file.write_all(text.as_bytes()).map_err(failed)?;
        Ok(StagedTimeline { path, file })
    }
}

/// A finished timeline file waiting to take its name.
pub(crate) struct StagedTimeline {
    path: PathBuf,
    file: tempfile::NamedTempFile,
}

impl StagedTimeline {
    /// Where the file goes.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Gives the file its name, over an existing one only when `replace` says so.
    pub(crate) fn publish(self, replace: bool) -> Result<(), SessionError> {
        let path = self.path;
        let result = if replace {
            self.file.persist(&path)
        } else {
            self.file.persist_noclobber(&path)
        };
        result.map(drop).map_err(|error| {
            SessionError::Timeline(format!("cannot write {}: {}", path.display(), error.error))
        })
    }
}

/// Writes JSON with one bar, one note, one drum hit to a line: a song has thousands, and a
/// person or a program reading part of the file wants them whole. Lists of numbers and text stay
/// on the line they begin on.
#[derive(Default)]
struct Rows {
    /// The open lists and objects: whether each is a list, and whether it has broken its line.
    open: Vec<(bool, bool)>,
}

impl Rows {
    fn in_list(&self) -> bool {
        self.open.iter().any(|(list, _)| *list)
    }

    fn new_line<W: ?Sized + std::io::Write>(&self, out: &mut W) -> std::io::Result<()> {
        write!(out, "\n{:1$}", "", self.open.len() * 2)
    }

    fn close<W: ?Sized + std::io::Write>(&mut self, out: &mut W) -> std::io::Result<()> {
        match self.open.pop() {
            Some((_, true)) => self.new_line(out),
            _ => Ok(()),
        }
    }
}

impl serde_json::ser::Formatter for Rows {
    fn begin_array<W: ?Sized + std::io::Write>(&mut self, out: &mut W) -> std::io::Result<()> {
        self.open.push((true, false));
        out.write_all(b"[")
    }

    fn end_array<W: ?Sized + std::io::Write>(&mut self, out: &mut W) -> std::io::Result<()> {
        self.close(out)?;
        out.write_all(b"]")
    }

    fn begin_object<W: ?Sized + std::io::Write>(&mut self, out: &mut W) -> std::io::Result<()> {
        // A row, unless it is inside one.
        if self.open.iter().filter(|(list, _)| *list).count() == 1
            && let Some((true, broken)) = self.open.last_mut()
        {
            *broken = true;
            self.new_line(out)?;
        }
        self.open.push((false, false));
        out.write_all(b"{")
    }

    fn begin_object_key<W: ?Sized + std::io::Write>(
        &mut self,
        out: &mut W,
        first: bool,
    ) -> std::io::Result<()> {
        if !first {
            out.write_all(b",")?;
        }
        if self.in_list() {
            return if first { Ok(()) } else { out.write_all(b" ") };
        }
        if let Some((_, broken)) = self.open.last_mut() {
            *broken = true;
        }
        self.new_line(out)
    }

    fn begin_object_value<W: ?Sized + std::io::Write>(
        &mut self,
        out: &mut W,
    ) -> std::io::Result<()> {
        out.write_all(b": ")
    }

    fn end_object<W: ?Sized + std::io::Write>(&mut self, out: &mut W) -> std::io::Result<()> {
        self.close(out)?;
        out.write_all(b"}")
    }
}

/// Feeds a hash from anything that writes.
struct HashWriter<'a>(&'a mut Sha256);

impl std::io::Write for HashWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// `HH:MM:SS,mmm`.
fn srt_time(seconds: f64) -> String {
    let total = (seconds * 1000.0).round() as u64;
    format!(
        "{:02}:{:02}:{:02},{:03}",
        total / 3_600_000,
        total / 60_000 % 60,
        total / 1000 % 60,
        total % 1000
    )
}

/// `[MM:SS.cc]`.
fn lrc_time(seconds: f64) -> String {
    let total = (seconds * 100.0).round() as u64;
    format!(
        "[{:02}:{:02}.{:02}]",
        total / 6000,
        total / 100 % 60,
        total % 100
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SessionOptions;
    use auris_core::Note;
    use auris_core::time::{TICKS_PER_QUARTER, TimeSignature};

    const BAR: Ticks = Ticks(TICKS_PER_QUARTER * 4);

    #[track_caller]
    fn near(moment: Moment, seconds: f64) {
        assert!(
            (moment.seconds - seconds).abs() < 1e-5,
            "{moment:?} is not at {seconds}"
        );
    }

    /// Four bars: two at 120 BPM and two at 60, so a bar is two seconds and then four.
    fn song() -> Session {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Tune", Ticks::ZERO, BAR * 4)
            .unwrap();
        session
            .replace_notes(clip, vec![Note::new(60, Ticks::ZERO, BAR * 3)])
            .unwrap();
        session.project.tempo_map.set_point(BAR * 2, 60.0);
        section(&mut session, Ticks::ZERO, "Verse");
        section(&mut session, BAR * 2, "Chorus");
        session
    }

    fn section(session: &mut Session, at: Ticks, label: &str) {
        session.project.sections.set_point(at, Some(label.into()));
    }

    /// One word to a quarter note, from bar 2.
    fn sing(session: &mut Session, words: &[&str]) {
        let track = session
            .project
            .add_singer_track("Vocal", auris_synth::Vocal::ID);
        let clip = session
            .project
            .add_midi_clip(track, "verse", BAR, BAR)
            .unwrap();
        let target = session.project.midi_clip_mut(clip).unwrap();
        for (index, word) in words.iter().enumerate() {
            let mut note = Note::new(60, Ticks::QUARTER * index as i64, Ticks::QUARTER);
            note.lyric = (*word).into();
            target.notes.push(note);
        }
    }

    #[test]
    fn sections_and_bars_follow_a_tempo_change() {
        let timeline = song().song_timeline(None).unwrap();
        assert_eq!(timeline.sections.len(), 2);
        let chorus = &timeline.sections[1];
        assert_eq!((chorus.label.as_str(), chorus.bar), ("Chorus", 3));
        assert_eq!(chorus.beat, 1.0);
        near(chorus.span.start, 4.0);
        near(chorus.span.end, 12.0);
        assert_eq!(timeline.bars.len(), 4);
        near(timeline.bars[2].span.start, 4.0);
        near(timeline.bars[2].span.end, 8.0);
        near(timeline.bars[2].beats[1], 5.0);
        assert_eq!(timeline.tempos.len(), 2);
        near(timeline.tempos[1].at, 4.0);
        assert_eq!(timeline.meters[0].signature, "4/4");
    }

    #[test]
    fn the_three_ends_are_told_apart() {
        let mut session = song();
        let timeline = session.song_timeline(None).unwrap();
        near(timeline.ends.last_note, 8.0);
        near(timeline.ends.score, 12.0);
        near(timeline.ends.last_bar, 12.0);
        // A clip that ends half way through the fifth bar leaves the bar to finish.
        let track = session.add_default_instrument_track("Tail").unwrap();
        session
            .add_midi_clip(track, "Tail", BAR * 4, Ticks::QUARTER * 2)
            .unwrap();
        let timeline = session.song_timeline(None).unwrap();
        near(timeline.ends.score, 14.0);
        near(timeline.ends.last_bar, 16.0);
    }

    #[test]
    fn an_empty_document_has_a_timeline_of_no_length() {
        let session = Session::new(SessionOptions::headless()).unwrap();
        let timeline = session.song_timeline(Some(60.0)).unwrap();
        near(timeline.ends.last_bar, 0.0);
        assert!(timeline.bars.is_empty() && timeline.sections.is_empty());
        assert_eq!(timeline.lyrics.line_source, LineSource::None);
        assert_eq!(timeline.warnings.len(), 1);
    }

    #[test]
    fn a_section_inside_a_bar_names_its_beat() {
        let mut session = song();
        section(
            &mut session,
            BAR + Ticks(TICKS_PER_QUARTER * 5 / 2),
            "Pickup",
        );
        let timeline = session.song_timeline(None).unwrap();
        assert_eq!(timeline.sections[1].bar, 2);
        assert_eq!(timeline.sections[1].beat, 3.5);
        near(timeline.sections[1].span.start, 3.25);
    }

    #[test]
    fn frames_are_the_nearest_and_neighbours_share_a_cut() {
        let mut session = song();
        section(&mut session, Ticks::QUARTER, "A");
        let timeline = session.song_timeline(Some(30000.0 / 1001.0)).unwrap();
        // Half a second at 29.97 is frame 14.985.
        assert_eq!(timeline.sections[0].span.end.frame, Some(15));
        for pair in timeline.sections.windows(2) {
            assert_eq!(pair[0].span.end.frame, pair[1].span.start.frame);
        }
        assert!(session.song_timeline(Some(0.0)).is_err());
        assert!(session.song_timeline(Some(f64::NAN)).is_err());
        let plain = session.song_timeline(None).unwrap();
        assert_eq!(plain.sections[0].span.end.frame, None);
    }

    #[test]
    fn lines_keep_their_spelling_and_syllables_their_notes() {
        let mut session = song();
        session.write_lyric_line(BAR, BAR * 2, "光る");
        sing(&mut session, &["光", "+", "る"]);
        let lyrics = session.song_timeline(None).unwrap().lyrics;
        assert_eq!(lyrics.line_source, LineSource::Lyrics);
        assert_eq!(lyrics.lines.len(), 1);
        assert_eq!(lyrics.lines[0].text, "光る");
        near(lyrics.lines[0].span.start, 2.0);
        near(lyrics.lines[0].span.end, 4.0);
        let sung = lyrics.lines[0].sung.unwrap();
        near(sung.start, 2.0);
        near(sung.end, 3.5);
        let read: Vec<_> = lyrics
            .syllables
            .iter()
            .map(|note| (note.text.as_str(), note.continues, note.line))
            .collect();
        assert_eq!(
            read,
            [
                ("光", false, Some(0)),
                ("", true, Some(0)),
                ("る", false, Some(0))
            ]
        );
        near(lyrics.syllables[2].span.start, 3.0);
    }

    #[test]
    fn a_song_without_lyric_lines_reads_them_off_the_notes_and_says_so() {
        let mut session = song();
        sing(&mut session, &["光", "+", "る"]);
        let timeline = session.song_timeline(None).unwrap();
        assert_eq!(timeline.lyrics.line_source, LineSource::Notes);
        assert_eq!(timeline.lyrics.lines[0].text, "光る");
        assert_eq!(timeline.warnings.len(), 1);
    }

    #[test]
    fn a_line_too_short_to_read_is_reported() {
        let mut session = song();
        session.write_lyric_line(BAR, BAR * 2, "長い行");
        session.write_lyric_line(BAR * 2 - Ticks(240), BAR * 2, "短い行");
        let warnings = session.song_timeline(None).unwrap().warnings;
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("短い行"), "{warnings:?}");
    }

    #[test]
    fn a_muted_singer_is_not_heard_and_not_listed() {
        let mut session = song();
        session.write_lyric_line(BAR, BAR * 2, "光る");
        sing(&mut session, &["ひ", "か", "る"]);
        session.project.tracks.last_mut().unwrap().mixer.mute = true;
        let lyrics = session.song_timeline(None).unwrap().lyrics;
        assert!(lyrics.syllables.is_empty());
        assert_eq!(lyrics.lines[0].sung, None);
    }

    #[test]
    fn subtitles_and_lyric_sheets_are_written_in_their_own_time_formats() {
        let mut session = song();
        session.write_lyric_line(BAR, BAR * 2, "一行目");
        session.write_lyric_line(BAR * 2, BAR * 3, "二行目");
        let timeline = session.song_timeline(None).unwrap();
        assert_eq!(
            timeline.to_text(TimelineFormat::Srt).unwrap(),
            "1\n00:00:02,000 --> 00:00:04,000\n一行目\n\n\
             2\n00:00:04,000 --> 00:00:08,000\n二行目\n\n"
        );
        assert_eq!(
            timeline.to_text(TimelineFormat::Lrc).unwrap(),
            "[00:02.00]一行目\n[00:04.00]二行目\n[00:08.00]\n"
        );
        assert_eq!(srt_time(3723.4567), "01:02:03,457");
        assert_eq!(lrc_time(59.999), "[01:00.00]");
        let wordless = song().song_timeline(None).unwrap();
        assert!(wordless.to_text(TimelineFormat::Srt).is_err());
    }

    #[test]
    fn the_revision_follows_edits_and_the_json_names_itself() {
        let mut session = song();
        let before = session.song_timeline(Some(60.0)).unwrap();
        assert_eq!(
            before.document_revision,
            session.agent_document_revision().unwrap()
        );
        let json: serde_json::Value =
            serde_json::from_str(&before.to_text(TimelineFormat::Json).unwrap()).unwrap();
        assert_eq!(json["format"], "auris-timeline");
        assert_eq!(json["sections"][1]["start"]["seconds"], 4.0);
        assert_eq!(json["sections"][1]["start"]["frame"], 240);
        section(&mut session, BAR * 3, "Outro");
        let after = session.song_timeline(Some(60.0)).unwrap();
        assert_ne!(before.document_revision, after.document_revision);
    }

    /// A mono file, loud for `loud` seconds and one step above digital silence after.
    fn write_wav(path: &Path, seconds: f64, loud: f64) {
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(path, spec).unwrap();
        for frame in 0..(seconds * 8000.0) as usize {
            let loud = (frame as f64) < loud * 8000.0;
            writer.write_sample(if loud { 8000i16 } else { 1 }).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn an_attached_render_says_where_it_ends_and_where_it_goes_quiet() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mix.wav");
        write_wav(&path, 14.0, 12.5);
        let mut timeline = song().song_timeline(Some(30.0)).unwrap();
        timeline.attach_audio(&path).unwrap();
        let audio = timeline.audio.as_ref().unwrap();
        near(audio.end, 14.0);
        near(audio.audible_end, 12.5);
        assert_eq!(audio.end.frame, Some(420));
        assert_eq!(
            audio.sha256,
            hex::encode(Sha256::digest(std::fs::read(&path).unwrap()))
        );
        assert_eq!(audio.shift_seconds, None);
        let excerpt = |timeline: &SongTimeline| {
            timeline
                .warnings
                .iter()
                .any(|line| line.contains("excerpt"))
        };
        assert!(!excerpt(&timeline));
        write_wav(&path, 5.0, 5.0);
        timeline.attach_audio(&path).unwrap();
        assert!(excerpt(&timeline));
        assert!(
            timeline
                .attach_audio(&directory.path().join("none.wav"))
                .is_err()
        );
    }

    #[test]
    fn an_existing_file_is_replaced_only_when_asked() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("new").join("song.json");
        let session = song();
        let timeline = session.song_timeline(None).unwrap();
        session.export_timeline(&timeline, &path, false).unwrap();
        std::fs::write(&path, b"mine").unwrap();
        assert!(session.export_timeline(&timeline, &path, false).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"mine");
        session.export_timeline(&timeline, &path, true).unwrap();
        let written = std::fs::read_to_string(&path).unwrap();
        assert!(written.contains("auris-timeline"));
        let unknown = directory.path().join("song.txt");
        assert!(session.export_timeline(&timeline, &unknown, false).is_err());
    }

    #[test]
    fn six_eight_lists_the_beats_it_is_written_in() {
        let mut session = song();
        session
            .project
            .signatures
            .set_initial(TimeSignature::new(6, 8));
        let timeline = session.song_timeline(None).unwrap();
        assert_eq!(timeline.bars[0].beats.len(), 6);
        near(timeline.bars[0].span.end, 1.5);
    }

    fn change(seconds: f64, change_db: f64, stands_out: bool) -> sound::Change {
        sound::Change {
            seconds,
            change_db,
            louder_db: 3.0,
            stands_out,
        }
    }

    #[test]
    fn a_section_is_heard_where_the_sound_turns() {
        // The chorus is at four seconds, in a bar of four; nothing turns on the spot.
        let mut timeline = song().song_timeline(Some(10.0)).unwrap();
        timeline.hear(&[change(8.0, 9.0, true)]);
        let heard = timeline.sections[1].heard.unwrap();
        near(heard.at, 8.0);
        assert_eq!((heard.offset_seconds, heard.at.frame), (4.0, Some(80)));
        assert_eq!(timeline.sections[0].heard, None);
        // A change on the spot is the section's unless one further off is far larger.
        timeline.hear(&[change(4.05, 7.0, false), change(8.0, 9.0, true)]);
        assert_eq!(timeline.sections[1].heard.unwrap().offset_seconds, 0.05);
        timeline.hear(&[change(4.05, 4.0, false), change(8.0, 9.0, true)]);
        assert_eq!(timeline.sections[1].heard.unwrap().offset_seconds, 4.0);
        // What the music does all the time is not a section heard late.
        timeline.hear(&[change(8.0, 9.0, false)]);
        assert_eq!(timeline.sections[1].heard, None);
        // Nor is another section's own change.
        let mut session = song();
        section(&mut session, BAR * 3, "Outro");
        let mut timeline = session.song_timeline(None).unwrap();
        timeline.hear(&[change(8.0, 9.0, true)]);
        assert_eq!(timeline.sections[1].heard, None);
        assert_eq!(timeline.sections[2].heard.unwrap().offset_seconds, 0.0);
    }

    #[test]
    fn a_cut_takes_the_change_at_it_and_the_sound_adds_its_own() {
        let mut timeline = song().song_timeline(None).unwrap();
        let before = timeline.cuts.len();
        for _ in 0..2 {
            timeline.hear(&[
                change(1.25, 9.0, true),
                change(3.95, 4.0, false),
                change(6.0, 9.0, false),
                change(7.0, 3.5, true),
            ]);
            assert_eq!(timeline.cuts.len(), before + 1, "{:?}", timeline.cuts);
        }
        let sound = &timeline.cuts[0];
        assert_eq!(sound.reasons, [CutReason::Sound]);
        assert_eq!((sound.bar, sound.beat, sound.strength), (1, 3.5, 0.0));
        let chorus = timeline.cuts.iter().find(|cut| cut.bar == 3).unwrap();
        assert_eq!(chorus.heard.unwrap().offset_seconds, -0.05);
    }

    #[test]
    fn a_shifted_file_is_named_and_its_changes_are_put_back() {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_default_instrument_track("Lead").unwrap();
        let clip = session
            .add_midi_clip(track, "Tune", Ticks::ZERO, BAR * 8)
            .unwrap();
        // Uneven steps, so that only one shift fits.
        let mut at = 0;
        let notes: Vec<Note> = (0..48)
            .map(|index: i64| {
                at += 240 + (index * index * 37 % 11) * 60;
                Note::new(60, Ticks(at), Ticks(120))
            })
            .collect();
        session.replace_notes(clip, notes).unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mix.wav");
        let mut timeline = session.song_timeline(None).unwrap();
        let onsets = timeline.onsets.clone();
        assert!(onsets.len() >= 32);
        for (shift, expected) in [(0.0, 0.0), (1.2, 1.2)] {
            let mut writer = hound::WavWriter::create(
                &path,
                hound::WavSpec {
                    channels: 1,
                    sample_rate: 16_000,
                    bits_per_sample: 16,
                    sample_format: hound::SampleFormat::Int,
                },
            )
            .unwrap();
            for frame in 0..(20.0 * 16_000.0) as usize {
                let seconds = frame as f64 / 16_000.0 - shift;
                let since = onsets
                    .iter()
                    .map(|onset| seconds - onset)
                    .filter(|since| *since >= 0.0)
                    .fold(9.0, f64::min);
                let level = (-since * 40.0).exp() * 12_000.0;
                let wave = (seconds * 440.0 * std::f64::consts::TAU).sin();
                writer.write_sample((level * wave) as i16).unwrap();
            }
            writer.finalize().unwrap();
            timeline.warnings.clear();
            timeline.attach_audio(&path).unwrap();
            let found = timeline.audio.as_ref().unwrap().shift_seconds.unwrap();
            assert!((found - expected).abs() <= 0.03, "{found}");
            let warned = timeline.warnings.iter().any(|line| line.contains("later"));
            assert_eq!(warned, shift > 0.0, "{:?}", timeline.warnings);
        }
        let levels = timeline.levels.as_ref().unwrap();
        assert_eq!(levels.loudness_lufs.len(), 200);
        assert_eq!(levels.low.len(), 200);
    }

    #[test]
    fn the_json_has_a_line_a_row_and_reads_back() {
        let mut session = song();
        sing(&mut session, &["ひ", "か", "る"]);
        let timeline = session.song_timeline(Some(60.0)).unwrap();
        let text = timeline.to_text(TimelineFormat::Json).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value, serde_json::to_value(&timeline).unwrap());
        assert!(text.contains("\n  \"hits\": []\n}"), "{text}");
        let syllable = text.lines().find(|line| line.contains("\"か\"")).unwrap();
        assert!(syllable.trim_start().starts_with('{'), "{syllable}");
        assert!(syllable.trim_end_matches(',').ends_with('}'), "{syllable}");
    }
}
