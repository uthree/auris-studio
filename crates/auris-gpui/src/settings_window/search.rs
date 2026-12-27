//! Searchable settings sections, shared by filtering and the cross-page results.

use super::*;
use crate::dock::{Dock, Panel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Agent,
    Personalization,
    Appearance,
    Language,
    Pointer,
    Autosave,
    AutoUpdate,
    DesktopNotifications,
    Snap,
    Dictionary,
    Voicevox,
    Singer,
    Panels,
    Toolbar,
    Titlebar,
    Host,
    Output,
    Input,
    Rate,
    Buffer,
    Export,
    MidiInputs,
    MidiRecording,
}

impl Section {
    const ALL: [Self; 23] = [
        Self::Agent,
        Self::Personalization,
        Self::Appearance,
        Self::Language,
        Self::Pointer,
        Self::Autosave,
        Self::AutoUpdate,
        Self::DesktopNotifications,
        Self::Snap,
        Self::Dictionary,
        Self::Voicevox,
        Self::Singer,
        Self::Panels,
        Self::Toolbar,
        Self::Titlebar,
        Self::Host,
        Self::Output,
        Self::Input,
        Self::Rate,
        Self::Buffer,
        Self::Export,
        Self::MidiInputs,
        Self::MidiRecording,
    ];

    fn tab(self) -> SettingsTab {
        match self {
            Self::Agent => SettingsTab::Agent,
            Self::Personalization => SettingsTab::Personalization,
            Self::Host | Self::Output | Self::Input | Self::Rate | Self::Buffer | Self::Export => {
                SettingsTab::Audio
            }
            Self::MidiInputs | Self::MidiRecording => SettingsTab::Midi,
            Self::Voicevox | Self::Singer | Self::Dictionary => SettingsTab::Singing,
            _ => SettingsTab::General,
        }
    }

