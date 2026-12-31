use super::*;
use crate::{auxiliary_window::Surface, harness};
use gpui::{Entity, VisualTestContext, point, size};

#[test]
fn frame_history_accepts_observed_motion_once_and_stays_bounded() {
    let mut view = PhysicalView::default();
    let frames = PhysicalView::HISTORY_LIMIT + 8;
    for index in 0..frames {
        let mut frame = MotionFrame {
            active: 1,
            ..Default::default()
        };
        frame.voices[0].pitch = index as f32;
        frame.voices[0].points[1] = 0.25;
        assert!(view.accept_frame(frame));
    }
    assert_eq!(view.history.len(), PhysicalView::HISTORY_LIMIT);
    assert_eq!(view.history[0].voices[0].pitch, 8.);
    assert!(!view.accept_frame(view.frame.unwrap()));
}

#[test]
fn frozen_view_does_not_accept_new_frames_or_advance_trails() {
    let mut view = PhysicalView::default();
    let first = MotionFrame {
        active: 1,
        ..Default::default()
    };
    assert!(view.accept_frame(first));
    view.frozen = true;
    let mut changed = first;
    changed.voices[0].points[17] = 0.75;
    assert!(!view.accept_frame(changed));
    assert_eq!(view.history.len(), 1);
    assert_eq!(view.frame, Some(first));
}

#[test]
fn a_lane_projection_keeps_fixed_ends_scale_and_every_sample() {
    let mut voice = MotionVoice::default();
    for (index, value) in voice.points.iter_mut().enumerate() {
        *value = (std::f32::consts::PI * index as f32 / 63.).sin() * 0.01;
    }
    voice.points[0] = 0.3;
    let loud = body_points(&voice, MotionGeometry::String, 24.);
    assert_eq!(loud.len(), 64);
    assert_eq!((loud[0], loud[63]), (0., 0.));
    voice.points.iter_mut().for_each(|value| *value *= 0.1);
    let quiet = body_points(&voice, MotionGeometry::String, 24.);
    assert!((quiet[32] / loud[32] - 0.1).abs() < 1e-5);
    // A bore's mouthpiece is not fixed: its pressure is drawn as it is.
    assert!(body_points(&voice, MotionGeometry::Bore, 24.)[0] > 0.);
    assert_eq!(displayed_motion(f32::NAN, 6.), 0.);
    assert_eq!(displayed_motion(1., 6.), 1.);
}

#[test]
fn a_pointer_on_a_lane_is_read_against_the_string_as_drawn() {
    let bounds = Bounds::new(point(px(100.), px(50.)), size(px(220.), px(40.)));
    // The anchors sit LANE_INSET inside the lane.
    assert_eq!(lane_touch(bounds, point(px(110.), px(70.))), (0., 0.));
    assert_eq!(lane_touch(bounds, point(px(310.), px(70.))).0, 1.);
    let (at, pull) = lane_touch(bounds, point(px(160.), px(60.)));
    assert!((at - 0.25).abs() < 1e-6);
    assert!((pull - 0.5).abs() < 1e-6);
    // Off the lane, a pull is as hard as it goes rather than harder.
    assert_eq!(lane_touch(bounds, point(px(0.), px(500.))), (0., -1.));
    assert_eq!(touch_velocity(0.), 0.3);
    assert_eq!(touch_velocity(-1.), 1.);
}

#[test]
fn a_pointer_on_a_head_is_a_radius_and_off_it_is_nothing() {
    // A wide cell fits its head into the square at its centre, as the heatmap draws it.
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(200.), px(100.)));
    assert_eq!(head_touch(bounds, point(px(100.), px(50.))), Some(0.));
    let rim = head_touch(bounds, point(px(100.), px(5.))).unwrap();
    assert!((rim - 0.9).abs() < 1e-5);
    assert_eq!(head_touch(bounds, point(px(10.), px(50.))), None);
}

#[test]
fn a_pulled_string_is_two_straight_segments_from_its_anchors() {
    let shape = pulled_string(0.25, 1.);
    assert_eq!(shape.len(), auris_session::MOTION_POINTS);
    assert_eq!(shape[0], 0.);
    assert!(shape[63].abs() < 1e-6);
    let apex = shape
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .unwrap()
        .0;
    assert!((apex as f32 / 63. - 0.25).abs() < 0.02, "apex at {apex}");
    assert!(pulled_string(0.5, -0.5).iter().all(|value| *value <= 0.));
}

#[test]
fn lanes_keep_a_chord_in_pitch_order_whatever_the_voices_recency() {
    let mut frame = MotionFrame {
        active: 3,
        ..Default::default()
    };
    for (voice, pitch) in frame.voices.iter_mut().zip([60., 67., 64.]) {
        voice.pitch = pitch;
        voice.level = 0.5;
    }
    assert_eq!(lane_voices(&frame), [Some(1), Some(2), Some(0), None]);
    frame.voices.swap(0, 2);
    assert_eq!(lane_voices(&frame), [Some(1), Some(0), Some(2), None]);
}

#[test]
fn every_model_is_played_the_way_the_instrument_is() {
    // As each model opens: its first instrument, played its first way.
    let played = |id: &str| Gesture::of(id, Choice::default());
    assert_eq!(played("auris.physical.guitar"), Gesture::Pluck);
    assert_eq!(played("auris.physical.bass"), Gesture::Pluck);
    assert_eq!(played("auris.physical.harp"), Gesture::Pluck);
    assert_eq!(played("auris.physical.koto"), Gesture::Pluck);
    assert_eq!(played("auris.physical.sitar"), Gesture::Pluck);
    assert_eq!(played("auris.physical.timpani"), Gesture::Strike);
    assert_eq!(played("auris.physical.taiko"), Gesture::Strike);
    assert_eq!(played("auris.physical.bell"), Gesture::Strike);
    assert_eq!(played("auris.physical.mallet"), Gesture::Strike);
    assert_eq!(played("auris.physical.piano"), Gesture::Key);
    assert_eq!(played("auris.physical.harpsichord"), Gesture::Key);
    assert_eq!(played("auris.physical.electric_piano"), Gesture::Key);
    assert_eq!(played("auris.physical.organ"), Gesture::Key);
    assert_eq!(played("auris.physical.violin"), Gesture::Sustain);
    assert_eq!(played("auris.physical.erhu"), Gesture::Sustain);
    assert_eq!(played("auris.physical.clarinet"), Gesture::Sustain);
    assert_eq!(played("auris.physical.saxophone"), Gesture::Sustain);
    assert_eq!(played("auris.physical.bagpipe"), Gesture::Sustain);
    assert_eq!(played("auris.physical.shakuhachi"), Gesture::Sustain);
    assert_eq!(played("auris.physical.ocarina"), Gesture::Sustain);
    assert_eq!(played("auris.physical.brass"), Gesture::Sustain);
    assert_eq!(played("auris.physical.handpan"), Gesture::Strike);
    assert_eq!(
        resting_geometry("auris.physical.handpan", MotionGeometry::String),
        MotionGeometry::Shell
    );
    assert_eq!(
        resting_geometry("auris.physical.shakuhachi", MotionGeometry::String),
        MotionGeometry::Bore
    );
    assert_eq!(
        resting_geometry("auris.physical.brass", MotionGeometry::String),
        MotionGeometry::Bore
    );
    assert_eq!(played("auris.physical.choir"), Gesture::Sustain);
    assert_eq!(played("auris.physical.hammered_dulcimer"), Gesture::Strike);
    assert_eq!(played("auris.synth.drumkit"), Gesture::Strike);
    assert_eq!(played("auris.synth.percussion"), Gesture::Strike);
    assert_eq!(
        resting_geometry("auris.physical.tin_whistle", MotionGeometry::String),
        MotionGeometry::Bore
    );
    assert_eq!(
        resting_geometry("auris.physical.choir", MotionGeometry::String),
        MotionGeometry::Tract
    );
}

