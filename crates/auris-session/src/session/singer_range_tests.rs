//! The range probe end to end: a voice that sings, a measurement, and everything that reads it.

use super::*;
use crate::session::fixtures::session;
use auris_core::Ticks;

const RATE: u32 = 24_000;
const HOP: u32 = 240;

/// A voice whose pitch model holds from E3 to G5 and runs away outside, the way the VOICEVOX
/// singing model does, and whose second speaker loses its voicing below A3 on あ alone — the
/// shape two VOICEVOX styles showed.
struct Runaway {
    info: VoiceInfo,
    path: PathBuf,
}

impl Runaway {
    fn new(path: &Path) -> Self {
        Self {
            info: VoiceInfo {
                sample_rate: RATE,
                hop_length: HOP,
                n_speakers: 2,
                symbols: vec!["SP".into()],
                speaker_to_id: [("Clear".to_string(), 0), ("Rough".to_string(), 1)]
                    .into_iter()
                    .collect(),
                voice: None,
            },
            path: path.to_path_buf(),
        }
    }
}

impl auris_singer::SingingBackend for Runaway {
    fn kind(&self) -> BackendKind {
        BackendKind::DiffSinger
    }

    fn info(&self) -> &VoiceInfo {
        &self.info
    }

    fn acceleration(&self) -> auris_singer::Acceleration {
        auris_singer::Acceleration::Cpu
    }

    fn on_gpu(&self) -> bool {
        false
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn sing_with(
        &mut self,
        frames: &SingerFrames,
        score: Option<&SingerScore>,
        speaker: u32,
        _seed: u64,
        _progress: &mut dyn FnMut(usize, usize) -> bool,
    ) -> Result<Vec<f32>, auris_singer::SingError> {
        // Which lyric each frame belongs to, from the score laid on the same frame grid.
        let lyrics: Vec<&str> = score
            .into_iter()
            .flat_map(|score| &score.notes)
            .flat_map(|note| std::iter::repeat_n(note.lyric.as_str(), note.frame_length as usize))
            .collect();
        let mut samples = Vec::with_capacity(frames.len() * HOP as usize);
        let mut phase = 0.0f64;
        let mut noise = 77u32;
        for (frame, &f0) in frames.f0_hz.iter().enumerate() {
            let f0 = f64::from(f0);
            let pitch = 69.0 + 12.0 * (f0.max(1.0) / 440.0).log2();
            let sounding = match pitch {
                _ if f0 <= 0.0 => 0.0,
                p if p < 51.5 => f0 * 4.0,
                p if p > 79.5 => f0 / 2.0,
                _ => f0,
            };
            let rough =
                speaker == 1 && pitch < 56.5 && matches!(lyrics.get(frame), Some(&"あ" | &"ア"));
            for _ in 0..HOP {
                phase = (phase + sounding / f64::from(RATE)).fract();
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                let hiss = if rough {
                    0.6 * (noise as f32 / u32::MAX as f32 - 0.5)
                } else {
                    0.0
                };
                let tone = if sounding > 0.0 && !rough {
                    0.3 * (phase * std::f64::consts::TAU).sin() as f32
                } else {
                    0.0
                };
                samples.push(tone + hiss);
            }
        }
        Ok(samples)
    }
}

fn runaway(path: &Path) -> crate::voice_ranges::VoiceRangeJob {
    let loaded = loaded_voice(VoiceModel::from_backend(Runaway::new(path)), None);
    range_job(path, &loaded, None).unwrap()
}

#[test]
fn a_probe_finds_where_the_pitch_holds_and_where_the_voice_stays_clean() {
    let mut session = session();
    let path = PathBuf::from(if cfg!(windows) {
        r"C:\voices\runaway\dsconfig.yaml"
    } else {
        "/voices/runaway/dsconfig.yaml"
    });
    let job = runaway(&path);
    assert_eq!(job.speakers(), 2);
    let entries = job.run(&AtomicBool::new(false)).unwrap().unwrap();
    let clear = &entries[0];
    assert_eq!(clear.speaker, "Clear");
    assert_eq!(clear.range.usable, Some((52, 79)));
    assert_eq!(clear.range.comfortable, Some((52, 79)));
    let rough = &entries[1];
    assert_eq!(rough.range.usable, Some((52, 79)));
    assert_eq!(rough.range.comfortable, Some((57, 79)));

    session.keep_voice_ranges(entries).unwrap();
    assert_eq!(
        session
            .voice_range(&path, Some("Rough"))
            .unwrap()
            .range
            .comfortable,
        Some((57, 79))
    );

    // A singer track singing this voice is held to its range by the linter, and a phrase
    // written for it lands inside its comfortable range.
    let track = session.add_singer_track("Voice");
    session
        .project
        .track_mut(track)
        .and_then(|track| track.kind.as_singer_mut())
        .unwrap()
        .voice = Some(SingerVoice {
        path: AssetPath::external(&path),
        name: "Runaway".into(),
        consonants: None,
        levels: None,
        speaker: Some("Rough".into()),
    });
    assert_eq!(session.singer_voice_range(track).unwrap().speaker, "Rough");
    let clip = session
        .add_midi_clip(track, "Verse", Ticks::ZERO, Ticks(3840))
        .unwrap();
    // C3 sits inside the generic voice range and outside this voice's usable one.
    session
        .add_note(clip, auris_core::Note::new(48, Ticks::ZERO, Ticks(960)))
        .unwrap();
    let report = session.lint_score();
    let extreme: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.rule == crate::lint::Rule::ExtremePitch)
        .collect();
    assert_eq!(extreme.len(), 1, "{:?}", report.diagnostics);
    assert!(
        extreme[0].describe().contains("E3-G5"),
        "{}",
        extreme[0].describe()
    );
}

