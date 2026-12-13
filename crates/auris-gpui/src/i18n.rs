//! Where the interface gets its words.
//!
//! The tables live in `auris-i18n`; what belongs here is the mapping from the *backend's* types
//! to those tables. A [`auris_session::SessionError`] or an [`Edit`] is data the session hands over, and only a
//! frontend knows it has to become a sentence — so every such mapping is an exhaustive `match`
//! in this file, which makes a new variant a compile error rather than an English string leaking
//! into a Japanese window.

use auris_i18n::{Key, Language, audio, messages};
use auris_session::prelude::*;
use auris_session::{PluginFormat, VoicevoxEngineError};

use crate::app::AurisApp;

/// Localize stable worker diagnostics at display time, including restored candidates.
pub(crate) fn agent_error_text(error: &str, language: Language, workshop: bool) -> String {
    let limit = auris_agent::tool_calls::limit_from_error(error)
        .or_else(|| (workshop && error == "Candidate exceeded its tool budget").then_some(160));
    limit.map_or_else(
        || error.to_owned(),
        |limit| messages::agent_tool_call_limit(language, limit, workshop),
    )
}

impl AurisApp {
    /// The language the interface is currently in.
    pub(crate) fn language(&self) -> Language {
        self.language
    }

    /// A fixed string in the current language.
    pub(crate) fn t(&self, key: Key) -> &'static str {
        key.get(self.language)
    }

    /// A plugin's name, translated where we know it and left alone where we do not.
    ///
    /// Falls back to the registry id when the plugin is missing entirely, which is what a
    /// project saved with a plugin this build does not have will hit.
    pub(crate) fn plugin_label(&self, id: &str) -> String {
        match self.registry().descriptor(id) {
            Some(descriptor) => audio::plugin_name(&descriptor.name, self.language).to_string(),
            None => id.to_string(),
        }
    }

    /// The name to draw beside one effect slot.
    ///
    /// A hosted plugin has no registry entry, so [`Self::plugin_label`] falls back to its id —
    /// which is a reverse-DNS string somebody else chose, and is what a slot holding Surge XT
    /// showed until this existed. The plugin's own name is not translated: nobody here wrote it,
    /// and a translation table cannot know what is in a file that was installed yesterday.
    pub(crate) fn effect_label(&self, slot: EffectSlotId, effect_id: &str) -> String {
        plugin_label_with_format(
            hosted_label(self.session.hosted_name(slot), self.plugin_label(effect_id)),
            PluginFormat::from_plugin_id(effect_id),
        )
    }

    /// The name to draw for whatever plays a track, for the same reasons.
    pub(crate) fn instrument_label(&self, track: TrackId, instrument_id: &str) -> String {
        plugin_label_with_format(
            hosted_label(
                self.session.hosted_instrument_name(track),
                self.plugin_label(instrument_id),
            ),
            PluginFormat::from_plugin_id(instrument_id),
        )
    }

    /// The label a track header draws where it once said only what kind of track it was.
    ///
    /// A track that plays something names what it plays — the SoundFont sound, the sample, the
    /// built-in or hosted instrument, the voice — because "Instrument" is true of every one of
    /// them and tells nobody which piano this is. A track that plays nothing yet says *that*,
    /// rather than falling back to the kind, so an empty sampler does not look like a working
    /// one. Audio and bus tracks play no instrument, and their kind is still the useful word.
    pub(crate) fn track_sound_label(&self, track: TrackId) -> TrackSoundLabel {
        let Some(entry) = self.project().track(track) else {
            return TrackSoundLabel::Kind(Key::TrackKindAudio);
        };
        let kind = track_kind_key(&entry.kind);
        let named = match &entry.kind {
            TrackKind::Singer(_) => {
                return match self.singer_voice_label(track) {
                    Some(voice) => TrackSoundLabel::Named { name: voice, kind },
                    None => TrackSoundLabel::Unset {
                        placeholder: Key::TrackVoiceNone,
                        kind,
                    },
                };
            }
            TrackKind::Instrument(inner) | TrackKind::Drum(inner) => {
                match inner.instrument_id.as_str() {
                    SAMPLER_ID if self.session.track_plays_recordings(track) => self
                        .session
                        .track_sample_name(track)
                        .filter(|_| self.session.track_sample_is_loaded(track)),
                    SAMPLER_ID => self.session.track_preset_name(track),
                    id => Some(self.instrument_label(track, id)),
                }
            }
            TrackKind::Audio(_) | TrackKind::Bus => return TrackSoundLabel::Kind(kind),
        };
        match named {
            Some(name) => TrackSoundLabel::Named { name, kind },
            None => TrackSoundLabel::Unset {
                placeholder: Key::TrackSoundNone,
                kind,
            },
        }
    }

    /// A plugin's one-line description for the browser.
    pub(crate) fn plugin_description(&self, text: &str) -> String {
        audio::plugin_description(text, self.language).to_string()
    }

    /// A parameter's name.
    pub(crate) fn param_label(&self, name: &str) -> String {
        audio::parameter(name, self.language).to_string()
    }

    /// A plugin category, as the browser groups them.
    pub(crate) fn category_label(&self, category: PluginCategory) -> String {
        audio::category(category.label(), self.language).to_string()
    }

    /// A parameter's value, as text.
    ///
    /// Numbers and units are the same in every language, so those go straight to the core
    /// formatter; the words — a switch position, a named waveform — do not.
    pub(crate) fn format_param(&self, descriptor: &ParamDescriptor, value: f32) -> String {
        crate::ui::param_widget::format_param(descriptor, value, self.language)
    }
}

