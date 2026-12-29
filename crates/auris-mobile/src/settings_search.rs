//! Search only settings that the Android frontend exposes.
use auris_i18n::Key;

pub(crate) fn matches(query: &str, heading: Key) -> bool {
    use Key::*;
    let (keys, names): (&[Key], &[&str]) = match heading {
        AppearanceHeading => (
            &[
                AppearanceHeading,
                MobileThemeDark,
                MobileThemeLight,
                LanguageFollowSystem,
            ],
            &[],
        ),
        AgentPanel => (
            &[
                AgentPanel,
                AgentSystemPrompt,
                AgentProviderLabel,
                AgentUrlLabel,
                AgentContextTokens,
                AgentOutputTokens,
                AgentToolCallLimit,
                AgentToolFailureLimit,
                AgentEffort,
                AgentOllamaKeepAlive,
                AgentOllamaIdle,
                AgentOllamaCandidate,
                AgentOllamaParallel,
                MobileAgentRulesHelp,
                ChatGptAccount,
                ChatGptContinue,
                AgentRulesShowConfigured,
            ],
            &["Ollama", "OpenAI", "API", "Relay"],
        ),
        TabSinging => (
            &[
                TabSinging,
                VoicevoxConnectionHeading,
                VoiceSetupVoicevox,
                MobileModelTerms,
                MobileModelDownload,
                MobileModelFiles,
                MobileModelFolder,
                JapaneseDictionaryHeading,
            ],
            &["VOICEVOX CORE", "VVM"],
        ),
        TabAudio => (
            &[
                TabAudio,
                InputDevice,
                OutputDevice,
                SampleRate,
                BufferSize,
                InputLatency,
                CmdRecord,
            ],
            &[],
        ),
        TabMidi => (
            &[
                TabMidi,
                MidiInputsGroup,
                MidiEnabled,
                MidiLatency,
                MidiVelocity,
                MidiOctave,
                RecordQuantizeLabel,
                MobileRecordMidi,
            ],
            &[],
        ),
        _ => return auris_i18n::matches_settings(query, &[heading], &[]),
    };
    auris_i18n::matches_settings(query, keys, names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_language_search_keeps_all_terms_within_a_destination() {
        assert!(matches("  oLLaMa  文脈長 ", Key::AgentPanel));
        assert!(matches("Voicevox 辞書", Key::TabSinging));
        assert!(matches("カラーテーマ light", Key::AppearanceHeading));
        assert!(matches("MIDI latency", Key::TabMidi));
        assert!(matches("Audio sample rate", Key::TabAudio));
        assert!(!matches("Ollama 辞書", Key::AgentPanel));
        assert!(!matches("Ollama 辞書", Key::TabSinging));
        assert!(!matches("Claude Code", Key::AgentPanel));
        assert!(matches("  ", Key::CmdAbout));
    }
}
