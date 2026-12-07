//! Editor entry points keep native windows, parameter access, and bypass separate.

use super::*;
use crate::auxiliary_window::Surface;
use crate::harness::{choose, click, paint, resize, with_a_clip};
use crate::theme::Theme;
use gpui::{TestAppContext, size};

fn selector(id: impl Into<gpui::ElementId>) -> &'static str {
    Box::leak(id.into().to_string().into_boxed_str())
}

#[gpui::test]
fn instrument_action_reuses_the_parameter_window_and_menu_supports_keyboard(
    cx: &mut TestAppContext,
) {
    let (app, cx, track, _) = with_a_clip(cx);
    app.update(cx, |this, _| {
        this.select_track(track);
        this.panels.show(crate::dock::Panel::Inspector);
    });
    paint(&app, cx);
    click("inst-open", cx);
    paint(&app, cx);
    let first = app.read_with(cx, |this, _| {
        assert_eq!(
            this.plugin_window.unwrap().subject,
            PluginSubject::Instrument(track)
        );
        this.auxiliary_windows[&Surface::Plugin].window_id()
    });
    click("inst-open", cx);
    paint(&app, cx);
    app.read_with(cx, |this, _| {
        assert_eq!(this.auxiliary_windows[&Surface::Plugin].window_id(), first);
    });
    click("inst-menu", cx);
    paint(&app, cx);
    cx.simulate_keystrokes("escape");
    paint(&app, cx);
    assert!(app.read_with(cx, |this, _| this.menu.is_none()));
    // Escape preserves the trigger's focus, so Enter can open the same menu again.
    cx.simulate_keystrokes("enter");
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    paint(&app, cx);
    assert!(app.read_with(cx, |this, _| this.menu.is_some()));
    // Enter on the open menu closes it. Its release must not press the restored trigger.
    cx.simulate_keystrokes("enter");
    paint(&app, cx);
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    paint(&app, cx);
    assert!(app.read_with(cx, |this, _| this.menu.is_none()));
    cx.simulate_keystrokes("enter");
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    paint(&app, cx);
    assert!(app.read_with(cx, |this, _| this.menu.is_some()));
    choose(
        &app,
        cx,
        &MenuCommand::ClosePluginEditor(PluginSubject::Instrument(track)),
    );
    paint(&app, cx);
    assert!(app.read_with(cx, |this, _| this.plugin_window.is_none()));
}

#[gpui::test]
fn closing_a_menu_preserves_an_explicit_move_to_another_pane(cx: &mut TestAppContext) {
    let (app, cx, track, _) = with_a_clip(cx);
    app.update(cx, |this, _| {
        this.select_track(track);
        this.panels.show(crate::dock::Panel::Inspector);
    });
    paint(&app, cx);
    click("inst-menu", cx);
    paint(&app, cx);
    assert!(app.read_with(cx, |this, _| this.menu.is_some()));

    // Menu commands can deliberately send the keyboard to an editor. Teardown must preserve
    // that destination instead of sending it back to the menu's trigger.
    cx.update(|window, cx| {
        app.update(cx, |this, cx| {
            this.close_menu();
            this.focus_pane(crate::app::Pane::Arrangement, window);
            cx.notify();
        });
    });
    paint(&app, cx);
    cx.update(|window, cx| {
        app.read_with(cx, |this, cx| {
            assert!(this.pane_focused(crate::app::Pane::Arrangement, window, cx));
        });
    });
}

