//! Per-track mix balance, spectral profile, stereo spread and masking diagnostics.
//!
//! Designed so both text-only and audio-capable agents can see concrete acoustic balance facts
//! — which backing track masks the vocal in 1–4 kHz, which tracks pile up in 150–400 Hz mud or
//! 2–5 kHz harshness, whether harmonic parts are crowded in the center, and whether the chorus
//! actually hits louder than the verse — in a single read-only call.

use std::sync::atomic::{AtomicBool, Ordering};

use auris_core::project::{Project, Track, TrackId};
use auris_core::time::Ticks;
use auris_engine::{OfflineOptions, RenderProgress};
use serde::Serialize;

use crate::audio_metrics::{AudioMetrics, SpectralBands, analyze_audio_metrics};
use crate::session::melody_shape::is_chorus;
use crate::{RenderJob, Session};

/// Render rate for balance analysis: Nyquist 12 kHz covers sub through brilliance at half the
/// render cost of 48 kHz.
pub const MIX_BALANCE_RATE: f64 = 24_000.0;
/// Maximum length of each measured region, in seconds, keeping a multi-track pass fast.
pub const MAX_SECONDS: f64 = 30.0;
/// Maximum active source tracks rendered individually per call.
pub const MAX_TRACKS: usize = 16;

/// What one `mix_balance` call inspects.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MixBalanceRequest {
    /// Primary section label (omit to auto-select a chorus, drop or main section).
    pub section: Option<String>,
    /// Occurrence of `section`, from 1.
    pub instance: Option<usize>,
    /// Explicit 1-based start bar (supplied with `bars`).
    pub start_bar: Option<u32>,
    /// Explicit bar count (1..32).
    pub bars: Option<u32>,
    /// Optional second section label to compare loudness and spectrum against (e.g. Verse).
    pub compare_section: Option<String>,
    /// Optional explicit foreground track IDs; inferred from singers/lead tracks when empty.
    pub foreground_tracks: Vec<u64>,
}