#[test]
fn a_technique_that_changes_the_touch_changes_the_gesture() {
    let first = Choice::default();
    let second = Choice {
        technique: 1,
        ..first
    };
    let third = Choice {
        technique: 2,
        ..first
    };
    // Pizzicato: a bowed string is pulled aside and let go. Its tremolo is still a bow.
    for id in ["auris.physical.violin", "auris.physical.erhu"] {
        assert_eq!(Gesture::of(id, second), Gesture::Pluck, "{id}");
        assert_eq!(Gesture::of(id, third), Gesture::Sustain, "{id}");
        assert_eq!(touch_hint(id, Gesture::Pluck), Key::PhysicalTouchPluck);
        assert_eq!(touch_hint(id, Gesture::Sustain), Key::PhysicalTouchBow);
    }
    // A roll goes on for as long as the press and no longer; a single stroke rings on.
    for id in ["auris.physical.timpani", "auris.physical.taiko"] {
        assert_eq!(Gesture::of(id, first), Gesture::Strike, "{id}");
        assert_eq!(Gesture::of(id, second), Gesture::Sustain, "{id}");
        assert_eq!(touch_hint(id, Gesture::Strike), Key::PhysicalTouchHead);
        assert_eq!(touch_hint(id, Gesture::Sustain), Key::PhysicalTouchRoll);
    }
    // So does a rubbed rim.
    for (id, struck) in [
        ("auris.physical.bell", Key::PhysicalTouchRim),
        ("auris.physical.handpan", Key::PhysicalTouchField),
    ] {
        assert_eq!(Gesture::of(id, first), Gesture::Strike, "{id}");
        assert_eq!(Gesture::of(id, second), Gesture::Sustain, "{id}");
        assert_eq!(touch_hint(id, Gesture::Strike), struck);
        assert_eq!(touch_hint(id, Gesture::Sustain), Key::PhysicalTouchRub);
    }
    // Everywhere else the second technique is a way of sounding, not a way of touching.
    for id in [
        "auris.physical.guitar",
        "auris.physical.koto",
        "auris.physical.sitar",
        "auris.physical.clarinet",
        "auris.physical.saxophone",
        "auris.physical.ocarina",
        "auris.physical.piano",
        "auris.physical.mallet",
        "auris.synth.drumkit",
        "auris.synth.fm2",
    ] {
        assert_eq!(Gesture::of(id, second), Gesture::of(id, first), "{id}");
    }
    // Which of a model's instruments is chosen never changes how it is touched.
    for id in [
        "auris.physical.violin",
        "auris.physical.taiko",
        "auris.physical.bell",
        "auris.physical.brass",
        "auris.physical.koto",
    ] {
        for instrument in 0..5 {
            let chosen = Choice {
                instrument,
                mute: 2,
                ..first
            };
            assert_eq!(Gesture::of(id, chosen), Gesture::of(id, first), "{id}");
        }
    }
}

#[test]
fn every_picture_says_what_a_press_on_it_does() {
    let hint = |id: &str| touch_hint(id, Gesture::of(id, Choice::default()));
    assert_eq!(hint("auris.synth.drumkit"), Key::PhysicalTouchHead);
    assert_eq!(hint("auris.synth.percussion"), Key::PhysicalTouchPad);
    assert_eq!(hint("auris.synth.botanical_kit"), Key::PhysicalTouchPad);
    assert_eq!(hint("auris.synth.trap_kit"), Key::SynthTouchPad);
    assert_eq!(hint("auris.synth.supersaw"), Key::SynthTouchKey);
    // The organ is drawn as itself and played as the oscillator it is.
    assert_eq!(hint("auris.physical.organ"), Key::SynthTouchKey);
    assert_eq!(hint("auris.physical.harp"), Key::PhysicalTouchPluck);
    assert_eq!(hint("auris.physical.violin"), Key::PhysicalTouchBow);
    assert_eq!(hint("auris.physical.choir"), Key::PhysicalTouchSing);
    assert_eq!(hint("auris.physical.brass"), Key::PhysicalTouchBlow);
    assert_eq!(
        hint("auris.physical.electric_piano"),
        Key::PhysicalTouchElectric
    );
    assert_eq!(hint("auris.physical.mallet"), Key::PhysicalTouchBar);
    assert_eq!(
        hint("auris.physical.hammered_dulcimer"),
        Key::PhysicalTouchStrike
    );
    // Every hint is written in both languages, and none of them is another's.
    let hints = [
        Key::PhysicalTouchHead,
        Key::PhysicalTouchPad,
        Key::PhysicalTouchRoll,
        Key::PhysicalTouchRub,
        Key::PhysicalTouchRim,
        Key::PhysicalTouchField,
        Key::PhysicalTouchElectric,
        Key::PhysicalTouchBar,
        Key::PhysicalTouchStrike,
    ];
    for language in [Language::English, Language::Japanese] {
        for (index, key) in hints.iter().enumerate() {
            let text = key.get(language);
            assert!(!text.is_empty());
            for other in &hints[..index] {
                assert_ne!(text, other.get(language), "{key:?} and {other:?}");
            }
        }
    }
}

#[test]
fn drum_preview_covers_the_kit() {
    const KIT: &str = "auris.synth.drumkit";
    let mut pitch = 36;
    let mut pitches = Vec::new();
    for _ in 0..12 {
        pitches.push(pitch);
        pitch = next_drum_preview(KIT, pitch, true);
    }
    assert_eq!(pitch, 36);
    assert_eq!(next_drum_preview(KIT, 36, false), 50);
    assert!(pitches.contains(&51) && pitches.contains(&46));
    assert_eq!(drum_name(KIT, 38, Language::Japanese), "スネア");
    // A key that is not the one a pad is struck on steps from that pad all the same.
    assert_eq!(next_drum_preview(KIT, 35, true), 38);
    assert_eq!(next_drum_preview(KIT, 57, false), 46);
    // Each tom is a head of its own, and is named as the one it is.
    assert_eq!(drum_name(KIT, 41, Language::English), "Low floor tom");
    assert_ne!(
        drum_name(KIT, 41, Language::Japanese),
        drum_name(KIT, 50, Language::Japanese)
    );
    assert_eq!(drum_geometry(KIT, 36), MotionGeometry::Membrane);
    assert_eq!(drum_geometry(KIT, 49), MotionGeometry::Plate);
    // A key the kit does not play is drawn as a head until something says otherwise.
    assert_eq!(drum_geometry(KIT, 90), MotionGeometry::Membrane);
}

#[test]
fn every_modelled_kit_previews_names_and_shapes_its_own_pads() {
    for (id, count) in [
        ("auris.synth.drumkit", 12),
        ("auris.synth.percussion", 19),
        ("auris.synth.botanical_kit", 18),
    ] {
        let pads = auris_session::kit_pads(id);
        assert_eq!(pads.len(), count, "{id}");
        // Forward goes round every pad once and comes back; backward undoes it.
        let mut pitch = pads[0].key();
        for (index, pad) in pads.iter().enumerate() {
            assert_eq!(pitch, pad.key(), "{id}");
            assert_eq!(drum_geometry(id, pitch), pad.geometry, "{id}: {}", pad.name);
            // Every key of a pad is that pad, and no two pads of a kit share a name.
            for language in [Language::English, Language::Japanese] {
                let name = drum_name(id, pitch, language);
                assert!(!name.is_empty(), "{id}: {}", pad.name);
                for key in pad.keys {
                    assert_eq!(drum_name(id, *key, language), name, "{id}: key {key}");
                }
                for other in &pads[..index] {
                    assert_ne!(drum_name(id, other.key(), language), name, "{id}");
                }
            }
            let next = next_drum_preview(id, pitch, true);
            assert_eq!(next_drum_preview(id, next, false), pitch, "{id}");
            pitch = next;
        }
        assert_eq!(pitch, pads[0].key(), "{id}");
    }
    // What the old picture drew as one more drum head.
    const PERCUSSION: &str = "auris.synth.percussion";
    assert_eq!(drum_geometry(PERCUSSION, 82), MotionGeometry::Bar);
    assert_eq!(drum_geometry(PERCUSSION, 54), MotionGeometry::Plate);
    assert_eq!(drum_geometry(PERCUSSION, 63), MotionGeometry::Membrane);
    assert_eq!(drum_name(PERCUSSION, 82, Language::English), "Shaker");
    assert_eq!(
        drum_name(PERCUSSION, 81, Language::English),
        "Open triangle"
    );
    assert_eq!(drum_name(PERCUSSION, 54, Language::Japanese), "タンバリン");
    const BOTANICAL: &str = "auris.synth.botanical_kit";
    assert_eq!(drum_geometry(BOTANICAL, 47), MotionGeometry::Shell);
    assert_eq!(drum_geometry(BOTANICAL, 60), MotionGeometry::Bar);
    assert_eq!(drum_name(BOTANICAL, 36, Language::English), "Log thud");
    // The same key is a different thing on each kit.
    assert_ne!(
        drum_name(PERCUSSION, 36, Language::English),
        drum_name(BOTANICAL, 36, Language::English)
    );
}