#[gpui::test]
fn bypassed_effect_opens_from_inspector_and_mixer_without_changing_audio(cx: &mut TestAppContext) {
    let (app, cx, track, _) = with_a_clip(cx);
    let slot = app.update(cx, |this, _| {
        this.select_track(track);
        // The performance section opens with every dial showing and reaches past the bottom of
        // the test window, so the controls below it would be clicked off-screen.
        this.inspector_collapsed[crate::ui::inspector::InspectorSection::Performance as usize] =
            true;
        this.panels.show(crate::dock::Panel::Inspector);
        this.panels.show(crate::dock::Panel::Mixer);
        this.mixer_graph_visible = false;
        let slot = this
            .session
            .add_effect(Some(track), "auris.fx.reverb")
            .unwrap();
        this.session.set_effect_enabled(Some(track), slot, false);
        slot
    });
    let key = crate::ui::inspector::insert_element_key(Some(slot));
    let subject = PluginSubject::Insert {
        track: Some(track),
        slot,
    };
    paint(&app, cx);
    click(selector(("insert-open", key)), cx);
    paint(&app, cx);
    app.read_with(cx, |this, _| {
        assert_eq!(this.plugin_window.unwrap().subject, subject);
        assert_eq!(this.session.effect_enabled(Some(track), slot), Some(false));
    });
    click(selector(("mixer-fx", key)), cx);
    paint(&app, cx);
    app.read_with(cx, |this, _| {
        assert_eq!(this.plugin_window.unwrap().subject, subject);
        assert_eq!(this.session.effect_enabled(Some(track), slot), Some(false));
    });
    click(selector(("insert-menu", key)), cx);
    paint(&app, cx);
    choose(&app, cx, &MenuCommand::PluginParameters(subject));
    paint(&app, cx);
    assert_eq!(
        app.read_with(cx, |this, _| this.plugin_window.unwrap().subject),
        subject
    );
    click(selector(("fx-enabled", key)), cx);
    assert_eq!(
        app.read_with(cx, |this, _| this.session.effect_enabled(Some(track), slot)),
        Some(true)
    );
}

#[gpui::test]
fn editor_controls_fit_translations_themes_and_larger_type(cx: &mut TestAppContext) {
    let (app, cx, track, _) = with_a_clip(cx);
    let slot = app.update(cx, |this, _| {
        this.select_track(track);
        this.panels.show(crate::dock::Panel::Inspector);
        this.panels.show(crate::dock::Panel::Mixer);
        this.mixer_graph_visible = false;
        this.session
            .add_effect(Some(track), "auris.fx.reverb")
            .unwrap()
    });
    let key = crate::ui::inspector::insert_element_key(Some(slot));
    for (language, font_size, scheme) in [
        (
            auris_i18n::Language::Japanese,
            12.,
            &crate::theme::SCHEMES[0],
        ),
        (
            auris_i18n::Language::English,
            18.,
            crate::theme::SCHEMES.iter().find(|s| s.base > 0.5).unwrap(),
        ),
    ] {
        app.update(cx, |this, _| {
            this.language = language;
            this.theme = Theme::from_scheme(scheme);
        });
        cx.update(|window, _| window.set_rem_size(px(font_size)));
        resize(&app, cx, size(px(1280.), px(900.)));
        for (row, action, menu) in [
            ("instrument-editor-row", "inst-open", "inst-menu"),
            (
                selector(gpui::SharedString::from(format!("insert-editor-row-{key}"))),
                selector(("insert-open", key)),
                selector(("insert-menu", key)),
            ),
            (
                selector(gpui::SharedString::from(format!(
                    "{}-row",
                    gpui::ElementId::from(("mixer-fx", key))
                ))),
                selector(("mixer-fx", key)),
                selector(gpui::SharedString::from(format!(
                    "{}-menu",
                    gpui::ElementId::from(("mixer-fx", key))
                ))),
            ),
        ] {
            let row = cx.debug_bounds(row).unwrap();
            for control in [action, menu] {
                let bounds = cx.debug_bounds(control).unwrap();
                assert!(
                    bounds.left() >= row.left() && bounds.right() <= row.right() + px(1.),
                    "{control} escaped its row: {bounds:?} / {row:?}"
                );
            }
        }
    }
}

#[gpui::test]
#[ignore = "requires AURIS_VST3_SMOKE_PLUGIN with a native instrument editor"]
fn instrument_button_opens_native_editor_directly_and_parameters_remain_separate(
    cx: &mut TestAppContext,
) {
    let path = std::path::PathBuf::from(std::env::var_os("AURIS_VST3_SMOKE_PLUGIN").unwrap());
    let (app, cx, track, _) = with_a_clip(cx);
    app.update(cx, |this, _| {
        let info = this
            .session
            .vst3_plugins_in(&path)
            .unwrap()
            .into_iter()
            .find(|info| info.has_gui)
            .unwrap();
        this.session
            .set_vst3_instrument(track, &path, &info.class_id)
            .unwrap();
        this.session.poll();
        this.select_track(track);
    });
    paint(&app, cx);
    click("inst-open", cx);
    paint(&app, cx);
    app.read_with(cx, |this, _| {
        assert!(
            this.session
                .plugin_window_is_open(HostedWindow::Instrument(track))
        );
        assert!(
            this.plugin_window.is_none(),
            "the parameter window must not be an intermediate step"
        );
    });
    click("inst-open", cx);
    assert!(app.read_with(cx, |this, _| {
        this.session
            .plugin_window_is_open(HostedWindow::Instrument(track))
    }));
    click("inst-menu", cx);
    paint(&app, cx);
    choose(
        &app,
        cx,
        &MenuCommand::PluginParameters(PluginSubject::Instrument(track)),
    );
    paint(&app, cx);
    app.read_with(cx, |this, _| {
        assert_eq!(
            this.plugin_window.unwrap().subject,
            PluginSubject::Instrument(track)
        );
        assert!(
            this.session
                .plugin_window_is_open(HostedWindow::Instrument(track))
        );
    });
    app.update(cx, |this, _| {
        this.close_plugin_editor(PluginSubject::Instrument(track));
        this.close_plugin_window();
    });
}

