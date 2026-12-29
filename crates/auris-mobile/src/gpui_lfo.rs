//! Touch editing for Prism's four multi-segment LFOs.
use super::{
    PianoRoll, button,
    controls::{Binding, binding_row, history_controls},
    palette, prism_lfo, ui_language,
};
use crate::{
    editor::Editor,
    gpui::{ClickEvent, Context, Div, div, prelude::*, px, rgb},
};
use auris_i18n::Key;
use auris_session::{
    SYNTH_LFO_COUNT,
    prelude::{ParamDescriptor, ParamTarget, TrackId},
    prism::LfoEdit,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct View {
    selected: usize,
    erase: bool,
    last: Option<Tap>,
}

struct Tap {
    track: TrackId,
    revision: u64,
    at: Instant,
    x: f32,
    y: f32,
}

impl View {
    fn remove(&mut self, tap: &Tap) -> bool {
        self.erase
            || self.last.take().is_some_and(|last| {
                last.track == tap.track
                    && last.revision == tap.revision
                    && tap.at.duration_since(last.at) <= Duration::from_millis(350)
                    && (tap.x - last.x).hypot(tap.y - last.y) < 0.05
            })
    }
}

pub(super) fn panel(
    editor: &Editor,
    parameters: &[(ParamDescriptor, f32)],
    preview: Option<(ParamTarget, f32)>,
    binding: Option<Binding>,
    state: &View,
    cx: &Context<PianoRoll>,
) -> Div {
    let track = editor.track();
    let revision = editor.session().revision();
    let lfo = state.selected;
    let shape = editor.session().prism_patch(track).lfo_shapes[lfo].clone();
    let frame = editor.session().synth_telemetry(track);
    let bounds = Rc::new(Cell::new(None));
    let painted = bounds.clone();
    let row = || {
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .items_center()
            .flex_none()
    };
    let lang = ui_language();
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(7.))
        .child(
            row()
                .children((0..SYNTH_LFO_COUNT).map(|i| {
                    button(("prism-lfo", i), format!("LFO {}", i + 1))
                        .min_h(px(44.))
                        .when(lfo == i, |b| b.bg(rgb(palette().selected)))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.prism_lfo = View {
                                selected: i,
                                ..Default::default()
                            };
                            cx.notify();
                        }))
                }))
                .child(
                    button("prism-mseg-erase", Key::MobileErase.get(lang))
                        .min_h(px(44.))
                        .when(state.erase, |b| b.bg(rgb(palette().selected)))
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.prism_lfo.erase = !v.prism_lfo.erase;
                            v.prism_lfo.last = None;
                            cx.notify();
                        })),
                ),
        )
        .child(
            div()
                .id("prism-mseg-canvas")
                .w_full()
                .h(px(194.))
                .flex_none()
                .bg(rgb(palette().surface))
                .rounded_md()
                .child(prism_lfo::curve(
                    shape,
                    lfo,
                    frame.as_ref(),
                    painted,
                    rgb(palette().accent).into(),
                    rgb(palette().text).into(),
                ))
                .on_click(cx.listener(move |v, event: &ClickEvent, _, cx| {
                    let (Some(bounds), ClickEvent::Mouse(mouse)) = (bounds.get(), event) else {
                        return;
                    };
                    let travel = mouse.up.position - mouse.down.position;
                    if f32::from(travel.x).hypot(f32::from(travel.y)) > 10. {
                        return;
                    }
                    let (x, y) = prism_lfo::position(bounds, mouse.up.position);
                    let mut tap = Tap {
                        track,
                        revision,
                        x,
                        y,
                        at: Instant::now(),
                    };
                    let remove = v.prism_lfo.remove(&tap);
                    v.edit(
                        |e| {
                            let session = e.prism_session(track, revision)?;
                            session.edit_prism_lfo(track, lfo, LfoEdit::Point { x, y, remove })?;
                            tap.revision = session.revision();
                            Ok(())
                        },
                        cx,
                    );
                    if !remove {
                        v.prism_lfo.last = Some(tap);
                    }
                })),
        )
        .child(history_controls(cx))
        .child(
            row().children(prism_lfo::MSEG_PRESETS.into_iter().enumerate().map(
                |(i, (preset, label))| {
                    button(("prism-lfo-preset", i), label)
                        .min_h(px(44.))
                        .min_w(px(44.))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.prism_lfo.last = None;
                            v.edit(
                                |e| {
                                    e.prism_session(track, revision)?.edit_prism_lfo(
                                        track,
                                        lfo,
                                        LfoEdit::Preset(preset),
                                    )?;
                                    Ok(())
                                },
                                cx,
                            );
                        }))
                },
            )),
        )
        .child(Key::PrismMsegHint.get(lang))
        .children(
            ["rate", "sync", "mode", "smooth"]
                .into_iter()
                .filter_map(|suffix| {
                    let key = format!("lfo{}_{suffix}", lfo + 1);
                    let (d, value) = parameters.iter().find(|(d, _)| d.key == key)?;
                    Some(binding_row(
                        ParamTarget::Instrument { track, param: d.id },
                        d.clone(),
                        *value,
                        preview,
                        binding,
                        cx,
                    ))
                }),
        )
}