    fn keys(self) -> &'static [Key] {
        match self {
            Self::MidiInputs => &[
                Key::TabMidi,
                Key::MidiInputsGroup,
                Key::MidiEnabled,
                Key::MidiEnabledNote,
                Key::MidiOctave,
                Key::MidiOctaveNote,
                Key::MidiLatency,
                Key::MidiLatencyNote,
                Key::MidiVelocity,
                Key::MidiVelocityNote,
            ],
            Self::MidiRecording => &[
                Key::TabMidi,
                Key::MidiRecordingGroup,
                Key::NoteRecordModeLabel,
                Key::NoteRecordModeNote,
                Key::RecordQuantizeLabel,
                Key::RecordQuantizeNote,
                Key::RecordQuantizeStrength,
                Key::VoiceInputLabel,
                Key::VoiceInputNote,
            ],
            Self::Personalization => &[
                Key::PreferenceHeading,
                Key::PreferenceHelp,
                Key::WorkshopMemory,
                Key::WorkshopForget,
                Key::PreferenceDigest,
                Key::PreferenceDigestEdit,
            ],
            Self::Agent => &[
                Key::AgentPanel,
                Key::AgentSystemPrompt,
                Key::AgentProviderLabel,
                Key::AgentBackendLabel,
                Key::AgentCodexPathLabel,
                Key::AgentCodexHelp,
                Key::AgentOpenCodePathLabel,
                Key::AgentOpenCodeHelp,
                Key::AgentAntigravityPathLabel,
                Key::AgentAntigravityHelp,
                Key::AgentUrlLabel,
                Key::AgentKeyEnvLabel,
                Key::AgentContextTokens,
                Key::AgentOutputTokens,
                Key::AgentToolCallLimit,
                Key::AgentToolCallLimitHelp,
                Key::AgentInheritCliMcp,
                Key::AgentInheritCliMcpHelp,
                Key::AgentInheritCliSkills,
                Key::AgentInheritCliSkillsHelp,
                Key::AgentEffort,
            ],
            Self::Appearance => &[
                Key::AppearanceHeading,
                Key::GlassEffect,
                Key::GlassEffectNote,
                Key::ImportTheme,
                Key::ImportThemeNote,
                Key::UiFont,
                Key::UiFontNote,
                Key::MonoFont,
                Key::MonoFontNote,
                Key::ThemeName,
                Key::ThemeBase,
                Key::ThemeAccent,
                Key::ThemeTrackPalette,
                Key::ThemeTrackPaletteNote,
                Key::ThemeChordPalette,
                Key::ThemeChordNote,
                Key::ThemeSignalPalette,
                Key::ThemeSignalActive,
                Key::ThemeSignalWarning,
                Key::ThemeSignalDanger,
                Key::ThemeSignalMute,
                Key::ThemeVelocityPalette,
                Key::ThemeVelocitySoft,
                Key::ThemeVelocityLoud,
                Key::ThemeVelocityAdd,
                Key::ThemeVelocityPosition,
            ],
            Self::Language => &[
                Key::LanguageHeading,
                Key::LanguageNote,
                Key::LanguageFollowSystem,
            ],
            Self::Pointer => &[
                Key::PointerHeading,
                Key::PointerCreate,
                Key::PointerDelete,
                Key::PointerNote,
            ],
            Self::Autosave => &[Key::Autosave, Key::AutosaveNote],
            Self::AutoUpdate => &[Key::AutoUpdate, Key::AutoUpdateNote],
            Self::DesktopNotifications => {
                &[Key::DesktopNotifications, Key::DesktopNotificationsNote]
            }
            Self::Snap => &[Key::SnapNoteLengths, Key::SnapNoteLengthsNote],
            Self::Dictionary => &[
                Key::TabSinging,
                Key::SingingLyricsGroup,
                Key::JapaneseDictionaryHeading,
                Key::JapaneseDictionaryNote,
            ],
            Self::Voicevox => &[
                Key::TabSinging,
                Key::SettingsSingingHelp,
                Key::VoiceSetupTitle,
                Key::VoiceSetupVoicevox,
                Key::VoiceSetupEngine,
                Key::VoicevoxEngineNote,
                Key::VoicevoxEngineStartWhenNeeded,
                Key::VoicevoxEngineStartWhenNeededNote,
                Key::VoicevoxEngineStart,
                Key::VoicevoxEngineStop,
                Key::VoicevoxEngineRestart,
                Key::VoicevoxConnectionHeading,
                Key::VoicevoxConnectionNote,
                Key::BrowserSetupVoicevox,
            ],
            Self::Singer => &[
                Key::TabSinging,
                Key::SettingsSingingHelp,
                Key::SingingModelsGroup,
                Key::SingerComputeHeading,
                Key::SingerComputeDevice,
                Key::SingerComputeNote,
                Key::SingerComputeAuto,
                Key::BrowserVoices,
                Key::VoiceFoldersHeading,
                Key::BrowserAddVoiceFolder,
                Key::VoiceFoldersNote,
                Key::SingingLocalBackends,
                Key::SingingLocalBackendsNote,
                Key::VoiceSetupTitle,
                Key::VoiceSetupDiffSinger,
                Key::VoiceSetupLeapSinger,
                Key::BrowserSetupDiffSinger,
                Key::BrowserSetupLeapSinger,
            ],
            Self::Panels => &[
                Key::PanelPositions,
                Key::PanelPositionsNote,
                Key::Library,
                Key::PianoRoll,
                Key::Mixer,
                Key::Inspector,
                Key::LogPanel,
                Key::AgentPanel,
            ],
            Self::Host => &[Key::AudioHost, Key::RefreshAudioDevices],
            Self::Toolbar => &[
                Key::ToolbarHeading,
                Key::TopBarLayout,
                Key::TopBarLayoutNote,
                Key::TopBarSpacious,
                Key::TopBarCompact,
                Key::ToolbarNote,
                Key::ToolbarPlayback,
                Key::ToolbarVisualizer,
                Key::Grid,
                Key::Zoom,
                Key::Position,
                Key::Tempo,
                Key::Signature,
                Key::CurrentChord,
                Key::TakeClock,
                Key::InputMeter,
                Key::Master,
                Key::CmdRecord,
                Key::CmdTogglePunch,
                Key::CmdToggleCycle,
                Key::CmdToggleMetronome,
            ],
            Self::Titlebar => &[
                Key::TitlebarMenusHeading,
                Key::TitlebarMenusNote,
                Key::TitlebarMenusNative,
                Key::GroupFile,
                Key::GroupEdit,
                Key::GroupTrack,
                Key::GroupCompose,
                Key::GroupView,
                Key::GroupTransport,
                Key::MenuWindow,
                Key::GroupAnalysis,
                Key::GroupHelp,
            ],
            Self::Output => &[Key::OutputDevice],
            Self::Input => &[
                Key::InputDevice,
                Key::InputDeviceNote,
                Key::AsioInputNote,
                Key::InputLatency,
                Key::InputLatencyNote,
                Key::TypingLatency,
                Key::TypingLatencyNote,
            ],
            Self::Rate => &[Key::SampleRate, Key::DeviceDefaultRate],
            Self::Buffer => &[Key::BufferSize, Key::RequestedBufferNote],
            Self::Export => &[
                Key::ExportFormat,
                Key::FormatWav,
                Key::FormatFlac,
                Key::FormatMp3,
                Key::FormatOgg,
                Key::ExportBitDepth,
                Key::ExportRate,
                Key::ExportBitrate,
                Key::ExportVorbisQuality,
                Key::ExportDither,
                Key::ExportDitherNote,
            ],
        }
    }
}