#[derive(Clone, Debug)]
struct RegionSpan {
    label: Option<String>,
    start_bar: u32,
    bars: u32,
    start_seconds: f64,
    seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum TrackRole {
    Foreground,
    Drums,
    Bass,
    Backing,
}

#[derive(Clone, Debug)]
struct ActiveTrack {
    id: TrackId,
    name: String,
    role: TrackRole,
}

/// Prepared snapshot ready to render and analyze off the UI thread.
pub struct MixBalanceJob {
    revision: u64,
    render: RenderJob,
    primary: RegionSpan,
    comparison: Option<RegionSpan>,
    tracks: Vec<ActiveTrack>,
}

/// Per-track balance measurement in the primary region.
#[derive(Clone, Debug, Serialize)]
pub struct TrackBalance {
    /// Stable track ID.
    pub track: u64,
    /// Track name.
    pub name: String,
    /// Inferred or declared role (`foreground`, `drums`, `bass`, `backing`).
    pub role: &'static str,
    /// Track RMS in dBFS through its inserts, fader, pan and bus sends.
    pub rms_dbfs: f64,
    /// Difference from the loudest foreground track's RMS, when a foreground sounds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relative_to_foreground_db: Option<f64>,
    /// Absolute RMS in the 1–4 kHz presence/intelligibility band (dBFS).
    pub presence_1k_4k_dbfs: f64,
    /// Absolute RMS in the 150–400 Hz low-mid mud band (dBFS).
    pub low_mid_150_400_dbfs: f64,
    /// Absolute RMS in the 2–5 kHz upper-mid harshness band (dBFS).
    pub upper_mid_2k_5k_dbfs: f64,
    /// Measured stereo L/R balance (`-1` left, `0` center, `+1` right).
    pub pan_balance: f64,
    /// Measured side-to-mid ratio in dB (`-120` mono, `0` wide).
    pub stereo_width_db: f64,
}

/// Full-mix acoustic summary for one measured region.
#[derive(Clone, Debug, Serialize)]
pub struct MixSummary {
    /// Section label, if named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// 1-based start bar.
    pub start_bar: u32,
    /// Bars measured.
    pub bars: u32,
    /// Duration measured, in seconds.
    pub seconds: f64,
    /// Peak sample level in dBFS.
    pub peak_dbfs: Option<f64>,
    /// Full-band RMS in dBFS.
    pub rms_dbfs: Option<f64>,
    /// Crest factor (`peak - rms`) in dB.
    pub crest_factor_db: Option<f64>,
    /// Stereo L/R correlation (`-1..1`).
    pub stereo_correlation: Option<f64>,
    /// Stereo side-to-mid width in dB.
    pub stereo_width_db: Option<f64>,
    /// Measured L/R pan balance (`-1..1`).
    pub pan_balance: Option<f64>,
    /// Relative 6-band spectral profile (dB relative to full-band RMS).
    pub bands: Option<SpectralBands>,
}

/// Comparison between the primary section and a secondary section (such as Chorus vs Verse).
#[derive(Clone, Debug, Serialize)]
pub struct SectionComparison {
    /// Comparison section label.
    pub section: String,
    /// 1-based start bar.
    pub start_bar: u32,
    /// Bars measured.
    pub bars: u32,
    /// Full-band RMS in dBFS.
    pub rms_dbfs: Option<f64>,
    /// Primary section RMS minus comparison section RMS, in dB.
    pub primary_minus_comparison_db: Option<f64>,
    /// Relative 6-band spectral profile of the comparison section.
    pub bands: Option<SpectralBands>,
}

/// Complete mix-balance report. `warnings` is serialized first so it is never truncated behind
/// per-track details.
#[derive(Clone, Debug, Serialize)]
pub struct MixBalanceReport {
    /// Actionable acoustic findings (masking, harshness, low-mid mud, stereo crowding, flat contrast).
    pub warnings: Vec<String>,
    /// Document revision captured before rendering.
    pub revision: u64,
    /// Full-mix measurements of the primary region.
    pub mix: MixSummary,
    /// Active source tracks sorted loudest first.
    pub tracks: Vec<TrackBalance>,
    /// Optional section comparison (e.g. Chorus vs Verse).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comparison: Option<SectionComparison>,
    /// Clarifies scope so models never present measurements as subjective listening.
    pub note: &'static str,
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

// A drop is a mix target, but does not need the melodic lift of a sung chorus.
fn is_mix_peak(label: &str) -> bool {
    let name = label.trim_end_matches(|c: char| {
        c.is_ascii_digit() || c.is_whitespace() || matches!(c, '-' | '_')
    });
    is_chorus(label) || name.eq_ignore_ascii_case("drop") || name == "ドロップ"
}

fn is_verse_like(label: &str) -> bool {
    let lower = label.to_lowercase();
    !is_chorus(label)
        && (lower.contains("verse")
            || lower.contains("aメロ")
            || lower.contains("ａメロ")
            || lower.contains("bメロ")
            || lower.contains("pre")
            || lower.contains("bridge"))
}

fn is_frame_label(label: &str) -> bool {
    let lower = label.to_lowercase();
    lower.contains("intro")
        || lower.contains("outro")
        || lower.contains("イントロ")
        || lower.contains("アウトロ")
}

fn clamp_region(
    project: &Project,
    label: Option<String>,
    start: Ticks,
    end: Ticks,
) -> Result<RegionSpan, String> {
    let start_s = project.tempo_map.ticks_to_seconds(start).0;
    let raw_end_s = project.tempo_map.ticks_to_seconds(end).0;
    let duration = (raw_end_s - start_s).min(MAX_SECONDS);
    if !duration.is_finite() || duration <= 0.0 {
        return Err("The requested range is empty".into());
    }
    let clamped_end = if raw_end_s - start_s > MAX_SECONDS {
        project
            .tempo_map
            .seconds_to_ticks(auris_core::time::Seconds(start_s + MAX_SECONDS))
    } else {
        end
    };
    let start_bar = project.signatures.bar_beat_at(start).0;
    let end_bar = project
        .signatures
        .bar_beat_at(Ticks(clamped_end.raw().saturating_sub(1)).max(start))
        .0
        + 1;
    Ok(RegionSpan {
        label,
        start_bar,
        bars: end_bar.saturating_sub(start_bar).max(1),
        start_seconds: start_s,
        seconds: round1(duration),
    })
}

fn infer_role(track: &Track, foreground_ids: &[u64], has_singer: bool) -> TrackRole {
    if foreground_ids.contains(&track.id.0) {
        return TrackRole::Foreground;
    }
    if track.kind.is_drum()
        || track
            .kind
            .as_instrument()
            .is_some_and(|i| auris_synth::is_drum_kit(&i.instrument_id))
    {
        return TrackRole::Drums;
    }
    if foreground_ids.is_empty() {
        if track.kind.as_singer().is_some() {
            return TrackRole::Foreground;
        }
        if !has_singer {
            let lower = track.name.to_lowercase();
            if lower.contains("lead")
                || lower.contains("melody")
                || lower.contains("vocal")
                || lower.contains("主旋律")
                || lower.contains("メロ")
                || lower.contains("リード")
            {
                return TrackRole::Foreground;
            }
        }
    }
    let lower = track.name.to_lowercase();
    if lower.contains("bass") || lower.contains("ベース") || lower.contains("sub") {
        return TrackRole::Bass;
    }
    if let Some(clips) = track.kind.note_clips() {
        let mut count = 0usize;
        let mut sum = 0u64;
        for clip in clips.iter().filter(|c| !c.muted) {
            for note in clip.playable_notes() {
                sum += u64::from(note.pitch);
                count += 1;
            }
        }
        if count >= 8 && (sum as f64 / count as f64) < 46.0 {
            return TrackRole::Bass;
        }
    }
    TrackRole::Backing
}

fn role_label(role: TrackRole) -> &'static str {
    match role {
        TrackRole::Foreground => "foreground",
        TrackRole::Drums => "drums",
        TrackRole::Bass => "bass",
        TrackRole::Backing => "backing",
    }
}

fn track_has_content_in(track: &Track, start: Ticks, end: Ticks) -> bool {
    if track.mixer.mute || track.kind.is_bus() {
        return false;
    }
    if let Some(clips) = track.kind.note_clips() {
        return clips
            .iter()
            .any(|c| !c.muted && c.start < end && c.end() > start && !c.notes.is_empty());
    }
    if let Some(audio) = track.kind.as_audio() {
        return audio
            .clips
            .iter()
            .any(|c| !c.muted && c.start < end && c.length_frames > 0);
    }
    false
}

impl Session {
    /// Snapshots the document to measure full-mix spectrum/stereo and per-track balance/masking.
    pub fn mix_balance_job(
        &mut self,
        request: &MixBalanceRequest,
    ) -> Result<MixBalanceJob, String> {
        let project = self.project();
        let song_end = project.end_tick();
        if song_end <= Ticks::ZERO {
            return Err("The song is empty; nothing to analyze".into());
        }
        for &id in &request.foreground_tracks {
            if project.track(TrackId(id)).is_none() {
                return Err(format!("Unknown foreground track ID {id}"));
            }
        }

        let spans = project.sections.spans_in(Ticks::ZERO, song_end);
        let auto_mode =
            request.section.is_none() && request.start_bar.is_none() && request.bars.is_none();

        let (primary_start, primary_end, primary) = if auto_mode {
            let chosen = spans
                .iter()
                .find(|s| is_mix_peak(&s.label))
                .or_else(|| spans.iter().find(|s| !is_frame_label(&s.label)))
                .or_else(|| spans.first());
            match chosen {
                Some(span) => (
                    span.start,
                    span.end,
                    clamp_region(project, Some(span.label.clone()), span.start, span.end)?,
                ),
                None => (
                    Ticks::ZERO,
                    song_end,
                    clamp_region(project, None, Ticks::ZERO, song_end)?,
                ),
            }
        } else {
            let regions = crate::modulation::select_regions(
                project,
                &crate::modulation::RegionQuery {
                    section: request.section.as_deref(),
                    instance: request.instance.or(request.section.as_ref().map(|_| 1)),
                    start_bar: request.start_bar,
                    bars: request.bars,
                    each_section: false,
                    max_bars: 32,
                },
            )?;
            let region = regions.into_iter().next().ok_or("Nothing to analyze")?;
            (
                region.start,
                region.end,
                clamp_region(project, region.section, region.start, region.end)?,
            )
        };

        let comparison = if let Some(label) = request.compare_section.as_deref() {
            let regions = crate::modulation::select_regions(
                project,
                &crate::modulation::RegionQuery {
                    section: Some(label),
                    instance: Some(1),
                    start_bar: None,
                    bars: None,
                    each_section: false,
                    max_bars: 32,
                },
            )?;
            let region = regions
                .into_iter()
                .next()
                .ok_or("Comparison section not found")?;
            Some(clamp_region(
                project,
                region.section,
                region.start,
                region.end,
            )?)
        } else if auto_mode && primary.label.as_deref().is_some_and(is_mix_peak) {
            spans
                .iter()
                .find(|s| is_verse_like(&s.label))
                .and_then(|s| clamp_region(project, Some(s.label.clone()), s.start, s.end).ok())
        } else {
            None
        };

        let has_singer = project
            .tracks
            .iter()
            .any(|t| !t.mixer.mute && t.kind.as_singer().is_some());
        let tracks: Vec<ActiveTrack> = project
            .tracks
            .iter()
            .filter(|t| track_has_content_in(t, primary_start, primary_end))
            .take(MAX_TRACKS)
            .map(|t| ActiveTrack {
                id: t.id,
                name: t.name.clone(),
                role: infer_role(t, &request.foreground_tracks, has_singer),
            })
            .collect();

        Ok(MixBalanceJob {
            revision: self.revision(),
            render: self.render_job_at(Some(MIX_BALANCE_RATE)),
            primary,
            comparison,
            tracks,
        })
    }
}

impl MixBalanceJob {
    /// Renders the mix and active source tracks off the UI thread and builds the balance report.
    pub fn run(mut self, cancel: &AtomicBool) -> Result<MixBalanceReport, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("Mix balance analysis cancelled".into());
        }
        self.render.validate_complete().map_err(|e| e.to_string())?;

