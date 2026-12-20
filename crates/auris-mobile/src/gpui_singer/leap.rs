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
    shelf: PathBuf,
    setup: LeapSingerSetup,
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
        let mut models = vec![];
        let mut dictionaries = vec![];
        let mut entry = None;
        for file in fs::read_dir(&folder).map_err(|e| e.to_string())? {
            let file = file.map_err(|e| e.to_string())?;
            if !file.file_type().map_err(|e| e.to_string())?.is_file() {
                continue;
            }
            let name = PathBuf::from(file.file_name());
            let lower = name.to_string_lossy().to_ascii_lowercase();
            if lower.ends_with(".leapsinger.json") {
                if entry.replace(file.path()).is_some() {
                    return Err("Choose a folder with one LeapSinger entry".into());
                }
            } else if lower.ends_with(".onnx") {
                models.push(name);
            } else if lower.ends_with(".phonemes") || lower.ends_with(".txt") {
                dictionaries.push(name);
            }
        }
        models.sort();
        dictionaries.sort();
        let setup = if let Some(path) = entry {
            read_leapsinger_setup(&path).map_err(|e| e.to_string())?
        } else {
            if models.len() < 2 || dictionaries.is_empty() {
                return Err(Key::VoiceSetupLeapSingerNote.get(ui_language()).into());
            }
            let mut setup = LeapSingerSetup::default();
            setup.path = folder.join("singer.leapsinger.json");
            let manifest = &mut setup.manifest;
            manifest.name = folder
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let vocoder = models
                .iter()
                .find(|p| {
                    let name = p.to_string_lossy().to_ascii_lowercase();
                    name.contains("vocod") || name.contains("nhv")
                })
                .unwrap_or(&models[1]);
            manifest.vocoder = vocoder.clone();
            manifest.acoustic = models.iter().find(|p| *p != vocoder).unwrap().clone();
            if !dictionaries.contains(&manifest.phonemes) {
                manifest.phonemes = dictionaries[0].clone();
            }
            setup
        };
        Ok(Self {
            track,
            staging: Arc::new(staging),
            shelf,
            setup,
            models,
            dictionaries,
            choosing: None,
            pending: None,
            status: None,
        })
    }

    pub(super) fn render(&self, cx: &Context<PianoRoll>) -> Div {
        let lang = ui_language();
        let m = &self.setup.manifest;
        let mut pane = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(6.))
            .child(Key::VoiceSetupLeapSinger.get(lang));
        if let Some(key) = self.pending {
            return pane.child(key.get(lang));
        }
        pane = pane
            .child(Key::VoiceSetupLeapSingerNote.get(lang))
            .child(
                button("leap-close", Key::Cancel.get(lang)).on_click(cx.listener(|v, _, _, cx| {
                    v.singer.menu = Menu::Voices(v.voice_choices());
                    cx.notify();
                })),
            )
            .child(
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
        let speakers = if m.speakers.is_empty() {
            Key::VoiceSetupBakedSpeaker.get(lang).to_owned()
        } else {
            m.speakers
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        pane.child(
            div().flex().flex_wrap().gap(px(6.)).children(
                singer_labels::LEAP_VARIANTS
                    .into_iter()
                    .map(|(variant, label)| {
                        button(("leap-variant", variant as usize), label.get(lang))
                            .when(m.variant == variant, |b| {
                                b.bg(gpui::rgb(palette().selected))
                            })
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.change_leap(cx, |setup| {
                                    singer_labels::select_variant(&mut setup.manifest, variant);
                                })
                            }))
                    }),
            ),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(Key::VoiceSetupHopSize.get(lang))
                .children(
                    singer_labels::LEAP_HOPS
                        .into_iter()
                        .filter(|hop| singer_labels::supports_hop(m.variant, *hop))
                        .map(|hop| {
                            button(("leap-hop", hop as usize), hop.to_string())
                                .when(m.hop_size == hop, |b| b.bg(gpui::rgb(palette().selected)))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.change_leap(cx, |setup| setup.manifest.hop_size = hop)
                                }))
                        }),
                ),
        )
        .child(format!(
            "{} · {speakers}",
            Key::VoiceSetupSpeakers.get(lang)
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
    fn change_leap(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut LeapSingerSetup)) {
        if let Menu::Leap(form) = &mut self.singer.menu
            && form.pending.is_none()
        {
            edit(&mut form.setup);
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
        let name = form.setup.manifest.name.clone();
        self.request_text(Key::VoiceSetupName.get(ui_language()), &name, move |v,text,cx| {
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
        let key = if register {
            Key::VoiceSetupRegisteringVoice
        } else {
            Key::VoiceSetupTestingSynthesis
        };
        form.pending = Some(key);
        self.document_transfer = Some(key);
        let staging = Arc::clone(&form.staging);
        let shelf = form.shelf.clone();
        let setup = form.setup.clone();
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
