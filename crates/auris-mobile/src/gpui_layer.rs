//! Touch bindings for the shared layer inspector.
use super::{
    Panel, PianoRoll, button,
    controls::{history_controls, slider_look},
    layer_shape_ui::*,
    param_widget::slider_face,
    pointer_input::{Pointer, pointer_input},
    ui_language,
};
use crate::gpui_roll::palette;
use crate::{
    editor::Editor,
    gpui::{Context, Div, div, prelude::*, px, rgb},
};
use auris_i18n::Key;
use auris_session::prelude::{LayerShape, TrackId};

#[derive(Clone, Copy)]
pub(super) struct LayerDrag {
    track: TrackId,
    revision: u64,
    dial: LayerDial,
    fraction: f32,
}

impl PianoRoll {
    pub(super) fn layer_controls(
        drag: Option<LayerDrag>,
        editor: &Editor,
        cx: &Context<Self>,
    ) -> Div {
        let session = editor.session();
        let track = editor.track();
        let lang = ui_language();
        let header = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(
                button("layer-back", Panel::Tracks.label())
                    .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Tracks, cx))),
            )
            .child(history_controls(cx));
        let body = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .flex_shrink_0()
            .child(header);
        let Some(shape) = session.layer_shape(track) else {
            return body.child(Key::LayerSourceMissing.get(lang));
        };
        let name = session
            .layer_source(track)
            .and_then(|id| editor.project().track(id))
            .map(|t| t.name.as_str())
            .unwrap_or(Key::LayerSourceMissing.get(lang));
        let revision = session.revision();
        let preview = drag
            .filter(|d| d.track == track && d.revision == revision)
            .map(|d| with_layer_dial(shape, d.dial, d.fraction));
        let display = preview.as_ref().unwrap_or(shape);
        let voices =
            div()
                .flex()
                .flex_wrap()
                .gap(px(5.))
                .children(VOICES.into_iter().enumerate().map(|(i, voice)| {
                    button(("layer-voice", i), voice_key(voice).get(lang))
                        .when(voice == shape.voice, |row| row.bg(rgb(palette().selected)))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(
                                |editor| {
                                    let mut next = editor
                                        .session()
                                        .layer_shape(track)
                                        .ok_or_else(|| Key::MobileLayerMissing.get(ui_language()))?
                                        .clone();
                                    next.voice = voice;
                                    editor.set_layer_shape(track, next)
                                },
                                cx,
                            );
                        }))
                }));
        body.child(format!("{} · {name}", Key::LayerFollows.get(lang)))
            .child(Key::LayerVoice.get(lang))
            .child(voices)
            .children(LAYER_DIALS.iter().copied().map(|dial| {
                let bar = div()
                    .id(("layer-dial", dial.element_key()))
                    .relative()
                    .w_full()
                    .h(px(34.))
                    .child(slider_face(
                        layer_fraction(display, dial),
                        dial.fill(),
                        layer_text(display, dial).into(),
                        slider_look(),
                    ));
                let bar = pointer_input(bar, cx, move |view, area, phase, pos, cx| {
                    let fraction =
                        ((pos.x - area.origin.x) / area.size.width.max(px(1.))).clamp(0., 1.);
                    let active = view.layer_drag.is_some_and(|d| {
                        d.track == track && d.revision == revision && d.dial == dial
                    });
                    match phase {
                        Pointer::Start => {
                            view.layer_drag = Some(LayerDrag {
                                track,
                                revision,
                                dial,
                                fraction,
                            })
                        }
                        Pointer::Move if active => {
                            view.layer_drag.as_mut().unwrap().fraction = fraction
                        }
                        Pointer::End if active => {
                            view.layer_drag = None;
                            view.edit(
                                |editor| {
                                    if editor.session().revision() != revision
                                        || editor.track() != track
                                    {
                                        return Ok(());
                                    }
                                    let shape =
                                        editor.session().layer_shape(track).ok_or_else(|| {
                                            Key::MobileLayerMissing.get(ui_language())
                                        })?;
                                    editor.set_layer_shape(
                                        track,
                                        with_layer_dial(shape, dial, fraction),
                                    )
                                },
                                cx,
                            );
                        }
                        Pointer::Cancel | Pointer::End => view.layer_drag = None,
                        _ => {}
                    }
                    cx.notify();
                });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .flex_shrink_0()
                    .child(dial.label().get(lang))
                    .child(bar)
            }))
            .child(
                button("reset-layer", Key::LayerReset.get(lang)).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.edit(
                            |editor| editor.set_layer_shape(track, LayerShape::default()),
                            cx,
                        );
                    },
                )),
            )
    }
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn shape_summary(
    patch: &auris_session::live_agent::layers::ShapePatch,
    lang: auris_i18n::Language,
) -> String {
    let mut fields = Vec::new();
    if patch.reset {
        fields.push(Key::LayerReset.get(lang).to_owned());
    }
    if let Some(voice) = patch.voice.as_deref() {
        let value = match voice {
            "top" => Key::LayerVoiceTop.get(lang),
            "bottom" => Key::LayerVoiceBottom.get(lang),
            "all" => Key::LayerVoiceAll.get(lang),
            _ => voice,
        };
        fields.push(format!("{} {value}", Key::LayerVoice.get(lang)));
    }
    for &dial in LAYER_DIALS {
        let value = match dial {
            LayerDial::Lowest => patch.lowest.map(|n| n.to_string()),
            LayerDial::Highest => patch.highest.map(|n| n.to_string()),
            LayerDial::Transpose => patch.transpose.map(signed),
            LayerDial::Velocity => patch
                .velocity
                .map(|v| format!("{}%", (v * 10000.).round() / 100.)),
            LayerDial::Length => patch
                .length
                .map(|v| format!("{}%", (v * 10000.).round() / 100.)),
            LayerDial::Offset => patch.offset_quarters.map(|n| format!("{n:+}♩")),
        };
        if let Some(value) = value {
            fields.push(format!("{} {value}", dial.label().get(lang)));
        }
    }
    fields.join(" · ")
}

#[cfg(test)]
#[test]
fn layer_approval_keeps_explicit_zeroes_and_uses_inspector_units() {
    let patch = auris_session::live_agent::layers::ShapePatch {
        reset: true,
        voice: Some("top".into()),
        transpose: Some(12),
        velocity: Some(0.6),
        length: Some(1.),
        offset_quarters: Some(0.),
        lowest: Some(0),
        ..Default::default()
    };
    let summary = shape_summary(&patch, auris_i18n::Language::English);
    assert_eq!(
        summary,
        "Reset Shape · Notes Kept Top Note Only · Lowest Note 0 · Transpose +12 · Velocity 60% · Length 100% · Timing +0♩"
    );
}
