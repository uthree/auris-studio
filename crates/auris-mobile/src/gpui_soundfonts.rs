use crate::gpui_roll::palette;
use auris_i18n::{Key, messages};
use auris_session::prelude::{PresetRef, SoundFontId};

use crate::{
    editor::Editor,
    gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px, rgb},
};

use super::{
    Panel, PianoRoll, button,
    soundfont_picker::{bank_label, by_bank},
    ui_language,
};

/// An unnamed preset can still play. Keep its saved address visible.
pub(super) fn preset_label(editor: &Editor) -> Option<String> {
    let preset = editor.selected_preset()?;
    Some(editor.selected_preset_name().unwrap_or_else(|| {
        let lang = ui_language();
        format!(
            "{} · {} {}",
            bank_label(preset.bank, lang),
            Key::PartPreset.get(lang),
            preset.patch
        )
    }))
}

#[derive(Default)]
pub(super) struct SoundFontBrowser {
    font: Option<SoundFontId>,
    pub(super) removing: Option<auris_session::prelude::SoundFontRef>,
    bank: Option<i32>,
    #[cfg(target_os = "android")]
    importing: bool,
}

fn row(id: String, label: String, selected: bool) -> Stateful<Div> {
    button(SharedString::from(id), label)
        .w_full()
        .flex_shrink_0()
        .bg(rgb(if selected {
            palette().selected
        } else {
            palette().raised
        }))
}

impl SoundFontBrowser {
    pub(super) fn controls(
        &self,
        content: Stateful<Div>,
        editor: &Editor,
        #[cfg(target_os = "android")] host: &PianoRoll,
        cx: &Context<PianoRoll>,
    ) -> Stateful<Div> {
        let lang = ui_language();
        if let Some(font) = self.removing.as_ref()
            && editor.soundfonts().any(|current| current == font)
            && editor.session().soundfont_is_removable(font.id)
        {
            let users = editor.session().soundfont_users(font.id).len();
            let body = if users == 0 {
                Key::RemoveSoundFontBody.get(lang).to_owned()
            } else {
                messages::remove_soundfont_body_in_use(lang, users)
            };
            let target = font.clone();
            return content
                .child(messages::remove_soundfont_title(lang, &font.name))
                .child(body)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .child(
                            button("cancel-font-removal", Key::Cancel.get(lang)).on_click(
                                cx.listener(|view, _, _, cx| {
                                    view.soundfonts.removing = None;
                                    cx.notify();
                                }),
                            ),
                        )
                        .child(
                            button(
                                "confirm-font-removal",
                                Key::RemoveSoundFontConfirm.get(lang),
                            )
                            .bg(rgb(palette().danger_soft()))
                            .on_click(cx.listener(
                                move |view, _, _, cx| {
                                    if view.soundfonts.removing.take().as_ref() == Some(&target)
                                        && let Ok(editor) = &mut view.editor
                                        && editor.soundfonts().any(|current| current == &target)
                                        && editor.session().soundfont_users(target.id).len()
                                            == users
                                    {
                                        let message = match editor.remove_soundfont(target.id) {
                                            Ok(0) => {
                                                view.soundfonts.font = None;
                                                view.soundfonts.bank = None;
                                                messages::soundfont_removed(lang, &target.name)
                                            }
                                            Ok(kept) => messages::soundfont_removed_kept(
                                                lang,
                                                &target.name,
                                                kept,
                                            ),
                                            Err(error) => error.to_string(),
                                        };
                                        view.message = Some(message.into());
                                    }
                                    cx.notify();
                                },
                            )),
                        ),
                );
        }
        let actions = div().flex().flex_wrap().gap(px(6.)).child(
            button("soundfonts-back", Key::BrowserInstruments.get(lang))
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Sound, cx))),
        );
        #[cfg(target_os = "android")]
        let actions = actions.child(if self.importing {
            button("import-soundfont", Key::MobileImportingSoundFont.get(lang)).opacity(0.65)
        } else {
            button("import-soundfont", Key::CmdImportSoundFont.get(lang))
                .on_click(cx.listener(|view, _, _, cx| view.import_soundfont(cx)))
        });

        let selected = editor.selected_preset();
        content
            .child(actions)
            .children(
                editor
                    .soundfonts()
                    .next()
                    .is_none()
                    .then_some(Key::BrowserNoSoundFonts.get(lang)),
            )
            .children(editor.soundfonts().map(|font| {
                let id = font.id;
                let open = self.font == Some(id);
                let header = row(format!("font-{}", id.0), font.name.clone(), open).on_click(
                    cx.listener(move |view, _, _, cx| {
                        view.soundfonts.font = (!open).then_some(id);
                        view.soundfonts.bank = None;
                        cx.notify();
                    }),
                );
                let mut group = div()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .flex_shrink_0()
                    .child(header);
                if open {
                    if editor.session().soundfont_is_removable(id) {
                        let target = font.clone();
                        group = group.child(
                            button("remove-soundfont", Key::RemoveSoundFont.get(lang)).on_click(
                                cx.listener(move |view, _, _, cx| {
                                    view.soundfonts.removing = Some(target.clone());
                                    cx.notify();
                                }),
                            ),
                        );
                    }
                    let banks = by_bank(editor.soundfont_presets(id));
                    let active_bank = self.bank;
                    let open_bank = active_bank.or_else(|| (banks.len() == 1).then(|| banks[0].0));
                    group = group.child(
                        div()
                            .pl(px(14.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .children(
                                banks
                                    .is_empty()
                                    .then_some(Key::MobileNoFontPresets.get(lang)),
                            )
                            .children(banks.into_iter().map(|(bank, presets)| {
                                let open = open_bank == Some(bank);
                                let label = bank_label(bank, lang);
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        row(format!("font-{}-bank-{bank}", id.0), label, open)
                                            .on_click(cx.listener(move |view, _, _, cx| {
                                                view.soundfonts.bank = Some(bank);
                                                cx.notify();
                                            })),
                                    )
                                    .children(open.then(|| {
                                        div().pl(px(14.)).flex().flex_col().gap(px(4.)).children(
                                            presets.into_iter().map(|preset| {
                                                let patch = preset.patch;
                                                let choice = PresetRef {
                                                    font: id,
                                                    bank,
                                                    patch,
                                                };
                                                let preset_row = row(
                                                    format!(
                                                        "font-{}-bank-{bank}-patch-{patch}",
                                                        id.0
                                                    ),
                                                    format!("{patch}  {}", preset.name),
                                                    selected == Some(choice),
                                                );
                                                #[cfg(target_os = "android")]
                                                let preset_row = preset_row
                                                    .justify_between()
                                                    .child(host.timbre_library_icon(
                                                        editor.session(),
                                                        auris_session::prelude::SAMPLER_ID,
                                                        Some(choice),
                                                        &preset.name,
                                                    ));
                                                preset_row.on_click(cx.listener(
                                                    move |view, _, _, cx| {
                                                        #[cfg(target_os = "android")]
                                                        view.edit_drum_source(
                                                            move |editor| {
                                                                editor.set_soundfont_preset(choice)
                                                            },
                                                            cx,
                                                        );
                                                        #[cfg(not(target_os = "android"))]
                                                        view.edit(
                                                            |editor| {
                                                                editor.set_soundfont_preset(choice)
                                                            },
                                                            cx,
                                                        );
                                                    },
                                                ))
                                            }),
                                        )
                                    }))
                            })),
                    );
                }
                group
            }))
    }
}