        let primary_opts = OfflineOptions {
            start_frames: (self.primary.start_seconds * MIX_BALANCE_RATE).round() as u64,
            end_frames: Some(
                ((self.primary.start_seconds + self.primary.seconds) * MIX_BALANCE_RATE).round()
                    as u64,
            ),
            sample_rate: Some(MIX_BALANCE_RATE),
            include_tail: false,
            ..Default::default()
        };
        let mix_audio = self
            .render
            .render(
                &primary_opts,
                &mut RenderProgress::default().cancelled_by(cancel),
            )
            .map_err(|e| e.to_string())?;
        let mix_metrics = analyze_audio_metrics(&mix_audio, cancel)?;

        let mut measured: Vec<(ActiveTrack, AudioMetrics)> = Vec::with_capacity(self.tracks.len());
        for track in &self.tracks {
            if cancel.load(Ordering::Relaxed) {
                return Err("Mix balance analysis cancelled".into());
            }
            let audio = self
                .render
                .render_tracks(
                    Some(&[track.id]),
                    &primary_opts,
                    &mut RenderProgress::default().cancelled_by(cancel),
                )
                .map_err(|e| e.to_string())?;
            let metrics = analyze_audio_metrics(&audio, cancel)?;
            if metrics.rms_dbfs.is_some_and(|rms| rms > -70.0) {
                measured.push((track.clone(), metrics));
            }
        }

