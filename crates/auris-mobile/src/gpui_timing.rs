use crate::gpui_roll::palette;
use auris_i18n::Key;
use auris_session::prelude::Ticks;

use crate::{
    editor::Editor,
    gpui::{Context, Div, div, prelude::*, px, rgb},
};

use super::{
    Panel, PianoRoll, button, controls::history_controls, transport_position::format_position,
};

#[cfg(target_os = "android")]
use {super::transport_position::parse_position, auris_session::prelude::TimeSignature};

#[cfg(target_os = "android")]
#[derive(Clone, Copy)]
enum TimingKind {
    Tempo,
    Meter,
}

/// Edit the change already in force when the user tapped, even if playback continues.
pub(super) fn transport_timing(editor: &Editor, at: Ticks, cx: &Context<PianoRoll>) -> Div {
    let current = super::transport_position::playhead_context(editor.project(), at);
    let lang = super::ui_language();
    let tempo = button("transport-tempo", format!("{:.2} BPM", current.bpm));
    let meter = button(
        "transport-meter",
        format!("{} {}", Key::Signature.get(lang), current.signature),
    );
    #[cfg(target_os = "android")]
    let (tempo, meter) = {
        let tempo_start = editor.tempo_map().change_at(at);
        let meter_start = editor.signatures().change_at(at);
        let bpm = format!("{:.2}", current.bpm);
        let signature = current.signature.to_string();
        (
            tempo.on_click(cx.listener(move |view, _, _, cx| {
                view.edit_timing_point(TimingKind::Tempo, tempo_start, &bpm, true, cx);
            })),
            meter.on_click(cx.listener(move |view, _, _, cx| {
                view.edit_timing_point(TimingKind::Meter, meter_start, &signature, true, cx);
            })),
        )
    };
    #[cfg(not(target_os = "android"))]
    let (tempo, meter) = (
        tempo.on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Timing, cx))),
        meter.on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Timing, cx))),
    );
    div()
        .flex()
        .flex_wrap()
        .flex_shrink_0()
        .items_center()
        .gap(px(6.))
        .child(tempo)
        .child(meter)
        .child(
            div()
                .when(current.degree.is_none(), |label| {
                    label.text_color(rgb(palette().muted))
                })
                .child(format!("{} {}", Key::CurrentChord.get(lang), current.chord)),
        )
}

pub(super) fn timing_controls(editor: &Editor, cx: &Context<PianoRoll>) -> Div {
    let lang = super::ui_language();
    let signatures = editor.signatures();
    let actions = div()
        .flex()
        .flex_wrap()
        .gap(px(6.))
        .child(
            button("timing-back", Key::MenuArrangement.get(lang))
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Arrangement, cx))),
        )
        .child(history_controls(cx));
    let tempo_title = div()
        .flex()
        .items_center()
        .justify_between()
        .child(Key::Tempo.get(lang));
    let meter_title = div()
        .flex()
        .items_center()
        .justify_between()
        .child(Key::SetSignatureTitle.get(lang));
    #[cfg(target_os = "android")]
    let tempo_title = tempo_title.child(
        button("add-tempo", format!("+ {}", Key::Tempo.get(lang)))
            .on_click(cx.listener(|view, _, _, cx| view.add_timing_point(TimingKind::Tempo, cx))),
    );
    #[cfg(target_os = "android")]
    let meter_title = meter_title.child(
        button(
            "add-meter",
            format!("+ {}", Key::SetSignatureTitle.get(lang)),
        )
        .on_click(cx.listener(|view, _, _, cx| view.add_timing_point(TimingKind::Meter, cx))),
    );
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(actions)
        .child(tempo_title)
        .children(
            editor
                .tempo_map()
                .points()
                .iter()
                .enumerate()
                .map(|(index, point)| {
                    let at = point.tick;
                    let ramp = point.ramp;
                    let value = button(("tempo", index), format!("{} BPM", point.bpm));
                    #[cfg(target_os = "android")]
                    let value = {
                        let initial = point.bpm.to_string();
                        value.on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_timing_point(TimingKind::Tempo, at, &initial, true, cx);
                        }))
                    };
                    timing_row(format_position(at, signatures))
                        .child(value)
                        .child(
                            button(
                                ("tempo-ramp", index),
                                if ramp {
                                    Key::MobileTempoGlide.get(super::ui_language())
                                } else {
                                    Key::MobileTempoHold.get(super::ui_language())
                                },
                            )
                            .bg(rgb(if ramp {
                                palette().selected
                            } else {
                                palette().raised
                            }))
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.edit(|editor| editor.set_tempo_ramp(at, !ramp), cx);
                                },
                            )),
                        )
                        .children((at != Ticks::ZERO).then(|| {
                            button(("remove-tempo", index), Key::MenuRemove.get(lang)).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.edit(|editor| editor.remove_tempo_point(at), cx)
                                }),
                            )
                        }))
                }),
        )
        .child(meter_title)
        .children(
            signatures
                .points()
                .iter()
                .enumerate()
                .map(|(index, point)| {
                    let at = point.tick;
                    let value = button(("meter", index), point.signature.to_string());
                    #[cfg(target_os = "android")]
                    let value = {
                        let initial = point.signature.to_string();
                        value.on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_timing_point(TimingKind::Meter, at, &initial, true, cx);
                        }))
                    };
                    timing_row(signatures.bar_of(at).to_string())
                        .child(value)
                        .children((at != Ticks::ZERO).then(|| {
                            button(("remove-meter", index), Key::MenuRemove.get(lang)).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.edit(|editor| editor.remove_signature_point(at), cx)
                                }),
                            )
                        }))
                }),
        )
}