#[gpui::test]
#[ignore = "requires AURIS_CLAP_EFFECT_SMOKE_PLUGIN with a native effect editor"]
fn effect_button_opens_native_editor_without_changing_bypass(cx: &mut TestAppContext) {
    let path =
        std::path::PathBuf::from(std::env::var_os("AURIS_CLAP_EFFECT_SMOKE_PLUGIN").unwrap());
    let (app, cx, track, _) = with_a_clip(cx);
    let slot = app.update(cx, |this, _| {
        let info = this
            .session
            .hosted_plugins_in(&path)
            .unwrap()
            .into_iter()
            .find(|info| info.kind == PluginKind::Effect)
            .unwrap();
        let slot = this
            .session
            .add_hosted_effect(Some(track), &path, &info.clap_id)
            .unwrap();
        this.session.set_effect_enabled(Some(track), slot, false);
        this.session.poll();
        this.select_track(track);
        slot
    });
    let key = crate::ui::inspector::insert_element_key(Some(slot));
    paint(&app, cx);
    click(selector(("insert-open", key)), cx);
    paint(&app, cx);
    app.read_with(cx, |this, _| {
        assert!(
            this.session
                .plugin_window_is_open(HostedWindow::Effect(slot))
        );
        assert!(this.plugin_window.is_none());
        assert_eq!(this.session.effect_enabled(Some(track), slot), Some(false));
    });
    click(selector(("insert-open", key)), cx);
    app.read_with(cx, |this, _| {
        assert!(
            this.session
                .plugin_window_is_open(HostedWindow::Effect(slot))
        );
        assert_eq!(this.session.effect_enabled(Some(track), slot), Some(false));
    });
    app.update(cx, |this, _| {
        this.close_plugin_editor(PluginSubject::Insert {
            track: Some(track),
            slot,
        })
    });
}

#[gpui::test]
fn a_sample_loaded_from_the_window_puts_the_track_on_the_sampler(cx: &mut TestAppContext) {
    let (app, cx, track, _) = with_a_clip(cx);
    let rate = app.read_with(cx, |this, _| this.project().sample_rate);
    let tone: Vec<f32> = (0..4_800)
        .map(|n| (std::f64::consts::TAU * 440.0 * n as f64 / rate).sin() as f32)
        .collect();
    let buffer = AudioBuffer::from_planar(vec![tone], rate).unwrap();
    let line = app.update(cx, |this, _| {
        this.take_sample(
            track,
            std::path::Path::new("/samples/Pluck_C4.wav"),
            crate::ui::commands::Loaded::Audio(buffer),
        )
        .unwrap()
    });
    assert!(line.contains("Pluck_C4"), "{line}");
    app.read_with(cx, |this, _| {
        let inner = this
            .project()
            .track(track)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap();
        assert_eq!(inner.instrument_id, SAMPLER_ID);
        assert!(this.session.track_sample_is_loaded(track));
        assert_eq!(
            this.session.track_sample_name(track).as_deref(),
            Some("Pluck_C4")
        );
    });
    // The sampler's window draws its sample row with the rest of its controls.
    app.update(cx, |this, _| {
        this.select_track(track);
        this.panels.show(crate::dock::Panel::Inspector);
    });
    paint(&app, cx);
    click("inst-open", cx);
    paint(&app, cx);
    app.read_with(cx, |this, _| {
        assert_eq!(
            this.plugin_window.unwrap().subject,
            PluginSubject::Instrument(track)
        );
    });
}