        // Loudest foreground track establishes the reference for relative balance and masking.
        let fg_ref = measured
            .iter()
            .filter(|(t, _)| t.role == TrackRole::Foreground)
            .max_by(|a, b| {
                a.1.rms_dbfs
                    .unwrap_or(-120.0)
                    .total_cmp(&b.1.rms_dbfs.unwrap_or(-120.0))
            });
        let fg_rms = fg_ref.and_then(|(_, m)| m.rms_dbfs);

        let mut track_rows: Vec<TrackBalance> = measured
            .iter()
            .map(|(t, m)| {
                let rms = m.rms_dbfs.unwrap_or(-120.0);
                let diag = m.diagnostic.as_ref();
                TrackBalance {
                    track: t.id.0,
                    name: t.name.clone(),
                    role: role_label(t.role),
                    rms_dbfs: rms,
                    relative_to_foreground_db: fg_rms.map(|fg| round1(rms - fg)),
                    presence_1k_4k_dbfs: diag.map_or(-120.0, |d| d.presence_1k_4k_dbfs),
                    low_mid_150_400_dbfs: diag.map_or(-120.0, |d| d.low_mid_150_400_dbfs),
                    upper_mid_2k_5k_dbfs: diag.map_or(-120.0, |d| d.upper_mid_2k_5k_dbfs),
                    pan_balance: m.pan_balance.unwrap_or(0.0),
                    stereo_width_db: m.stereo_width_db.unwrap_or(-120.0),
                }
            })
            .collect();
        track_rows.sort_by(|a, b| b.rms_dbfs.total_cmp(&a.rms_dbfs));