fn timing_row(position: String) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .flex_shrink_0()
        .gap(px(6.))
        .child(div().min_w(px(70.)).child(position))
}

#[cfg(target_os = "android")]
impl PianoRoll {
    fn add_timing_point(&mut self, kind: TimingKind, cx: &mut Context<Self>) {
        let title = match kind {
            TimingKind::Tempo => Key::MobileTempoPosition,
            TimingKind::Meter => Key::MobileMeterPosition,
        };
        let first_bar = self.arrangement.first_bar().max(2).to_string();
        self.request_text(
            title,
            &first_bar,
            move |view, text, cx| {
                let Ok(editor) = &view.editor else {
                    return;
                };
                let Some(at) = parse_position(text, editor.signatures()) else {
                    view.message = Some(Key::MobileTimingInvalid.get(super::ui_language()).into());
                    cx.notify();
                    return;
                };
                let initial = match kind {
                    TimingKind::Tempo => editor.tempo_map().bpm_at(at).to_string(),
                    TimingKind::Meter => {
                        if at != editor.signatures().bar_floor(at) {
                            view.message =
                                Some(Key::MobileMeterBarStart.get(super::ui_language()).into());
                            cx.notify();
                            return;
                        }
                        editor.signatures().signature_at(at).to_string()
                    }
                };
                view.edit_timing_point(kind, at, &initial, false, cx);
            },
            cx,
        );
    }

    fn edit_timing_point(
        &mut self,
        kind: TimingKind,
        at: Ticks,
        initial: &str,
        existing: bool,
        cx: &mut Context<Self>,
    ) {
        let title = match kind {
            TimingKind::Tempo => Key::MobileTempoBpm,
            TimingKind::Meter => Key::MobileMeterValue,
        };
        let live = self.audio.playing
            && self.editor.as_ref().is_ok_and(|editor| {
                !editor.session().is_recording() && !editor.session().input_is_open()
            });
        let input = if live {
            crate::gpui_text_input::request_playback_timing(title, initial)
        } else {
            crate::gpui_text_input::request_text(title, initial, false)
        };
        self.await_text(
            input,
            move |view, text, cx| {
                view.edit(
                    |editor| match kind {
                        TimingKind::Tempo => {
                            editor.set_tempo_point(at, text.trim().parse::<f64>()?, existing)
                        }
                        TimingKind::Meter => {
                            editor.set_signature_point(at, text.trim().parse::<TimeSignature>()?)
                        }
                    },
                    cx,
                )
            },
            cx,
        );
    }
}