fn matches(query: &str, keys: &[Key]) -> bool {
    let haystack = keys
        .iter()
        .flat_map(|key| Language::ALL.map(|language| key.get(language)))
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    query
        .split_whitespace()
        .all(|word| haystack.contains(&word.to_lowercase()))
}

impl SettingsWindow {
    pub(super) fn searching(&self) -> bool {
        !self.search.as_str().trim().is_empty()
    }

    pub(super) fn matches_section(&self, section: Section) -> bool {
        if section == Section::Panels {
            Panel::ALL
                .into_iter()
                .any(|panel| self.matches_panel(panel))
        } else {
            matches(self.search.as_str(), section.keys())
        }
    }

    fn matches_panel(&self, panel: Panel) -> bool {
        matches(
            self.search.as_str(),
            &[Key::PanelPositions, Key::PanelPositionsNote, panel.label()],
        )
    }

    fn found_sections(&self, tab: SettingsTab) -> bool {
        Section::ALL
            .into_iter()
            .any(|section| section.tab() == tab && self.matches_section(section))
    }

    pub(super) fn render_results(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = Vec::new();
        for tab in [
            SettingsTab::General,
            SettingsTab::Audio,
            SettingsTab::Midi,
            SettingsTab::Singing,
            SettingsTab::Agent,
            SettingsTab::Personalization,
            SettingsTab::Keys,
        ] {
            let found = if tab == SettingsTab::Keys {
                !self.found_commands().is_empty()
            } else {
                self.found_sections(tab)
            };
            if !found {
                continue;
            }
            let title = match tab {
                SettingsTab::General => Key::TabGeneral,
                SettingsTab::Audio => Key::TabAudio,
                SettingsTab::Keys => Key::TabKeys,
                SettingsTab::Midi => Key::TabMidi,
                SettingsTab::Singing => Key::TabSinging,
                SettingsTab::Agent => Key::AgentPanel,
                SettingsTab::Personalization => Key::PreferenceHeading,
            };
            rows.push(section_title(self.t(title), &self.theme));
            rows.push(match tab {
                SettingsTab::General => self.render_general(cx),
                SettingsTab::Audio => self.render_audio(cx),
                SettingsTab::Keys => self.render_keys(cx),
                SettingsTab::Midi => self.render_midi(cx),
                SettingsTab::Singing => self.render_singing(cx),
                SettingsTab::Agent => self.render_agent(cx),
                SettingsTab::Personalization => self.render_personalization(cx),
            });
        }
        if rows.is_empty() {
            rows.push(
                div()
                    .debug_selector(|| "settings-no-results".to_owned())
                    .child(note(self.t(Key::NoSettingsMatch), &self.theme))
                    .into_any_element(),
            );
        }
        div()
            .id("settings-results")
            .flex()
            .flex_col()
            .gap_2()
            .children(rows)
            .into_any_element()
    }

