//! Configure a private copy of an Android document tree before adding it to the voice shelf.
use super::*;
use crate::gpui_roll::palette;
use auris_session::{
    LeapSingerSetup, check_leapsinger_setup, read_leapsinger_setup, write_leapsinger_manifest,
};

#[derive(Clone, Copy, PartialEq)]
enum Field {
    Acoustic,
    Vocoder,
    Dictionary,
}

pub(super) struct Form {
    pub(super) track: TrackId,
    staging: Arc<tempfile::TempDir>,
    documents: super::super::voice_policy::BankDocuments,
    shelf: PathBuf,
    setup: Option<LeapSingerSetup>,
    entries: Vec<PathBuf>,
    models: Vec<PathBuf>,
    dictionaries: Vec<PathBuf>,
    choosing: Option<Field>,
    pub(super) pending: Option<Key>,
    status: Option<String>,
}

impl Form {
    pub(super) fn open(
        track: TrackId,
        staging: tempfile::TempDir,
        shelf: PathBuf,
    ) -> std::result::Result<Self, String> {
        let folder = picked_voice_folder(staging.path())?;
        let crate::leap_bank::Bank {
            setup,
            entries,
            models,
            dictionaries,
        } = crate::leap_bank::Bank::scan(&folder, ui_language())?;
        Ok(Self {
            track,
            documents: super::super::voice_policy::BankDocuments::new(folder),
            staging: Arc::new(staging),
            shelf,
            setup,
            entries,
            models,
            dictionaries,
            choosing: None,
            pending: None,
            status: None,
        })
    }

    pub(super) fn render(&self, cx: &Context<PianoRoll>) -> Div {
        let lang = ui_language();

        let mut pane = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(6.))
            .child(Key::VoiceSetupLeapSinger.get(lang));
        if self.pending.is_none() {
            pane = pane.child(self.documents.panel(
                lang,
                |v| match &mut v.singer.menu {
                    Menu::Leap(form) => Some(&mut form.documents),
                    _ => None,
                },
                cx,
            ));
        }
        if let Some(key) = self.pending {
            return pane.child(key.get(lang));
        }
        pane = pane.child(Key::VoiceSetupLeapSingerNote.get(lang)).child(
            button("leap-close", Key::Cancel.get(lang)).on_click(cx.listener(|v, _, _, cx| {
                v.singer.menu = Menu::Voices(v.voice_choices());
                cx.notify();
            })),
        );
        let Some(setup) = &self.setup else {
            pane = pane
                .child(Key::MobileLeapChooseEntry.get(lang))
                .children(self.status.clone());
            for (index, path) in self.entries.iter().enumerate() {
                let staging = Arc::clone(&self.staging);
                let name = path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned();
                pane =
                    pane.child(
                        button(("leap-entry", index), name)
                            .h_auto()
                            .min_h(px(44.))
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.choose_leap_entry(&staging, index, cx)
                            })),
                    );
            }
            return pane;
        };
        let m = &setup.manifest;
        if self.entries.len() > 1 {
            pane = pane.child(
                setup
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        pane = pane.child(
            button(
                "leap-name",
                format!("{} · {}", Key::VoiceSetupName.get(lang), m.name),
            )
            .h_auto()
            .min_h(px(44.))
            .on_click(cx.listener(|v, _, _, cx| v.edit_leap_name(cx))),
        );
        for (field, label, value) in [
            (Field::Acoustic, Key::VoiceSetupAcoustic, &m.acoustic),
            (Field::Vocoder, Key::VoiceSetupVocoderFile, &m.vocoder),
            (Field::Dictionary, Key::VoiceSetupPhonemes, &m.phonemes),
        ] {
            pane = pane.child(
                button(
                    ("leap-field", field as usize),
                    format!("{} · {}", label.get(lang), value.display()),
                )
                .h_auto()
                .min_h(px(44.))
                .on_click(cx.listener(move |v, _, _, cx| {
                    if let Menu::Leap(form) = &mut v.singer.menu {
                        form.choosing = (form.choosing != Some(field)).then_some(field);
                        cx.notify();
                    }
                })),
            );
            if self.choosing == Some(field) {
                let choices = if field == Field::Dictionary {
                    &self.dictionaries
                } else {
                    &self.models
                };
                pane = pane.children(choices.iter().enumerate().map(|(index, path)| {
                    let file = path.clone();
                    button(("leap-file", index), path.display().to_string())
                        .h_auto()
                        .min_h(px(44.))
                        .when(value == path, |b| b.bg(gpui::rgb(palette().selected)))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.change_leap(cx, |setup| {
                                let target = match field {
                                    Field::Acoustic => &mut setup.manifest.acoustic,
                                    Field::Vocoder => &mut setup.manifest.vocoder,
                                    Field::Dictionary => &mut setup.manifest.phonemes,
                                };
                                *target = file.clone();
                            })
                        }))
                }));
            }
        }
        let speakers = singer_labels::leap_speakers(&m.speakers, lang);
        let choices = || div().flex().flex_wrap().items_center().gap(px(6.));
        let variants = choices().children(singer_labels::LEAP_VARIANTS.into_iter().map(
            |(variant, label)| {
                button(("leap-variant", variant as usize), label.get(lang))
                    .h_auto()
                    .min_h(px(44.))
                    .when(m.variant == variant, |b| {
                        b.bg(gpui::rgb(palette().selected))
                    })
                    .on_click(cx.listener(move |v, _, _, cx| {
                        v.change_leap(cx, |setup| {
                            singer_labels::select_variant(&mut setup.manifest, variant)
                        })
                    }))
            },
        ));
        let hops = choices().children(singer_labels::LEAP_HOPS.into_iter().map(|hop| {
            let choice = button(("leap-hop", hop as usize), hop.to_string())
                .h_auto()
                .min_h(px(44.))
                .when(m.hop_size == hop, |b| b.bg(gpui::rgb(palette().selected)));
            if !singer_labels::supports_hop(m.variant, hop) {
                return choice.opacity(0.5);
            }
            choice.on_click(cx.listener(move |v, _, _, cx| {
                v.change_leap(cx, |setup| setup.manifest.hop_size = hop)
            }))
        }));
        pane.child(Key::VoiceSetupModel.get(lang))
            .children(singer_labels::leap_fields(
                |key| {
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap(px(4.))
                        .child(key.get(lang))
                },
                variants,
                hops,
                speakers,
                Key::VoiceSetupLeapSpeakerNote.get(lang),
            ))
            .children(self.status.clone())
            .child(
                button("leap-test", Key::VoiceSetupTestSynthesis.get(lang))
                    .min_h(px(44.))
                    .on_click(cx.listener(|v, _, _, cx| v.run_leap_setup(false, cx))),
            )
            .child(
                button("leap-register", Key::VoiceSetupRegisterVoice.get(lang))
                    .min_h(px(44.))
                    .on_click(cx.listener(|v, _, _, cx| v.run_leap_setup(true, cx))),
            )
    }
}

