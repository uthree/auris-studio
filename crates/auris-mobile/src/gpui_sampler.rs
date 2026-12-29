//! File-backed instrument controls in the mobile parameter panel.
use super::{
    PianoRoll, button,
    sample_map_ui::{VELOCITY_LAYERS, nudged_root, plays_label, root_label, velocity_label},
};
use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use crate::{
    editor::Editor,
    gpui::{Context, Div, div, prelude::*, px, rgb},
};
use auris_i18n::Key;
use auris_session::prelude::{SAMPLER_ID, TrackId, VelocityRange};

fn text(key: Key) -> &'static str {
    key.get(ui_language())
}

#[cfg(target_os = "android")]
pub(super) fn load_button(replace: bool, cx: &Context<PianoRoll>) -> crate::gpui::Stateful<Div> {
    button(
        if replace {
            "replace-map"
        } else {
            "load-sample"
        },
        if replace {
            auris_i18n::Key::MobileReplaceMap.get(ui_language())
        } else {
            text(Key::SamplerAddSamples)
        },
    )
    .on_click(cx.listener(move |view, _, _, cx| {
        view.import_media(super::media::ImportMedia::Sample { replace }, cx)
    }))
}

pub(super) fn map(
    editor: &Editor,
    layers: Option<(TrackId, usize)>,
    list: Option<(TrackId, bool)>,
    choke: Option<(TrackId, u8)>,
    cx: &Context<PianoRoll>,
) -> Option<Div> {
    if editor.is_drum() {
        let track = editor.track();
        let open = list.filter(|(id, _)| *id == track).map_or_else(
            || editor.session().is_on_drum_sampler(track),
            |(_, visible)| visible,
        );
        return Some(pads(editor, open, choke, cx));
    }
    if editor.current_instrument() != Some(SAMPLER_ID) {
        return None;
    }
    let track = editor.track();
    let session = editor.session();
    let revision = session.revision();
    let recording = session.track_plays_recordings(track);
    let row = || {
        div()
            .flex()
            .flex_wrap()
            .flex_shrink_0()
            .gap(px(6.))
            .items_center()
    };
    let sources = row().child(
        button("sampler-font", "SoundFonts")
            .bg(rgb(if recording {
                palette().raised
            } else {
                palette().selected
            }))
            .on_click(cx.listener(|view, _, _, cx| view.show_soundfonts(cx))),
    );
    #[cfg(target_os = "android")]
    let sources = sources.child(load_button(false, cx));
    let mut panel = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(6.))
        .child(sources);
    if !recording {
        return Some(
            panel.child(
                super::soundfonts::preset_label(editor)
                    .unwrap_or_else(|| text(Key::BrowserSoundFonts).into()),
            ),
        );
    }
    let zones = session.track_sample_map(track);
    if !zones.is_empty() {
        let actions = row().child(
            button("detect-roots", text(Key::SamplerDetectPitch)).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.edit(
                        |editor| {
                            editor
                                .sample_session(track, revision)?
                                .detect_sample_roots(track)?;
                            Ok(())
                        },
                        cx,
                    );
                },
            )),
        );
        #[cfg(target_os = "android")]
        let actions = actions.child(load_button(true, cx));
        panel = panel.child(actions);
    }
    for (index, entry) in zones.into_iter().enumerate() {
        let zone = entry.zone;
        let step = |delta| {
            cx.listener(move |view: &mut PianoRoll, _, _, cx| {
                view.edit(
                    |editor| {
                        let mut next = zone;
                        next.root = nudged_root(zone.root, delta);
                        editor
                            .sample_session(track, revision)?
                            .set_sample_zone(track, index, next)?;
                        Ok(())
                    },
                    cx,
                );
            })
        };
        let name = if entry.loaded {
            entry.name
        } else {
            format!("{} ({})", entry.name, text(Key::SamplerSampleMissing))
        };
        panel = panel
            .child(format!("{}  ·  {}", name, plays_label(entry.plays)))
            .child(
                row()
                    .child(button(("root-down", index), "−").on_click(step(-1)))
                    .child(root_label(zone.root, zone.tune))
                    .child(button(("root-up", index), "+").on_click(step(1)))
                    .child(
                        button(
                            ("layer", index),
                            format!(
                                "{} {}",
                                text(Key::SamplerVelocity),
                                velocity_label(zone.velocity)
                            ),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.sample_layers = (view.sample_layers != Some((track, index)))
                                .then_some((track, index));
                            cx.notify();
                        })),
                    )
                    .child(
                        button(
                            ("remove-recording", index),
                            auris_i18n::Key::MenuRemove.get(ui_language()),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.sample_layers = None;
                            view.edit(
                                |editor| {
                                    editor
                                        .sample_session(track, revision)?
                                        .remove_sample_zone(track, index)?;
                                    Ok(())
                                },
                                cx,
                            );
                        })),
                    ),
            );
        if layers == Some((track, index)) {
            panel = panel.child(row().children(VELOCITY_LAYERS.into_iter().map(
                |(key, low, high)| {
                    let velocity = VelocityRange::new(low, high);
                    button(text(key), text(key))
                        .bg(rgb(if velocity == zone.velocity {
                            palette().selected
                        } else {
                            palette().raised
                        }))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.sample_layers = None;
                            view.edit(
                                |editor| {
                                    let mut next = zone;
                                    next.velocity = velocity;
                                    editor
                                        .sample_session(track, revision)?
                                        .set_sample_zone(track, index, next)?;
                                    Ok(())
                                },
                                cx,
                            );
                        }))
                },
            )));
        }
    }
    Some(panel.child(super::controls::history_controls(cx)))
}

