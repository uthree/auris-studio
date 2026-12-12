//! File-backed instrument controls in the mobile parameter panel.
use super::{
    PianoRoll, button,
    sample_map_ui::{VELOCITY_LAYERS, nudged_root, plays_label, root_label, velocity_label},
};
use crate::{
    editor::Editor,
    gpui::{Context, Div, div, prelude::*, px, rgb},
};
use auris_i18n::{Key, Language};
use auris_session::prelude::{SAMPLER_ID, TrackId, VelocityRange};

fn text(key: Key) -> &'static str {
    key.get(Language::English)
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
            "Replace map…"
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
    cx: &Context<PianoRoll>,
) -> Option<Div> {
    if editor.current_instrument() != Some(SAMPLER_ID) || editor.is_drum() {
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
            .bg(rgb(if recording { 0x354760 } else { 0x26635f }))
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
                editor
                    .selected_preset_name()
                    .unwrap_or_else(|| "SoundFont".into()),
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
                        button(("remove-recording", index), "Remove").on_click(cx.listener(
                            move |view, _, _, cx| {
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
                            },
                        )),
                    ),
            );
        if layers == Some((track, index)) {
            panel = panel.child(row().children(VELOCITY_LAYERS.into_iter().map(
                |(key, low, high)| {
                    let velocity = VelocityRange::new(low, high);
                    button(text(key), text(key))
                        .bg(rgb(if velocity == zone.velocity {
                            0x26635f
                        } else {
                            0x354760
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