#[test]
fn an_electronic_kit_previews_and_names_its_own_pads() {
    const ELECTRO: &str = "auris.synth.trap_kit";
    let mut pitch = 36;
    let mut pitches = Vec::new();
    for _ in 0..13 {
        pitches.push(pitch);
        pitch = next_drum_preview(ELECTRO, pitch, true);
    }
    assert_eq!(pitch, 36);
    for pad in [35, 37, 39, 56] {
        assert!(pitches.contains(&pad), "{pad} is previewed");
    }
    assert_eq!(drum_name(ELECTRO, 39, Language::English), "Clap");
    assert_eq!(drum_name(ELECTRO, 56, Language::Japanese), "カウベル");
    // The modelled kit has no clap of its own: 39 is its snare's neighbour.
    assert_eq!(
        drum_name("auris.synth.drumkit", 39, Language::English),
        "Snare"
    );
    assert_eq!(Gesture::of(ELECTRO, Choice::default()), Gesture::Strike);
    assert_eq!(
        Gesture::of("auris.synth.boom_bass", Choice::default()),
        Gesture::Key
    );
    assert_eq!(
        resting_geometry("auris.synth.edm_kit", MotionGeometry::String),
        MotionGeometry::Oscillator
    );
}

/// Opens `id` on a new track in the plugin window and returns the window to drive.
fn open_model(
    app: &Entity<AurisApp>,
    cx: &mut VisualTestContext,
    id: &str,
) -> (TrackId, VisualTestContext) {
    app.update(cx, |app, cx| {
        app.close_plugin_window();
        cx.notify();
    });
    harness::paint(app, cx);
    let track = app.update(cx, |app, cx| {
        let track = app.session.add_instrument_track("Model", id).unwrap();
        app.open_plugin_window(PluginSubject::Instrument(track));
        app.poll_physical_view();
        cx.notify();
        track
    });
    harness::paint(app, cx);
    let handle = app.read_with(cx, |app, _| app.auxiliary_windows[&Surface::Plugin]);
    let mut utility = VisualTestContext::from_window(handle.into(), cx);
    harness::resize(app, &mut utility, size(px(1080.), px(760.)));
    // A window already that size is not laid out again by the resize.
    harness::paint(app, &mut utility);
    (track, utility)
}

/// How many choices one of a track's instrument selectors offers.
fn choices(app: &Entity<AurisApp>, cx: &mut VisualTestContext, track: TrackId, key: &str) -> u8 {
    app.update(cx, |app, _| {
        app.session
            .instrument_descriptors(track)
            .iter()
            .find(|descriptor| descriptor.key == key)
            .unwrap_or_else(|| panic!("the instrument has no `{key}`"))
            .choices
            .len() as u8
    })
}

/// Moves one of a track's instrument selectors, as the editor beside the picture does, and
/// lets the picture catch up with it.
fn choose(
    app: &Entity<AurisApp>,
    cx: &mut VisualTestContext,
    track: TrackId,
    key: &str,
    value: u8,
) {
    app.update(cx, |app, cx| {
        let descriptor = app
            .session
            .instrument_descriptors(track)
            .iter()
            .find(|descriptor| descriptor.key == key)
            .unwrap_or_else(|| panic!("the instrument has no `{key}`"))
            .clone();
        app.session.set_param(
            ParamTarget::Instrument {
                track,
                param: descriptor.id,
            },
            f32::from(value),
        );
        app.poll_physical_view();
        cx.notify();
    });
    harness::paint(app, cx);
}

/// Shows `id` with two notes sounding from `pitch`. No audio thread runs here to publish a
/// frame, so this one is a fixture, and the view is frozen on it so that the next poll does not
/// take it away again.
fn sound(app: &Entity<AurisApp>, cx: &mut VisualTestContext, id: &str, pitch: u8) {
    app.update(cx, |app, cx| {
        let mut frame = MotionFrame {
            geometry: resting_geometry(id, MotionGeometry::String),
            active: 2,
            pressure: 0.6,
            ..Default::default()
        };
        for (index, voice) in frame.voices.iter_mut().take(2).enumerate() {
            voice.pitch = f32::from(pitch) + index as f32 * 7.;
            voice.level = 0.6;
            voice.held = index == 0;
            voice.contact = 0.2;
            voice.excitation = 0.5;
            for (n, point) in voice.points.iter_mut().enumerate() {
                *point = (n as f32 * 0.3).sin() * 0.04;
            }
            voice.modes = [0.9, 0.7, 0.5, 0.4, 0.6, 0.8, 0.6, 0.3];
            voice.partials[0] = 0.05;
            voice.scope[4] = 0.6;
        }
        app.physical_view.frozen = false;
        assert!(
            app.physical_view.accept_frame(frame),
            "{id}: the same frame twice"
        );
        app.physical_view.frozen = true;
        cx.notify();
    });
    harness::paint(app, cx);
}

/// Lets go of the fixture [`sound`] left, so that the picture is of the instrument at rest.
fn quiet(app: &Entity<AurisApp>, cx: &mut VisualTestContext) {
    app.update(cx, |app, cx| {
        app.physical_view.frozen = false;
        app.physical_view.frame = None;
        app.physical_view.history.clear();
        cx.notify();
    });
    harness::paint(app, cx);
}

/// What `id` is drawn as with its selectors at `choice`, as something to tell pictures apart by.
fn picture_of(id: &str, choice: Choice) -> String {
    match grand::Style::of(id, choice.instrument) {
        Some(style) => format!("{style:?}"),
        None => format!(
            "{:?}",
            instrument::Kind::of(id, choice).unwrap_or_else(|| panic!("{id} has no picture"))
        ),
    }
}

#[gpui::test]
fn every_physical_model_shows_its_bodies_in_every_direction(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    // A physical instrument has its inside under its bodies; a kit, a choir and an oscillator
    // have the picture that suits them instead.
    for (id, analysis) in [
        ("auris.physical.clarinet", false),
        ("auris.physical.saxophone", false),
        ("auris.physical.bagpipe", false),
        ("auris.physical.bass", false),
        ("auris.physical.violin", false),
        ("auris.physical.erhu", false),
        ("auris.physical.bell", false),
        ("auris.physical.handpan", false),
        ("auris.physical.mallet", false),
        ("auris.physical.hammered_dulcimer", false),
        ("auris.physical.tin_whistle", false),
        ("auris.physical.shakuhachi", false),
        ("auris.physical.ocarina", false),
        ("auris.physical.brass", false),
        ("auris.physical.harp", false),
        ("auris.physical.koto", false),
        ("auris.physical.sitar", false),
        ("auris.physical.timpani", false),
        ("auris.physical.taiko", false),
        ("auris.physical.electric_piano", false),
        ("auris.physical.organ", true),
        ("auris.physical.choir", true),
        ("auris.synth.drumkit", true),
        ("auris.synth.percussion", true),
        ("auris.synth.botanical_kit", true),
        ("auris.synth.fm2", true),
        ("auris.synth.chiptune", true),
        ("auris.synth.supersaw", true),
        ("auris.synth.wavetable", true),
        ("auris.synth.kick_bass", true),
        ("auris.synth.edm_kit", true),
    ] {
        let (track, mut utility) = open_model(&app, cx, id);
        app.read_with(&utility, |app, _| {
            assert!(app.session.has_instrument_motion(track), "{id} has a body");
        });
        assert!(utility.debug_bounds("physical-motion").is_some(), "{id}");
        assert!(utility.debug_bounds("physical-audition").is_none(), "{id}");
        assert!(utility.debug_bounds("physical-body-0").is_none(), "{id}");
        assert_eq!(
            utility.debug_bounds("physical-analysis").is_some(),
            analysis,
            "{id}"
        );
        assert!(utility.debug_bounds("physical-resonance").is_none(), "{id}");
        assert_eq!(
            utility.debug_bounds("physical-exciter").is_some(),
            super::super::physical_stage::Exciter::of(id, Choice::default()).is_some(),
            "{id}"
        );
    }
    // The instruments with a plan of their own are found by it, and have nothing else under
    // them: no lanes, no audition keyboard, no separate card for their inside.
    for (id, plan) in [
        ("auris.physical.piano", "grand-piano"),
        ("auris.physical.harpsichord", "harpsichord"),
        ("auris.physical.guitar", "guitar"),
        ("auris.physical.electric_guitar", "guitar"),
    ] {
        let (track, mut utility) = open_model(&app, cx, id);
        app.read_with(&utility, |app, _| {
            assert!(app.session.has_instrument_motion(track), "{id} has a body");
        });
        assert!(
            utility.debug_bounds(plan).is_some(),
            "{id} is drawn as {plan}"
        );
        for absent in [
            "physical-motion",
            "physical-audition",
            "physical-body-0",
            "physical-analysis",
            "physical-resonance",
        ] {
            assert!(utility.debug_bounds(absent).is_none(), "{id}: {absent}");
        }
        assert_eq!(
            utility.debug_bounds("physical-exciter").is_some(),
            super::super::physical_stage::Exciter::of(id, Choice::default()).is_some(),
            "{id}"
        );
    }
    let (_, mut utility) = open_model(&app, cx, "auris.physical.choir");
    for direction in [
        atelier::Direction::Studio,
        atelier::Direction::Glass,
        atelier::Direction::Mono,
    ] {
        for appearance in [atelier::Appearance::Light, atelier::Appearance::Dark] {
            app.update(&mut utility, |app, cx| {
                app.theme.atelier = atelier::Theme::new(direction, appearance);
                app.theme.install(cx);
                let mut frame = MotionFrame {
                    geometry: MotionGeometry::Tract,
                    active: 1,
                    ..Default::default()
                };
                frame.voices[0].pitch = 60.;
                frame.voices[0].level = 0.5;
                frame.voices[0].held = true;
                frame.voices[0].points[20] = 0.02;
                frame.voices[0].modes = [1., 0.8, 0.5, 0.4, 0.6, 0.9, 0.7, 0.3];
                app.physical_view.accept_frame(frame);
                app.physical_view.frozen = true;
                cx.notify();
            });
            harness::resize(&app, &mut utility, size(px(1080.), px(760.)));
            assert!(utility.debug_bounds("physical-analysis").is_some());
            harness::resize(&app, &mut utility, size(px(520.), px(480.)));
            assert!(utility.debug_bounds("physical-motion").is_some());
        }
    }
}

