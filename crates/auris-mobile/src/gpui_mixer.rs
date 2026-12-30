use crate::gpui_roll::palette;
use auris_i18n::Key;
use auris_session::prelude::{EffectSlotId, ParamTarget, Session, TrackId, gain_to_db};

use crate::{
    editor::{Editor, TrackSwitch},
    gpui::{Axis, Context, Div, Stateful, div, prelude::*, px, rgb},
};

use super::{
    Panel, PianoRoll, button,
    controls::{history_controls, parameter_row},
    meter_widget::{MeterLook, MeterReading, channel_meter},
};

fn navigate(
    id: &'static str,
    label: &'static str,
    target: Panel,
    cx: &Context<PianoRoll>,
) -> Stateful<Div> {
    button(id, label).on_click(cx.listener(move |view, _, _, cx| view.show_panel(target, cx)))
}

fn label(key: Key) -> &'static str {
    key.get(super::ui_language())
}

fn owner_for(master: bool, editor: &Editor) -> Option<TrackId> {
    (!master).then(|| editor.track())
}

fn strip_name(editor: &Editor, owner: Option<TrackId>) -> String {
    owner.map_or_else(
        || label(Key::Master).into(),
        |id| {
            editor
                .track_rows()
                .find(|track| track.id == id)
                .map_or_else(|| label(Key::Track).into(), |track| track.name.to_owned())
        },
    )
}

