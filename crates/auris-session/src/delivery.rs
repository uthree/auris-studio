//! Shaping a render into a file somebody else's engine will play: game audio delivery.
//!
//! A mix written for listening is done when it sounds right. A sound effect or a jingle handed
//! to a game is done when it also starts on its first sound, sits at the level the rest of the
//! game's audio was set to, and — for music that loops — says where the loop is. Those three
//! jobs are what this module adds on top of [`RenderJob`]:
//!
//! * [`shape_delivery`] trims the silence a render starts and ends with, folds it to mono, and
//!   normalises it to a sample peak or an integrated loudness. It works on a finished buffer,
//!   because every one of those needs the whole file before it can decide anything.
//! * [`RenderJob::render_delivery`] renders, shapes and writes one file. With `intro_loop` it
//!   writes the lead-in and one cycle of the loop region, and the loop points with them.
//! * [`RenderJob::render_sections`] writes one file per section of the structure lane, which is
//!   how a project holding a dozen effects side by side becomes a dozen files.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use auris_core::AudioBuffer;
use auris_core::param::{db_to_gain, gain_to_db};
use auris_core::time::Ticks;
use auris_engine::{OfflineOptions, RenderProgress};
use auris_io::{AudioExportSettings, LoopPoints, write_audio_with_progress};
use serde::{Deserialize, Serialize};

use crate::error::SessionError;
use crate::render::{RenderJob, stem_file_name};

/// Level below which a render's start and end count as silence, in dBFS.
///
/// Sixty decibels under full scale is where a reverb tail is conventionally over (RT60), and
/// cutting there leaves a step nobody can hear on any playback chain a game runs on.
pub const TRIM_THRESHOLD_DB: f32 = -60.0;

/// How much of the quiet before the first loud sample is kept, in seconds.
///
/// An attack rises from silence through the threshold; starting the file exactly where it
/// crosses would clip the first fraction of a millisecond off every transient.
const TRIM_PRE_ROLL_SECONDS: f64 = 0.001;

/// The true-peak ceiling a loudness normalisation never pushes past, in dBTP.
///
/// Raising a quiet, spiky effect to a loudness target can take its peaks past full scale; the
/// gain is held back to this ceiling instead, and the report says so. -1 dBTP is the margin
/// the streaming and broadcast loudness recommendations leave for lossy encoders.
pub const TRUE_PEAK_CEILING_DB: f32 = -1.0;

/// What level a delivered file is set to.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Normalize {
    /// Scale so the loudest sample reaches `dbfs`.
    Peak {
        /// Target sample peak in dBFS, e.g. -1.
        dbfs: f32,
    },
    /// Scale so the integrated loudness (ITU-R BS.1770) reaches `lufs`, holding the true peak
    /// under -1 dBTP. A file shorter than 0.4 s has no integrated loudness; use a peak instead.
    Loudness {
        /// Target integrated loudness in LUFS, e.g. -16.
        lufs: f32,
    },
}

/// How a render is shaped before it is written.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct DeliveryShaping {
    /// Remove the silence (under -60 dBFS) before the first sound and after the last.
    #[serde(default)]
    pub trim_silence: bool,
    /// Fold the channels into one.
    #[serde(default)]
    pub mono: bool,
    /// Set the level.
    #[serde(default)]
    pub normalize: Option<Normalize>,
}

/// What [`shape_delivery`] did.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct ShapingReport {
    /// Frames cut from the start.
    pub trimmed_start_frames: u64,
    /// Frames cut from the end.
    pub trimmed_end_frames: u64,
    /// Gain applied, in dB. Zero when nothing was normalised.
    pub gain_db: f32,
    /// Sample peak of the result, in dBFS.
    pub peak_db: f32,
    /// Integrated loudness of the result, when it is long enough to have one.
    pub loudness_lufs: Option<f32>,
    /// Whether a loudness target was missed because the true-peak ceiling held the gain back.
    pub ceiling_limited: bool,
}