#[gpui::test]
fn guitars_fret_and_strum_without_editing_the_track(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    for id in ["auris.physical.guitar", "auris.physical.electric_guitar"] {
        let (_, mut utility) = open_model(&app, cx, id);
        let before = app.read_with(&utility, |app, _| app.project().clone());
        let b = utility.debug_bounds("guitar").unwrap();
        assert!(utility.debug_bounds("physical-audition").is_none());
        assert!(utility.debug_bounds("physical-body-0").is_none());
        let at = |x: f32, y: f32| {
            point(
                b.left() + b.size.width * (x / 1000.),
                b.top() + b.size.height * (y / 380.),
            )
        };
        harness::press(&mut utility, at(490., 242.));
        harness::paint(&app, &mut utility);
        app.read_with(&utility, |app, _| {
            assert_eq!(app.physical_view.touch.unwrap().pitch, 52)
        });
        harness::release(&mut utility, at(490., 242.));
        harness::paint(&app, &mut utility);
        harness::press(&mut utility, at(745., 242.));
        harness::paint(&app, &mut utility);
        harness::drag_to(&mut utility, at(745., 138.));
        harness::paint(&app, &mut utility);
        harness::release(&mut utility, at(745., 138.));
        harness::paint(&app, &mut utility);
        app.read_with(&utility, |app, _| {
            assert_eq!(
                app.physical_view.guitar.ringing,
                [40, 45, 50, 55, 59, 64].map(Some)
            );
            assert_eq!(app.project(), &before);
        });
    }
}

#[gpui::test]
fn a_string_is_pulled_aside_and_plucked_where_it_is_let_go(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    let (_, mut utility) = open_model(&app, cx, "auris.physical.harp");
    let before = app.read_with(&utility, |app, _| app.project().clone());
    let lane = utility.debug_bounds("physical-motion").unwrap();
    let grab = point(
        lane.left() + lane.size.width * 0.459,
        lane.top() + lane.size.height * 0.55,
    );
    harness::press(&mut utility, grab);
    harness::paint(&app, &mut utility);
    app.read_with(&utility, |app, _| {
        let touch = app.physical_view.touch.expect("the string is held");
        assert!(!touch.sounding, "a pluck sounds when it is let go");
        assert_eq!(touch.pitch, 60);
        assert!((0.1..0.8).contains(&touch.at));
    });
    let pulled = grab + point(lane.size.width * 0.004, px(0.));
    harness::drag_to(&mut utility, pulled);
    harness::paint(&app, &mut utility);
    app.read_with(&utility, |app, _| {
        assert!(app.physical_view.touch.unwrap().pull > 0.45)
    });
    harness::release(&mut utility, pulled);
    harness::paint(&app, &mut utility);
    app.read_with(&utility, |app, _| {
        assert!(app.physical_view.touch.is_none());
        assert_eq!(
            app.physical_view.ringing,
            Some(60),
            "the plucked note rings on"
        );
        // A touch is a performance, not an edit.
        assert_eq!(app.project(), &before);
    });
    // The next touch damps the last one before it plays.
    harness::press(&mut utility, grab);
    app.read_with(&utility, |app, _| {
        assert!(app.physical_view.ringing.is_none())
    });
    harness::release(&mut utility, grab);
    utility.simulate_keystrokes("escape");
    harness::paint(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(app.physical_view.ringing.is_none());
        assert!(app.physical_view.source.is_none());
    });
}

#[gpui::test]
fn a_bow_and_a_breath_last_as_long_as_the_press(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    for id in ["auris.physical.violin", "auris.physical.clarinet"] {
        let (_, mut utility) = open_model(&app, cx, id);
        let lane = utility.debug_bounds("physical-motion").unwrap();
        let at = if id.ends_with("violin") {
            lane.center()
        } else {
            point(lane.center().x, lane.top() + lane.size.height * 0.05)
        };
        harness::press(&mut utility, at);
        harness::paint(&app, &mut utility);
        app.read_with(&utility, |app, _| {
            let touch = app.physical_view.touch.expect("the press is held");
            assert!(touch.sounding, "{id} sounds while pressed");
            assert!(touch.pull > 0.6, "strength {}", touch.pull);
        });
        harness::release(&mut utility, at);
        harness::paint(&app, &mut utility);
        app.read_with(&utility, |app, _| {
            assert!(app.physical_view.touch.is_none());
            assert!(app.physical_view.ringing.is_none(), "{id} stops on release");
        });
    }
}

#[gpui::test]
fn grand_black_key_releases_outside_the_keyboard(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    let (_, mut utility) = open_model(&app, cx, "auris.physical.piano");
    let grand = utility.debug_bounds("grand-piano").unwrap();
    assert!(grand.size.height > px(80.));
    for removed in [
        "physical-body-0",
        "physical-audition",
        "physical-resonance",
        "physical-resonance-plot",
    ] {
        assert!(utility.debug_bounds(removed).is_none(), "{removed}");
    }
    assert!(utility.debug_bounds("physical-exciter").is_some());
    let at = point(
        grand.left() + grand.size.width * 0.05,
        grand.top() + grand.size.height * 0.76,
    );
    harness::press(&mut utility, at);
    harness::paint(&app, &mut utility);
    app.read_with(&utility, |app, _| {
        assert_eq!(app.physical_view.touch.unwrap().pitch, 22);
    });
    let front = point(
        grand.left() + grand.size.width * 0.095,
        grand.top() + grand.size.height * 0.86,
    );
    for (position, expected) in [(front, Some(26)), (grand.center(), None), (at, Some(22))] {
        harness::drag_to(&mut utility, position);
        harness::paint(&app, &mut utility);
        app.read_with(&utility, |app, _| {
            let touch = app.physical_view.touch.unwrap();
            assert_eq!(touch.sounding.then_some(touch.pitch), expected);
        });
    }
    harness::release(&mut utility, grand.origin - point(px(2.), px(2.)));
    harness::paint(&app, &mut utility);
    app.read_with(&utility, |app, _| {
        assert!(app.physical_view.touch.is_none())
    });
}

#[gpui::test]
fn integrated_keys_change_octave_and_release_on_exit(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    let (_, mut utility) = open_model(&app, cx, "auris.synth.fm2");
    harness::click("physical-octave-up", &mut utility);
    harness::paint(&app, &mut utility);
    let b = utility.debug_bounds("physical-motion").unwrap();
    let at =
        |x: f32, y: f32| b.origin + point(b.size.width * (x / 1000.), b.size.height * (y / 440.));
    harness::press(&mut utility, at(38., 405.));
    harness::paint(&app, &mut utility);
    for (x, y, pitch) in [
        (38., 405., Some(60)),
        (60., 320., Some(61)),
        (346., 410., Some(72)),
        (346., 250., None),
    ] {
        harness::drag_to(&mut utility, at(x, y));
        harness::paint(&app, &mut utility);
        app.read_with(&utility, |app, _| {
            let t = app.physical_view.touch.unwrap();
            assert_eq!(t.sounding.then_some(t.pitch), pitch);
        });
    }
    harness::release(&mut utility, at(346., 250.));
    harness::paint(&app, &mut utility);
    app.read_with(&utility, |app, _| {
        assert!(app.physical_view.touch.is_none())
    });
}

