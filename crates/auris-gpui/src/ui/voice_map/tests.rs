use super::*;
use crate::harness::{click, open, paint};
use crate::ui::voice_finder::{RANGE_LIMITS, axis_percent, target_value, voice_rows};
use auris_session::voice_ranges::RangeFit;
use auris_session::voice_timbres::VoiceTargets;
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
        app.auxiliary_windows[&crate::auxiliary_window::Surface::TimbreMap]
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
                .contains_key(&crate::auxiliary_window::Surface::TimbreMap)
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
    app.read_with(cx, |this, _| {
        let map = this.voice_map.map.as_ref().unwrap();
        let lang = this.language();
        let lines = voice_finder::selected_details(&this.session, lang, map, 1);
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], "Test voice");
        assert!(!lines.join(" ").contains("test.voicevox.json"));
        assert!(voice_finder::selected_details(&this.session, lang, map, usize::MAX).is_empty());
        assert!(voice_finder::target_hint(lang, Some("Lead singer")).contains("Lead singer"));
        assert_eq!(
            voice_finder::target_hint(lang, None),
            Key::SingerSelectTrack.get(lang)
        );
    });
    let mut utility = map_window(&app, cx);
    let group = app.read_with(&utility, |this, _| {
        this.voice_map.map.as_ref().unwrap().clusters()[1]
    });
    let selector = ["voice-group-0", "voice-group-1", "voice-group-2"][group];
    click(selector, &mut utility);
    paint(&app, &mut utility);
    app.read_with(&utility, |this, _| {
        assert_eq!(this.voice_map.group, Some(group));
        let map = this.voice_map.map.as_ref().unwrap();
        let targets = voice_targets([3, 0, 0]);
        let rows = voice_finder::scoped_rows(map, None, Some(group), &targets);
        let expected: Vec<_> = voice_rows(map, None, &targets)
            .into_iter()
            .filter(|(i, _)| map.clusters()[*i] == group)
            .collect();
        assert_eq!(rows, expected);
        assert!(rows.iter().any(|(i, _)| *i == 1));
        assert_eq!(this.project(), &before);
    });
    click(selector, &mut utility);
    paint(&app, &mut utility);
    app.read_with(&utility, |this, _| assert!(this.voice_map.group.is_none()));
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

#[test]
fn a_manual_range_steps_by_semitones_inside_the_measured_span_and_never_crosses() {
    assert_eq!(step_range((60, 72), true, 1), (61, 72));
    assert_eq!(step_range((60, 72), false, -1), (60, 71));
    assert_eq!(step_range((60, 60), true, 1), (60, 60));
    assert_eq!(step_range((60, 60), false, -1), (60, 60));
    assert_eq!(step_range(RANGE_LIMITS, true, -1), RANGE_LIMITS);
    assert_eq!(step_range(RANGE_LIMITS, false, 1), RANGE_LIMITS);
}

#[test]
fn a_melody_ranks_comfortable_voices_first_and_centred_ones_before_edge_ones() {
    let fits = [
        (RangeFit::Outside, Some(0.0)),
        (RangeFit::Comfortable, Some(3.0)),
        (RangeFit::Unmeasured, None),
        (RangeFit::Comfortable, Some(0.5)),
        (RangeFit::Usable, Some(0.0)),
    ];
    let mut rows: Vec<_> = (0..5).map(|i| (i, None)).collect();
    rank_by_range(&mut rows, &fits);
    assert_eq!(
        rows.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
        [3, 1, 4, 2, 0]
    );
    // Rows the targets ranked keep that order inside a tier.
    let mut ranked = vec![(1, Some(0.1)), (3, Some(0.2)), (0, Some(0.3))];
    rank_by_range(&mut ranked, &fits);
    assert_eq!(
        ranked.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
        [1, 3, 0]
    );
}

/// A kept range, as the range book would read it.
fn range(
    voice: &Path,
    speaker: &str,
    index: u32,
    comfortable: (u8, u8),
) -> auris_session::voice_ranges::VoiceRangeEntry {
    serde_json::from_value(serde_json::json!({
        "voice": voice,
        "speaker": speaker,
        "speaker_index": index,
        "identity": "",
        "algorithm": auris_session::voice_ranges::ALGORITHM,
        "usable": [40, 84],
        "comfortable": [comfortable.0, comfortable.1],
    }))
    .unwrap()
}

#[gpui::test]
fn the_track_melody_orders_voices_by_whether_they_sing_it_and_edits_nothing(
    cx: &mut TestAppContext,
) {
    let voice = PathBuf::from("/v/a.voicevox.json");
    let (app, cx) = open(cx);
    let before = app.update(cx, |this, _| {
        let track = this.session.add_singer_track("Singer");
        let clip = this
            .session
            .add_midi_clip(
                track,
                "Verse",
                auris_session::prelude::Ticks::ZERO,
                auris_session::prelude::Ticks::from_beats(4.0),
            )
            .unwrap();
        for pitch in [67, 79] {
            this.session
                .add_note(
                    clip,
                    auris_session::prelude::Note::new(
                        pitch,
                        auris_session::prelude::Ticks::ZERO,
                        auris_session::prelude::Ticks::QUARTER,
                    ),
                )
                .unwrap();
        }
        this.select_track(track);
        // Deep is comfortable low, Bright high; Breathy has not been measured.
        this.session
            .keep_voice_ranges(vec![
                range(&voice, "Deep", 0, (48, 64)),
                range(&voice, "Bright", 1, (60, 81)),
            ])
            .unwrap();
        this.voice_map.map = Some(Arc::new(map(&voice)));
        this.voice_map.open = true;
        this.project().clone()
    });
    paint(&app, cx);
    let mut utility = map_window(&app, cx);
    click("voice-range-source-1", &mut utility);
    paint(&app, &mut utility);
    app.read_with(&utility, |this, _| {
        assert_eq!(this.voice_range_span(), Some((67, 79)));
        let map = this.voice_map.map.as_ref().unwrap();
        let fits = voice_range_fits(&this.session, map, (67, 79));
        let mut rows = voice_rows(map, None, &VoiceTargets::default());
        rank_by_range(&mut rows, &fits);
        let names: Vec<_> = rows.iter().map(|(i, _)| map.points()[*i].name()).collect();
        assert_eq!(names, ["Bright", "Deep", "Breathy"]);
        assert_eq!(fits[1].0, RangeFit::Comfortable);
        assert_eq!(fits[0].0, RangeFit::Usable);
        assert_eq!(fits[2].0, RangeFit::Unmeasured);
        assert_eq!(this.project(), &before);
    });
    // One voice is unmeasured, so the window offers to measure it rather than guessing.
    assert!(utility.debug_bounds("voice-range-measure").is_some());
    // By hand, starting from the track's melody.
    click("voice-range-source-2", &mut utility);
    paint(&app, &mut utility);
    click("voice-range-high-down", &mut utility);
    paint(&app, &mut utility);
    app.read_with(&utility, |this, _| {
        assert_eq!(this.voice_map.manual, (67, 78));
        assert_eq!(this.project(), &before);
    });
}