    pub(super) fn render_panel_positions(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme.clone();
        let mut rows = vec![
            section_title(self.t(Key::PanelPositions), &theme),
            note(self.t(Key::PanelPositionsNote), &theme),
        ];
        for panel in Panel::ALL {
            if !self.matches_panel(panel) {
                continue;
            }
            // Read the current placement so changes made through the main window's panel menu
            // also appear here. Moving a panel uses the same persistence path as that menu.
            let current = (!self.panels.is_detached(panel)).then_some(self.panels.dock(panel));
            let choices = Dock::ALL
                .into_iter()
                .map(|dock| (Some(dock), self.t(dock.label()).to_owned(), String::new()))
                .chain([(None, self.t(Key::DetachedWindow).to_owned(), String::new())])
                .collect();
            let control = self.dropdown(
                panel.command(),
                choices,
                &current,
                move |this, dock, cx| {
                    let _ = this.app.update(cx, |app, cx| {
                        match dock {
                            Some(dock) => app.dock_panel(panel, dock),
                            None => {
                                app.panels.set_detached(panel, true);
                                app.remember_layout();
                            }
                        }
                        cx.notify();
                    });
                    cx.notify();
                },
                cx,
            );
            rows.push(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .w(px(160.0))
                            .flex_shrink_0()
                            .text_xs()
                            .child(self.t(panel.label())),
                    )
                    .child(div().flex_1().min_w_0().child(control))
                    .into_any_element(),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(rows)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Entity, TestAppContext, VisualTestContext, WindowHandle};

    fn open_settings(
        cx: &mut TestAppContext,
    ) -> (
        Entity<AurisApp>,
        WindowHandle<SettingsWindow>,
        VisualTestContext,
    ) {
        let (app, cx) = crate::harness::open(cx);
        app.update(cx, |this, cx| {
            this.panels = PanelLayout::default();
            this.keymap = Keymap::default();
            this.open_settings(cx);
        });
        cx.run_until_parked();
        let handle = app.read_with(cx, |this, _| this.settings_window.unwrap());
        let cx = VisualTestContext::from_window(handle.into(), cx);
        cx.simulate_resize(gpui::size(px(800.0), px(900.0)));
        cx.run_until_parked();
        (app, handle, cx)
    }

    #[gpui::test]
    fn search_uses_ime_and_finds_controls_on_other_tabs(cx: &mut TestAppContext) {
        let (_, handle, mut cx) = open_settings(cx);
        let cx = &mut cx;
        crate::harness::click("settings-search", cx);
        handle
            .update(cx, |this, window, cx| {
                this.type_into_focused("サンプル", Some(4..4), window, cx);
            })
            .unwrap();
        cx.run_until_parked();
        cx.simulate_input("サンプル");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("sample-rate").is_some(),
            "audio setting appears on the general tab"
        );
        handle
            .update(cx, |this, _, _| {
                assert_eq!(this.search.as_str(), "サンプル");
                assert_eq!(this.tab, SettingsTab::General);
                assert!(!this.matches_section(Section::Language));
            })
            .unwrap();

        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input("unfindable-setting-987654");
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-no-results").is_some());
        handle
            .update(cx, |this, _, _| {
                assert!(!this.found_sections(SettingsTab::General));
                assert!(!this.found_sections(SettingsTab::Audio));
                assert!(this.found_commands().is_empty());
            })
            .unwrap();
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert!(cx.debug_bounds("language").is_some());

        crate::harness::click("tab-audio", cx);
        cx.simulate_input("UI font");
        cx.run_until_parked();
        assert!(
            cx.debug_bounds("create-theme").is_some(),
            "general settings appear on the audio tab"
        );
        crate::harness::click("clear-settings-search", cx);
        cx.run_until_parked();
        assert!(cx.debug_bounds("audio-host").is_some());
    }

    #[gpui::test]
    fn search_finds_voice_management_in_settings(cx: &mut TestAppContext) {
        let (_, handle, mut cx) = open_settings(cx);
        let cx = &mut cx;
        crate::harness::click("settings-search", cx);
        cx.simulate_input("VOICEVOX");
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-setup-voicevox").is_some());

        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input("DiffSinger");
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-setup-diffsinger").is_some());

        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input("LeapSinger");
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-setup-leapsinger").is_some());

        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input("ボイスフォルダ");
        cx.run_until_parked();
        assert!(cx.debug_bounds("settings-add-voice-path").is_some());
        handle
            .update(cx, |this, _, _| {
                assert!(this.matches_section(Section::Singer));
            })
            .unwrap();
    }