#[gpui::test]
fn an_oscillator_is_drawn_as_its_waveform_and_played_like_a_key(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    for (id, pictures) in [
        ("auris.synth.fm2", ["synth-operators", "synth-sidebands"]),
        ("auris.synth.chiptune", ["synth-cycle", "synth-harmonics"]),
        ("auris.synth.supersaw", ["synth-stack", "synth-filter"]),
        ("auris.synth.pluck", ["synth-stack", "synth-filter"]),
        ("auris.synth.boom_bass", ["synth-punch", "synth-drive"]),
        ("auris.synth.sub_bass", ["synth-punch", "synth-harmonics"]),
    ] {
        let (track, mut utility) = open_model(&app, cx, id);
        for picture in pictures {
            assert!(
                utility.debug_bounds(picture).is_some(),
                "{id} draws {picture}"
            );
        }
        // The display gain and trails belong to bodies, not waveforms.
        assert!(utility.debug_bounds("physical-gain").is_none(), "{id}");
        app.update(&mut utility, |app, _| {
            // The patch's own cycle waits on the first lane before anything is played.
            let resting = app.oscillator_resting_cycle(track, id);
            assert_eq!(resting.len(), auris_session::MOTION_POINTS);
            assert!(resting.iter().any(|sample| sample.abs() > 0.5), "{id}");
        });
        let before = app.read_with(&utility, |app, _| app.project().clone());
        let lane = utility.debug_bounds("physical-motion").unwrap();
        let at = point(lane.center().x, lane.top() + lane.size.height * 0.25);
        harness::press(&mut utility, at);
        harness::paint(&app, &mut utility);
        app.read_with(&utility, |app, _| {
            let touch = app.physical_view.touch.expect("the key is held");
            assert!(touch.sounding, "{id} sounds as it is pressed");
            // A kick bass is auditioned two octaves down, where it is played.
            let audition = if id.contains("_bass") { 36 } else { 60 };
            assert_eq!(touch.pitch, audition, "{id}");
        });
        harness::release(&mut utility, at);
        harness::paint(&app, &mut utility);
        app.read_with(&utility, |app, _| {
            assert!(app.physical_view.touch.is_none());
            assert!(app.physical_view.ringing.is_none(), "{id} stops on release");
            assert_eq!(app.project(), &before);
        });
        // A sounding voice is drawn from its frame, and the patch follows the knobs.
        app.update(&mut utility, |app, cx| {
            let mut frame = MotionFrame {
                geometry: MotionGeometry::Oscillator,
                active: 1,
                ..Default::default()
            };
            frame.voices[0].pitch = 64.;
            frame.voices[0].level = 0.7;
            frame.voices[0].held = true;
            frame.voices[0].excitation = 2.5;
            for (n, point) in frame.voices[0].points.iter_mut().enumerate() {
                *point = (n as f32 * 0.1).sin() * 0.7;
            }
            app.physical_view.accept_frame(frame);
            app.physical_view.frozen = true;
            cx.notify();
        });
        harness::paint(&app, &mut utility);
        assert!(utility.debug_bounds("physical-motion").is_some(), "{id}");
    }
}

#[gpui::test]
fn an_electronic_kit_is_drawn_as_waveforms_and_struck_by_pad(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    for id in [
        "auris.synth.electro_kit",
        "auris.synth.edm_kit",
        "auris.synth.trap_kit",
    ] {
        let (track, mut utility) = open_model(&app, cx, id);
        for picture in ["synth-kick", "synth-metal"] {
            assert!(
                utility.debug_bounds(picture).is_some(),
                "{id} draws {picture}"
            );
        }
        // A kit is auditioned by pad, and starts on its kick.
        app.update(&mut utility, |app, _| {
            assert_eq!(app.physical_view.pitch, 36);
            assert!(app.physical_view.drum_preview);
            let resting = app.oscillator_resting_cycle(track, id);
            assert_eq!(resting.len(), auris_session::MOTION_POINTS);
            assert!(resting.iter().any(|sample| sample.abs() > 0.5), "{id}");
        });
        let lane = utility.debug_bounds("physical-motion").unwrap();
        let at = lane.origin + point(lane.size.width * 0.125, lane.size.height * 0.16);
        harness::press(&mut utility, at);
        harness::paint(&app, &mut utility);
        app.read_with(&utility, |app, _| {
            let touch = app.physical_view.touch.expect("the pad is struck");
            assert!(touch.sounding, "{id} sounds as it is struck");
            assert_eq!(touch.pitch, 36);
        });
        harness::release(&mut utility, at);
        harness::paint(&app, &mut utility);
        app.read_with(&utility, |app, _| {
            // A struck pad rings on after the press, as a drum does.
            assert_eq!(app.physical_view.ringing, Some(36), "{id}");
        });
    }
}

#[gpui::test]
fn each_body_is_drawn_as_the_thing_it_is(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    for (id, geometry) in [
        ("auris.physical.mallet", MotionGeometry::Bar),
        ("auris.physical.electric_piano", MotionGeometry::Bar),
        ("auris.physical.bell", MotionGeometry::Shell),
        ("auris.physical.clarinet", MotionGeometry::Bore),
        ("auris.physical.saxophone", MotionGeometry::Bore),
        ("auris.physical.tin_whistle", MotionGeometry::Bore),
        ("auris.physical.brass", MotionGeometry::Bore),
        ("auris.physical.harp", MotionGeometry::String),
        ("auris.physical.koto", MotionGeometry::String),
        ("auris.physical.timpani", MotionGeometry::Membrane),
        ("auris.physical.choir", MotionGeometry::Tract),
        ("auris.physical.bass", MotionGeometry::String),
        ("auris.physical.hammered_dulcimer", MotionGeometry::String),
    ] {
        let (_, mut utility) = open_model(&app, cx, id);
        let surface = utility.debug_bounds("physical-motion").unwrap();
        assert!(surface.size.height > px(60.), "{id}");
        app.update(&mut utility, |app, cx| {
            let mut frame = MotionFrame {
                geometry,
                active: 2,
                pedal: true,
                ..Default::default()
            };
            for (index, voice) in frame.voices.iter_mut().take(2).enumerate() {
                voice.pitch = 60. + index as f32 * 7.;
                voice.level = 0.6;
                voice.held = index == 0;
                voice.contact = 0.2;
                voice.excitation = 0.5;
                for (n, point) in voice.points.iter_mut().enumerate() {
                    *point = (n as f32 * 0.3).sin() * 0.04;
                }
                voice.modes = [0.9, 0.7, 0.5, 0.4, 0.6, 0.8, 0.6, 0.3];
            }
            app.physical_view.accept_frame(frame);
            app.physical_view.frozen = true;
            cx.notify();
        });
        harness::paint(&app, &mut utility);
        assert!(utility.debug_bounds("physical-motion").is_some(), "{id}");
    }
}

#[gpui::test]
fn a_bell_is_struck_around_its_rim(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    let (_, mut utility) = open_model(&app, cx, "auris.physical.bell");
    let cell = utility.debug_bounds("physical-motion").unwrap();
    let right = cell.origin + point(cell.size.width * 0.61, cell.size.height * (141. / 440.));
    harness::press(&mut utility, right);
    app.read_with(&utility, |app, _| {
        let touch = app.physical_view.touch.expect("the rim is struck");
        assert!(touch.sounding, "a bell sounds as it is struck");
        assert!(
            (touch.at - 0.25).abs() < 0.01,
            "a quarter turn, {}",
            touch.at
        );
    });
    harness::release(&mut utility, right);
    app.read_with(&utility, |app, _| {
        assert_eq!(app.physical_view.ringing, Some(60), "and rings on");
    });
}

#[gpui::test]
fn a_drum_head_is_struck_where_it_is_pressed(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    let track = app.update(cx, |app, cx| {
        let track = app.session.add_default_drum_track("Kit").unwrap();
        app.open_plugin_window(PluginSubject::Instrument(track));
        cx.notify();
        track
    });
    harness::paint(&app, cx);
    let handle = app.read_with(cx, |app, _| app.auxiliary_windows[&Surface::Plugin]);
    let mut utility = VisualTestContext::from_window(handle.into(), cx);
    // Tall enough that the audition card is on screen below the kit and its modes.
    harness::resize(&app, &mut utility, size(px(1080.), px(1100.)));
    app.read_with(&utility, |app, _| assert_eq!(app.physical_view.pitch, 36));
    let kit = utility.debug_bounds("physical-motion").unwrap();
    let center = kit.origin + point(kit.size.width * 0.5, kit.size.height * (322. / 440.));
    harness::press(&mut utility, center);
    app.read_with(&utility, |app, _| {
        let touch = app.physical_view.touch.unwrap();
        assert!(touch.sounding && touch.at < 0.05, "struck at the centre");
        assert_eq!(touch.pitch, 36);
    });
    harness::release(&mut utility, center);
    // Outside the circle is not the head.
    harness::press(&mut utility, kit.origin + point(px(1.), px(1.)));
    app.read_with(&utility, |app, _| {
        assert!(app.physical_view.touch.is_none());
        assert_eq!(app.physical_view.ringing, Some(36));
    });
    harness::release(&mut utility, kit.origin + point(px(1.), px(1.)));
    let snare = kit.origin + point(kit.size.width * 0.282, kit.size.height * (300. / 440.));
    harness::press(&mut utility, snare);
    harness::release(&mut utility, snare);
    app.read_with(&utility, |app, _| assert_eq!(app.physical_view.pitch, 38));
    utility.simulate_keystrokes("escape");
    harness::paint(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(app.plugin_window.is_none());
        assert!(app.session.has_instrument_motion(track));
    });
}