#[test]
fn a_cancelled_probe_keeps_nothing() {
    let job = runaway(Path::new("/voices/runaway/dsconfig.yaml"));
    assert!(job.run(&AtomicBool::new(true)).unwrap().is_none());
}

#[test]
fn a_probe_names_its_speakers_or_refuses() {
    let path = Path::new("/voices/runaway/dsconfig.yaml");
    let loaded = loaded_voice(VoiceModel::from_backend(Runaway::new(path)), None);
    let job = range_job(path, &loaded, Some(&["Rough".to_string()])).unwrap();
    assert_eq!(job.speakers(), 1);
    assert!(matches!(
        range_job(path, &loaded, Some(&["Nobody".to_string()])),
        Err(SessionError::NoSuchSpeaker { .. })
    ));
    assert!(matches!(
        range_job(path, &loaded, Some(&[])),
        Err(SessionError::TooManyRangeSpeakers { .. })
    ));
}

#[test]
fn a_melody_fits_where_the_voice_is_comfortable_before_where_it_is_usable() {
    use crate::voice_ranges::{RangeFit, range_fit, range_offset};
    let range = auris_analysis::voice_range::VoiceRange {
        usable: Some((52, 79)),
        comfortable: Some((59, 72)),
    };
    assert_eq!(range_fit(Some(&range), (60, 72)), RangeFit::Comfortable);
    assert_eq!(range_fit(Some(&range), (55, 72)), RangeFit::Usable);
    assert_eq!(range_fit(Some(&range), (50, 72)), RangeFit::Outside);
    assert_eq!(range_fit(None, (60, 72)), RangeFit::Unmeasured);
    assert!(RangeFit::Comfortable < RangeFit::Usable);
    assert!(RangeFit::Unmeasured < RangeFit::Outside);
    // The middle of C4–C5 sits half a semitone above the middle of B3–C5.
    assert_eq!(range_offset(Some(&range), (60, 72)), Some(0.5));
    assert_eq!(range_offset(None, (60, 72)), None);
}

#[test]
fn a_melody_span_reads_the_unmuted_notes_of_a_singer_track() {
    let mut session = session();
    let track = session.add_singer_track("Singer");
    assert_eq!(session.singer_melody_span(track), None);
    let sung = session
        .add_midi_clip(track, "Verse", Ticks::ZERO, Ticks::from_beats(4.0))
        .unwrap();
    for pitch in [64, 59, 71] {
        session
            .add_note(
                sung,
                auris_core::project::Note::new(pitch, Ticks::ZERO, Ticks::QUARTER),
            )
            .unwrap();
    }
    let muted = session
        .add_midi_clip(
            track,
            "Muted",
            Ticks::from_beats(4.0),
            Ticks::from_beats(4.0),
        )
        .unwrap();
    session
        .add_note(
            muted,
            auris_core::project::Note::new(40, Ticks::ZERO, Ticks::QUARTER),
        )
        .unwrap();
    session.set_clip_muted(muted, true).unwrap();
    assert_eq!(session.singer_melody_span(track), Some((59, 71)));
}

#[test]
fn a_range_scan_measures_only_the_mapped_speakers_not_yet_measured() {
    use crate::voice_timbres::{
        ALGORITHM, StoredDescriptors, VoiceMap, VoicePoint, VoiceTimbreEntry,
    };
    let mut session = session();
    let voice = PathBuf::from("/voices/a.voicevox.json");
    let point = |speaker: &str, index: u32| {
        VoicePoint::from_entry(VoiceTimbreEntry {
            voice: voice.clone(),
            voice_name: "A".into(),
            speaker: speaker.into(),
            speaker_index: index,
            file_stamp: "1:2".into(),
            identity: "x".into(),
            algorithm: ALGORITHM,
            descriptors: StoredDescriptors {
                features: vec![f64::from(index), 0.0],
                tilt_db: -9.0,
                aperiodicity: 0.05,
                tract_scale: 1.0,
            },
        })
    };
    let map = VoiceMap::new(vec![point("Alto", 0), point("Bass", 1)], Vec::new(), false).unwrap();
    assert_eq!(session.voice_range_scan_job(&map).speakers(), 2);
    session
        .keep_voice_ranges(vec![crate::voice_ranges::VoiceRangeEntry {
            voice: voice.clone(),
            speaker: "Alto".into(),
            speaker_index: 0,
            identity: String::new(),
            algorithm: crate::voice_ranges::ALGORITHM,
            range: auris_analysis::voice_range::VoiceRange {
                usable: Some((52, 79)),
                comfortable: Some((57, 74)),
            },
        }])
        .unwrap();
    assert_eq!(session.voice_range_scan_job(&map).speakers(), 1);
}