/// The frame range of `buffer` that is not silence, or `None` when all of it is.
///
/// The start is backed off by a millisecond so the attack that crossed the threshold is kept
/// whole; the end is one past the last sample at or above it.
pub fn audible_range(buffer: &AudioBuffer) -> Option<(usize, usize)> {
    let threshold = db_to_gain(TRIM_THRESHOLD_DB);
    let frames = buffer.frame_count();
    let loud = |frame: usize| {
        buffer
            .channels()
            .iter()
            .any(|channel| channel[frame].abs() >= threshold)
    };
    let first = (0..frames).find(|&frame| loud(frame))?;
    let last = (0..frames).rev().find(|&frame| loud(frame))?;
    let pre_roll = (TRIM_PRE_ROLL_SECONDS * buffer.sample_rate()).round() as usize;
    Some((first.saturating_sub(pre_roll), last + 1))
}

/// Trims, folds and normalises a finished render, in that order.
///
/// `loop_start` is the frame a looping file wraps to. Trimming would move it and cut the end
/// the loop wraps from, so a looping file is never trimmed; it is folded and normalised as any
/// other. Normalising silence is refused rather than turning the noise floor up by however far
/// the target happens to be.
pub fn shape_delivery(
    buffer: AudioBuffer,
    shaping: &DeliveryShaping,
    loop_start: Option<u64>,
) -> Result<(AudioBuffer, ShapingReport), String> {
    let mut report = ShapingReport::default();
    let rate = buffer.sample_rate();
    let mut channels: Vec<Vec<f32>> = buffer.channels().to_vec();
    if shaping.trim_silence && loop_start.is_none() {
        let frames = buffer.frame_count();
        let (start, end) = audible_range(&buffer).ok_or("the render is silent")?;
        report.trimmed_start_frames = start as u64;
        report.trimmed_end_frames = (frames - end) as u64;
        for channel in &mut channels {
            channel.truncate(end);
            channel.drain(..start);
        }
    }
    if shaping.mono && channels.len() > 1 {
        let count = channels.len() as f32;
        let folded = (0..channels[0].len())
            .map(|frame| channels.iter().map(|channel| channel[frame]).sum::<f32>() / count)
            .collect();
        channels = vec![folded];
    }
    let mut shaped = AudioBuffer::from_planar(channels, rate).map_err(|error| error.to_string())?;
    if let Some(normalize) = shaping.normalize {
        let peak = shaped.peak();
        if peak <= 0.0 {
            return Err("the render is silent, so there is no level to normalise".into());
        }
        let gain_db = match normalize {
            Normalize::Peak { dbfs } => dbfs - gain_to_db(peak),
            Normalize::Loudness { lufs } => {
                let measured = auris_dsp::loudness::integrated_lufs(&shaped).ok_or(
                    "the file is too short or too quiet to have an integrated loudness \
                     (it needs 0.4 s over the gate); normalise its peak instead",
                )?;
                let wanted = lufs - measured;
                let true_peak = shaped
                    .channels()
                    .iter()
                    .map(|channel| auris_dsp::true_peak::measure_channel(channel))
                    .fold(0.0f32, f32::max);
                let room = TRUE_PEAK_CEILING_DB - gain_to_db(true_peak);
                if wanted > room {
                    report.ceiling_limited = true;
                    room
                } else {
                    wanted
                }
            }
        };
        let gain = db_to_gain(gain_db);
        for channel in 0..shaped.channel_count() {
            for sample in shaped.channel_mut(channel) {
                *sample *= gain;
            }
        }
        report.gain_db = gain_db;
    }
    report.peak_db = gain_to_db(shaped.peak());
    report.loudness_lufs = auris_dsp::loudness::integrated_lufs(&shaped);
    Ok((shaped, report))
}

/// One file a delivery export wrote.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DeliveredFile {
    /// Where it was written.
    pub path: PathBuf,
    /// The section it holds, for a section export.
    pub section: Option<String>,
    /// Its length in seconds.
    pub seconds: f64,
    /// Channels written.
    pub channels: usize,
    /// Where it loops, in frames, when it does.
    pub loop_start_frames: Option<u64>,
    /// What shaping did to it.
    pub shaping: ShapingReport,
}

/// One section of the structure lane, ready to render as its own file.
#[derive(Clone, Debug)]
pub struct SectionCut {
    /// The section's label on the structure lane.
    pub label: String,
    /// The file name it is written under, with the format's extension.
    pub file_name: String,
    /// Options that render exactly this section.
    pub options: OfflineOptions,
}

