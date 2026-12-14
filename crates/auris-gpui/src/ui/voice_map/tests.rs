use super::*;
use crate::harness::{click, open, paint};
use auris_session::voice_timbres::{ALGORITHM, StoredDescriptors, VoicePoint, VoiceTimbreEntry};
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::path::{Path, PathBuf};

/// A kept measurement: `tilt_db` sets brightness, `aperiodicity` breathiness and
/// `tract_scale` depth, as the probe would have read them.
fn entry(
    voice: &Path,
    speaker: &str,
    index: u32,
    features: Vec<f64>,
    tilt_db: f64,
    aperiodicity: f64,
    tract_scale: f64,
) -> VoiceTimbreEntry {
    VoiceTimbreEntry {
        voice: voice.to_path_buf(),
        voice_name: "Test voice".into(),
        speaker: speaker.into(),
        speaker_index: index,
        file_stamp: "1:2".into(),
        identity: "x".into(),
        algorithm: ALGORITHM,
        descriptors: StoredDescriptors {
            features,
            tilt_db,
            aperiodicity,
            tract_scale,
        },
    }
}

/// Three speakers: a dark deep one, a bright light one beside it in features, and a breathy
/// one far from both.
fn map(voice: &Path) -> VoiceMap {
    VoiceMap::new(
        vec![
            VoicePoint::from_entry(entry(voice, "Deep", 0, vec![0.0, 0.0], -20.0, 0.02, 0.7)),
            VoicePoint::from_entry(entry(voice, "Bright", 1, vec![0.2, 0.1], 3.0, 0.03, 1.2)),
            VoicePoint::from_entry(entry(voice, "Breathy", 2, vec![6.0, 5.0], -9.0, 0.5, 1.0)),
        ],
        Vec::new(),
        false,
    )
    .unwrap()
}

fn map_window(app: &Entity<AurisApp>, cx: &mut VisualTestContext) -> VisualTestContext {
    let handle = app.read_with(cx, |app, _| {
        app.auxiliary_windows[&crate::auxiliary_window::Surface::VoiceMap]
    });
    VisualTestContext::from_window(handle.into(), cx)
}

#[test]
fn a_target_choice_is_a_point_on_the_axis_and_any_is_none() {
    assert_eq!(target_value(0), None);
    assert!(target_value(1).unwrap() < target_value(2).unwrap());
    assert!(target_value(2).unwrap() < target_value(3).unwrap());
    let targets = voice_targets([3, 0, 1]);
    assert_eq!(targets.brightness, target_value(3));
    assert_eq!(targets.breathiness, None);
    assert_eq!(targets.depth, target_value(1));
    assert_eq!(axis_percent(-1.0), 0.0);
    assert_eq!(axis_percent(1.0), 100.0);
    assert_eq!(axis_percent(0.0), 50.0);
}

#[test]
fn the_list_ranks_by_targets_within_the_neighbours_it_is_narrowed_to() {
    let map = map(Path::new("/v/a.voicevox.json"));
    let names = |rows: &[(usize, Option<f64>)]| -> Vec<String> {
        rows.iter()
            .map(|(i, _)| map.points()[*i].name().to_owned())
            .collect()
    };
    let all = voice_rows(&map, None, &VoiceTargets::default());
    assert_eq!(names(&all), ["Deep", "Bright", "Breathy"]);
    assert!(all.iter().all(|(_, distance)| distance.is_none()));

    let bright = voice_rows(&map, None, &voice_targets([3, 0, 0]));
    assert_eq!(names(&bright)[0], "Bright");
    assert!(bright.windows(2).all(|w| w[0].1 <= w[1].1));

    let breathy = voice_rows(&map, None, &voice_targets([0, 3, 0]));
    assert_eq!(names(&breathy)[0], "Breathy");

    // Narrowed to Deep's neighbours, Deep itself is not listed; its nearest is Bright.
    let similar = voice_rows(&map, Some(0), &VoiceTargets::default());
    assert_eq!(names(&similar), ["Bright", "Breathy"]);
    let similar_breathy = voice_rows(&map, Some(0), &voice_targets([0, 3, 0]));
    assert_eq!(names(&similar_breathy), ["Breathy", "Bright"]);
}