fn pads(editor: &Editor, open: bool, choke: Option<(TrackId, u8)>, cx: &Context<PianoRoll>) -> Div {
    use super::drum_pad_ui::*;
    use auris_session::DrumPadEdit;
    let track = editor.track();
    let session = editor.session();
    let revision = session.revision();
    let lanes = editor.rows();
    let pads = session.drum_pads(track);
    let keys = pad_keys(
        &lanes.iter().map(|row| row.pitch).collect::<Vec<_>>(),
        &pads,
    );
    let row = || {
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .flex_shrink_0()
            .gap(px(6.))
    };
    let header = row().child(
        button(
            "toggle-pads",
            format!(
                "{} {}",
                if open { "-" } else { "+" },
                text(Key::DrumSamplerPads)
            ),
        )
        .on_click(cx.listener(move |v, _, _, cx| {
            v.pad_list = Some((track, !open));
            v.pad_choke = None;
            cx.notify();
        })),
    );
    if !open {
        return header;
    }
    #[cfg(target_os = "android")]
    let header = header.child(
        button("pw-pad-add", text(Key::DrumPadAdd)).on_click(cx.listener(|v, _, _, cx| {
            v.import_media(super::media::ImportMedia::Pads { target: None }, cx);
        })),
    );
    let mut panel = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(8.))
        .child(header);
    if !session.is_on_drum_sampler(track) {
        panel = panel.child(auris_i18n::Key::MobilePadSwitchNotice.get(ui_language()));
    }
    for note in keys {
        let index = usize::from(note);
        let pad = pads.iter().find(|p| p.note == note);
        let lane = lanes
            .iter()
            .find(|l| l.pitch == note)
            .map_or("", |l| l.label.as_str());
        let file = match pad {
            None => text(Key::DrumPadEmpty).to_string(),
            Some(p) if p.loaded => names_label(&p.names),
            Some(p) => format!(
                "{} ({})",
                names_label(&p.names),
                text(Key::SamplerSampleMissing)
            ),
        };
        let mut card = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(5.))
            .p(px(6.))
            .rounded(px(5.))
            .bg(rgb(palette().sunken))
            .child(format!("{note} {lane} / {file}"));
        let actions = row();
        #[cfg(target_os = "android")]
        let actions = {
            let load = |layer| {
                cx.listener(move |v: &mut PianoRoll, _, _, cx| {
                    v.import_media(
                        super::media::ImportMedia::Pads {
                            target: Some((note, layer)),
                        },
                        cx,
                    )
                })
            };
            actions
                .child(
                    button(
                        ("pw-pad-load", index),
                        if pad.is_some() {
                            auris_i18n::Key::MobileReplace.get(ui_language())
                        } else {
                            auris_i18n::Key::MobileLoad.get(ui_language())
                        },
                    )
                    .on_click(load(false)),
                )
                .when(pad.is_some(), |r| {
                    r.child(
                        button(
                            ("pw-pad-layer", index),
                            auris_i18n::Key::MobileLayer.get(ui_language()),
                        )
                        .on_click(load(true)),
                    )
                })
        };
        if let Some(p) = pad {
            let edit = |change: DrumPadEdit| {
                cx.listener(move |v: &mut PianoRoll, _, _, cx| {
                    v.edit(
                        |e| {
                            e.pad_session(track, revision)?
                                .set_drum_pad(track, note, change)?;
                            Ok(())
                        },
                        cx,
                    )
                })
            };
            let mut controls = row();
            for level in [true, false] {
                controls = controls.child(steps(p, level, |id, up, _, change| {
                    button((id, index), if up { "+" } else { "-" }).on_click(edit(change))
                }));
            }
            let choosing = choke == Some((track, note));
            card = card.child(controls).child(
                row()
                    .child(
                        button(("pw-pad-one-shot", index), text(Key::DrumPadOneShot))
                            .bg(rgb(if p.one_shot {
                                palette().selected
                            } else {
                                palette().raised
                            }))
                            .on_click(edit(DrumPadEdit {
                                one_shot: Some(!p.one_shot),
                                ..Default::default()
                            })),
                    )
                    .child(
                        button(
                            ("pw-pad-choke", index),
                            format!(
                                "{} {}",
                                text(Key::DrumPadChoke),
                                p.choke.map_or_else(|| "-".into(), |g| g.to_string())
                            ),
                        )
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.pad_choke = (!choosing).then_some((track, note));
                            cx.notify();
                        })),
                    ),
            );
            if choosing {
                card = card.child(row().children((0..=OFFERED_CHOKE_GROUPS).map(|n| {
                    let group = (n != 0).then_some(n);
                    button(
                        ("pad-group", index * 16 + n as usize),
                        if n == 0 {
                            text(Key::DrumPadChokeNone).to_string()
                        } else {
                            n.to_string()
                        },
                    )
                    .bg(rgb(if p.choke == group {
                        palette().selected
                    } else {
                        palette().raised
                    }))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.pad_choke = None;
                        v.edit(
                            |e| {
                                e.pad_session(track, revision)?.set_drum_pad(
                                    track,
                                    note,
                                    DrumPadEdit {
                                        choke: Some(group),
                                        ..Default::default()
                                    },
                                )?;
                                Ok(())
                            },
                            cx,
                        )
                    }))
                })));
            }
        }
        let actions = actions.child(
            button(
                ("pw-pad-remove", index),
                auris_i18n::Key::MobileRemovePad.get(ui_language()),
            )
            .on_click(cx.listener(move |v, _, _, cx| {
                v.edit(
                    |e| {
                        e.pad_session(track, revision)?
                            .remove_drum_pad(track, note)?;
                        Ok(())
                    },
                    cx,
                )
            })),
        );
        panel = panel.child(card.child(actions));
    }
    panel
}
