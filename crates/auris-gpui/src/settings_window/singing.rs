//! The Singing Synthesis page: VOICEVOX Engine, local voice models and the lyric dictionary.

#[path = "voice_banks.rs"]
mod voice_banks;
use std::path::PathBuf;

use auris_session::library::{
    VoiceSourceKind, installed_voices_in, voice_roots, voice_source_kind,
};

use super::*;

#[derive(Default)]
pub(super) struct Registrations {
    connections: Vec<String>,
    banks: voice_banks::Banks,
}

/// Collect both sections in a single library scan.
pub(super) fn registrations(voice_paths: &[PathBuf]) -> Registrations {
    let mut roots = voice_roots();
    roots.extend(voice_paths.iter().cloned());
    let entries = installed_voices_in(&roots);
    let banks = voice_banks::Banks::from_entries(&entries);
    let connections = entries
        .into_iter()
        .filter(|(_, path)| voice_source_kind(path) == Some(VoiceSourceKind::Voicevox))
        .map(|(name, _)| name)
        .collect();
    Registrations { connections, banks }
}

/// Summary line for the VOICEVOX library connection row.
pub(super) fn voicevox_connections_text(connections: &[String], language: Language) -> String {
    if connections.is_empty() {
        Key::VoicevoxConnectionsNone.get(language).to_string()
    } else {
        messages::voicevox_connections_registered(language, connections.join(", "))
    }
}

impl SettingsWindow {
    /// VOICEVOX Engine management, local voice models and the Japanese lyric dictionary.
    pub(super) fn render_singing(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let acceleration = self.singer_acceleration;
        let acceleration_choices = vec![
            (
                Acceleration::Auto,
                self.t(Key::SingerComputeAuto).to_owned(),
                String::new(),
            ),
            (Acceleration::Gpu, "GPU".to_owned(), String::new()),
            (Acceleration::Cpu, "CPU".to_owned(), String::new()),
        ];
        let acceleration_control = self.dropdown(
            "singer-compute",
            acceleration_choices,
            &acceleration,
            |this, value, cx| this.apply_singer_acceleration(value, cx),
            cx,
        );
        let [voicevox_engine, voicevox_when_needed] = self.render_voicevox_engine(cx);
        let voice_paths = self.render_voice_paths(cx);
        let setup = |id: &'static str, label: Key, tab: VoiceSetupTab| {
            Button::new(id, self.t(label))
                .size(ControlSize::Small)
                .on_click(cx.listener(move |this, _, _, cx| this.open_voice_setup(tab, cx)))
        };
        let voicevox_connection = FormField::new(self.t(Key::VoicevoxConnectionHeading))
            .description(self.t(Key::VoicevoxConnectionNote))
            .note(voicevox_connections_text(
                &self.registrations.connections,
                self.language,
            ))
            .child(setup(
                "settings-setup-voicevox",
                Key::BrowserSetupVoicevox,
                VoiceSetupTab::Voicevox,
            ));

        let local_backends = FormField::new(self.t(Key::SingingLocalBackends))
            .description(self.t(Key::SingingLocalBackendsNote))
            .note(self.registrations.banks.summary(self.language))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme.atelier.spacing.sm)
                    .child(setup(
                        "settings-setup-diffsinger",
                        Key::BrowserSetupDiffSinger,
                        VoiceSetupTab::DiffSinger,
                    ))
                    .child(setup(
                        "settings-setup-leapsinger",
                        Key::BrowserSetupLeapSinger,
                        VoiceSetupTab::LeapSinger,
                    )),
            );

        let installed_dictionary = auris_session::library::installed_dictionary();
        let dictionary = FormField::new(self.t(Key::JapaneseDictionaryHeading))
            .description(self.t(Key::JapaneseDictionaryNote))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(theme.atelier.typography.size_sm)
                    .text_color(match (&self.japanese_dictionary, &installed_dictionary) {
                        (None, None) => theme.text_muted,
                        _ => theme.text,
                    })
                    .truncate()
                    // An empty setting is not an empty state: the shipped dictionary stands in,
                    // and the row should say which one is answering.
                    .child(crate::ui::singer_labels::dictionary_label(
                        self.japanese_dictionary
                            .as_ref()
                            .map(|folder| folder.display().to_string()),
                        installed_dictionary.is_some(),
                        self.language,
                    )),
            )
            .child(
                Button::new("dictionary-choose", self.t(Key::MenuChoose))
                    .size(ControlSize::Small)
                    .on_click(cx.listener(|this, _, _, cx| this.choose_japanese_dictionary(cx))),
            )
            .child(
                Button::new("dictionary-clear", self.t(Key::MenuClear))
                    .ghost()
                    .size(ControlSize::Small)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.apply_japanese_dictionary(None, cx);
                    })),
            );

        div()
            .flex()
            .flex_col()
            .gap(theme.atelier.spacing.xl)
            .when(self.matches_section(Section::Voicevox), |view| {
                view.child(
                    FormGroup::new(self.t(Key::VoiceSetupVoicevox))
                        .child(voicevox_engine)
                        .child(voicevox_when_needed)
                        .child(voicevox_connection),
                )
            })
            .when(self.matches_section(Section::Singer), |view| {
                view.child(
                    FormGroup::new(self.t(Key::SingingModelsGroup))
                        .child(
                            FormField::new(self.t(Key::SingerComputeDevice))
                                .description(self.t(Key::SingerComputeNote))
                                .child(acceleration_control),
                        )
                        .child(
                            FormField::new(self.t(Key::VoiceFoldersHeading))
                                .description(self.t(Key::VoiceFoldersNote))
                                .child(voice_paths),
                        )
                        .child(local_backends),
                )
            })
            .when(self.matches_section(Section::Dictionary), |view| {
                view.child(FormGroup::new(self.t(Key::SingingLyricsGroup)).child(dictionary))
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_summary_names_registered_connections_or_empty_state() {
        assert_eq!(
            voicevox_connections_text(&[], Language::English),
            Key::VoicevoxConnectionsNone.get(Language::English)
        );
        assert_eq!(
            voicevox_connections_text(&[], Language::Japanese),
            Key::VoicevoxConnectionsNone.get(Language::Japanese)
        );
        assert_eq!(
            voicevox_connections_text(&["VOICEVOX".into(), "Studio PC".into()], Language::English),
            "Registered: VOICEVOX, Studio PC"
        );
        assert_eq!(
            voicevox_connections_text(&["VOICEVOX".into()], Language::Japanese),
            "登録済み: VOICEVOX"
        );
    }
}