#[gpui::test]
fn several_samples_make_a_map_the_window_can_retune_layer_and_trim(cx: &mut TestAppContext) {
    let (app, cx, track, _) = with_a_clip(cx);
    let rate = app.read_with(cx, |this, _| this.project().sample_rate);
    let tone = |hz: f64| {
        let data: Vec<f32> = (0..4_800)
            .map(|n| (std::f64::consts::TAU * hz * n as f64 / rate).sin() as f32)
            .collect();
        crate::ui::commands::Loaded::Audio(AudioBuffer::from_planar(vec![data], rate).unwrap())
    };
    let line = app.update(cx, |this, _| {
        this.take_samples(
            track,
            vec![
                ("/samples/Piano_C3.wav".into(), tone(130.81)),
                ("/samples/Piano_C4.wav".into(), tone(261.63)),
                ("/samples/Piano_C5.wav".into(), tone(523.25)),
            ],
        )
        .unwrap()
    });
    assert!(line.contains('3'), "{line}");
    app.update(cx, |this, _| {
        let roots: Vec<u8> = this
            .session
            .track_sample_zones(track)
            .iter()
            .map(|zone| zone.root)
            .collect();
        assert_eq!(roots, [48, 60, 72]);
        this.nudge_sample_root(track, 1, 1);
        this.set_sample_velocity(track, 2, 0.5, 1.0);
        this.remove_sample_zone(track, 0);
        let zones = this.session.track_sample_zones(track);
        assert_eq!(zones.len(), 2);
        assert_eq!(zones[0].root, 61);
        assert_eq!(zones[1].velocity, VelocityRange::new(0.5, 1.0));
        let menu = this.sample_velocity_menu(gpui::point(px(0.), px(0.)), track, 1);
        assert!(!menu.is_empty());
        // Three edits, three undo steps, and the load before them a fourth.
        this.session.undo();
        assert_eq!(this.session.track_sample_zones(track).len(), 3);
    });
    // The window draws the map with the rest of the sampler's controls.
    app.update(cx, |this, _| {
        this.select_track(track);
        this.panels.show(crate::dock::Panel::Inspector);
    });
    paint(&app, cx);
    click("inst-open", cx);
    paint(&app, cx);
    app.read_with(cx, |this, _| {
        assert_eq!(
            this.plugin_window.unwrap().subject,
            PluginSubject::Instrument(track)
        );
    });
}

#[gpui::test]
fn a_drum_sampler_window_lists_its_lanes_as_pads_the_window_can_set(cx: &mut TestAppContext) {
    let (app, cx) = crate::harness::open(cx);
    let rate = app.read_with(cx, |this, _| this.project().sample_rate);
    let (track, kick) = app.update(cx, |this, _| {
        let track = this.session.add_default_drum_track("Kit").unwrap();
        let kick = this.session.drum_assignments(track).unwrap().voices[&DrumRole::Kick];
        let hit = AudioBuffer::from_planar(vec![vec![0.5; 4_800]], rate).unwrap();
        this.take_drum_sample(
            track,
            kick,
            std::path::Path::new("/samples/Kick.wav"),
            crate::ui::commands::Loaded::Audio(hit),
            false,
        )
        .unwrap();
        (track, kick)
    });
    app.update(cx, |this, _| {
        let inner = this
            .project()
            .track(track)
            .unwrap()
            .kind
            .as_instrument()
            .unwrap();
        assert_eq!(inner.instrument_id, DRUM_SAMPLER_ID);
        this.edit_drum_pad(
            track,
            kick,
            auris_session::DrumPadEdit {
                gain_db: Some(-4.0),
                one_shot: Some(false),
                ..Default::default()
            },
        );
        let pad = this.session.drum_pads(track)[0].clone();
        assert_eq!((pad.gain_db, pad.one_shot), (-4.0, false));
        let menu = this.drum_pad_choke_menu(gpui::point(px(0.), px(0.)), track, kick);
        assert!(!menu.is_empty());
        this.select_track(track);
        this.panels.show(crate::dock::Panel::Inspector);
    });
    paint(&app, cx);
    click("inst-open", cx);
    paint(&app, cx);
    app.read_with(cx, |this, _| {
        assert_eq!(
            this.plugin_window.unwrap().subject,
            PluginSubject::Instrument(track)
        );
    });
    // The pads are drawn in the plugin's own window, in place of the keyboard sampler's map.
    let handle = app.read_with(cx, |this, _| this.auxiliary_windows[&Surface::Plugin]);
    let mut utility = gpui::VisualTestContext::from_window(handle.into(), cx);
    paint(&app, &mut utility);
    assert!(utility.debug_bounds("pw-drum-pads").is_some());
    assert!(
        utility
            .debug_bounds(Box::leak(format!("pw-drum-pad-{kick}").into_boxed_str()))
            .is_some()
    );
    assert!(utility.debug_bounds("pw-sample-map").is_none());

    // The window adds a pad on a key nothing uses, and takes one off again with its lane.
    app.update(cx, |this, _| {
        let free = this.session.free_drum_pad_key(track).unwrap();
        let clap = AudioBuffer::from_planar(vec![vec![0.5; 4_800]], rate).unwrap();
        let line = this
            .take_drum_pad(
                track,
                std::path::Path::new("/samples/Clap.wav"),
                crate::ui::commands::Loaded::Audio(clap),
            )
            .unwrap();
        assert!(line.contains("Clap"), "{line}");
        assert!(
            this.session
                .drum_pads(track)
                .iter()
                .any(|pad| pad.note == free)
        );
        this.remove_drum_pad(track, kick);
        assert!(
            this.session
                .drum_pads(track)
                .iter()
                .all(|pad| pad.note != kick)
        );
        assert!(
            this.session
                .drum_lanes(track)
                .unwrap()
                .iter()
                .all(|lane| lane.note != kick)
        );
    });
}

