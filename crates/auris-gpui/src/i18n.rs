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

// Note: `src/i18n/agent_errors.rs` is kept on disk because `crates/auris-mobile` includes it via
// `#[path = "../../auris-gpui/src/i18n/agent_errors.rs"]`.
#[cfg(test)]
mod agent_errors;
#[cfg(test)]
use agent_errors::agent_error_text;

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
        track_sound::label(
            &self.session,
            track,
            || self.singer_voice_label(track),
            |id| self.instrument_label(track, id),
        )
    }

    /// Display name for one built-in performance processor kind.
    pub(crate) fn performance_kind_label(&self, kind: PerformanceKind) -> &'static str {
        match (kind, self.language) {
            (PerformanceKind::Swing, Language::Japanese) => "スイング",
            (PerformanceKind::Swing, Language::English) => "Swing",
            (PerformanceKind::Gate, Language::Japanese) => "ゲート",
            (PerformanceKind::Gate, Language::English) => "Gate",
            (PerformanceKind::Pedal, Language::Japanese) => "ペダル",
            (PerformanceKind::Pedal, Language::English) => "Pedal",
            (PerformanceKind::Expression, Language::Japanese) => "表現",
            (PerformanceKind::Expression, Language::English) => "Expression",
            (PerformanceKind::Interpretation, Language::Japanese) => "解釈",
            (PerformanceKind::Interpretation, Language::English) => "Interpretation",
            (PerformanceKind::Strum, Language::Japanese) => "ストローク",
            (PerformanceKind::Strum, Language::English) => "Strum",
            (PerformanceKind::Ghost, Language::Japanese) => "ゴーストノート",
            (PerformanceKind::Ghost, Language::English) => "Ghost Notes",
            (PerformanceKind::Pitch, Language::Japanese) => "メロディーの表情",
            (PerformanceKind::Pitch, Language::English) => "Melody Expression",
        }
    }

    /// Display name for one performance slot, including drum-voice scopes.
    pub(crate) fn performance_slot_label(&self, slot: &PerformanceSlot) -> String {
        if let Some(kind) = slot.kind() {
            return self.performance_kind_label(kind).to_string();
        }
        match &slot.transform {
            NoteTransform::ForDrumVoice { voice, .. } => match self.language {
                Language::Japanese => format!("ドラムパート: {voice}"),
                Language::English => format!("Drum Voice: {voice}"),
            },
            _ => String::new(),
        }
    }

    /// Hover description for one built-in performance processor kind.
    pub(crate) fn performance_kind_description(&self, kind: PerformanceKind) -> &'static str {
        self.t(performance_kind_description_key(kind))
    }

    /// Hover description for one parameter of a performance processor.
    pub(crate) fn performance_param_description(
        &self,
        kind: PerformanceKind,
        descriptor: &ParamDescriptor,
    ) -> Option<&'static str> {
        performance_param_description_key(kind, &descriptor.key).map(|key| self.t(key))
    }

    /// Display label for one parameter of a performance processor.
    pub(crate) fn performance_param_label(
        &self,
        kind: PerformanceKind,
        descriptor: &ParamDescriptor,
    ) -> String {
        if self.language == Language::English {
            return descriptor.name.to_string();
        }
        match (kind, descriptor.key.as_ref()) {
            (PerformanceKind::Swing, "percent") => "スイング",
            (PerformanceKind::Swing, "subdivision") => "グリッド",
            (PerformanceKind::Gate, "amount") => "長さ",
            (PerformanceKind::Pedal, "amount") => "ペダル",
            (PerformanceKind::Expression, "timing") => "タイミングのゆらぎ",
            (PerformanceKind::Expression, "velocity") => "強弱のゆらぎ",
            (PerformanceKind::Expression, "swell") => "フレーズの抑揚",
            (PerformanceKind::Expression, "accent") => "拍アクセント",
            (PerformanceKind::Expression, "delay_ms") => "前ノリ / 後ろノリ",
            (PerformanceKind::Expression, "shared") => "アンサンブル同期",
            (PerformanceKind::Interpretation, "contour") => "旋律の抑揚",
            (PerformanceKind::Interpretation, "voicing") => "和音のバランス",
            (PerformanceKind::Interpretation, "articulate") => "アーティキュレーション",
            (PerformanceKind::Strum, "spread_ms") => "ストローク幅",
            (PerformanceKind::Strum, "direction") => "方向",
            (PerformanceKind::Strum, "up_velocity") => "アップの強さ",
            (PerformanceKind::Strum, "low_accent") => "ダウンの低音アクセント",
            (PerformanceKind::Strum, "string_ms") => "弦ごとの時間",
            (PerformanceKind::Strum, "variation") => "ストロークのばらつき",
            (PerformanceKind::Strum, "clock") => "上下運動の基準",
            (PerformanceKind::Strum, "up_notes") => "アップで鳴らす高音側の音数",
            (PerformanceKind::Ghost, "density") => "密度",
            (PerformanceKind::Ghost, "velocity") => "強さ",
            (PerformanceKind::Ghost, "length_ms") => "長さ",
            (PerformanceKind::Ghost, "pattern") => "パターン",
            (PerformanceKind::Ghost, "variation") => "ばらつき",
            (PerformanceKind::Ghost, "preserve_rests") => "休符を守る",
            (PerformanceKind::Ghost, "max_gap_beats") => "最大間隔 (拍)",
            (PerformanceKind::Pitch, "scoop") => "しゃくり",
            (PerformanceKind::Pitch, "scoop_ms") => "しゃくり時間",
            (PerformanceKind::Pitch, "vibrato") => "ビブラート",
            (PerformanceKind::Pitch, "vibrato_hz") => "ビブラート速度",
            (PerformanceKind::Pitch, "vibrato_delay_ms") => "ビブラート開始",
            (PerformanceKind::Pitch, "vibrato_variation") => "ビブラートのばらつき",
            (PerformanceKind::Pitch, "fall") => "フォール",
            (PerformanceKind::Pitch, "fall_ms") => "フォール時間",
            (PerformanceKind::Pitch, "glide_ms") => "グライド",
            (PerformanceKind::Pitch, "brightness") => "音色の明るさ",
            (PerformanceKind::Pitch, "intonation") => "音程のゆらぎ",
            _ => return descriptor.name.to_string(),
        }
        .to_string()
    }

    /// Display label for one choice of a discrete performance parameter.
    pub(crate) fn performance_choice_label(
        &self,
        kind: PerformanceKind,
        key: &str,
        choice: &str,
    ) -> String {
        if self.language == Language::English {
            return choice.to_string();
        }
        match (kind, key, choice) {
            (PerformanceKind::Swing, "subdivision", "Eighth") => "8分音符",
            (PerformanceKind::Swing, "subdivision", "Sixteenth") => "16分音符",
            (PerformanceKind::Strum, "direction", "Low to High") => "ダウン (低音から)",
            (PerformanceKind::Strum, "direction", "High to Low") => "アップ (高音から)",
            (PerformanceKind::Strum, "direction", "Alternate") => "オルタネイト",
            (PerformanceKind::Strum, "clock", "Attacks") => "打鍵ごと",
            (PerformanceKind::Strum, "clock", "Eighths") => "8分音符・空振りあり",
            (PerformanceKind::Strum, "clock", "Sixteenths") => "16分音符・空振りあり",
            (PerformanceKind::Strum, "up_notes", "All") => "すべての音",
            (PerformanceKind::Ghost, "pattern", "Sixteenths") => "16分音符",
            (PerformanceKind::Ghost, "pattern", "Offbeats") => "裏拍",
            (PerformanceKind::Ghost, "pattern", "Pickup") => "ピックアップ",
            (PerformanceKind::Ghost, "pattern", "Repeating") => "繰り返しパターン",
            _ => return choice.to_string(),
        }
        .to_string()
    }

    /// Formatted value readout for one performance parameter.
    pub(crate) fn format_performance_param(
        &self,
        kind: PerformanceKind,
        descriptor: &ParamDescriptor,
        value: f32,
    ) -> String {
        match descriptor.unit {
            ParamUnit::Choice => {
                let raw = descriptor.format(value);
                self.performance_choice_label(kind, &descriptor.key, &raw)
            }
            ParamUnit::Toggle => self
                .t(if value >= 0.5 {
                    Key::ValueOn
                } else {
                    Key::ValueOff
                })
                .to_string(),
            _ => descriptor.format(value),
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

/// The localized description key for one built-in performance processor kind.
pub(crate) fn performance_kind_description_key(kind: PerformanceKind) -> Key {
    match kind {
        PerformanceKind::Swing => Key::PerformKindSwingTip,
        PerformanceKind::Gate => Key::PerformKindGateTip,
        PerformanceKind::Pedal => Key::PerformKindPedalTip,
        PerformanceKind::Expression => Key::PerformKindExpressionTip,
        PerformanceKind::Interpretation => Key::PerformKindInterpretationTip,
        PerformanceKind::Strum => Key::PerformKindStrumTip,
        PerformanceKind::Ghost => Key::PerformKindGhostTip,
        PerformanceKind::Pitch => Key::PerformKindPitchTip,
    }
}

/// The localized description key for one parameter of a built-in performance processor.
pub(crate) fn performance_param_description_key(kind: PerformanceKind, key: &str) -> Option<Key> {
    Some(match (kind, key) {
        (PerformanceKind::Swing, "percent") => Key::PerformSwingPercentTip,
        (PerformanceKind::Swing, "subdivision") => Key::PerformSwingSubdivisionTip,
        (PerformanceKind::Gate, "amount") => Key::PerformGateAmountTip,
        (PerformanceKind::Pedal, "amount") => Key::PerformPedalAmountTip,
        (PerformanceKind::Expression, "timing") => Key::PerformExpressionTimingTip,
        (PerformanceKind::Expression, "velocity") => Key::PerformExpressionVelocityTip,
        (PerformanceKind::Expression, "swell") => Key::PerformExpressionSwellTip,
        (PerformanceKind::Expression, "accent") => Key::PerformExpressionAccentTip,
        (PerformanceKind::Expression, "delay_ms") => Key::PerformExpressionDelayTip,
        (PerformanceKind::Expression, "shared") => Key::PerformExpressionSharedTip,
        (PerformanceKind::Interpretation, "contour") => Key::PerformInterpretationContourTip,
        (PerformanceKind::Interpretation, "voicing") => Key::PerformInterpretationVoicingTip,
        (PerformanceKind::Interpretation, "articulate") => Key::PerformInterpretationArticulateTip,
        (PerformanceKind::Strum, "spread_ms") => Key::PerformStrumSpreadTip,
        (PerformanceKind::Strum, "direction") => Key::PerformStrumDirectionTip,
        (PerformanceKind::Strum, "up_velocity") => Key::PerformStrumUpVelocityTip,
        (PerformanceKind::Strum, "low_accent") => Key::PerformStrumLowAccentTip,
        (PerformanceKind::Strum, "string_ms") => Key::PerformStrumStringTimeTip,
        (PerformanceKind::Strum, "variation") => Key::PerformStrumVariationTip,
        (PerformanceKind::Strum, "clock") => Key::PerformStrumClockTip,
        (PerformanceKind::Strum, "up_notes") => Key::PerformStrumUpNotesTip,
        (PerformanceKind::Ghost, "density") => Key::PerformGhostDensityTip,
        (PerformanceKind::Ghost, "velocity") => Key::PerformGhostVelocityTip,
        (PerformanceKind::Ghost, "length_ms") => Key::PerformGhostLengthTip,
        (PerformanceKind::Ghost, "pattern") => Key::PerformGhostPatternTip,
        (PerformanceKind::Ghost, "variation") => Key::PerformGhostVariationTip,
        (PerformanceKind::Ghost, "preserve_rests") => Key::PerformGhostPreserveRestsTip,
        (PerformanceKind::Ghost, "max_gap_beats") => Key::PerformGhostMaxGapTip,
        (PerformanceKind::Pitch, "scoop") => Key::PerformPitchScoopTip,
        (PerformanceKind::Pitch, "scoop_ms") => Key::PerformPitchScoopTimeTip,
        (PerformanceKind::Pitch, "vibrato") => Key::PerformPitchVibratoTip,
        (PerformanceKind::Pitch, "vibrato_hz") => Key::PerformPitchVibratoRateTip,
        (PerformanceKind::Pitch, "vibrato_delay_ms") => Key::PerformPitchVibratoDelayTip,
        (PerformanceKind::Pitch, "vibrato_variation") => Key::PerformPitchVibratoVariationTip,
        (PerformanceKind::Pitch, "fall") => Key::PerformPitchFallTip,
        (PerformanceKind::Pitch, "fall_ms") => Key::PerformPitchFallTimeTip,
        (PerformanceKind::Pitch, "glide_ms") => Key::PerformPitchGlideTip,
        (PerformanceKind::Pitch, "brightness") => Key::PerformPitchBrightnessTip,
        (PerformanceKind::Pitch, "intonation") => Key::PerformPitchIntonationTip,
        _ => return None,
    })
}

pub use crate::ui::history_ui::edit_key;

#[path = "track_sound.rs"]
mod track_sound;
pub(crate) use track_sound::TrackSoundLabel;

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
    fn every_performance_kind_and_parameter_has_a_hover_description() {
        for &kind in PerformanceKind::ALL {
            let kind_key = performance_kind_description_key(kind);
            for language in Language::ALL {
                assert!(
                    !kind_key.get(language).trim().is_empty(),
                    "{kind:?} description is blank in {language:?}"
                );
            }
            for descriptor in kind.descriptors() {
                let param_key = performance_param_description_key(kind, &descriptor.key)
                    .unwrap_or_else(|| {
                        panic!("{kind:?}.{} is missing a hover description", descriptor.key)
                    });
                for language in Language::ALL {
                    assert!(
                        !param_key.get(language).trim().is_empty(),
                        "{kind:?}.{} description is blank in {language:?}",
                        descriptor.key
                    );
                }
            }
        }
    }

    #[test]
    fn every_error_says_something_in_both_languages() {
        let errors = [
            SessionError::UnknownPlugin("auris.fx.nope".into()),
            SessionError::UnknownTrack(1),
            SessionError::UnknownClip(2),
            SessionError::UnknownPerformanceSlot(3),
            SessionError::UnknownPerformancePreset("gone".into()),
            SessionError::PerformancePreset(
                auris_session::performance_presets::KeepRefusal::Exists,
            ),
            SessionError::UnknownComment(4),
            SessionError::TooManyRangeSpeakers {
                limit: 64,
                offered: 90,
            },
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
