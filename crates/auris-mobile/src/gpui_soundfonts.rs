use auris_session::prelude::{PresetRef, SoundFontId};

use crate::{
    editor::Editor,
    gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px, rgb},
};

use super::{
    Panel, PianoRoll, button,
    soundfont_picker::{PERCUSSION_BANK, by_bank},
};

#[derive(Default)]
pub(super) struct SoundFontBrowser {
    font: Option<SoundFontId>,
    bank: Option<i32>,
    #[cfg(target_os = "android")]
    importing: bool,
}

fn row(id: String, label: String, selected: bool) -> Stateful<Div> {
    button(SharedString::from(id), label)
        .w_full()
        .flex_shrink_0()
        .bg(rgb(if selected { 0x26635f } else { 0x354760 }))
}

impl SoundFontBrowser {
    pub(super) fn controls(
        &self,
        content: Stateful<Div>,
        editor: &Editor,
        #[cfg(target_os = "android")] host: &PianoRoll,
        cx: &Context<PianoRoll>,
    ) -> Stateful<Div> {
        let actions = div().flex().flex_wrap().gap(px(6.)).child(
            button("soundfonts-back", "Instruments")
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Sound, cx))),
        );
        #[cfg(target_os = "android")]
        let actions = actions.child(if self.importing {
            button("import-soundfont", "Importing…").opacity(0.65)
        } else {
            button("import-soundfont", "Import SoundFont")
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
                    .then_some("No SoundFonts imported"),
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
                                    .then_some("SoundFont unavailable or has no presets"),
                            )
                            .children(banks.into_iter().map(|(bank, presets)| {
                                let open = open_bank == Some(bank);
                                let label = if bank == PERCUSSION_BANK {
                                    "Percussion".to_owned()
                                } else {
                                    format!("Bank {bank}")
                                };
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
