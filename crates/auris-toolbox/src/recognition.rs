//! CPU music recognition commands shared by both model frontends.

use super::*;
use auris_session::{AnalysisControl, ChordOptions, TranscribeProfile};

fn analysis_control() -> AnalysisControl {
    AnalysisControl::cancelled_by(cancellation::current().flag_handle())
}

/// Written notes or audio tracks to chromatic chord candidates and optional explicit harmony edits.
pub mod analyze_chords {
    use super::*;
    /// Wire name.
    pub const NAME: &str = "analyze_chords";
    /// Model-facing command description.
    pub const DESCRIPTION: &str = "Recognizes chords on the CPU from written note tracks or imported audio tracks (STFT chroma and bass root templates). Reports absolute-tick intervals, alternate chord symbols and unknown/silent regions. Known percussion is excluded. Apply explicitly replaces recognized harmony and clears silence while preserving unknown intervals and outside harmony; saves a checkpoint. Large results return an immutable report_id snapshot; use read_report for details instead of repeating analysis or edits.";
    /// Track selection, time range and optional acceptance.
    #[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Args {
        /// Absolute project path.
        pub project: String,
        /// Stable numeric track IDs (instrument or audio); empty selects all pitched/audio tracks.
        #[serde(default)]
        pub tracks: Vec<u64>,
        /// Nonnegative absolute start tick; defaults to zero.
        pub from_tick: Option<i64>,
        /// Exclusive absolute end tick; defaults to the project end.
        pub to_tick: Option<i64>,
        /// Positive analysis window in ticks; defaults to one quarter note (960).
        pub window_ticks: Option<i64>,
        /// Explicitly accept recognized candidates and save; false only reports.
        #[serde(default)]
        pub apply: bool,
    }
    /// Analyzes one immutable selection and optionally accepts its recognized harmony.
    pub fn run(args: &Args) -> Result<String, String> {
        let mut session = opened(&args.project)?;
        let tracks: Vec<_> = args.tracks.iter().copied().map(TrackId).collect();
        let from = Ticks(args.from_tick.unwrap_or(0));
        let to = args
            .to_tick
            .map(Ticks)
            .unwrap_or_else(|| session.project().end_tick());
        let window = Ticks(args.window_ticks.unwrap_or(Ticks::QUARTER.0));
        if from < Ticks::ZERO || to <= from || window <= Ticks::ZERO {
            return Err(
                "Use nonnegative from_tick, to_tick > from_tick and positive window_ticks".into(),
            );
        }
        let options = ChordOptions { window };
        let report = session
            .chord_analysis_job(&tracks, from, to, options)
            .and_then(|j| j.run(&analysis_control()))
            .map_err(|e| e.to_string())?;
        let response = reports::publish(&report)?;
        if args.apply {
            session
                .apply_chord_analysis(&report)
                .map_err(|e| e.to_string())?;
            save_from_tool(&mut session)?;
        }
        Ok(response)
    }
}

/// Deterministic YIN or bundled Basic Pitch ONNX transcription plus audio chroma key/chord estimation.
pub mod transcribe_audio {
    use super::*;
    /// Wire name.
    pub const NAME: &str = "transcribe_audio";
    /// Model-facing command description.
    pub const DESCRIPTION: &str = "Transcribes an imported audio clip locally on the CPU using YIN pitch tracking or the bundled Basic Pitch ONNX model, paired with STFT chroma analysis. Returns exact-octave MIDI notes in song bar/beat coordinates, pitch register summary (octave anchor), top key candidates and per-window chord/bass/chroma summaries. Choose profile 'polyphonic' for chords, two-hand piano, guitar or multi-instrument mixes (bundled Basic Pitch), 'instrument' (default) for crisp monophonic melodies, or 'voice' for sung/hummed tracks. Set apply=true to import the detected notes onto a new instrument track under the audio clip for listen overlay verification. Large results return a report_id snapshot; use read_report for details.";
    /// Audio clip selection, tuning profile and optional track import.
    #[derive(Debug, serde::Deserialize, schemars::JsonSchema)]
    #[serde(deny_unknown_fields)]
    pub struct Args {
        /// Project path or project_id from open_project/create_project.
        pub project: String,
        /// Stable numeric audio clip ID from inspect_project; omit to resolve from track or single clip.
        pub clip: Option<u64>,
        /// Stable numeric audio track ID from inspect_project; uses its first audio clip when clip is omitted.
        pub track: Option<u64>,
        /// Transcription profile: 'polyphonic' (bundled Basic Pitch ONNX for chords/mixes), 'instrument' (default, YIN monophonic) or 'voice' (YIN sung/hummed).
        pub profile: Option<TranscribeProfile>,
        /// Positive harmonic analysis window in ticks; defaults to one bar (3840 in 4/4).
        pub chord_window_ticks: Option<i64>,
        /// Import detected monophonic notes onto a new instrument track and save; false only reports.
        #[serde(default)]
        pub apply: bool,
        /// Track name used when apply=true; defaults to 'Transcribed'.
        pub name: Option<String>,
    }