pub(super) fn mixer_controls(
    nav: &super::Navigation,
    editor: &Editor,
    master: bool,
    audio_active: bool,
    preview: Option<(ParamTarget, f32)>,
    cx: &Context<PianoRoll>,
) -> Div {
    let owner = owner_for(master, editor);
    let Some(strip) = editor.strip(owner) else {
        return div();
    };
    let gain = owner.map_or(ParamTarget::MasterGain, ParamTarget::TrackGain);
    let pan = owner.map_or(ParamTarget::MasterPan, ParamTarget::TrackPan);
    let mute = strip.mute;
    let solo = strip.solo;
    let targets = [(gain, strip.gain_db), (pan, strip.pan)];
    let switch = label(if master {
        Key::MobileTrackMixer
    } else {
        Key::Master
    });
    let toolbar = div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .child(nav.bind(
            button("mixer-owner", switch),
            Key::MobileTrackMixer as usize,
            switch,
            false,
            cx,
            |view, cx| {
                view.master_mixer = !view.master_mixer;
                view.parameter_preview = None;
                cx.notify();
            },
        ))
        .child(nav.bind(
            button("mixer-inserts", label(Key::Effects)),
            Key::Effects as usize,
            label(Key::Effects),
            false,
            cx,
            |view, cx| view.show_panel(Panel::Effects, cx),
        ))
        .child(super::controls::editor_history_controls(
            Some(nav),
            Some(editor),
            cx,
        ))
        .child({
            let language = super::ui_language();
            let title = editor.balance_progress().map_or_else(
                || Key::CmdBalanceLevels.get(language).to_string(),
                |progress| format!("{} {:.0}%", Key::Cancel.get(language), 100. * progress),
            );
            nav.bind(
                button("balance-mix", title.clone()),
                Key::CmdBalanceLevels as usize,
                &title,
                false,
                cx,
                |view, cx| {
                    let Ok(editor) = &mut view.editor else { return };
                    let language = super::ui_language();
                    if editor.balance_progress().is_some() {
                        editor.cancel_balance();
                        view.message = Some(Key::BackgroundCommandCancelled.get(language).into());
                    } else if let Some((job, flag, progress)) = editor.begin_balance() {
                        view.message = None;
                        super::balance_ui::balance(
                            cx,
                            job,
                            flag,
                            progress,
                            |view, flag| view.editor.as_mut().ok()?.audio_job_session(flag),
                            |view, result, _| {
                                let Ok(editor) = &mut view.editor else { return };
                                editor.end_audio_job();
                                let language = super::ui_language();
                                view.message = Some(
                                    match result {
                                        Ok(report) => super::balance_ui::summary(language, &report),
                                        Err(auris_session::SessionError::StaleBalance) => {
                                            Key::BackgroundCommandChanged.get(language).to_string()
                                        }
                                        Err(error) => error.to_string(),
                                    }
                                    .into(),
                                );
                            },
                        );
                    } else {
                        view.message = Some(label(Key::MobileAudioCheckBusy).into());
                    }
                    cx.notify();
                },
            )
        });
    #[cfg(target_os = "android")]
    let toolbar = toolbar
        .child(nav.bind(
            button("mixer-graph", Panel::SignalFlow.label()),
            (1 << 24) + Panel::SignalFlow as usize,
            Panel::SignalFlow.label(),
            false,
            cx,
            |view, cx| view.show_panel(Panel::SignalFlow, cx),
        ))
        .child(super::routing::add_bus_button(Some(&nav.frame), cx));
    let name = strip_name(editor, owner);
    let heading = div().child(name.clone());
    #[cfg(target_os = "android")]
    let heading = nav.frame.readable(heading, 0, name.clone());
    let controls = div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(toolbar)
        .child(heading)
        .children(targets.map(|(target, value)| {
            let descriptor = Session::mixer_descriptor(target).expect("built-in mixer descriptor");
            #[cfg(target_os = "android")]
            let (text, range) = {
                let lang = super::ui_language();
                let displayed = preview
                    .filter(|(active, _)| *active == target)
                    .map_or(value, |(_, v)| v);
                (
                    format!(
                        "{} · {}",
                        auris_i18n::audio::parameter(&descriptor.name, lang),
                        super::param_widget::format_param(&descriptor, displayed, lang)
                    ),
                    [
                        descriptor.min,
                        descriptor.max,
                        displayed,
                        if target == gain { 1.0 } else { 0.05 },
                    ],
                )
            };
            let row = parameter_row(target, descriptor, value, preview, cx);
            #[cfg(target_os = "android")]
            let row = nav.frame.slider(
                row,
                usize::from(master) * 2 + usize::from(target == pan),
                text,
                range,
                move |view, next, cx| {
                    if view.master_mixer == master
                        && view.parameter_preview.is_none()
                        && view
                            .editor
                            .as_ref()
                            .is_ok_and(|e| owner_for(master, e) == owner)
                    {
                        view.edit(|editor| editor.set_parameter(target, next), cx);
                    }
                },
            );
            row
        }))
        .children(owner.map(|track| {
            div().flex().gap(px(6.)).children(
                [
                    ("mute", Key::Mute, mute, TrackSwitch::Mute),
                    ("solo", Key::Solo, solo, TrackSwitch::Solo),
                ]
                .into_iter()
                .map(|(id, key, active, switch)| {
                    nav.bind(
                        button(id, label(key)).bg(rgb(if active {
                            palette().selected
                        } else {
                            palette().raised
                        })),
                        key as usize,
                        &format!("{} · {}", label(key), name),
                        active,
                        cx,
                        move |view, cx| {
                            view.edit(|editor| editor.toggle_track_switch(track, switch), cx)
                        },
                    )
                }),
            )
        }));
    #[cfg(target_os = "android")]
    let controls =
        controls.children(owner.map(|track| super::routing::output_button(nav, editor, track, cx)));
    controls.child(meter(nav, editor, owner, audio_active, cx))
}

fn meter_look() -> MeterLook {
    let clip_color = rgb(0xe47472);
    MeterLook {
        background: rgb(palette().sunken).into(),
        levels: [
            rgb(0x54bd9c).into(),
            rgb(0xe5bb6f).into(),
            clip_color.into(),
        ],
        clip: clip_color.into(),
    }
}

pub(super) fn track_meter(editor: &Editor, track: TrackId, active: bool) -> Div {
    let (peaks, stereo, clipped) = editor.mixer_meter(Some(track));
    let reading = if active {
        MeterReading { peaks, stereo }
    } else {
        MeterReading::default()
    };
    div()
        .w(px(7.))
        .flex_shrink_0()
        .py(px(4.))
        .child(channel_meter(
            reading,
            clipped,
            Axis::Vertical,
            px(7.),
            meter_look(),
        ))
}