pub use crate::ui::history_ui::edit_key;

/// What a track header says about what plays the track; see
/// [`AurisApp::track_sound_label`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TrackSoundLabel {
    /// Something plays it, and this is its name.
    Named {
        /// The sound, instrument or voice, as its owner calls it.
        name: String,
        /// The track's kind, which the label no longer shows and its tooltip still does.
        kind: Key,
    },
    /// The track has room for a sound and nothing in it that will play.
    Unset {
        /// What to say instead of a name.
        placeholder: Key,
        /// The track's kind, for the tooltip.
        kind: Key,
    },
    /// A track that plays no instrument at all, for which the kind is the right word.
    Kind(Key),
}

impl TrackSoundLabel {
    /// The words drawn in the header.
    pub(crate) fn text(&self, language: Language) -> String {
        match self {
            Self::Named { name, .. } => name.clone(),
            Self::Unset { placeholder, .. } => placeholder.get(language).to_string(),
            Self::Kind(kind) => kind.get(language).to_string(),
        }
    }

    /// The fuller account for the tooltip: the kind the label replaced, then the label.
    pub(crate) fn tooltip(&self, language: Language) -> String {
        match self {
            Self::Named { kind, .. } | Self::Unset { kind, .. } => {
                format!("{} · {}", kind.get(language), self.text(language))
            }
            Self::Kind(kind) => kind.get(language).to_string(),
        }
    }

    /// `true` when nothing will play, which the header draws more quietly than a name.
    pub(crate) fn is_unset(&self) -> bool {
        matches!(self, Self::Unset { .. })
    }
}

/// What a track's kind is called in its header.
pub fn track_kind_key(kind: &TrackKind) -> Key {
    match kind {
        TrackKind::Instrument(_) => Key::TrackKindInstrument,
        TrackKind::Drum(_) => Key::TrackKindDrum,
        TrackKind::Singer(_) => Key::TrackKindSinger,
        TrackKind::Audio(_) => Key::TrackKindAudio,
        TrackKind::Bus => Key::TrackKindBus,
    }
}

/// Why the VOICEVOX Engine could not be started or stopped, in the user's language.
pub fn voicevox_engine_error_text(error: &VoicevoxEngineError, language: Language) -> String {
    match error {
        VoicevoxEngineError::NotFound => Key::VoicevoxEngineNotFound.get(language).to_string(),
        VoicevoxEngineError::Missing(path) => {
            messages::voicevox_engine_missing(language, path.display())
        }
        VoicevoxEngineError::External(_) => Key::VoicevoxEngineExternal.get(language).to_string(),
        VoicevoxEngineError::NotLocal(_) => Key::VoicevoxEngineNotLocal.get(language).to_string(),
        VoicevoxEngineError::Exited(detail) => messages::voicevox_engine_exited(language, detail),
        VoicevoxEngineError::Timeout(seconds) => {
            messages::voicevox_engine_timeout(language, seconds)
        }
        VoicevoxEngineError::Io(error) => messages::voicevox_engine_failed(language, error),
    }
}

pub use crate::ui::session_error::error_text;

/// Which of the two names a plugin gets — an insert's or a track's, the rule is the same.
///
/// The hosted one wins whenever there is one. A free function because the alternative is a rule
/// that only exists inside a `Render` implementation, which is the one place it cannot be checked.
pub(crate) fn hosted_label(hosted: Option<&str>, from_registry: String) -> String {
    match hosted {
        // A plugin that gives no name at all is not improved by an empty label.
        Some(name) if !name.trim().is_empty() => name.to_string(),
        _ => from_registry,
    }
}