    fn resolve_audio_clip(
        session: &Session,
        clip: Option<u64>,
        track: Option<u64>,
    ) -> Result<ClipId, String> {
        if let Some(id) = clip {
            return Ok(ClipId(id));
        }
        if let Some(track_id) = track {
            let found = session
                .project()
                .tracks
                .iter()
                .find(|t| t.id == TrackId(track_id))
                .ok_or_else(|| format!("Unknown track {track_id}"))?;
            let audio = found
                .kind
                .as_audio()
                .ok_or_else(|| format!("Track {track_id} is not an audio track"))?;
            return audio
                .clips
                .first()
                .map(|c| c.id)
                .ok_or_else(|| format!("Audio track {track_id} has no clips"));
        }
        let mut clips = session
            .project()
            .tracks
            .iter()
            .filter_map(|t| t.kind.as_audio())
            .flat_map(|t| t.clips.iter().map(|c| c.id));
        let first = clips
            .next()
            .ok_or_else(|| "Project has no audio clips; import_audio first".to_string())?;
        if clips.next().is_some() {
            return Err("Project has multiple audio clips; specify clip or track".into());
        }
        Ok(first)
    }

    /// Analyzes an audio clip and optionally imports its monophonic notes onto a new track.
    pub fn run(args: &Args) -> Result<String, String> {
        let mut session = opened(&args.project)?;
        let clip_id = resolve_audio_clip(&session, args.clip, args.track)?;
        let profile = args.profile.unwrap_or(TranscribeProfile::Instrument);
        let default_bar = (session.project().signatures.bar_start(2)
            - session.project().signatures.bar_start(1))
        .max(Ticks::QUARTER);
        let chord_window = Ticks(args.chord_window_ticks.unwrap_or(default_bar.raw()));
        if chord_window <= Ticks::ZERO {
            return Err("Use positive chord_window_ticks".into());
        }
        let report = session
            .audio_analysis_job(clip_id)
            .and_then(|job| job.run_transcription(profile, chord_window, &analysis_control()))
            .map_err(|e| e.to_string())?;
        let mut value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
        if args.apply {
            let name = args.name.as_deref().unwrap_or("Transcribed");
            let (new_track, new_clip) = session
                .import_audio_transcription(&report, name)
                .map_err(|e| e.to_string())?;
            save_from_tool(&mut session)?;
            if let Some(obj) = value.as_object_mut() {
                obj.insert(
                    "imported".into(),
                    serde_json::json!({
                        "track": new_track.0,
                        "clip": new_clip.0,
                        "name": name,
                    }),
                );
            }
        }
        reports::publish(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chord_report_writes_nothing_then_external_notes_are_accepted() {
        let root = std::env::temp_dir().join(format!(
            "auris-recognition-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let project = root.join("Song.auris");
        let mut s = Session::new(SessionOptions::headless()).unwrap();
        let track = s.add_default_instrument_track("Existing").unwrap();
        let clip = s
            .add_midi_clip(track, "Triad", Ticks::ZERO, Ticks::QUARTER)
            .unwrap();
        for pitch in [60, 64, 67] {
            s.add_note(clip, Note::new(pitch, Ticks::ZERO, Ticks::QUARTER))
                .unwrap();
        }
        s.save(&project).unwrap();
        let original = std::fs::read(&project).unwrap();
        let chord_args = analyze_chords::Args {
            project: project.display().to_string(),
            tracks: vec![track.0],
            from_tick: Some(13),
            to_tick: None,
            window_ticks: None,
            apply: false,
        };
        let chord_json: serde_json::Value =
            serde_json::from_str(&analyze_chords::run(&chord_args).unwrap()).unwrap();
        assert_eq!(
            chord_json["segments"][0]["reading"]["candidates"][0]["symbol"],
            "C"
        );
        assert_eq!(std::fs::read(&project).unwrap(), original);
        let accepted = crate::runtime::call_saved(
            &crate::ToolGroups::default(),
            "import_transcription",
            serde_json::json!({"project":project,"transcription":{"source":{"method":"external-fixture"},"seconds":1.0,"notes":[{"pitch":69,"start":0.2,"end":0.8,"strength":0.7}]},"at_tick":7680}),
        )
        .unwrap();
        let accepted: serde_json::Value = serde_json::from_str(&accepted).unwrap();
        assert_eq!(accepted["notes"], 1);
        let saved = opened(project.to_str().unwrap()).unwrap();
        assert_eq!(saved.project().tracks.len(), 2);
        assert_eq!(saved.project().midi_clip(clip).unwrap().1.notes.len(), 3);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn audio_track_supports_analyze_chords_and_transcribe_audio() {
        let root = std::env::temp_dir().join(format!(
            "auris-audio-recognition-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let project = root.join("AudioSong.auris");
        let mut s = Session::new(SessionOptions::headless()).unwrap();
        s.set_bpm(120.0);
        let rate = s.project().sample_rate;

        // 2 seconds (4 beats = 1 bar at 120 BPM) of an Em triad with bass E2 (40), E3 (52), G3 (55), B3 (59).
        let chord_frames = (2.0 * rate) as usize;
        let chord_samples: Vec<f32> = (0..chord_frames)
            .map(|i| {
                let t = i as f32 / rate as f32;
                [40u8, 52, 55, 59]
                    .iter()
                    .map(|&p| {
                        let f = 440.0 * 2f32.powf((f32::from(p) - 69.0) / 12.0);
                        (1..=4)
                            .map(|h| {
                                (std::f32::consts::TAU * f * h as f32 * t).sin()
                                    / (h as f32).powf(1.2)
                            })
                            .sum::<f32>()
                            * 0.15
                    })
                    .sum()
            })
            .collect();
        let write_wav = |path: &std::path::Path, samples: &[f32], rate: u32| {
            let data_bytes = (samples.len() * 2) as u32;
            let mut bytes = Vec::with_capacity(44 + data_bytes as usize);
            bytes.extend_from_slice(b"RIFF");
            bytes.extend_from_slice(&(36 + data_bytes).to_le_bytes());
            bytes.extend_from_slice(b"WAVEfmt ");
            bytes.extend_from_slice(&16u32.to_le_bytes());
            bytes.extend_from_slice(&1u16.to_le_bytes()); // PCM
            bytes.extend_from_slice(&1u16.to_le_bytes()); // mono
            bytes.extend_from_slice(&rate.to_le_bytes());
            bytes.extend_from_slice(&(rate * 2).to_le_bytes());
            bytes.extend_from_slice(&2u16.to_le_bytes());
            bytes.extend_from_slice(&16u16.to_le_bytes());
            bytes.extend_from_slice(b"data");
            bytes.extend_from_slice(&data_bytes.to_le_bytes());
            for &sample in samples {
                let pcm = (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16;
                bytes.extend_from_slice(&pcm.to_le_bytes());
            }
            std::fs::write(path, bytes).unwrap();
        };

        let chord_wav = root.join("chords.wav");
        write_wav(&chord_wav, &chord_samples, rate as u32);
        let chord_clip = s.import_audio(&chord_wav, Ticks::ZERO).unwrap();
        let chord_track = s
            .project()
            .tracks
            .iter()
            .find(|t| {
                t.kind
                    .as_audio()
                    .is_some_and(|a| a.clips.iter().any(|c| c.id == chord_clip))
            })
            .unwrap()
            .id;

        // Second audio clip: monophonic melody E4 (64) then G4 (67) for 0.5s each.
        let mut mel_samples = Vec::new();
        for pitch in [64u8, 67] {
            let f = 440.0 * 2f32.powf((f32::from(pitch) - 69.0) / 12.0);
            for i in 0..(0.5 * rate) as usize {
                let t = i as f32 / rate as f32;
                mel_samples.push(
                    0.25 * (std::f32::consts::TAU * f * t).sin()
                        + 0.08 * (std::f32::consts::TAU * 2.0 * f * t).sin(),
                );
            }
        }
        let mel_wav = root.join("melody.wav");
        write_wav(&mel_wav, &mel_samples, rate as u32);
        let mel_clip = s.import_audio(&mel_wav, Ticks::ZERO).unwrap();
        s.save(&project).unwrap();

        // analyze_chords works directly on the imported audio track.
        let chord_args = analyze_chords::Args {
            project: project.display().to_string(),
            tracks: vec![chord_track.0],
            from_tick: Some(0),
            to_tick: Some(3840),
            window_ticks: Some(3840),
            apply: false,
        };
        let chord_json: serde_json::Value =
            serde_json::from_str(&analyze_chords::run(&chord_args).unwrap()).unwrap();
        assert_eq!(chord_json["algorithm"], "cpu-audio-chroma-chords-v1");
        assert_eq!(
            chord_json["segments"][0]["reading"]["candidates"][0]["symbol"],
            "Em"
        );

        // transcribe_audio detects exact-octave E4 (64) and G4 (67) and applies onto a new track.
        let tr_args = transcribe_audio::Args {
            project: project.display().to_string(),
            clip: Some(mel_clip.0),
            track: None,
            profile: Some(TranscribeProfile::Instrument),
            chord_window_ticks: Some(1920),
            apply: true,
            name: Some("Lead Draft".into()),
        };
        let tr_json: serde_json::Value =
            serde_json::from_str(&transcribe_audio::run(&tr_args).unwrap()).unwrap();
        assert_eq!(tr_json["algorithm"], "cpu-yin-chroma-v1");
        assert_eq!(tr_json["pitch_register"]["min_pitch"], 64);
        assert_eq!(tr_json["pitch_register"]["max_pitch"], 67);
        assert_eq!(tr_json["pitch_register"]["min_name"], "E4");
        assert_eq!(tr_json["notes"][0]["bar"], 1);
        assert_eq!(tr_json["chords"][0]["bar"], 1);
        assert_eq!(tr_json["imported"]["name"], "Lead Draft");
        let saved = opened(project.to_str().unwrap()).unwrap();
        assert_eq!(saved.project().tracks.len(), 3);

        // Polyphonic mode (bundled Basic Pitch ONNX) extracts all simultaneous tones of the Em triad.
        let poly_args = transcribe_audio::Args {
            project: project.display().to_string(),
            clip: Some(chord_clip.0),
            track: None,
            profile: Some(TranscribeProfile::Polyphonic),
            chord_window_ticks: Some(3840),
            apply: true,
            name: Some("Poly Draft".into()),
        };
        let poly_json: serde_json::Value =
            serde_json::from_str(&transcribe_audio::run(&poly_args).unwrap()).unwrap();
        assert_eq!(poly_json["algorithm"], "cpu-basic-pitch-chroma-v1");
        let poly_pitches: Vec<u64> = poly_json["notes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|n| n["pitch"].as_u64())
            .collect();
        for expected in [40u64, 52, 55, 59] {
            assert!(
                poly_pitches.contains(&expected),
                "missing chord tone {expected} in polyphonic output: {poly_pitches:?}"
            );
        }
        assert_eq!(poly_json["imported"]["name"], "Poly Draft");
        let saved = opened(project.to_str().unwrap()).unwrap();
        assert_eq!(saved.project().tracks.len(), 4);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