pub(super) fn track_faders(
    editor: &Editor,
    track: TrackId,
    preview: Option<(ParamTarget, f32)>,
    cx: &Context<PianoRoll>,
) -> Div {
    let Some(strip) = editor.strip(Some(track)) else {
        return div();
    };
    let targets = [
        (
            "track-gain",
            Key::Volume,
            ParamTarget::TrackGain(track),
            strip.gain_db,
        ),
        (
            "track-pan",
            Key::Pan,
            ParamTarget::TrackPan(track),
            strip.pan,
        ),
    ];
    div()
        .flex()
        .gap(px(4.))
        .px(px(5.))
        .pb(px(4.))
        .children(targets.map(|(id, key, target, stored)| {
            let descriptor = Session::mixer_descriptor(target).expect("built-in mixer descriptor");
            let value = preview
                .filter(|(current, _)| *current == target)
                .map_or(stored, |(_, v)| v);
            let readout = format!("{} {}", label(key), descriptor.format(value));
            let cell = div().min_w_0().flex_1().text_sm().h(px(40.));
            if editor.session().is_automated(target) {
                cell.flex()
                    .items_center()
                    .child(div().truncate().child(readout))
            } else {
                cell.child(super::controls::slider_bar(
                    (id, track.0 as usize),
                    target,
                    descriptor,
                    value,
                    readout,
                    px(40.),
                    cx,
                ))
            }
        }))
}

fn meter(
    nav: &super::Navigation,
    editor: &Editor,
    owner: Option<TrackId>,
    audio_active: bool,
    cx: &Context<PianoRoll>,
) -> Div {
    let (peaks, stereo, clipped) = editor.mixer_meter(owner);
    let reading = if audio_active {
        MeterReading { peaks, stereo }
    } else {
        MeterReading::default()
    };
    level_meter(label(Key::MixerSignalLevel), reading, clipped).children(clipped.then(|| {
        nav.bind(
            button("clear-clips", label(Key::ClearClipping))
                .bg(rgb(0xe47472))
                .text_color(rgb(0x17_1b_24)),
            Key::ClearClipping as usize,
            label(Key::ClearClipping),
            false,
            cx,
            |view, cx| {
                if let Ok(editor) = &mut view.editor {
                    editor.clear_meter_clips();
                    cx.notify();
                }
            },
        )
    }))
}

pub(super) fn level_meter(title: &'static str, reading: MeterReading, clipped: bool) -> Div {
    scaled_level_meter(title, reading, clipped, 1.0)
}

pub(super) fn scaled_level_meter(
    title: &'static str,
    reading: MeterReading,
    clipped: bool,
    scale: f32,
) -> Div {
    let peak = gain_to_db(reading.peak());
    let label = if peak <= -60. {
        "— dBFS".into()
    } else {
        format!("{peak:.1} dBFS")
    };

    div()
        .flex()
        .flex_col()
        .gap(px(4. * scale))
        .flex_shrink_0()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(title)
                .child(label),
        )
        .child(div().h(px(14. * scale)).child(channel_meter(
            reading,
            clipped,
            Axis::Horizontal,
            px(14. * scale),
            meter_look(),
        )))
}

pub(super) fn effect_chain(
    editor: &Editor,
    master: bool,
    back: Panel,
    cx: &Context<PianoRoll>,
) -> Div {
    let owner = owner_for(master, editor);
    let effects = editor
        .strip(owner)
        .map_or(&[][..], |strip| strip.effects.as_slice());
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .child(navigate("effects-back", back.label(), back, cx))
                .child(navigate(
                    "add-effect",
                    label(Key::MenuAddEffect),
                    Panel::EffectCatalog,
                    cx,
                ))
                .child(history_controls(cx)),
        )
        .child(strip_name(editor, owner))
        .children(effects.is_empty().then_some(label(Key::MobileNoEffects)))
        .children(effects.iter().enumerate().map(|(index, effect)| {
            let slot = effect.id;
            let enabled = effect.enabled;
            div()
                .flex()
                .flex_col()
                .flex_shrink_0()
                .gap(px(4.))
                .child(
                    button(
                        ("effect", slot.0 as usize),
                        editor.insert_name(effect, crate::gpui_roll::ui_language()),
                    )
                    .w_full()
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.effect_in_editor = Some((owner, slot));
                        view.show_panel(Panel::EffectParameters, cx);
                    })),
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(
                            button(
                                ("bypass", slot.0 as usize),
                                if enabled {
                                    label(Key::MobileBypassEffect)
                                } else {
                                    label(Key::MobileEnableEffect)
                                },
                            )
                            .bg(rgb(if enabled {
                                palette().raised
                            } else {
                                palette().warning_soft()
                            }))
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.edit(
                                        |editor| editor.enable_insert(owner, slot, !enabled),
                                        cx,
                                    );
                                },
                            )),
                        )
                        .children(
                            [
                                (label(Key::MenuMoveUp), -1, index > 0),
                                (label(Key::MenuMoveDown), 1, index + 1 < effects.len()),
                            ]
                            .into_iter()
                            .filter(|(_, _, available)| *available)
                            .map(|(label, delta, _)| {
                                button((label, slot.0 as usize), label).on_click(cx.listener(
                                    move |view, _, _, cx| {
                                        view.edit(
                                            |editor| editor.reorder_insert(owner, slot, delta),
                                            cx,
                                        );
                                    },
                                ))
                            }),
                        )
                        .child(
                            button(("remove", slot.0 as usize), label(Key::MenuRemove)).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.edit(|editor| editor.remove_insert(owner, slot), cx);
                                }),
                            ),
                        ),
                )
        }))
}