    #[gpui::test]
    fn search_and_a_theme_draft_keep_separate_input(cx: &mut TestAppContext) {
        let (_, handle, mut cx) = open_settings(cx);
        let cx = &mut cx;
        crate::harness::click("tab-audio", cx);
        cx.simulate_input("font");
        cx.run_until_parked();
        crate::harness::click("create-theme", cx);
        cx.simulate_input("下書き");
        cx.run_until_parked();
        crate::harness::click("settings-search", cx);
        cx.simulate_keystrokes("secondary-a");
        cx.simulate_input("mixer");
        cx.run_until_parked();
        handle
            .update(cx, |this, _, _| {
                assert_eq!(this.search.as_str(), "mixer");
                assert_eq!(
                    this.appearance_editor
                        .as_ref()
                        .unwrap()
                        .readable_field()
                        .content(),
                    "下書き"
                );
            })
            .unwrap();
        assert!(cx.debug_bounds("view.mixer").is_some());
        handle
            .update(cx, |this, _, _| {
                assert!(this.matches_panel(Panel::Mixer));
                assert!(!this.matches_panel(Panel::Library));
            })
            .unwrap();
        crate::harness::click("tab-general", cx);
        crate::harness::click("theme-name", cx);
        cx.simulate_input("の続き");
        handle
            .update(cx, |this, _, _| {
                assert_eq!(this.search.as_str(), "");
                assert_eq!(
                    this.appearance_editor
                        .as_ref()
                        .unwrap()
                        .readable_field()
                        .content(),
                    "下書きの続き"
                );
            })
            .unwrap();
    }

    #[gpui::test]
    fn key_capture_in_search_results_does_not_edit_the_query(cx: &mut TestAppContext) {
        let (_, handle, mut cx) = open_settings(cx);
        let cx = &mut cx;
        crate::harness::click("settings-search", cx);
        cx.simulate_input("Play / Stop");
        cx.run_until_parked();
        crate::harness::click("bind:transport.play:0", cx);
        handle
            .update(cx, |this, _, _| {
                assert!(this.capturing.is_some());
                assert!(this.field().is_none());
            })
            .unwrap();
        cx.simulate_keystrokes("escape");
        handle
            .update(cx, |this, _, _| {
                assert!(this.capturing.is_none());
                assert_eq!(this.search.as_str(), "Play / Stop");
            })
            .unwrap();
    }

    #[gpui::test]
    fn every_panel_can_move_from_search_and_updates_both_windows(cx: &mut TestAppContext) {
        let (app, handle, mut cx) = open_settings(cx);
        let cx = &mut cx;
        crate::harness::click("settings-search", cx);
        cx.simulate_input("panel positions");
        cx.run_until_parked();
        // Assert the two live views here; PanelLayout's tests cover its serialization round trip
        // separately.
        for panel in Panel::ALL {
            for dock in Dock::ALL {
                crate::harness::click(panel.command(), cx);
                cx.simulate_keystrokes(match dock {
                    Dock::Left => "home enter",
                    Dock::Bottom => "home down enter",
                    Dock::Right => "home down down enter",
                });
                cx.run_until_parked();
                app.read_with(cx, |this, _| assert_eq!(this.panels.dock(panel), dock));
                handle
                    .update(cx, |this, _, _| assert_eq!(this.panels.dock(panel), dock))
                    .unwrap();
            }
        }
        app.update(cx, |this, cx| {
            this.dock_panel(Panel::Mixer, Dock::Bottom);
            cx.notify();
        });
        cx.run_until_parked();
        handle
            .update(cx, |this, _, _| {
                assert_eq!(this.panels.dock(Panel::Mixer), Dock::Bottom)
            })
            .unwrap();
    }

    #[test]
    fn settings_search_accepts_both_languages_case_and_multiple_words() {
        assert!(matches("  SAMPLE rate ", Section::Rate.keys()));
        assert!(matches("サンプル", Section::Rate.keys()));
        assert!(matches("ミキサー", Section::Panels.keys()));
        assert!(matches("UI フォント", Section::Appearance.keys()));
        assert!(matches(" \t", Section::Autosave.keys()));
        assert!(matches("automatic updates", Section::AutoUpdate.keys()));
        assert!(matches("自動更新", Section::AutoUpdate.keys()));
        assert!(matches(
            "desktop notifications",
            Section::DesktopNotifications.keys()
        ));
        assert!(matches(
            "デスクトップ通知",
            Section::DesktopNotifications.keys()
        ));
        assert!(!matches("sample autosave", Section::Rate.keys()));
        assert!(!matches("unfindable-setting", Section::Panels.keys()));
    }
}