#[gpui::test]
fn an_installation_with_no_voices_opens_an_empty_map_and_edits_nothing(cx: &mut TestAppContext) {
    let (app, cx) = open(cx);
    let before = app.read_with(cx, |this, _| this.project().clone());
    cx.dispatch_action(crate::actions::FindVoices);
    paint(&app, cx);
    app.read_with(cx, |this, _| {
        assert!(this.voice_map.open);
        assert!(this.voice_map.control.is_none(), "the scan has finished");
        let map = this.voice_map.map.as_ref().expect("an empty map, not none");
        assert!(map.points().is_empty());
        assert_eq!(this.project(), &before);
    });
    let mut utility = map_window(&app, cx);
    click("voice-close", &mut utility);
    paint(&app, cx);
    app.read_with(cx, |this, _| {
        assert!(!this.voice_map.open);
        assert!(
            !this
                .auxiliary_windows
                .contains_key(&crate::auxiliary_window::Surface::VoiceMap)
        );
    });
}

/// A metadata-only VOICEVOX connection with two styles, which loads without an engine.
fn write_voice(path: &Path) {
    let config = serde_json::json!({
        "format_version": 1,
        "name": "Test voice",
        "url": "http://127.0.0.1:0",
        "sample_rate": 24000,
        "frame_rate": 93.75,
        "styles": [
            {"name": "Deep", "query_style_id": 6000, "decode_style_id": 3001},
            {"name": "Bright", "query_style_id": 6000, "decode_style_id": 3002},
            {"name": "Breathy", "query_style_id": 6000, "decode_style_id": 3003},
        ],
    });
    std::fs::write(path, serde_json::to_vec(&config).unwrap()).unwrap();
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "auris-gpui-voice-map-{}-{name}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[gpui::test]
fn browsing_edits_nothing_and_using_a_voice_is_one_undo(cx: &mut TestAppContext) {
    let scratch = Scratch::new("adopt");
    let voice = scratch.0.join("test.voicevox.json");
    write_voice(&voice);
    let (app, cx) = open(cx);
    let (track, before) = app.update(cx, |this, _| {
        let track = this.session.add_singer_track("Singer");
        this.select_track(track);
        this.voice_map.map = Some(Arc::new(map(&voice)));
        this.voice_map.open = true;
        (track, this.project().clone())
    });
    paint(&app, cx);
    let mut utility = map_window(&app, cx);
    // Choosing from the list, narrowing and asking for neighbours change nothing in the song.
    click("voice-all-1", &mut utility);
    paint(&app, &mut utility);
    click("voice-target-Breathiness-3", &mut utility);
    paint(&app, &mut utility);
    click("voice-find-similar", &mut utility);
    paint(&app, &mut utility);
    app.read_with(&utility, |this, _| {
        assert_eq!(this.voice_map.selected, Some(1));
        assert_eq!(this.voice_map.similar_to, Some(1));
        assert_eq!(this.voice_map.targets, [0, 3, 0]);
        assert_eq!(this.project(), &before);
    });
    assert!(utility.debug_bounds("voice-neighbors").is_some());
    click("voice-similar-chip", &mut utility);
    paint(&app, &mut utility);
    app.read_with(&utility, |this, _| {
        assert_eq!(this.voice_map.similar_to, None)
    });

    click("voice-use", &mut utility);
    paint(&app, &mut utility);
    app.read_with(&utility, |this, _| {
        let chosen = this.session.singer_voice(track).unwrap().unwrap();
        assert_eq!(chosen.speaker.as_deref(), Some("Bright"));
        assert!(
            this.voice_map.open,
            "the finder stays open to keep comparing"
        );
    });
    utility.dispatch_action(crate::actions::Undo);
    app.read_with(&utility, |this, _| assert_eq!(this.project(), &before));
}