        let comparison = if let Some(comp) = &self.comparison {
            let comp_opts = OfflineOptions {
                start_frames: (comp.start_seconds * MIX_BALANCE_RATE).round() as u64,
                end_frames: Some(
                    ((comp.start_seconds + comp.seconds) * MIX_BALANCE_RATE).round() as u64,
                ),
                sample_rate: Some(MIX_BALANCE_RATE),
                include_tail: false,
                ..Default::default()
            };
            let comp_audio = self
                .render
                .render(
                    &comp_opts,
                    &mut RenderProgress::default().cancelled_by(cancel),
                )
                .map_err(|e| e.to_string())?;
            let comp_metrics = analyze_audio_metrics(&comp_audio, cancel)?;
            let delta = match (mix_metrics.rms_dbfs, comp_metrics.rms_dbfs) {
                (Some(p), Some(c)) => Some(round1(p - c)),
                _ => None,
            };
            Some(SectionComparison {
                section: comp.label.clone().unwrap_or_else(|| "Comparison".into()),
                start_bar: comp.start_bar,
                bars: comp.bars,
                rms_dbfs: comp_metrics.rms_dbfs,
                primary_minus_comparison_db: delta,
                bands: comp_metrics.bands,
            })
        } else {
            None
        };

        // An explicit comparison can run in either direction. Only recommend a lift
        // when the measured peak is being compared with a quieter part of the form.
        let contrast = comparison.as_ref().filter(|other| {
            self.primary.label.as_deref().is_some_and(is_mix_peak) && is_verse_like(&other.section)
        });
        let warnings = collect_warnings(&mix_metrics, &track_rows, contrast);

        Ok(MixBalanceReport {
            warnings,
            revision: self.revision,
            mix: MixSummary {
                section: self.primary.label,
                start_bar: self.primary.start_bar,
                bars: self.primary.bars,
                seconds: self.primary.seconds,
                peak_dbfs: mix_metrics.peak_dbfs,
                rms_dbfs: mix_metrics.rms_dbfs,
                crest_factor_db: mix_metrics.crest_factor_db,
                stereo_correlation: mix_metrics.stereo_correlation,
                stereo_width_db: mix_metrics.stereo_width_db,
                pan_balance: mix_metrics.pan_balance,
                bands: mix_metrics.bands,
            },
            tracks: track_rows,
            comparison,
            note: "Objective measurements of rendered stems and mix, not listening preference. Use warnings to target EQ, faders, panning and section dynamics, then run normalize_mix.",
        })
    }
}