#[gpui::test]
fn physical_editor_supports_preview_freeze_parameter_undo_and_escape(
    cx: &mut gpui::TestAppContext,
) {
    let (app, cx) = harness::open(cx);
    let (track, target, descriptor, before) = app.update(cx, |app, cx| {
        let track = app
            .session
            .add_instrument_track("Violin", "auris.physical.violin")
            .unwrap();
        let descriptor = app
            .session
            .instrument_descriptors(track)
            .iter()
            .find(|d| d.key == "bow_response")
            .unwrap()
            .clone();
        let target = ParamTarget::Instrument {
            track,
            param: descriptor.id,
        };
        let before = app.session.param_value(target, &descriptor);
        app.open_plugin_window(PluginSubject::Instrument(track));
        cx.notify();
        (track, target, descriptor, before)
    });
    harness::paint(&app, cx);
    let handle = app.read_with(cx, |app, _| app.auxiliary_windows[&Surface::Plugin]);
    let mut utility = VisualTestContext::from_window(handle.into(), cx);
    assert!(utility.debug_bounds("physical-motion").is_some());
    harness::click("physical-gain", &mut utility);
    app.read_with(&utility, |app, _| assert_eq!(app.physical_view.gain, 96.));
    // Re-enter the native button through the real tab order. Mouse activation may leave
    // focus on the button, so walk out and back in before testing keyboard activation.
    utility.simulate_keystrokes("shift-tab tab");
    utility.simulate_keystrokes("enter");
    utility.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    app.read_with(&utility, |app, _| assert_eq!(app.physical_view.gain, 6.));
    harness::resize(&app, &mut utility, size(px(1080.), px(900.)));
    let violin = utility.debug_bounds("physical-motion").unwrap();
    harness::press(&mut utility, violin.center());
    harness::paint(&app, &mut utility);
    app.read_with(&utility, |app, _| {
        assert!(app.physical_view.touch.unwrap().sounding)
    });
    harness::release(&mut utility, violin.center());
    harness::resize(&app, &mut utility, size(px(520.), px(560.)));
    // No audio device exists in this harness: supply a captured-frame fixture for the
    // presentation-only resume gesture. DSP-to-monitor integration has numerical tests.
    app.update(&mut utility, |app, cx| {
        app.physical_view.frame = Some(MotionFrame {
            active: 1,
            ..Default::default()
        });
        app.toggle_physical_freeze();
        cx.notify();
    });
    app.read_with(&utility, |app, _| assert!(app.physical_view.frozen));
    harness::click("physical-freeze", &mut utility);
    app.read_with(&utility, |app, _| assert!(!app.physical_view.frozen));
    let body = utility.debug_bounds("pw-body").unwrap();
    utility.simulate_event(gpui::ScrollWheelEvent {
        position: body.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-10000.))),
        ..Default::default()
    });
    harness::paint(&app, &mut utility);
    let selector = Box::leak(format!("pw-inst-param-{}", descriptor.id.0).into_boxed_str());
    let bounds = utility.debug_bounds(selector).unwrap();
    harness::drag(
        &mut utility,
        bounds.center(),
        bounds.center() + point(px(60.), px(0.)),
    );
    app.read_with(&utility, |app, _| {
        assert_ne!(app.session.param_value(target, &descriptor), before)
    });
    utility.dispatch_action(crate::actions::Undo);
    app.read_with(&utility, |app, _| {
        assert_eq!(app.session.param_value(target, &descriptor), before)
    });
    utility.simulate_keystrokes("escape");
    harness::paint(&app, cx);
    app.read_with(cx, |app, _| {
        assert!(!app.physical_view.playing);
        assert!(app.plugin_window.is_none());
        assert!(app.session.has_instrument_motion(track));
    });
}

#[gpui::test]
fn nonphysical_instrument_replaces_the_motion_surface_and_releases_preview(
    cx: &mut gpui::TestAppContext,
) {
    let (app, cx) = harness::open(cx);
    app.update(cx, |app, cx| {
        let physical = app
            .session
            .add_instrument_track("Guitar", "auris.physical.guitar")
            .unwrap();
        app.open_plugin_window(PluginSubject::Instrument(physical));
        app.poll_physical_view();
        app.toggle_physical_preview(cx);
        assert!(app.physical_view.playing);
        app.physical_view.ringing = Some(64);
        app.physical_view.effects_disabled = true;
        app.physical_view.accept_frame(MotionFrame {
            active: 1,
            ..Default::default()
        });
        assert!(!app.physical_view.history.is_empty());
        let plain = app
            .session
            .add_instrument_track("Noise", "auris.synth.noisedrum")
            .unwrap();
        app.open_plugin_window(PluginSubject::Instrument(plain));
        app.poll_physical_view();
        assert!(!app.physical_view.playing);
        assert!(app.physical_view.ringing.is_none());
        assert!(app.physical_view.source.is_none());
        assert!(app.physical_view.frame.is_none());
        assert!(app.physical_view.history.is_empty());
        assert!(app.physical_view.effects_disabled);
        cx.notify();
    });
    harness::paint(&app, cx);
}

/// Reads one of a track's instrument parameters by key.
fn param(app: &Entity<AurisApp>, cx: &mut VisualTestContext, track: TrackId, key: &str) -> f32 {
    app.update(cx, |app, _| app.instrument_param(track, key).unwrap())
}

/// Opens `id` in a window tall enough that the patch's pictures are on screen without
/// scrolling.
fn open_tall(
    app: &Entity<AurisApp>,
    cx: &mut VisualTestContext,
    id: &str,
) -> (TrackId, VisualTestContext) {
    let (track, mut utility) = open_model(app, cx, id);
    harness::resize(app, &mut utility, size(px(1080.), px(1600.)));
    harness::paint(app, &mut utility);
    (track, utility)
}

/// Drags across a picture from its centre by `(dx, dy)` pixels and lets go.
fn drag_plot(
    app: &Entity<AurisApp>,
    cx: &mut VisualTestContext,
    selector: &'static str,
    from: (f32, f32),
    by: (f32, f32),
) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    assert!(
        app.read_with(cx, |app, _| app.drag.is_none()),
        "nothing is held before {selector}"
    );
    let at = point(
        bounds.center().x + px(from.0),
        bounds.center().y + px(from.1),
    );
    let to = point(at.x + px(by.0), at.y + px(by.1));
    harness::press(cx, at);
    harness::paint(app, cx);
    harness::drag_to(cx, point(at.x + px(by.0 / 2.), at.y + px(by.1 / 2.)));
    harness::paint(app, cx);
    harness::drag_to(cx, to);
    harness::paint(app, cx);
    harness::release(cx, to);
    harness::paint(app, cx);
}