#[gpui::test]
fn a_soundfont_shows_its_envelope_only_with_the_switch_on(cx: &mut TestAppContext) {
    use auris_session::prelude::SAMPLER_ID;
    let (app, cx, _, _) = with_a_clip(cx);
    // Added with nothing in its state, so it plays a SoundFont rather than waiting for recordings.
    let track = app.update(cx, |this, _| {
        let track = this
            .session
            .add_instrument_track("Font", SAMPLER_ID)
            .unwrap();
        this.select_track(track);
        this.panels.show(crate::dock::Panel::Inspector);
        track
    });
    paint(&app, cx);
    click("inst-open", cx);
    paint(&app, cx);
    let handle = app.read_with(cx, |this, _| this.auxiliary_windows[&Surface::Plugin]);
    let mut utility = gpui::VisualTestContext::from_window(handle.into(), cx);
    paint(&app, &mut utility);
    let keys = |app: &gpui::Entity<AurisApp>, cx: &mut gpui::VisualTestContext| {
        app.update(cx, |this, _| {
            this.session
                .instrument_controls(track)
                .iter()
                .map(|descriptor| descriptor.key.to_string())
                .collect::<Vec<_>>()
        })
    };
    // Off: the font's own envelope plays, so neither the graph nor the four controls are shown.
    assert!(utility.debug_bounds("pw-envelope").is_none());
    let off = keys(&app, &mut utility);
    assert!(off.contains(&"envelope".to_string()), "{off:?}");
    assert!(!off.contains(&"decay".to_string()), "{off:?}");

    app.update(&mut utility, |this, _| {
        let switch = this
            .session
            .instrument_descriptors(track)
            .iter()
            .find(|descriptor| descriptor.key == "envelope")
            .unwrap()
            .id;
        this.session.set_param(
            ParamTarget::Instrument {
                track,
                param: switch,
            },
            1.0,
        );
    });
    paint(&app, &mut utility);
    let on = keys(&app, &mut utility);
    assert!(on.contains(&"decay".to_string()), "{on:?}");
    let graph = utility
        .debug_bounds("pw-envelope")
        .expect("no envelope graph");
    let body = utility.debug_bounds("pw-body").expect("no body");
    assert!(
        graph.size.width >= body.size.width - px(2.),
        "the graph is {graph:?} in a body of {body:?}"
    );
}

#[gpui::test]
fn the_envelope_graph_spans_the_plugin_window(cx: &mut TestAppContext) {
    let (app, cx, track, _) = with_a_clip(cx);
    app.update(cx, |this, _| {
        this.session
            .set_track_instrument(track, auris_session::prelude::SAMPLER_ID)
            .unwrap();
        this.select_track(track);
        this.panels.show(crate::dock::Panel::Inspector);
    });
    paint(&app, cx);
    click("inst-open", cx);
    paint(&app, cx);
    let handle = app.read_with(cx, |this, _| this.auxiliary_windows[&Surface::Plugin]);
    let mut utility = gpui::VisualTestContext::from_window(handle.into(), cx);
    paint(&app, &mut utility);
    let graph = utility
        .debug_bounds("pw-envelope")
        .expect("no envelope graph");
    let body = utility.debug_bounds("pw-body").expect("no body");
    assert!(
        graph.size.width >= body.size.width - px(2.),
        "the graph is {graph:?} in a body of {body:?}"
    );
}