pub(super) fn effect_catalog(
    editor: &Editor,
    master: bool,
    back: Panel,
    cx: &Context<PianoRoll>,
) -> Div {
    let owner = owner_for(master, editor);
    let mut effects = editor.effects(super::ui_language());
    effects.sort_by(|a, b| a.1.cmp(&b.1));
    let catalog =
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(navigate("catalog-back", back.label(), back, cx));
    #[cfg(target_os = "android")]
    let catalog = catalog.child(super::media::clap_import_button(cx));
    catalog.children(effects.into_iter().enumerate().map(|(index, (id, name))| {
        button(("catalog-effect", index), name)
            .flex_shrink_0()
            .on_click(cx.listener(move |view, _, _, cx| {
                view.edit(|editor| editor.add_insert(owner, &id), cx);
                if view.message.is_none() {
                    view.show_panel(back, cx);
                }
            }))
    }))
}

pub(super) fn effect_editor(
    editor: &mut Editor,
    insert: Option<(Option<TrackId>, EffectSlotId)>,
    back: Panel,
    preview: Option<(ParamTarget, f32)>,
    envelope_drag: Option<super::envelope::Drag>,
    cx: &Context<PianoRoll>,
) -> Div {
    let panel = div().flex().flex_col().gap(px(8.)).child(
        div()
            .flex()
            .gap(px(6.))
            .child(navigate("insert-back", back.label(), back, cx))
            .child(history_controls(cx)),
    );
    let Some((track, slot)) = insert else {
        return panel;
    };
    match editor.insert_parameters(track, slot, super::ui_language()) {
        Ok((name, parameters)) => {
            let graph = editor.insert(track, slot).ok().and_then(|effect| {
                let id = effect.effect_id.as_str();
                let target = |param| ParamTarget::Effect { track, slot, param };
                let picture = crate::effect_picture::EffectPicture::of(id)?;
                let live = editor
                    .effect_monitor
                    .frame
                    .as_ref()
                    .filter(|frame| effect.enabled && frame.kind == picture.kind());
                let graph = if id == "auris.fx.filter" {
                    super::filter_ui::graph(
                        &parameters,
                        editor.session().sample_rate(),
                        live,
                        target,
                        preview,
                    )
                } else if let Some(kind) = super::vibration::kind(id) {
                    let knob = |key: &str| {
                        parameters
                            .iter()
                            .find(|(d, _)| d.key == key)
                            .map_or(0., |(d, value)| {
                                preview
                                    .filter(|(active, _)| *active == target(d.id))
                                    .map_or(*value, |(_, v)| v)
                            })
                    };
                    Some(super::vibration::graph(
                        kind,
                        editor,
                        live.filter(|_| preview.is_none()),
                        knob,
                        cx,
                    ))
                } else if id == "auris.fx.cabinet" {
                    Some(super::cabinet_ui::graph(&parameters, live, target, preview))
                } else if matches!(id, "auris.fx.tape" | "auris.fx.tube" | "auris.fx.rotary") {
                    Some(super::resonance_ui::graph(id, live))
                } else if id == "auris.fx.granular" {
                    let bpm = editor
                        .project()
                        .tempo_map
                        .bpm_at(editor.session().playhead());
                    Some(super::grains_ui::graph(
                        &parameters,
                        bpm,
                        live,
                        target,
                        preview,
                    ))
                } else if matches!(id, "auris.fx.chorus" | "auris.fx.pitch_shift") {
                    Some(super::motion_ui::graph(
                        id,
                        &parameters,
                        live,
                        target,
                        preview,
                    ))
                } else if matches!(id, "auris.fx.delay" | "auris.fx.reverb") {
                    Some(super::echo_ui::graph(
                        id,
                        &parameters,
                        editor.session(),
                        live,
                        target,
                        preview,
                    ))
                } else if id == "auris.fx.spatial" {
                    Some(super::spatial_ui::graph(&parameters, live, target, preview))
                } else if id == "auris.fx.gain" {
                    Some(super::stereo_ui::graph(&parameters, live, target, preview))
                } else if id == "auris.fx.ring_mod" {
                    Some(super::ring_ui::graph(&parameters, live, target, preview))
                } else if let Some(kind) = crate::editor::shaper_kind(id) {
                    Some(super::shaper_ui::graph(
                        kind,
                        &parameters,
                        editor.session().sample_rate(),
                        live,
                        target,
                        preview,
                    ))
                } else {
                    let kind = crate::editor::dynamics_kind(id)?;
                    Some(super::transfer_ui::graph(
                        kind,
                        &parameters,
                        live,
                        target,
                        preview,
                    ))
                }?;
                Some(effect_card(picture, effect.enabled, live, graph))
            });
            let panel = panel
                .child(name)
                .children(graph)
                .children(super::envelope::graph(
                    &parameters,
                    |param| ParamTarget::Effect { track, slot, param },
                    editor.session().revision(),
                    envelope_drag,
                    cx,
                ));
            #[cfg(target_os = "android")]
            let panel = panel.children(super::routing::sidechain_button(editor, track, slot, cx));
            panel
                .children(
                    parameters
                        .is_empty()
                        .then_some(label(Key::MobileNoEffectParameters)),
                )
                .children(parameters.into_iter().map(|(descriptor, value)| {
                    let target = ParamTarget::Effect {
                        track,
                        slot,
                        param: descriptor.id,
                    };
                    parameter_row(target, descriptor, value, preview, cx)
                }))
        }
        Err(error) => panel.child(error.to_string()),
    }
}