#[gpui::test]
fn the_subtractive_pictures_are_dragged_like_curves(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    let (track, mut utility) = open_tall(&app, cx, "auris.synth.pad");
    let cutoff = param(&app, &mut utility, track, "cutoff");
    let resonance = param(&app, &mut utility, track, "resonance");
    // Right and up: the knee moves to a higher harmonic and peaks harder.
    drag_plot(&app, &mut utility, "synth-filter", (0., 0.), (60., -30.));
    let opened = param(&app, &mut utility, track, "cutoff");
    let peaked = param(&app, &mut utility, track, "resonance");
    assert!(opened > cutoff + 100., "{cutoff} Hz → {opened} Hz");
    assert!(peaked > resonance + 0.1, "{resonance} → {peaked}");
    // The whole drag, both parameters, is one step back.
    app.update(&mut utility, |app, _| {
        app.session.undo();
    });
    assert_eq!(param(&app, &mut utility, track, "cutoff"), cutoff);
    assert_eq!(param(&app, &mut utility, track, "resonance"), resonance);

    // A stack widens whichever side it is pulled out from, and the axis holds still under it.
    let detune = param(&app, &mut utility, track, "detune");
    drag_plot(&app, &mut utility, "synth-stack", (-40., 0.), (-30., 0.));
    let left = param(&app, &mut utility, track, "detune");
    assert!(left > detune, "pulled left: {detune} → {left}");
    drag_plot(&app, &mut utility, "synth-stack", (40., 0.), (30., 0.));
    let right = param(&app, &mut utility, track, "detune");
    assert!(right > left, "pulled right: {left} → {right}");
    // Down lowers the side copies.
    let mix = param(&app, &mut utility, track, "mix");
    drag_plot(&app, &mut utility, "synth-stack", (40., 0.), (0., 20.));
    assert!(param(&app, &mut utility, track, "mix") < mix);

    // The wheel adds a copy a notch.
    let copies = param(&app, &mut utility, track, "unison");
    let stack = utility.debug_bounds("synth-stack").unwrap();
    utility.simulate_event(gpui::ScrollWheelEvent {
        position: stack.center(),
        delta: gpui::ScrollDelta::Lines(point(0., -1.)),
        ..Default::default()
    });
    harness::paint(&app, &mut utility);
    let after = param(&app, &mut utility, track, "unison");
    assert_eq!((after - copies).abs(), 1.0, "{copies} → {after}");

    // A double click puts the filter back where the patch has it.
    drag_plot(&app, &mut utility, "synth-filter", (0., 0.), (40., -20.));
    let filter = utility.debug_bounds("synth-filter").unwrap();
    harness::double_click(&mut utility, filter.center());
    harness::paint(&app, &mut utility);
    let defaults = app.update(&mut utility, |app, _| {
        let descriptors = app.session.instrument_descriptors(track);
        let default = |key: &str| {
            descriptors
                .iter()
                .find(|descriptor| descriptor.key == key)
                .unwrap()
                .default
        };
        (default("cutoff"), default("resonance"))
    });
    assert_eq!(param(&app, &mut utility, track, "cutoff"), defaults.0);
    assert_eq!(param(&app, &mut utility, track, "resonance"), defaults.1);
}

#[gpui::test]
fn the_fm_and_chiptune_pictures_take_a_drag(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    let (track, mut utility) = open_tall(&app, cx, "auris.synth.fm2");
    let ratio = param(&app, &mut utility, track, "ratio");
    let index = param(&app, &mut utility, track, "index");
    drag_plot(&app, &mut utility, "synth-sidebands", (0., 0.), (40., -20.));
    assert!(param(&app, &mut utility, track, "ratio") > ratio);
    assert!(param(&app, &mut utility, track, "index") > index);

    let (track, mut utility) = open_tall(&app, cx, "auris.synth.chiptune");
    assert!(utility.debug_bounds("synth-chip-stack").is_some());
    let width = param(&app, &mut utility, track, "pulse_width");
    let bits = param(&app, &mut utility, track, "bits");
    // The default square: sideways moves the duty cycle, down crushes the bits.
    drag_plot(&app, &mut utility, "synth-cycle", (0., 0.), (-40., 40.));
    assert!(param(&app, &mut utility, track, "pulse_width") < width);
    assert!(param(&app, &mut utility, track, "bits") < bits);
    let spread = param(&app, &mut utility, track, "spread");
    drag_plot(&app, &mut utility, "synth-chip-stack", (30., 0.), (40., 0.));
    assert!(param(&app, &mut utility, track, "spread") > spread);
}

#[gpui::test]
fn the_integrated_soundboard_switches_to_decay(cx: &mut gpui::TestAppContext) {
    use super::super::physical_stage::Resonance;
    let (app, cx) = harness::open(cx);
    let (_, mut utility) = open_model(&app, cx, "auris.physical.violin");
    app.read_with(&utility, |app, _| {
        assert_eq!(app.physical_view.resonance, Resonance::Body);
    });
    // Frames with partials in them are drawn in both pictures without complaint.
    for resonance in [Resonance::Body, Resonance::Decay] {
        app.update(&mut utility, |app, cx| {
            app.physical_view.resonance = resonance;
            for step in 0..4 {
                let mut frame = MotionFrame {
                    active: 1,
                    ..Default::default()
                };
                frame.voices[0].pitch = 60.;
                frame.voices[0].level = 0.5;
                frame.voices[0].held = true;
                frame.voices[0].partials[0] = 0.05 / (step + 1) as f32;
                frame.voices[0].partials[1] = 0.02;
                frame.voices[0].scope[4] = 0.6;
                frame.body[0] = 0.01;
                frame.body[1] = -0.004;
                app.physical_view.accept_frame(frame);
            }
            cx.notify();
        });
        harness::paint(&app, &mut utility);
        assert!(utility.debug_bounds("physical-motion").is_some());
    }
    // The choice and the angle outlive the window being pointed at another instrument.
    let (_, utility) = open_model(&app, cx, "auris.physical.guitar");
    app.read_with(&utility, |app, _| {
        assert_eq!(app.physical_view.resonance, Resonance::Decay);
    });
    // A pipe has no box: only its decay is there to turn, whatever was chosen.
    let (_, mut utility) = open_model(&app, cx, "auris.physical.tin_whistle");
    assert!(utility.debug_bounds("physical-resonance").is_none());
    assert!(utility.debug_bounds("physical-exciter").is_some());
}

#[gpui::test]
fn sustain_pedal_keeps_toolbar_controls_stationary(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    let (_, mut utility) = open_model(&app, cx, "auris.physical.piano");

    let mut bounds = |pedal: bool| {
        app.update(&mut utility, |app, cx| {
            let mut frame = MotionFrame {
                geometry: MotionGeometry::String,
                active: 1,
                pedal,
                ..Default::default()
            };
            frame.voices[0].pitch = 60.;
            frame.voices[0].level = 0.6;
            frame.voices[0].held = true;
            app.physical_view.accept_frame(frame);
            app.physical_view.frozen = true;
            cx.notify();
        });
        harness::paint(&app, &mut utility);
        utility
            .debug_bounds("physical-toolbar-resonance")
            .expect("piano toolbar shows resonance control")
    };

    let without_pedal = bounds(false);
    let with_pedal = bounds(true);
    assert_eq!(
        without_pedal.origin, with_pedal.origin,
        "sustain pedal state must not shift toolbar controls to its right"
    );
}

#[gpui::test]
fn every_instrument_choice_has_its_own_picture(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    for (id, key) in [
        ("auris.physical.electric_piano", "instrument"),
        ("auris.physical.koto", "instrument"),
        ("auris.physical.sitar", "instrument"),
        ("auris.physical.erhu", "instrument"),
        ("auris.physical.handpan", "instrument"),
        ("auris.physical.taiko", "instrument"),
        ("auris.physical.bagpipe", "instrument"),
        ("auris.physical.shakuhachi", "instrument"),
        ("auris.physical.ocarina", "instrument"),
        ("auris.physical.organ", "instrument"),
        ("auris.physical.mallet", "bar"),
        ("auris.physical.bell", "bell"),
        ("auris.physical.tin_whistle", "instrument"),
        ("auris.physical.brass", "instrument"),
    ] {
        let (track, mut utility) = open_model(&app, cx, id);
        let count = choices(&app, &mut utility, track, key);
        assert!(count > 1, "{id} should offer multiple `{key}` choices");
        let mut seen = std::collections::BTreeSet::new();
        for value in 0..count {
            choose(&app, &mut utility, track, key, value);
            let choice = app.read_with(&utility, |app, _| app.physical_view.choice);
            assert_eq!(choice.instrument, value, "{id}.{key}");
            seen.insert(picture_of(id, choice));
            sound(&app, &mut utility, id, 60);
            assert!(
                utility.debug_bounds("physical-motion").is_some(),
                "{id} choice {value} should render motion surface"
            );
            quiet(&app, &mut utility);
        }
        assert!(
            seen.len() > 1,
            "{id} choices should not collapse to a single picture: {seen:?}"
        );
    }
}

/// The place at `(x, y)` of the thousand by 440 drawing an instrument is laid out in.
fn on_drawing(cx: &mut VisualTestContext, x: f32, y: f32) -> Point<Pixels> {
    let b = cx.debug_bounds("physical-motion").unwrap();
    b.origin + point(b.size.width * (x / 1000.), b.size.height * (y / 440.))
}

