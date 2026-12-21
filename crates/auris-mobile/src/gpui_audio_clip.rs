use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use auris_i18n::{Key, messages};
use auris_session::prelude::{ClipId, FadeCurve};

use crate::{
    editor::AudioClipOption,
    gpui::{Context, Div, Stateful, div, prelude::*, px, rgb},
};

use super::{
    Panel, PianoRoll,
    audio_clip_ui::{AudioClipOptions, FADE_SHAPES, parse_source_tempo},
    audio_process_ui::{ClipProcessor, ProcessAction, processor_view},
    button,
    controls::history_controls,
};

impl PianoRoll {
    pub(super) fn render_audio_clip_options(&self, cx: &Context<Self>) -> Stateful<Div> {
        let back = self
            .arrangement
            .audio_clip_back
            .unwrap_or(Panel::Arrangement);
        let panel = div()
            .id("audio-clip-options")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        button("audio-clip-back", back.label())
                            .on_click(cx.listener(move |view, _, _, cx| view.show_panel(back, cx))),
                    )
                    .child(history_controls(cx)),
            );
        let Some((editor, id, name)) = self.editor.as_ref().ok().and_then(|editor| {
            let (id, name) = editor.selected_audio_clip()?;
            Some((editor, id, name))
        }) else {
            return panel;
        };
        let Some(options) = AudioClipOptions::read(editor.session(), id) else {
            return panel;
        };

        panel
            .child(div().truncate().child(name.to_owned()))
            .child(
                button(
                    "open-audio-process",
                    Key::ClipProcessTitle.get(ui_language()),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.clip_processor = Some(ClipProcessor::new(id));
                    view.message = None;
                    cx.notify();
                })),
            )
            .children(options.can_crossfade.then(|| {
                button(
                    "audio-clip-crossfade",
                    Key::MenuCrossfade.get(ui_language()),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit_with_status(
                        |editor| {
                            let seconds = editor.crossfade_clip(id)?;
                            Ok(Some(messages::crossfaded(ui_language(), seconds)))
                        },
                        cx,
                    );
                }))
            }))
            .children(
                options
                    .fade_in
                    .map(|curve| fade_choices(id, Key::MenuFadeInShape, curve, true, cx)),
            )
            .children(
                options
                    .fade_out
                    .map(|curve| fade_choices(id, Key::MenuFadeOutShape, curve, false, cx)),
            )
            .children(
                (options.fade_in.is_some() || options.fade_out.is_some()).then(|| {
                    button(
                        "audio-clip-clear-fades",
                        Key::MenuClearFades.get(ui_language()),
                    )
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.edit(
                            |editor| editor.set_audio_clip_option(id, AudioClipOption::ClearFades),
                            cx,
                        );
                    }))
                }),
            )
            .child(
                button(
                    "audio-clip-follow-tempo",
                    checked_label(Key::MenuFollowTempo, options.follows_tempo),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.edit(
                        |editor| {
                            editor.set_audio_clip_option(
                                id,
                                AudioClipOption::FollowTempo(!options.follows_tempo),
                            )
                        },
                        cx,
                    );
                })),
            )
            .child(
                button(
                    "audio-clip-source-tempo",
                    options.source_tempo_label(ui_language()),
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.request_editor_text(
                        Key::SetClipSourceTempoTitle.get(ui_language()),
                        &options.suggested_bpm.to_string(),
                        move |editor, text| {
                            let bpm = parse_source_tempo(text)
                                .map_err(|()| messages::not_a_tempo(ui_language(), text))?;
                            editor.set_audio_clip_option(id, AudioClipOption::SourceTempo(bpm))
                        },
                        cx,
                    );
                })),
            )
    }
}

impl PianoRoll {
    pub(super) fn render_clip_processor(&self, cx: &Context<Self>) -> Option<Div> {
        let form = self.clip_processor.as_ref()?;
        let body = processor_view(form, ui_language(), |action, label, selected| {
            button(action.id(), label)
                .when(selected, |button| button.bg(rgb(palette().selected)))
                .on_click(cx.listener(move |view, _, _, cx| view.handle_clip_process(action, cx)))
                .into_any_element()
        });
        Some(
            div()
                .w_full()
                .max_w(px(560.))
                .max_h_full()
                .flex()
                .flex_col()
                .gap(px(8.))
                .p(px(14.))
                .rounded(px(8.))
                .bg(rgb(palette().background))
                .child(Key::ClipProcessTitle.get(ui_language()))
                .child(body),
        )
    }

    fn handle_clip_process(&mut self, action: ProcessAction, cx: &mut Context<Self>) {
        match action {
            ProcessAction::Cancel => self.clip_processor = None,
            ProcessAction::Reverse | ProcessAction::KeepLength => {
                if let Some(form) = self.clip_processor.as_mut() {
                    form.toggle(action);
                }
            }
            ProcessAction::Edit(field) => {
                if let Some(form) = self.clip_processor.as_ref() {
                    self.request_text(
                        field.label().get(ui_language()),
                        &form.value(field).unwrap_or_default(),
                        move |view, text, _| {
                            if let Some(form) = view.clip_processor.as_mut()
                                && let Err(error) = form.set(field, text, ui_language())
                            {
                                form.set_error(error);
                            }
                        },
                        cx,
                    );
                }
            }
            ProcessAction::Apply => {
                let Ok(editor) = &self.editor else { return };
                if let Some((job, request)) = self
                    .clip_processor
                    .as_mut()
                    .and_then(|form| form.start(editor.session()))
                {
                    let cancelled = request.clone();
                    let worker = cx
                        .background_executor()
                        .spawn(async move { job.run(&cancelled) });
                    cx.spawn(async move |view, cx| {
                        let result = worker.await;
                        let _ = view.update(cx, |view, cx| {
                            if let (Some(form), Ok(editor)) =
                                (&mut view.clip_processor, &mut view.editor)
                                && form.finish(editor.mixer_session(), &request, result)
                            {
                                view.clip_processor = None;
                                view.message = Some(Key::ClipProcessDone.get(ui_language()).into());
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
        }
        cx.notify();
    }
}

fn fade_choices(
    id: ClipId,
    title: Key,
    current: FadeCurve,
    fade_in: bool,
    cx: &Context<PianoRoll>,
) -> Div {
    let key = if fade_in {
        "fade-in-shape"
    } else {
        "fade-out-shape"
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(title.get(ui_language()))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.))
                .children(
                    FADE_SHAPES
                        .into_iter()
                        .enumerate()
                        .map(|(index, (curve, label))| {
                            let selected = current == curve;
                            let option = if fade_in {
                                AudioClipOption::FadeIn(curve)
                            } else {
                                AudioClipOption::FadeOut(curve)
                            };
                            button((key, index), checked_label(label, selected))
                                .min_w(px(132.))
                                .bg(rgb(if selected {
                                    palette().selected
                                } else {
                                    palette().raised
                                }))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.edit(
                                        |editor| editor.set_audio_clip_option(id, option),
                                        cx,
                                    );
                                }))
                        }),
                ),
        )
}

fn checked_label(key: Key, selected: bool) -> String {
    format!(
        "{} {}",
        if selected { "✓" } else { " " },
        key.get(ui_language())
    )
}