/// Whether `project` can be written as an intro and loop: looping on and a cycle region holding
/// all the music, the same test the audition loops by.
///
/// A frontend asks before offering the choice; [`RenderJob::render_intro_loop`] refuses anyway.
pub fn intro_loop_possible(project: &auris_core::project::Project) -> bool {
    crate::audition::audition_loop(project).is_some()
}

/// Output names and ordered timeline spans shared by section rendering and credit previews.
/// Unlabelled gaps produce no files. Resolve collisions across the entire export before filtering.
pub fn section_files(
    project: &auris_core::Project,
    format: auris_io::AudioExportFormat,
) -> Vec<(auris_core::structure::SectionSpan, String)> {
    let mut taken = HashSet::new();
    project
        .sections
        .spans_in(Ticks::ZERO, project.end_tick())
        .into_iter()
        .map(|span| {
            let label = if project.sections.repeats(&span.label) > 1 {
                format!("{} {}", span.label, span.instance)
            } else {
                span.label.clone()
            };
            let name = stem_file_name(&label, format, &mut taken);
            (span, name)
        })
        .collect()
}

impl RenderJob {
    /// Renders, shapes and writes one delivery file.
    ///
    /// With `intro_loop` the file is the lead-in before the loop region followed by exactly one
    /// cycle of it, captured warm (see [`RenderJob::render_audition`]), and the loop points are
    /// written into it for the formats that carry them. A project with no loop region holding
    /// its music is refused rather than written as a file that claims to loop and does not.
    pub fn render_delivery(
        &mut self,
        path: &Path,
        settings: &AudioExportSettings,
        options: &OfflineOptions,
        shaping: &DeliveryShaping,
        intro_loop: bool,
        progress: &mut RenderProgress<'_>,
    ) -> Result<DeliveredFile, SessionError> {
        let rate = options.sample_rate.unwrap_or(self.project().sample_rate);
        let (audio, loop_start) = progress.within(0.0, 0.9, |progress| {
            if intro_loop {
                let (audio, start) = self.render_intro_loop(rate, progress)?;
                Ok::<_, SessionError>((audio, Some(start)))
            } else {
                Ok((self.render(options, progress)?, None))
            }
        })?;
        let file = progress.within(0.9, 0.1, |progress| {
            write_delivered(path, audio, settings, shaping, loop_start, None, progress)
        })?;
        progress.report(1.0);
        Ok(file)
    }

    /// The lead-in before the cycle region followed by exactly one warm cycle of it, at `rate`,
    /// and the frame the loop starts at (see [`RenderJob::render_audition`]).
    ///
    /// A project with no loop region holding its music is refused rather than rendered as a file
    /// that claims to loop and does not.
    pub fn render_intro_loop(
        &mut self,
        rate: f64,
        progress: &mut RenderProgress<'_>,
    ) -> Result<(AudioBuffer, u64), SessionError> {
        match self.render_audition(rate, false, progress)? {
            (audio, Some(start)) => Ok((audio, (start * rate).round() as u64)),
            (_, None) => Err(SessionError::RenderSource(
                "an intro-and-loop export needs looping on and a cycle region that holds the music"
                    .into(),
            )),
        }
    }

    /// The sections of the structure lane as files to render: each section's label, the file
    /// name it is written under in `format`, and the options that render exactly it.
    ///
    /// Each section runs from its start to the next section's, without the effect tail that
    /// would run into its neighbour; the last one keeps its tail. Files are named by label,
    /// numbered when a label repeats, and never collide.
    pub fn section_cuts(
        &self,
        options: &OfflineOptions,
        format: auris_io::AudioExportFormat,
    ) -> Result<Vec<SectionCut>, SessionError> {
        let project = self.project();
        let rate = options.sample_rate.unwrap_or(project.sample_rate);
        let spans = section_files(project, format);
        if spans.is_empty() {
            return Err(SessionError::RenderSource(
                "the project has no sections to export; mark them on the structure lane".into(),
            ));
        }
        let count = spans.len();
        Ok(spans
            .into_iter()
            .enumerate()
            .map(|(index, (span, file_name))| {
                let to_frames = |tick: Ticks| project.tempo_map.ticks_to_samples(tick, rate).raw();
                SectionCut {
                    label: span.label,
                    file_name,
                    options: OfflineOptions {
                        include_tail: index + 1 == count,
                        sample_rate: Some(rate),
                        ..options
                            .clone()
                            .with_range(to_frames(span.start), to_frames(span.end))
                    },
                }
            })
            .collect())
    }