#[gpui::test]
fn another_instrument_is_brought_to_an_octave_it_reaches(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    for (id, from, to, button, shift, settled, lowest) in [
        // Piccolo to flute, and bassoon to clarinet.
        (
            "auris.physical.tin_whistle",
            2,
            1,
            "physical-octave-down",
            -60,
            -48,
            0,
        ),
        (
            "auris.physical.clarinet",
            3,
            0,
            "physical-octave-up",
            60,
            36,
            84,
        ),
    ] {
        let (track, mut utility) = open_model(&app, cx, id);
        choose(&app, &mut utility, track, "instrument", from);
        for _ in 0..5 {
            harness::click(button, &mut utility);
            harness::paint(&app, &mut utility);
        }
        let key = on_drawing(&mut utility, 38., 405.);
        harness::press(&mut utility, key);
        harness::paint(&app, &mut utility);
        let offset = app.read_with(&utility, |app, _| {
            assert_eq!(app.physical_view.key_shift, shift, "{id}");
            assert!(app.physical_view.touch.unwrap().sounding);
            i16::from(app.physical_view.pitch) - i16::from(shift)
        });

        choose(&app, &mut utility, track, "instrument", to);
        app.read_with(&utility, |app, _| {
            assert_eq!(app.physical_view.key_shift, settled, "{id}");
            // The chosen note moves with the keyboard it was chosen on.
            assert_eq!(
                i16::from(app.physical_view.pitch) - i16::from(settled),
                offset,
                "{id}"
            );
            assert!(
                app.physical_view.touch.is_none(),
                "{id}: the note is let go"
            );
            assert!(app.physical_view.key_pointer.is_none());
        });
        harness::release(&mut utility, key);

        harness::press(&mut utility, key);
        harness::paint(&app, &mut utility);
        app.read_with(&utility, |app, _| {
            assert_eq!(app.physical_view.touch.unwrap().pitch, lowest, "{id}");
        });
        harness::release(&mut utility, key);
    }
}

#[test]
fn every_keyboard_keeps_all_its_keys_wherever_it_settles() {
    use instrument::{Kind, Winds, keyboard};
    for wind in [Winds::Piccolo, Winds::Flute, Winds::Trombone, Winds::Tuba] {
        let kind = Kind::Wind(wind, 0);
        for shift in i8::MIN..=i8::MAX {
            let settled = kind.nearest_shift(shift);
            assert!(kind.reaches(settled), "{wind:?} at {shift}");
            assert_eq!(settled == shift, kind.reaches(shift), "{wind:?} at {shift}");
            let low = kind.low().saturating_add_signed(settled);
            assert_eq!(keyboard(low).count(), 37, "{wind:?} at {shift}");
            assert_eq!(
                keyboard(low).next().unwrap().pitch,
                kind.lowest_key(settled)
            );
            // One that has not settled yet is short of keys rather than a panic.
            let low = kind.low().saturating_add_signed(shift);
            assert!(keyboard(low).all(|key| key.pitch <= 127));
        }
    }
}

#[gpui::test]
fn a_frozen_picture_stays_the_instrument_it_was_taken_from(cx: &mut gpui::TestAppContext) {
    const ID: &str = "auris.physical.tin_whistle";
    let (app, cx) = harness::open(cx);
    let (track, mut utility) = open_model(&app, cx, ID);
    choose(&app, &mut utility, track, "instrument", 1);
    sound(&app, &mut utility, ID, 60);
    let frozen = app.read_with(&utility, |app, _| app.physical_view.frame);
    choose(&app, &mut utility, track, "instrument", 2);
    app.read_with(&utility, |app, _| {
        assert_eq!(app.physical_view.choice.instrument, 1);
        assert_eq!(app.physical_view.frame, frozen);
    });
    app.update(&mut utility, |app, _| app.toggle_physical_freeze());
    app.read_with(&utility, |app, _| {
        assert!(!app.physical_view.frozen);
        assert_eq!(app.physical_view.choice.instrument, 2);
        // The old instrument's motion is not drawn on the new one's body: all there is to show
        // is what the session has now, which is silence.
        let view = &app.physical_view;
        assert!(
            view.frame
                .iter()
                .chain(&view.history)
                .all(|frame| frame.active == 0)
        );
    });
}

#[gpui::test]
fn toolbar_buttons_stay_where_they_are_as_their_labels_change(cx: &mut gpui::TestAppContext) {
    const ID: &str = "auris.physical.piano";
    const CONTROLS: [&str; 4] = [
        "physical-gain",
        "physical-effects",
        "physical-freeze",
        "physical-toolbar-resonance",
    ];
    let (app, cx) = harness::open(cx);
    let (_, mut utility) = open_model(&app, cx, ID);
    for language in [Language::English, Language::Japanese] {
        app.update(&mut utility, |app, _| app.language = language);
        quiet(&app, &mut utility);
        sound(&app, &mut utility, ID, 60);
        let places = |cx: &mut VisualTestContext| CONTROLS.map(|name| cx.debug_bounds(name));
        let before = places(&mut utility);
        assert!(before.iter().all(Option::is_some));
        for button in [
            "physical-gain",
            "physical-gain",
            "physical-gain",
            "physical-effects",
            "physical-effects",
            "physical-freeze",
        ] {
            harness::click(button, &mut utility);
            harness::paint(&app, &mut utility);
            assert_eq!(places(&mut utility), before, "{language:?}: {button}");
        }
        app.read_with(&utility, |app, _| assert!(!app.physical_view.frozen));
    }
}

#[gpui::test]
fn the_caption_is_one_line_whatever_it_says(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    for id in [
        "auris.physical.piano",
        "auris.physical.violin",
        "auris.synth.drumkit",
    ] {
        let (_, mut utility) = open_model(&app, cx, id);
        let mut heights = Vec::new();
        for width in [1080., 360.] {
            harness::resize(&app, &mut utility, size(px(width), px(1600.)));
            quiet(&app, &mut utility);
            heights.push(
                utility
                    .debug_bounds("physical-caption")
                    .unwrap()
                    .size
                    .height,
            );
            sound(&app, &mut utility, id, 60);
            heights.push(
                utility
                    .debug_bounds("physical-caption")
                    .unwrap()
                    .size
                    .height,
            );
        }
        assert!(heights[0] > px(0.));
        // The same whatever it says, and one line in a narrow card too: the layout rounds an
        // edge to the pixel it falls on, so heights can differ by up to one pixel when the
        // caption starts on a fractional y coordinate.
        assert!(
            (heights[0] - heights[1]).abs() <= px(1.),
            "{id}: {heights:?}"
        );
        assert!(
            (heights[2] - heights[3]).abs() <= px(1.),
            "{id}: {heights:?}"
        );
        assert!(
            (heights[0] - heights[2]).abs() <= px(1.),
            "{id}: {heights:?}"
        );
    }
}

#[gpui::test]
fn the_two_bells_of_an_agogo_are_struck_apart(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    let (track, mut utility) = open_model(&app, cx, "auris.physical.taiko");
    choose(&app, &mut utility, track, "instrument", 3);
    let mut strike = |x: f32| {
        let at = on_drawing(&mut utility, x, 170.);
        harness::press(&mut utility, at);
        harness::paint(&app, &mut utility);
        let pitch = app.read_with(&utility, |app, _| app.physical_view.touch.unwrap().pitch);
        harness::release(&mut utility, at);
        harness::paint(&app, &mut utility);
        pitch
    };
    let (low, high, again) = (strike(464.), strike(576.), strike(464.));
    assert!(low < high, "{low} and {high}");
    assert_eq!(low, again);
}

#[gpui::test]
fn a_note_ends_when_the_window_stops_hearing_the_pointer(cx: &mut gpui::TestAppContext) {
    let (app, cx) = harness::open(cx);
    let (_, mut utility) = open_model(&app, cx, "auris.physical.violin");
    let at = on_drawing(&mut utility, 500., 220.);
    let held = |cx: &VisualTestContext| app.read_with(cx, |app, _| app.physical_view.touch);

    // Let go outside the window: the pointer comes back with no button held.
    harness::press(&mut utility, at);
    harness::paint(&app, &mut utility);
    assert!(held(&utility).unwrap().sounding);
    utility.simulate_mouse_move(at, None, gpui::Modifiers::none());
    assert_eq!(held(&utility), None);
    harness::release(&mut utility, at);

    // Another window takes the focus with the bow still down.
    utility.update(|window, _| window.activate_window());
    harness::paint(&app, &mut utility);
    harness::press(&mut utility, at);
    harness::paint(&app, &mut utility);
    assert!(held(&utility).unwrap().sounding);
    utility.deactivate_window();
    harness::paint(&app, &mut utility);
    assert_eq!(held(&utility), None);
}

#[test]
fn only_a_string_that_has_not_sounded_is_drawn_pulled_aside() {
    use instrument::{Bowing, Kind};
    let press = |plucked: bool| {
        Kind::Bowed(Bowing::Violin, plucked)
            .hit(780., 220., 60, 0)
            .unwrap()
    };
    assert!(press(false).pulled().is_none(), "a bow holds nothing aside");
    let mut pizzicato = press(true);
    assert_eq!(
        pizzicato.pulled(),
        Some(pulled_string(pizzicato.at, pizzicato.pull))
    );
    pizzicato.sounding = true;
    assert!(pizzicato.pulled().is_none());
}
