//! Project tuning in the harmony panel.
use super::{PianoRoll, button, controls::history_controls, tuning_ui, ui_language};
use crate::{
    editor::Editor,
    gpui::{Context, Div, div, prelude::*, px},
};
use auris_i18n::{Key, messages};
use auris_session::prelude::Ticks;

pub(super) fn controls(editor: &mut Editor, cx: &Context<PianoRoll>) -> Div {
    let count = editor.refresh_tuning_warnings();
    let lang = ui_language();
    let session = editor.session();
    let tuning = session.tuning();
    let root = session.harmony().key_at(Ticks::ZERO).tonic;
    let mut choices = div().flex().flex_wrap().gap(px(6.));
    for (i, (preset, label, checked)) in tuning_ui::choices(root, tuning, lang).enumerate() {
        let label = if checked {
            format!("✓ {label}")
        } else {
            label
        };
        choices = choices.child(button(("tuning-preset", i), label).on_click(cx.listener(
            move |view, _, _, cx| {
                view.change_tuning(|editor| editor.choose_tuning(preset), cx);
            },
        )));
    }
    let (title, current) = tuning_ui::reference_prompt(tuning, lang);
    let panel =
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(button("tuning-back", Key::WorkshopBack.get(lang)).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.arrangement.tuning_open = false;
                            cx.notify();
                        }),
                    ))
                    .child(history_controls(cx)),
            )
            .child(messages::tuning_menu_current(
                lang,
                tuning_ui::tuning_name(tuning, lang),
            ))
            .when(count > 0, |panel| {
                panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .flex_shrink_0()
                        .child(messages::tuning_untuned_tracks(lang, count))
                        .child(Key::TrackUntunedTip.get(lang))
                        .children(
                            editor
                                .track_rows()
                                .enumerate()
                                .filter(|(_, row)| row.untuned)
                                .map(|(index, row)| format!("{}   {}", index + 1, row.name)),
                        ),
                )
            })
            .child(choices);
    #[cfg(target_os = "android")]
    let panel = {
        let prompt = crate::gpui_text_input::DialogTitle::new(|lang| {
            tuning_ui::reference_prompt(tuning, lang).0
        });
        let mut panel = panel.child(
            button("tuning-hz", format!("{title} · {current} Hz")).on_click(cx.listener(
                move |view, _, _, cx| {
                    view.request_text(
                        prompt.clone(),
                        &current,
                        move |view, text, cx| {
                            view.change_tuning(
                                |editor| {
                                    let hz = tuning_ui::frequency(text)
                                        .ok_or_else(|| messages::not_a_frequency(lang, text))?;
                                    editor.tune_reference(hz)
                                },
                                cx,
                            )
                        },
                        cx,
                    );
                },
            )),
        );
        for (keyboard, key) in [
            (false, Key::MenuImportScala),
            (true, Key::MenuImportKeyboardMap),
        ] {
            panel = panel.child(
                button(("tuning-file", usize::from(keyboard)), key.get(lang)).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.report_project_operation(cx, |view, cx| {
                            view.pick_tuning(keyboard, cx)
                        });
                    }),
                ),
            );
        }
        panel
    };
    #[cfg(not(target_os = "android"))]
    let panel = panel.child(format!("{title} · {current} Hz"));
    panel
}

#[cfg(target_os = "android")]
impl PianoRoll {
    fn pick_tuning(&mut self, keyboard: bool, cx: &mut Context<Self>) -> crate::editor::Result<()> {
        let Ok(editor) = &self.editor else {
            return Ok(());
        };
        let document = editor.document().to_path_buf();
        let revision = editor.session().revision();
        let staging = tempfile::tempdir()?;
        let reply = crate::gpui_document_picker::pick_import(
            staging.path(),
            if keyboard { &["kbm"] } else { &["scl"] },
            Some(1 << 20),
        )?;
        self.document_transfer = Some(Key::TuningTitle);
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let completed: crate::editor::Result<Option<String>> = async {
                let Some(path) = super::media::picked_file(&executor, reply).await? else {
                    return Ok(None);
                };
                view.update(cx, |view, _| -> crate::editor::Result<Option<String>> {
                    let lang = ui_language();
                    let editor = view
                        .editor
                        .as_mut()
                        .map_err(|_| Key::MobileTuningChanged.get(lang))?;
                    if editor.document() != document || editor.session().revision() != revision {
                        return Err(Key::MobileTuningChanged.get(lang).into());
                    }
                    editor.import_tuning(&path, keyboard)?;
                    Ok(Some(status(editor)))
                })
                .map_err(|error| error.to_string())?
            }
            .await;
            drop(staging);
            let _ = view.update(cx, |view, cx| view.finish_media_transfer(completed, cx));
        })
        .detach();
        Ok(())
    }
}

impl PianoRoll {
    fn change_tuning(
        &mut self,
        edit: impl FnOnce(&mut Editor) -> crate::editor::Result<()>,
        cx: &mut Context<Self>,
    ) {
        self.edit(edit, cx);
        if self.message.is_none()
            && let Ok(editor) = &mut self.editor
        {
            self.message = Some(status(editor).into());
        }
    }
}

fn status(editor: &mut Editor) -> String {
    let count = editor.refresh_tuning_warnings();
    tuning_ui::status(editor.session().tuning(), count, ui_language())
}