    /// Writes one file per section of the structure lane into `folder`, which must exist.
    ///
    /// The files are the ones [`RenderJob::section_cuts`] names. A section holding one effect
    /// with a gap after it is the intended layout, and `trim_silence` then cuts each file down to
    /// its sound.
    pub fn render_sections(
        &mut self,
        folder: &Path,
        settings: &AudioExportSettings,
        options: &OfflineOptions,
        shaping: &DeliveryShaping,
        progress: &mut RenderProgress<'_>,
    ) -> Result<Vec<DeliveredFile>, SessionError> {
        let cuts = self.section_cuts(options, settings.format)?;
        let count = cuts.len();
        let mut written = Vec::with_capacity(count);
        for (index, cut) in cuts.into_iter().enumerate() {
            let share = 1.0 / count as f32;
            written.push(progress.within(index as f32 * share, share, |progress| {
                let audio =
                    progress.within(0.0, 0.9, |progress| self.render(&cut.options, progress))?;
                progress.within(0.9, 0.1, |progress| {
                    write_delivered(
                        &folder.join(&cut.file_name),
                        audio,
                        settings,
                        shaping,
                        None,
                        Some(cut.label),
                        progress,
                    )
                })
            })?);
        }
        progress.report(1.0);
        Ok(written)
    }
}