/// Standard format names stay the same in every locale.
pub(crate) fn plugin_format_label(format: PluginFormat) -> &'static str {
    match format {
        PluginFormat::Clap => "CLAP",
        PluginFormat::Vst3 => "VST3",
    }
}

fn plugin_label_with_format(name: String, format: Option<PluginFormat>) -> String {
    match format {
        Some(format) => format!("{name} · {}", plugin_format_label(format)),
        None => name,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_i18n::audio;
    use auris_session::{CoreError, EngineError, IoError, SessionError, plugin_catalogue};

    #[test]
    fn identically_named_hosted_plugins_keep_their_format_in_slot_labels() {
        assert_eq!(
            plugin_label_with_format("Twin".into(), PluginFormat::from_plugin_id("clap:shared")),
            "Twin · CLAP"
        );
        assert_eq!(
            plugin_label_with_format("Twin".into(), PluginFormat::from_plugin_id("vst3:shared")),
            "Twin · VST3"
        );
        assert_eq!(
            plugin_label_with_format(
                "Reverb".into(),
                PluginFormat::from_plugin_id("auris.fx.reverb")
            ),
            "Reverb"
        );
    }

    #[test]
    fn tool_call_limit_errors_are_localized_at_display_time_in_both_surfaces() {
        for (error, limit) in [
            ("Auris tool call limit reached (2000).", 2000),
            ("Candidate exceeded its tool budget", 160),
        ] {
            let text = agent_error_text(error, Language::Japanese, true);
            assert!(text.contains(&limit.to_string()));
            assert!(text.contains("途中から復旧"));
            assert!(!text.contains("budget"));
        }
        let panel = agent_error_text(
            "Auris tool call limit reached (500).",
            Language::Japanese,
            false,
        );
        assert!(panel.contains("新しい指示"));
        let english = agent_error_text(
            "Auris tool call limit reached (500).",
            Language::English,
            false,
        );
        assert!(english.contains("500") && english.contains("Settings > Agent"));
        assert_eq!(
            agent_error_text("Unrelated transport failure", Language::Japanese, false),
            "Unrelated transport failure"
        );
    }

    #[test]
    fn workspace_owned_error_details_are_japanese() {
        for (error, english) in [
            (
                SessionError::Engine(EngineError::NoOutputDevice),
                "no default audio output device",
            ),
            (
                SessionError::Core(CoreError::NoChannels),
                "audio buffer must have",
            ),
            (
                SessionError::Io(IoError::FileNotFound("lost.wav".into())),
                "file not found",
            ),
        ] {
            let japanese = error_text(&error, Language::Japanese);
            assert!(!japanese.contains(english), "{japanese}");
        }
    }

    #[test]
    fn a_hosted_plugin_is_named_by_itself_and_not_by_its_id() {
        assert_eq!(
            hosted_label(
                Some("Surge XT Effects"),
                "clap:org.surge-synth-team.surge-xt-fx".into()
            ),
            "Surge XT Effects"
        );
        // A built-in has no hosted name and keeps the translated one.
        assert_eq!(hosted_label(None, "Reverb".into()), "Reverb");
        // And a plugin that answers with nothing does not get a blank row.
        assert_eq!(
            hosted_label(Some("   "), "auris.dsp.gain".into()),
            "auris.dsp.gain"
        );
    }

    #[test]
    fn every_progression_and_groove_says_what_it_is_in_japanese() {
        // The pickers show these sentences, and a missing entry falls back to English silently.
        // The catalogues live in crates that may not name a language, so this is the only place
        // the two halves can be checked against each other.
        for (kind, description) in auris_session::prelude::progression_catalog()
            .iter()
            .map(|entry| ("progression", entry.description))
            .chain(
                auris_session::prelude::groove_catalog()
                    .iter()
                    .map(|groove| ("groove", groove.description)),
            )
        {
            let translated = audio::theory_description(description, Language::Japanese);
            assert_ne!(
                translated, description,
                "the {kind} described as {description:?} is still in English",
            );
        }
    }

    #[test]
    fn every_progression_has_a_name_short_enough_to_pick_from_a_menu() {
        // The pickers used to show the *description*, which is a sentence: sixteen rows reading
        // "王道進行 (4536): the J-pop staple" is a menu nobody can scan. They show the name now,
        // and a name missing from the table falls back to the catalogue slug — `royal-road`,
        // which is the vocabulary of a file rather than of a person. This is the only place the
        // catalogue and the table can be checked against each other, for the same reason the
        // test above it exists.
        for entry in auris_session::prelude::progression_catalog() {
            for language in Language::ALL {
                let shown = audio::theory_name(entry.name, language);
                assert_ne!(
                    shown, entry.name,
                    "{:?} has no {language:?} name and would show its slug",
                    entry.name
                );
                // Long enough to be a sentence is long enough to be the old bug back again. The
                // longest legitimate one is 丸サ進行 (ii–V) at fifteen.
                assert!(
                    shown.chars().count() <= 24,
                    "{:?} shows {shown:?} in {language:?}, which is a description and not a name",
                    entry.name
                );
            }
        }
    }

    #[test]
    fn every_built_in_plugin_is_translated() {
        // The lookup falls back to English for a plugin nobody has translated, which is right
        // for a third-party one and wrong for ours — so ours are checked here rather than being
        // silently left in English.
        let registry = plugin_catalogue();
        for descriptor in registry.instruments().chain(registry.effects()) {
            assert!(
                audio::is_known(&descriptor.name),
                "`{}` has no Japanese name",
                descriptor.name
            );
            assert!(
                audio::is_known(&descriptor.description),
                "`{}` has no Japanese description",
                descriptor.name
            );
        }
    }

    #[test]
    fn every_built_in_parameter_is_translated() {
        let registry = plugin_catalogue();
        let mut checked = 0;
        let mut missing: Vec<String> = Vec::new();
        for descriptor in registry.instruments().chain(registry.effects()) {
            let params = match registry.create_instrument(&descriptor.id) {
                Ok(plugin) => plugin.parameters().to_vec(),
                Err(_) => registry
                    .create_effect(&descriptor.id)
                    .map(|plugin| plugin.parameters().to_vec())
                    .unwrap_or_default(),
            };
            for param in params {
                if !audio::is_known(&param.name) {
                    missing.push(format!("parameter `{}`", param.name));
                }
                for choice in param.choices.iter() {
                    if !audio::is_known(choice) {
                        missing.push(format!("choice `{choice}`"));
                    }
                }
                checked += 1;
            }
        }
        missing.sort();
        missing.dedup();
        // Every miss is reported at once: fixing a translation table one panic at a time is a
        // slow way to find out there were nine.
        assert!(missing.is_empty(), "untranslated: {missing:?}");
        assert!(checked > 40, "only {checked} parameters were checked");
    }

    #[test]
    fn every_error_says_something_in_both_languages() {
        let errors = [
            SessionError::UnknownPlugin("auris.fx.nope".into()),
            SessionError::UnknownTrack(1),
            SessionError::UnknownClip(2),
            SessionError::UnknownPerformancePreset("gone".into()),
            SessionError::PerformancePreset(
                auris_session::performance_presets::KeepRefusal::Exists,
            ),
            SessionError::UnknownComment(4),
            SessionError::UnknownMixerNode("effect:9".into()),
            SessionError::EmptyComment,
            SessionError::UnknownGlissando(3),
            SessionError::Glissando("flat".into()),
            SessionError::NotANoteClip(5),
            SessionError::CannotSplit(3),
            SessionError::GenerationPositionOccupied,
            SessionError::NoPath,
            SessionError::EmptySample("silence.wav".into()),
            SessionError::SampleMap("there is no sample 3".into()),
            SessionError::AudioRestart("device gone".into()),
            SessionError::MissingAudio(vec!["a.wav".into()]),
            SessionError::RecordingInProgress,
            SessionError::NoSuchSpeaker {
                name: "Alice".into(),
                offered: vec!["Bob".into(), "Carol".into()],
            },
        ];
        for error in &errors {
            for language in Language::ALL {
                let text = error_text(error, language);
                assert!(
                    !text.trim().is_empty(),
                    "{error:?} is blank in {language:?}"
                );
            }
        }

        let japanese = error_text(
            &SessionError::NoSuchSpeaker {
                name: "Alice".into(),
                offered: vec!["Bob".into(), "Carol".into()],
            },
            Language::Japanese,
        );
        assert!(japanese.contains("Alice") && japanese.contains("Bob, Carol"));
        assert!(!japanese.contains("the voice has no speaker"), "{japanese}");
        assert!(
            !error_text(&SessionError::RecordingInProgress, Language::Japanese)
                .contains("recording")
        );
    }
}
