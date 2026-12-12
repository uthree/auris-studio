//! Attenuation before delivery encoding, measured from the captured waveform.

use super::*;
use auris_core::param::{db_to_gain, gain_to_db};
use auris_gpu::analysis::analyze_loudness_cpu;

/// How many times a lossy file is encoded again, each time a little quieter, when its decoded
/// true peak lands over the ceiling. The codec's overshoot is not known before encoding.
const LOSSY_RETRIES: usize = 3;

/// What one delivery writes on top of the plain render: the file format, the shaping each file
/// gets, and the sections to cut the song into, one per target.
pub(super) struct Delivery<'a> {
    pub(super) settings: auris_io::AudioExportSettings,
    pub(super) shaping: &'a crate::DeliveryShaping,
    pub(super) cuts: Option<&'a [crate::SectionCut]>,
    /// Render the one target as the lead-in and one warm cycle, and write its loop points.
    pub(super) intro_loop: bool,
}

/// Render each source once, shape it, then encode all files under the ceiling.
///
/// Files share one measured attenuation, so stems and sections keep their balance, unless
/// shaping normalises each file to its own level; then each is held to the ceiling alone.
pub(super) fn stage(
    job: &mut crate::RenderJob,
    targets: Vec<(PathBuf, Option<TrackId>)>,
    options: &OfflineOptions,
    delivery: Delivery<'_>,
    ceiling_db: f32,
    cancelled: &AtomicBool,
) -> Result<Vec<StagedAudio>, String> {
    let check = || {
        if cancelled.load(Ordering::Relaxed) {
            Err("File operation cancelled".to_string())
        } else {
            Ok(())
        }
    };
    let shaped = *delivery.shaping != crate::DeliveryShaping::default();
    let mut captures = Vec::with_capacity(targets.len());
    let mut shared_peak = 0.0f32;
    for (index, (path, track)) in targets.into_iter().enumerate() {
        check()?;
        let cut = delivery.cuts.map(|cuts| &cuts[index]);
        let mut progress = RenderProgress::default().cancelled_by(cancelled);
        let (audio, loop_start) = if delivery.intro_loop {
            let rate = options.sample_rate.unwrap_or(job.project().sample_rate);
            let (audio, start) = job
                .render_intro_loop(rate, &mut progress)
                .map_err(|e| e.to_string())?;
            (audio, Some(start))
        } else {
            let audio = job
                .render_target(
                    track,
                    cut.map_or(options, |cut| &cut.options),
                    &mut progress,
                )
                .map_err(|e| e.to_string())?;
            (audio, None)
        };
        check()?;
        if audio
            .iter_channels()
            .flatten()
            .any(|sample| !sample.is_finite())
        {
            return Err("Rendered audio contains non-finite samples".into());
        }
        let source_true_peak_db = analyze_loudness_cpu(&audio).true_peak_db();
        let (audio, report) = if shaped {
            let (audio, report) =
                crate::delivery::shape_delivery(audio, delivery.shaping, loop_start)
                    .map_err(|error| format!("{}: {error}", path.display()))?;
            (audio, Some(report))
        } else {
            (audio, None)
        };
        let peak = analyze_loudness_cpu(&audio).true_peak_estimate;
        shared_peak = shared_peak.max(peak);
        // Preserve over-range floats, not already clipped PCM. Private stages avoid
        // rerendering stateful plugins and keep only one duration-sized buffer in memory.
        let float_settings = WavExportSettings {
            bit_depth: WavBitDepth::Float32,
            sample_rate: audio.sample_rate().round() as u32,
            dither: false,
        };
        let mut writer = auris_io::AudioExportWriter::create(
            &path,
            audio.channel_count(),
            audio.frame_count(),
            &float_settings.into(),
        )
        .map_err(|e| e.to_string())?;
        writer.write(&audio).map_err(|e| e.to_string())?;
        check()?;
        captures.push(Capture {
            path,
            captured: writer.finish_staged().map_err(|e| e.to_string())?,
            source_true_peak_db,
            peak,
            section: cut.map(|cut| cut.label.clone()),
            shaping: report,
            loop_start,
        });
    }
    let settings = delivery.settings;
    let step = if settings.format.is_lossy() {
        1.0 / 32768.0
    } else {
        match settings.bit_depth {
            WavBitDepth::Int16 => 1.0 / 32768.0,
            WavBitDepth::Int24 => 1.0 / 8388608.0,
            WavBitDepth::Float32 => f32::EPSILON,
        }
    };
    // Reserve a few encoding steps for quantization/dither, float multiplication
    // and the true-peak interpolator's signed weights. This is not a limiter.
    let ceiling = db_to_gain(ceiling_db) - 4.0 * step.max(f32::EPSILON);
    let gain_under = |peak: f32| if peak > ceiling { ceiling / peak } else { 1.0 };
    let per_file = delivery.shaping.normalize.is_some();
    let mut staged = Vec::with_capacity(captures.len());
    for capture in captures {
        check()?;
        let source = auris_io::decode_audio_file(capture.captured.staged_path())
            .map_err(|e| e.to_string())?
            .buffer;
        let source_inspection =
            Some(crate::inspect_export(capture.captured.staged_path()).map_err(|e| e.to_string())?);
        let mut gain = gain_under(if per_file { capture.peak } else { shared_peak });
        let mut attempt = 0;
        let (encoded, inspection) = loop {
            check()?;
            let mut audio = source.clone();
            audio.apply_gain(gain);
            let settings = auris_io::AudioExportSettings {
                sample_rate: audio.sample_rate().round() as u32,
                loop_points: capture.loop_start.map(|start| auris_io::LoopPoints {
                    start,
                    end: audio.frame_count() as u64,
                }),
                ..settings
            };
            let mut writer = auris_io::AudioExportWriter::create(
                &capture.path,
                audio.channel_count(),
                audio.frame_count(),
                &settings,
            )
            .map_err(|e| e.to_string())?;
            writer.write(&audio).map_err(|e| e.to_string())?;
            let encoded = writer.finish_staged().map_err(|e| e.to_string())?;
            drop(audio);
            check()?;
            let inspection =
                crate::inspect_export(encoded.staged_path()).map_err(|e| e.to_string())?;
            let over = inspection.true_peak_db > ceiling_db || inspection.full_scale_samples != 0;
            if !over {
                break (encoded, inspection);
            }
            if !settings.format.is_lossy() || attempt == LOSSY_RETRIES {
                return Err(
                    "Encoded delivery exceeds its peak ceiling; no files were published".into(),
                );
            }
            attempt += 1;
            gain *= db_to_gain(-((inspection.true_peak_db - ceiling_db).max(0.0) + 0.1));
        };
        check()?;
        staged.push(StagedAudio {
            path: capture.path,
            encoded,
            inspection,
            source_true_peak_db: capture.source_true_peak_db,
            attenuation_db: gain_to_db(gain),
            ceiling_db,
            source_inspection,
            section: capture.section,
            shaping: capture.shaping,
            loop_start_frames: capture.loop_start,
        });
    }
    Ok(staged)
}

/// One rendered and shaped file waiting for its gain.
struct Capture {
    path: PathBuf,
    captured: auris_io::StagedAudioExport,
    source_true_peak_db: f32,
    /// True peak after shaping, linear.
    peak: f32,
    section: Option<String>,
    shaping: Option<crate::ShapingReport>,
    /// The frame the file loops back to, for an intro-and-loop file.
    loop_start: Option<u64>,
}