fn write_delivered(
    path: &Path,
    audio: AudioBuffer,
    settings: &AudioExportSettings,
    shaping: &DeliveryShaping,
    loop_start: Option<u64>,
    section: Option<String>,
    progress: &mut RenderProgress<'_>,
) -> Result<DeliveredFile, SessionError> {
    let rate = audio.sample_rate();
    let (audio, report) =
        shape_delivery(audio, shaping, loop_start).map_err(SessionError::RenderSource)?;
    let frames = audio.frame_count() as u64;
    let settings = AudioExportSettings {
        sample_rate: rate.round().max(1.0) as u32,
        loop_points: loop_start.map(|start| LoopPoints { start, end: frames }),
        ..*settings
    };
    write_audio_with_progress(path, &audio, &settings, &mut |fraction| {
        progress.report(fraction);
        !progress.is_cancelled()
    })?;
    Ok(DeliveredFile {
        path: path.to_path_buf(),
        section,
        seconds: frames as f64 / rate,
        channels: audio.channel_count(),
        loop_start_frames: loop_start,
        shaping: report,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn burst(lead: usize, sound: usize, trail: usize) -> AudioBuffer {
        let mut left = vec![0.0; lead];
        left.extend((0..sound).map(|i| (i as f32 * 0.05).sin() * 0.25));
        left.extend(std::iter::repeat_n(0.0, trail));
        let right = left.iter().map(|s| s * 0.5).collect();
        AudioBuffer::from_planar(vec![left, right], 48_000.0).unwrap()
    }

    #[test]
    fn trimming_keeps_the_sound_and_a_millisecond_before_it() {
        let shaping = DeliveryShaping {
            trim_silence: true,
            ..Default::default()
        };
        let (audio, report) = shape_delivery(burst(4_800, 2_000, 9_600), &shaping, None).unwrap();
        // The first non-zero sample is one frame in (sin 0 = 0); 48 frames of pre-roll.
        assert_eq!(report.trimmed_start_frames, 4_801 - 48);
        assert!(report.trimmed_end_frames >= 9_600);
        assert!(audio.frame_count() <= 2_000 + 48);
        assert!(audio.frame_count() > 1_900);
    }

    #[test]
    fn a_looping_file_is_not_trimmed() {
        let shaping = DeliveryShaping {
            trim_silence: true,
            ..Default::default()
        };
        let (audio, report) = shape_delivery(burst(100, 100, 100), &shaping, Some(0)).unwrap();
        assert_eq!(audio.frame_count(), 300);
        assert_eq!(report.trimmed_start_frames, 0);
    }

    #[test]
    fn mono_folds_to_the_mean_of_the_channels() {
        let shaping = DeliveryShaping {
            mono: true,
            ..Default::default()
        };
        let input = burst(0, 100, 0);
        let (audio, _) = shape_delivery(input.clone(), &shaping, None).unwrap();
        assert_eq!(audio.channel_count(), 1);
        assert!((audio.sample(0, 10) - input.sample(0, 10) * 0.75).abs() < 1e-6);
    }

    #[test]
    fn peak_normalisation_lands_on_the_target() {
        let shaping = DeliveryShaping {
            normalize: Some(Normalize::Peak { dbfs: -1.0 }),
            ..Default::default()
        };
        let (_, report) = shape_delivery(burst(0, 4_000, 0), &shaping, None).unwrap();
        assert!((report.peak_db + 1.0).abs() < 0.01, "{}", report.peak_db);
    }

    #[test]
    fn loudness_normalisation_reaches_the_target_or_stops_at_the_ceiling() {
        let tone = |amplitude: f32| {
            let samples: Vec<f32> = (0..48_000)
                .map(|i| (std::f32::consts::TAU * 1_000.0 * i as f32 / 48_000.0).sin() * amplitude)
                .collect();
            AudioBuffer::from_planar(vec![samples.clone(), samples], 48_000.0).unwrap()
        };
        let quiet_target = DeliveryShaping {
            normalize: Some(Normalize::Loudness { lufs: -20.0 }),
            ..Default::default()
        };
        let (_, report) = shape_delivery(tone(0.05), &quiet_target, None).unwrap();
        assert!(!report.ceiling_limited);
        let lufs = report.loudness_lufs.unwrap();
        assert!((lufs + 20.0).abs() < 0.1, "{lufs}");

        let too_loud = DeliveryShaping {
            normalize: Some(Normalize::Loudness { lufs: 0.0 }),
            ..Default::default()
        };
        let (_, report) = shape_delivery(tone(0.05), &too_loud, None).unwrap();
        assert!(report.ceiling_limited);
        assert!(
            report.peak_db <= TRUE_PEAK_CEILING_DB + 0.01,
            "{}",
            report.peak_db
        );
    }

    #[test]
    fn loudness_of_a_blip_is_refused_and_silence_is_never_normalised() {
        let loudness = DeliveryShaping {
            normalize: Some(Normalize::Loudness { lufs: -16.0 }),
            ..Default::default()
        };
        let error = shape_delivery(burst(0, 4_000, 0), &loudness, None).unwrap_err();
        assert!(error.contains("peak"), "{error}");
        let peak = DeliveryShaping {
            normalize: Some(Normalize::Peak { dbfs: -1.0 }),
            ..Default::default()
        };
        assert!(shape_delivery(burst(10, 0, 10), &peak, None).is_err());
    }

    #[test]
    fn repeated_section_labels_are_numbered_and_only_the_last_keeps_its_tail() {
        let mut session = crate::Session::new(crate::SessionOptions::headless()).unwrap();
        let track = session
            .add_instrument_track("Cues", "auris.synth.chiptune")
            .unwrap();
        session
            .add_midi_clip(track, "Cues", Ticks::ZERO, Ticks::from_beats(12.0))
            .unwrap();
        session.set_section(Ticks::ZERO, Some("Laser".into()));
        session.set_section(Ticks::from_beats(4.0), Some("Coin".into()));
        session.set_section(Ticks::from_beats(8.0), Some("Laser".into()));
        let job = session.render_job();
        let cuts = job
            .section_cuts(&OfflineOptions::default(), auris_io::AudioExportFormat::Ogg)
            .unwrap();
        let names: Vec<_> = cuts.iter().map(|cut| cut.file_name.as_str()).collect();
        assert_eq!(names, ["Laser 1.ogg", "Coin.ogg", "Laser 2.ogg"]);
        let tails: Vec<_> = cuts.iter().map(|cut| cut.options.include_tail).collect();
        assert_eq!(tails, [false, false, true]);
        assert_eq!(
            cuts[0].options.end_frames,
            Some(cuts[1].options.start_frames)
        );
    }
}