impl PianoRoll {
    pub(super) fn show_soundfonts(&mut self, cx: &mut Context<Self>) {
        if let Ok(editor) = &self.editor
            && let Some(preset) = editor.selected_preset()
        {
            self.soundfonts.font = Some(preset.font);
            self.soundfonts.bank = Some(preset.bank);
        }
        self.show_panel(Panel::SoundFonts, cx);
    }

    #[cfg(target_os = "android")]
    fn import_soundfont(&mut self, cx: &mut Context<Self>) {
        use std::{sync::mpsc::TryRecvError, time::Duration};

        let Some(shelf) = self.editor.as_ref().ok().and_then(Editor::soundfont_shelf) else {
            return;
        };
        let staging = match tempfile::tempdir() {
            Ok(directory) => directory,
            Err(error) => {
                self.message = Some(error.to_string().into());
                cx.notify();
                return;
            }
        };
        let receiver = match crate::gpui_document_picker::pick_import(
            staging.path(),
            &["sf2"],
            Some(auris_session::MAX_SOUNDFONT_FILE_BYTES),
        ) {
            Ok(receiver) => receiver,
            Err(error) => {
                self.message = Some(error.into());
                cx.notify();
                return;
            }
        };
        self.soundfonts.importing = true;
        self.message = None;
        cx.notify();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let picked = loop {
                match receiver.try_recv() {
                    Ok(result) => break result,
                    Err(TryRecvError::Empty) => executor.timer(Duration::from_millis(55)).await,
                    Err(TryRecvError::Disconnected) => {
                        break Err(auris_i18n::Key::MobileFilePickerClosed
                            .get(crate::gpui_roll::ui_language())
                            .into());
                    }
                }
            };
            let imported = match picked {
                Ok(Some(path)) => {
                    executor
                        .spawn(async move {
                            let font = auris_session::read_soundfont(&path)
                                .and_then(|font| font.place_on_shelf(&shelf, &path))
                                .map_err(|error| error.to_string())?;
                            Ok(Some((path, font)))
                        })
                        .await
                }
                Ok(None) => Ok(None),
                Err(error) => Err(error),
            };
            let _ = view.update(cx, |view, cx| {
                view.soundfonts.importing = false;
                match imported {
                    Ok(Some((path, font))) => {
                        if let Ok(editor) = &mut view.editor {
                            match editor.install_soundfont(&path, font) {
                                Ok(id) => {
                                    view.soundfonts.font = Some(id);
                                    view.soundfonts.bank = None;
                                }
                                Err(error) => view.message = Some(error.to_string().into()),
                            }
                        }
                    }
                    Err(error) => view.message = Some(error.into()),
                    Ok(None) => {}
                }
                cx.notify();
            });
            drop(staging);
        })
        .detach();
    }
}