fn collect_warnings(
    mix: &AudioMetrics,
    tracks: &[TrackBalance],
    comparison: Option<&SectionComparison>,
) -> Vec<String> {
    let mut warnings = Vec::new();

    // 1. Foreground vs backing presence-band masking (1-4 kHz) & level balance.
    if let Some(fg) = tracks.iter().find(|t| t.role == "foreground") {
        for other in tracks.iter().filter(|t| t.role == "backing") {
            let presence_diff = other.presence_1k_4k_dbfs - fg.presence_1k_4k_dbfs;
            let pan_gap = (other.pan_balance - fg.pan_balance).abs();
            let centered_clash = presence_diff >= -2.0 && pan_gap < 0.35;
            let overpowering_clash = presence_diff >= 2.0;
            if (centered_clash || overpowering_clash) && other.presence_1k_4k_dbfs > -45.0 {
                warnings.push(format!(
                    "Masking: {} (track {}) competes with {} (track {}) in 1–4 kHz ({:+.1} dB, pan {:+.2} vs {:+.2}); cut 1.5–3.5 kHz with EQ, trim its fader, or pan backing away from center",
                    other.name, other.track, fg.name, fg.track, presence_diff, other.pan_balance, fg.pan_balance
                ));
            }
            if other.rms_dbfs > -65.0 && fg.rms_dbfs - other.rms_dbfs >= 16.0 {
                warnings.push(format!(
                    "Nearly inaudible backing: {} (track {}) sits {:.1} dB below {} (track {}) in this section; raise its fader or trim louder parts if it should be heard",
                    other.name,
                    other.track,
                    fg.rms_dbfs - other.rms_dbfs,
                    fg.name,
                    fg.track
                ));
            }
        }
        if let Some(mix_rms) = mix.rms_dbfs {
            let fg_below_mix = mix_rms - fg.rms_dbfs;
            if fg_below_mix > 7.5 && tracks.len() >= 2 {
                warnings.push(format!(
                    "Buried foreground: {} (track {}) sits {:.1} dB below the full mix; raise its fader or lower competing backing tracks",
                    fg.name, fg.track, fg_below_mix
                ));
            }
        }
        if let Some(loudest_backing) = tracks.iter().find(|t| t.role != "foreground") {
            let gap = fg.rms_dbfs - loudest_backing.rms_dbfs;
            if gap > 8.0 {
                warnings.push(format!(
                    "Detached foreground: {} (track {}) sits {:.1} dB above the loudest backing track ({}); raise the backing or trim the foreground and blend with shared reverb/delay",
                    fg.name, fg.track, gap, loudest_backing.name
                ));
            }
        }
    }

    // 2. Upper-mid harshness (2-5 kHz) and low-mid mud (150-400 Hz).
    if let Some(bands) = &mix.bands {
        if bands.upper_mid_2k_5k_db > -5.5 {
            let mut offenders: Vec<&TrackBalance> = tracks
                .iter()
                .filter(|t| t.upper_mid_2k_5k_dbfs > -40.0)
                .collect();
            offenders.sort_by(|a, b| b.upper_mid_2k_5k_dbfs.total_cmp(&a.upper_mid_2k_5k_dbfs));
            let names: Vec<String> = offenders
                .iter()
                .take(2)
                .map(|t| format!("{} (track {})", t.name, t.track))
                .collect();
            let blame = if names.is_empty() {
                String::new()
            } else {
                format!("; top contributors: {}", names.join(", "))
            };
            warnings.push(format!(
                "Upper-mid harshness: 2–5 kHz sits at {:.1} dB relative to full-band RMS{blame}; tame 2.5–4.5 kHz with EQ or softer amp drive/cabinet",
                bands.upper_mid_2k_5k_db
            ));
        }

        let mut low_mid_warned = false;
        if bands.low_mid_250_500_db > bands.mid_500_2k_db + 5.0 && bands.low_mid_250_500_db > -6.5 {
            let mut muddy: Vec<&TrackBalance> = tracks
                .iter()
                .filter(|t| t.role == "backing" && t.low_mid_150_400_dbfs > -40.0)
                .collect();
            muddy.sort_by(|a, b| b.low_mid_150_400_dbfs.total_cmp(&a.low_mid_150_400_dbfs));
            let names: Vec<String> = muddy
                .iter()
                .take(2)
                .map(|t| format!("{} (track {})", t.name, t.track))
                .collect();
            let blame = if names.is_empty() {
                String::new()
            } else {
                format!("; high-pass or cut 200–350 Hz on {}", names.join(", "))
            };
            warnings.push(format!(
                "Low-mid buildup: 250–500 Hz ({:.1} dB) exceeds 500–2000 Hz ({:.1} dB) by {:.1} dB{blame}",
                bands.low_mid_250_500_db,
                bands.mid_500_2k_db,
                bands.low_mid_250_500_db - bands.mid_500_2k_db
            ));
            low_mid_warned = true;
        }
        if !low_mid_warned
            && let Some(bass) = tracks.iter().find(|t| t.role == "bass")
            && let Some(mix_rms) = mix.rms_dbfs
        {
            let mut muddy: Vec<&TrackBalance> = tracks
                .iter()
                .filter(|t| {
                    t.role == "backing"
                        && t.low_mid_150_400_dbfs >= mix_rms - 6.0
                        && t.low_mid_150_400_dbfs >= bass.low_mid_150_400_dbfs + 2.5
                })
                .collect();
            muddy.sort_by(|a, b| b.low_mid_150_400_dbfs.total_cmp(&a.low_mid_150_400_dbfs));
            if let Some(top) = muddy.first() {
                warnings.push(format!(
                    "Low-mid masking: {} (track {}) is {:.1} dB louder than {} (track {}) in 150–400 Hz ({:.1} vs {:.1} dBFS); high-pass at 100–140 Hz or cut 200–350 Hz on {}",
                    top.name,
                    top.track,
                    top.low_mid_150_400_dbfs - bass.low_mid_150_400_dbfs,
                    bass.name,
                    bass.track,
                    top.low_mid_150_400_dbfs,
                    bass.low_mid_150_400_dbfs,
                    top.name
                ));
            }
        }
    }

    // 3. Stereo crowding: multiple harmonic/melodic backing tracks piled in the center.
    let centered_backing: Vec<&TrackBalance> = tracks
        .iter()
        .filter(|t| t.role == "backing" && t.pan_balance.abs() < 0.15 && t.stereo_width_db < -12.0)
        .collect();
    if centered_backing.len() >= 3 {
        let names: Vec<String> = centered_backing
            .iter()
            .map(|t| format!("{} (track {})", t.name, t.track))
            .collect();
        warnings.push(format!(
            "Stereo crowding: {} backing tracks are centered and narrow ({}); pan complementary parts left and right to open space for the foreground",
            centered_backing.len(),
            names.join(", ")
        ));
    }

    // 4. Overall mono collapse when multiple tracks sound.
    let narrow_limit = if tracks.len() >= 4 { -14.5 } else { -18.0 };
    if tracks.len() >= 3 && mix.stereo_width_db.is_some_and(|w| w < narrow_limit) {
        warnings.push(format!(
            "Narrow stereo image: side energy is {:.1} dB below mid across {} tracks; pan backing parts or add stereo return reverb/delay",
            -mix.stereo_width_db.unwrap_or(-120.0),
            tracks.len()
        ));
    }

    // 5. Flat chorus vs verse dynamic contrast.
    if let Some(comp) = comparison
        && let Some(delta) = comp.primary_minus_comparison_db
        && delta < 0.8
    {
        warnings.push(format!(
            "Flat section dynamics: primary section is {:+.1} dB vs {}; if the arrival needs more impact, thin the backing before it or automate section gain",
            delta, comp.section
        ));
    }

    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ParamTarget, SessionOptions};
    use auris_core::project::Note;

    #[test]
    fn detects_presence_masking_and_stereo_crowding_and_clears_after_pan_and_trim() {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let lead = session.add_default_instrument_track("Lead").unwrap();
        let g1 = session.add_default_instrument_track("Guitar L").unwrap();
        let g2 = session.add_default_instrument_track("Guitar R").unwrap();
        let keys = session.add_default_instrument_track("Keys").unwrap();

        // Place notes inside the 1–4 kHz presence band (~1.3–2.1 kHz) so masking is unambiguous.
        for (track, pitch) in [(lead, 91), (g1, 89), (g2, 88), (keys, 86)] {
            session
                .set_track_instrument(track, "auris.synth.fm2")
                .unwrap();
            let clip = session
                .add_midi_clip(track, "Part", Ticks::ZERO, Ticks::QUARTER * 8)
                .unwrap();
            session
                .add_note(clip, Note::new(pitch, Ticks::ZERO, Ticks::QUARTER * 7))
                .unwrap();
        }
        // Make backing loud & centered on top of lead.
        session.set_param(ParamTarget::TrackGain(lead), -6.0);
        session.set_param(ParamTarget::TrackGain(g1), 0.0);

        let before = session
            .mix_balance_job(&MixBalanceRequest {
                start_bar: Some(1),
                bars: Some(2),
                foreground_tracks: vec![lead.0],
                ..Default::default()
            })
            .unwrap()
            .run(&AtomicBool::new(false))
            .unwrap();
        assert_eq!(before.tracks.len(), 4);
        assert!(
            before.warnings.iter().any(|w| w.starts_with("Masking:")),
            "expected masking warning: {:?}",
            before.warnings
        );
        assert!(
            before
                .warnings
                .iter()
                .any(|w| w.starts_with("Stereo crowding:")),
            "expected stereo crowding warning: {:?}",
            before.warnings
        );

        // Pan guitars wide and pull backing down relative to lead.
        session.set_param(ParamTarget::TrackPan(g1), -0.75);
        session.set_param(ParamTarget::TrackPan(g2), 0.75);
        session.set_param(ParamTarget::TrackGain(g1), -12.0);
        session.set_param(ParamTarget::TrackGain(g2), -12.0);
        session.set_param(ParamTarget::TrackGain(keys), -12.0);
        session.set_param(ParamTarget::TrackGain(lead), 0.0);

        let after = session
            .mix_balance_job(&MixBalanceRequest {
                start_bar: Some(1),
                bars: Some(2),
                foreground_tracks: vec![lead.0],
                ..Default::default()
            })
            .unwrap()
            .run(&AtomicBool::new(false))
            .unwrap();
        assert!(
            !after
                .warnings
                .iter()
                .any(|w| w.starts_with("Stereo crowding:")),
            "crowding should clear after panning: {:?}",
            after.warnings
        );
        assert!(
            !after.warnings.iter().any(|w| w.starts_with("Masking:")),
            "masking should clear after panning & trimming: {:?}",
            after.warnings
        );
    }

    #[test]
    fn auto_selects_chorus_and_verse_and_flags_flat_dynamics() {
        check_contrast("Chorus");
    }

    #[test]
    fn a_drop_is_a_mix_target_but_a_pre_drop_is_not() {
        assert!(!is_mix_peak("Pre-Drop"));
        assert!(!is_mix_peak("Backdrop"));
        assert!(is_mix_peak("ドロップ2"));
        check_contrast("Drop 1");
    }

    fn check_contrast(peak: &str) {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        session
            .agent_command(crate::live_agent::Command::EditHarmony {
                start_bar: 1,
                bars: 2,
                key: Some("C major".into()),
                clear_key: false,
                chords: None,
                clear_chords: false,
                section: Some("Verse".into()),
                clear_section: false,
            })
            .unwrap();
        session
            .agent_command(crate::live_agent::Command::EditHarmony {
                start_bar: 3,
                bars: 2,
                key: None,
                clear_key: false,
                chords: None,
                clear_chords: false,
                section: Some(peak.into()),
                clear_section: false,
            })
            .unwrap();
        let lead = session.add_default_instrument_track("Lead").unwrap();
        session
            .set_track_instrument(lead, "auris.synth.fm2")
            .unwrap();
        let clip = session
            .add_midi_clip(lead, "Line", Ticks::ZERO, Ticks::QUARTER * 16)
            .unwrap();
        for bar in 0..4 {
            session
                .add_note(
                    clip,
                    Note::new(69, Ticks::QUARTER * (bar * 4), Ticks::QUARTER * 3),
                )
                .unwrap();
        }
        let report = session
            .mix_balance_job(&MixBalanceRequest::default())
            .unwrap()
            .run(&AtomicBool::new(false))
            .unwrap();
        assert_eq!(report.mix.section.as_deref(), Some(peak));
        let comp = report
            .comparison
            .as_ref()
            .expect("auto comparison with Verse");
        assert_eq!(comp.section, "Verse");
        assert!(
            report
                .warnings
                .iter()
                .any(|w| w.starts_with("Flat section dynamics:")),
            "expected flat dynamics warning: {:?}",
            report.warnings
        );
        let reverse = session
            .mix_balance_job(&MixBalanceRequest {
                section: Some("Verse".into()),
                compare_section: Some(peak.into()),
                ..Default::default()
            })
            .unwrap()
            .run(&AtomicBool::new(false))
            .unwrap();
        assert_eq!(reverse.comparison.unwrap().section, peak);
        assert!(
            !reverse
                .warnings
                .iter()
                .any(|w| w.starts_with("Flat section dynamics:"))
        );
    }
}
