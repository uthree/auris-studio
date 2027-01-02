//! Edit the selected document tree in a private staging folder.
use super::*;
use crate::gpui_roll::palette;
use auris_session::voice_setup::{read_diffsinger_setup, write_portable_diffsinger_config};
use diffsinger_form::Fields;

pub(super) struct Form {
    pub(super) track: Option<TrackId>,
    staging: Arc<tempfile::TempDir>,
    documents: super::super::voice_policy::BankDocuments,
    shelf: PathBuf,
    fields: Fields<String>,
    pub(super) saving: bool,
    error: Option<String>,
}

type Input = fn(&mut Fields<String>) -> &mut String;

impl Form {
    pub(super) fn open(
        track: Option<TrackId>,
        staging: tempfile::TempDir,
        shelf: PathBuf,
    ) -> std::result::Result<Self, String> {
        let folder = picked_voice_folder(staging.path())?;
        let setup = read_diffsinger_setup(&folder).map_err(|e| e.to_string())?;
        Ok(Self {
            track,
            documents: super::super::voice_policy::BankDocuments::new(folder),
            staging: Arc::new(staging),
            shelf,
            fields: Fields::new(setup, std::convert::identity),
            saving: false,
            error: None,
        })
    }

    pub(super) fn render(&self, cx: &Context<PianoRoll>) -> Div {
        let lang = ui_language();
        let mut pane = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(6.))
            .child(Key::VoiceSetupDiffSinger.get(lang));
        if self.saving {
            return pane.child(Key::VoiceSetupRegisteringVoice.get(lang));
        }
        pane = pane.child(self.documents.panel(
            lang,
            |v| match &mut v.singer.menu {
                Menu::Diff(form) => Some(&mut form.documents),
                _ => None,
            },
            cx,
        ));
        let f = &self.fields;
        pane = pane
            .children(
                self.error
                    .clone()
                    .map(|error| div().text_color(gpui::rgb(palette().danger)).child(error)),
            )
            .child(Key::VoiceSetupDiffSingerHelp.get(lang))
            .child(setup_folder_actions(self.track, ImportMode::Diff, cx));
        let inputs: [(&str, Option<Input>); 8] = [
            (&f.folder, None),
            (&f.phonemes, Some(|f| &mut f.phonemes)),
            (&f.acoustic, Some(|f| &mut f.acoustic)),
            (&f.vocoder, Some(|f| &mut f.vocoder)),
            (&f.sample_rate, Some(|f| &mut f.sample_rate)),
            (&f.hop, Some(|f| &mut f.hop)),
            (&f.mel_bins, Some(|f| &mut f.mel_bins)),
            (&f.mel_base, Some(|f| &mut f.mel_base)),
        ];
        pane = pane.children(diffsinger_form::setup_rows(
            inputs,
            |key| {
                div()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(key.get(lang))
                    .into_any_element()
            },
            |(value, field), label| {
                let Some(field) = field else {
                    let name = Path::new(value)
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy();
                    return div()
                        .child(format!("{} · {name}", label.get(lang)))
                        .into_any_element();
                };
                button(
                    ("diff-input", label as usize),
                    format!("{} · {value}", label.get(lang)),
                )
                .h_auto()
                .min_h(px(44.))
                .py_1()
                .on_click(cx.listener(move |view, _, _, cx| view.edit_diff_field(label, field, cx)))
                .into_any_element()
            },
        ));
        pane.child(
            div()
                .flex()
                .flex_wrap()
                .gap(px(5.))
                .children(f.toggles().map(|(key, active, index)| {
                    button(("diff-option", index), key.get(lang))
                        .h_auto()
                        .min_h(px(44.))
                        .py_1()
                        .when(active, |b| b.bg(gpui::rgb(palette().selected)))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Menu::Diff(form) = view.singer.bank_menu_mut()
                                && !form.saving
                            {
                                form.fields.toggle(index);
                                form.error = None;
                                cx.notify();
                            }
                        }))
                })),
        )
        .child(
            button("diff-register", Key::VoiceSetupWriteConfig.get(lang))
                .min_h(px(44.))
                .on_click(cx.listener(|v, _, _, cx| v.register_diff(cx))),
        )
    }
}

impl PianoRoll {
    fn edit_diff_field(&mut self, label: Key, input: Input, cx: &mut Context<Self>) {
        let Menu::Diff(form) = self.singer.bank_menu_mut() else {
            return;
        };
        let staging = Arc::clone(&form.staging);
        let initial = input(&mut form.fields).clone();
        self.request_text(
            label,
            &initial,
            move |view, text, cx| {
                if let Menu::Diff(form) = view.singer.bank_menu_mut()
                    && !form.saving
                    && Arc::ptr_eq(&staging, &form.staging)
                {
                    *input(&mut form.fields) = text.trim().to_owned();
                    form.error = None;
                    view.message = None;
                    cx.notify();
                }
            },
            cx,
        );
    }

    fn register_diff(&mut self, cx: &mut Context<Self>) {
        let Menu::Diff(form) = self.singer.bank_menu_mut() else {
            return;
        };
        if form.saving || self.document_transfer.is_some() {
            return;
        }
        let setup = match form.fields.parse(ui_language(), String::as_str) {
            Ok(value) => value,
            Err(error) => {
                self.message = Some(error.into());
                cx.notify();
                return;
            }
        };
        let staging = Arc::clone(&form.staging);
        let shelf = form.shelf.clone();
        form.saving = true;
        self.message = None;
        self.document_transfer = Some(Key::VoiceSetupRegisteringVoice);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let files = Arc::clone(&staging);
            let result = cx
                .background_executor()
                .spawn(async move {
                    write_portable_diffsinger_config(&setup).map_err(|e| e.to_string())?;
                    install_voice_folder(files.path(), &shelf)
                })
                .await;
            let _ = view.update(cx, |v, cx| {
                v.document_transfer = None;
                cx.notify();
                let Menu::Diff(form) = v.singer.bank_menu_mut() else {
                    return;
                };
                if !Arc::ptr_eq(&form.staging, &staging) {
                    return;
                }
                match result {
                    Ok(()) => v.finish_bank_setup(true),
                    Err(error) => {
                        form.saving = false;
                        form.error = Some(error);
                    }
                }
            });
        })
        .detach();
    }
}