impl PianoRoll {
    fn choose_leap_entry(
        &mut self,
        staging: &Arc<tempfile::TempDir>,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        let Menu::Leap(form) = &mut self.singer.menu else {
            return;
        };
        if !Arc::ptr_eq(staging, &form.staging) || form.pending.is_some() || form.setup.is_some() {
            return;
        }
        let Some(path) = form.entries.get(index).cloned() else {
            return;
        };
        form.pending = Some(Key::MobileLeapReading);
        let staging = Arc::clone(staging);
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(
                    async move { read_leapsinger_setup(&path).map_err(|error| error.to_string()) },
                )
                .await;
            let _ = view.update(cx, |v, cx| {
                let Menu::Leap(form) = &mut v.singer.menu else {
                    return;
                };
                if !Arc::ptr_eq(&form.staging, &staging) {
                    return;
                }
                form.pending = None;
                match result {
                    Ok(setup) => {
                        form.setup = Some(setup);
                        form.status = None;
                    }
                    Err(error) => form.status = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn change_leap(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut LeapSingerSetup)) {
        if let Menu::Leap(form) = &mut self.singer.menu
            && form.pending.is_none()
            && let Some(setup) = &mut form.setup
        {
            edit(setup);
            form.choosing = None;
            form.status = None;
            cx.notify();
        }
    }

    fn edit_leap_name(&mut self, cx: &mut Context<Self>) {
        let Menu::Leap(form) = &self.singer.menu else {
            return;
        };
        let staging = Arc::clone(&form.staging);
        let Some(setup) = &form.setup else { return };
        let name = setup.manifest.name.clone();
        self.request_text(Key::VoiceSetupName, &name, move |v,text,cx| {
            if matches!(&v.singer.menu,Menu::Leap(current) if Arc::ptr_eq(&staging,&current.staging)) {
                v.change_leap(cx, |setup| setup.manifest.name = text.trim().to_owned());
            }
        },cx);
    }

    fn run_leap_setup(&mut self, register: bool, cx: &mut Context<Self>) {
        let Menu::Leap(form) = &mut self.singer.menu else {
            return;
        };
        if form.pending.is_some() || self.document_transfer.is_some() {
            return;
        }
        let Some(setup) = form.setup.clone() else {
            return;
        };
        let key = if register {
            Key::VoiceSetupRegisteringVoice
        } else {
            Key::VoiceSetupTestingSynthesis
        };
        form.pending = Some(key);
        self.document_transfer = Some(key);
        let staging = Arc::clone(&form.staging);
        let shelf = form.shelf.clone();

        cx.notify();
        cx.spawn(async move |view, cx| {
            let files = Arc::clone(&staging);
            let result = cx
                .background_executor()
                .spawn(async move {
                    if register {
                        write_leapsinger_manifest(&setup).map_err(|e| e.to_string())?;
                        install_voice_folder(files.path(), &shelf)?;
                        Ok::<_, String>(None)
                    } else {
                        check_leapsinger_setup(&setup)
                            .map(Some)
                            .map_err(|e| e.to_string())
                    }
                })
                .await;
            let _ = view.update(cx, |v, cx| {
                v.document_transfer = None;
                cx.notify();
                let Menu::Leap(form) = &mut v.singer.menu else {
                    return;
                };
                if !Arc::ptr_eq(&form.staging, &staging) {
                    return;
                }
                form.pending = None;
                match result {
                    Ok(None) => v.singer.menu = Menu::Voices(v.voice_choices()),
                    Ok(Some(check)) => {
                        form.status = Some(messages::leapsinger_voice_checked(
                            ui_language(),
                            check.speakers.len(),
                            check.sample_rate,
                        ))
                    }
                    Err(error) => form.status = Some(error),
                }
            });
        })
        .detach();
    }
}