fn effect_card(
    picture: crate::effect_picture::EffectPicture,
    enabled: bool,
    live: Option<&auris_session::ResonanceFrame>,
    graph: Div,
) -> Div {
    use crate::effect_picture::Activity;
    let t = |key: Key| key.get(super::ui_language());
    let activity = Activity::of(enabled, live);
    let (_, title, hint) = picture.card();
    let color = match activity {
        Activity::Live => palette().accent,
        Activity::Waiting => palette().muted,
        Activity::Bypassed => palette().warning,
    };
    let meter = |key, peak: f32| {
        div()
            .flex()
            .flex_1()
            .min_w(px(152.))
            .items_center()
            .gap(px(6.))
            .child(t(key))
            .child(div().flex_1().min_w_0().h(px(6.)).child(channel_meter(
                MeterReading {
                    peaks: [peak; 2],
                    stereo: false,
                },
                peak > 1.,
                Axis::Horizontal,
                px(6.),
                meter_look(),
            )))
    };
    div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(6.))
        .p(px(8.))
        .rounded(px(10.))
        .bg(rgb(palette().surface))
        .child(
            div()
                .flex()
                .flex_wrap()
                .justify_between()
                .gap(px(6.))
                .child(t(title))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_start()
                        .text_color(rgb(color))
                        .child(t(activity.label()))
                        // Reserve the widest translated badge so the graph stays under the finger.
                        .children(
                            [Activity::Live, Activity::Waiting, Activity::Bypassed]
                                .map(|a| div().h_0().invisible().child(t(a.label()))),
                        ),
                ),
        )
        .child(div().text_color(rgb(palette().muted)).child(t(hint)))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .when(!enabled, |d| d.opacity(0.55))
                .child(graph)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(10.))
                        .child(meter(Key::ResonanceInput, live.map_or(0., |f| f.input)))
                        .child(meter(picture.output(), live.map_or(0., |f| f.output))),
                ),
        )
        .child(
            div()
                .text_color(rgb(palette().muted))
                .when(activity == Activity::Live, |d| d.opacity(0.))
                .child(t(activity.note(picture))),
        )
}
