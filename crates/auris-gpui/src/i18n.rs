//! Where the interface gets its words.
//!
//! The tables live in `auris-i18n`; what belongs here is the mapping from the *backend's* types
//! to those tables. A [`SessionError`] or an [`Edit`] is data the session hands over, and only a
//! frontend knows it has to become a sentence — so every such mapping is an exhaustive `match`
//! in this file, which makes a new variant a compile error rather than an English string leaking
//! into a Japanese window.

use auris_i18n::{Key, Language, audio, messages};
use auris_session::prelude::*;
use auris_session::{
    CoreError, Edit, EngineError, IoError, PluginFormat, SessionError, VoicevoxEngineError,
};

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
        match descriptor.unit {
            ParamUnit::Toggle => {
                let key = if value >= 0.5 {
                    Key::ValueOn
                } else {
                    Key::ValueOff
                };
                self.t(key).to_string()
            }
            ParamUnit::Choice => descriptor
                .choices
                .get(value.round().max(0.0) as usize)
                .map(|label| audio::choice(label, self.language).to_string())
                .unwrap_or_else(|| descriptor.format(value)),
            _ => descriptor.format(value),
        }
    }
}

/// The localized label for one WAV sample format.
pub fn wav_bit_depth_key(depth: WavBitDepth) -> Key {
    match depth {
        WavBitDepth::Int16 => Key::WavPcm16,
        WavBitDepth::Int24 => Key::WavPcm24,
        WavBitDepth::Float32 => Key::WavFloat32,
    }
}

/// The localized label for one normalisation preset of the export dialog.
pub fn export_normalize_key(normalize: auris_session::ExportNormalize) -> Key {
    use auris_session::ExportNormalize;
    match normalize {
        ExportNormalize::Off => Key::ValueOff,
        ExportNormalize::PeakMinus1 => Key::NormalizePeak1,
        ExportNormalize::PeakMinus3 => Key::NormalizePeak3,
        ExportNormalize::Lufs16 => Key::NormalizeLufs16,
        ExportNormalize::Lufs23 => Key::NormalizeLufs23,
    }
}

/// The localized label for one audio export format.
pub fn audio_export_format_key(format: AudioExportFormat) -> Key {
    match format {
        AudioExportFormat::Wav => Key::FormatWav,
        AudioExportFormat::Flac => Key::FormatFlac,
        AudioExportFormat::Mp3 => Key::FormatMp3,
        AudioExportFormat::Ogg => Key::FormatOgg,
    }
}

/// What an undo step is called.
pub fn edit_key(edit: Edit) -> Key {
    match edit {
        Edit::ExternalChanges => Key::EditExternalChanges,
        Edit::RestoreBranch => Key::EditRestoreBranch,
        Edit::ApplyDrumMap => Key::EditApplyDrumMap,
        Edit::SetDrumAssignment => Key::EditSetDrumAssignment,
        Edit::ToggleLoop => Key::EditToggleLoop,
        Edit::SetLoopRegion => Key::EditSetLoopRegion,
        Edit::SetPunchRegion => Key::EditSetPunchRegion,
        Edit::ChangeTempo(_) => Key::EditChangeTempo,
        Edit::SetTempoPoint => Key::EditSetTempoPoint,
        Edit::SetStyle => Key::EditSetStyle,
        Edit::SetTuning => Key::EditSetTuning,
        Edit::RemoveTempoPoint => Key::EditRemoveTempoPoint,
        Edit::SetTempoRamp => Key::EditSetTempoRamp,
        Edit::ChangeSignature(_) => Key::EditChangeSignature,
        Edit::SetSignaturePoint => Key::EditSetSignaturePoint,
        Edit::RemoveSignaturePoint => Key::EditRemoveSignaturePoint,
        Edit::AddInstrumentTrack => Key::EditAddInstrumentTrack,
        Edit::AddDrumTrack => Key::EditAddDrumTrack,
        Edit::AddSingerTrack => Key::EditAddSingerTrack,
        Edit::AddAudioTrack => Key::EditAddAudioTrack,
        Edit::AddBusTrack => Key::EditAddBusTrack,
        Edit::DeleteTrack => Key::EditDeleteTrack,
        Edit::DuplicateTrack => Key::EditDuplicateTrack,
        Edit::PlaceExcerpt => Key::EditPlaceExcerpt,
        Edit::AddLayerTrack => Key::EditAddLayerTrack,
        Edit::SetLayerShape => Key::EditSetLayerShape,
        Edit::DetachLayer => Key::EditDetachLayer,
        Edit::ConvertTrackToAudio => Key::EditConvertTrackToAudio,
        Edit::MoveTrack => Key::EditMoveTrack,
        Edit::MoveMixerNodes => Key::EditMoveMixerNodes,
        Edit::ArrangeMixerNodes => Key::EditArrangeMixerNodes,
        Edit::RenameTrack => Key::EditRenameTrack,
        Edit::SetTrackColor => Key::EditSetTrackColor,
        Edit::SetTrackColors => Key::EditSetTrackColors,
        Edit::SetTrackHeight => Key::EditSetTrackHeight,
        Edit::MuteTrack => Key::EditMuteTrack,
        Edit::SoloTrack => Key::EditSoloTrack,
        Edit::SetTrackOutput => Key::EditSetTrackOutput,
        Edit::SetOutputTap => Key::EditSetOutputTap,
        Edit::ChangeInstrument => Key::EditChangeInstrument,
        Edit::RelinkPlugins => Key::EditRelinkPlugins,
        Edit::Accompany => Key::EditAccompany,
        Edit::AddClip => Key::EditAddClip,
        Edit::DeleteClip => Key::EditDeleteClip,
        Edit::CutClips => Key::EditCutClips,
        Edit::PasteClips => Key::EditPasteClips,
        Edit::DuplicateClip => Key::EditDuplicateClip,
        Edit::SplitClip => Key::EditSplitClip,
        Edit::JoinClips => Key::EditJoinClips,
        Edit::RenameClip => Key::EditRenameClip,
        Edit::MuteClip => Key::EditMuteClip,
        Edit::MoveClip => Key::EditMoveClip,
        Edit::ResizeClip => Key::EditResizeClip,
        Edit::LoopClip => Key::EditLoopClip,
        Edit::SetClipGain => Key::EditSetClipGain,
        Edit::SetClipFade => Key::EditSetClipFade,
        Edit::Crossfade => Key::EditCrossfade,
        Edit::SetClipTempo => Key::EditSetClipTempo,
        Edit::AddNote => Key::EditAddNote,
        Edit::DeleteNotes => Key::EditDeleteNotes,
        Edit::CutNotes => Key::EditCutNotes,
        Edit::PasteNotes => Key::EditPasteNotes,
        Edit::DuplicateNotes => Key::EditDuplicateNotes,
        Edit::TransposeNotes => Key::EditTransposeNotes,
        Edit::SetNoteVelocity => Key::EditSetNoteVelocity,
        Edit::EditEvent => Key::EditEditEvent,
        Edit::MoveNotes => Key::EditMoveNotes,
        Edit::ResizeNote => Key::EditResizeNote,
        Edit::QuantizeNotes => Key::EditQuantizeNotes,
        Edit::SetLyric => Key::EditSetLyric,
        Edit::WriteLyrics => Key::EditWriteLyrics,
        Edit::SetPhonemes => Key::EditSetPhonemes,
        Edit::SetPhonemeDuration(..) => Key::EditPhonemeDuration,
        Edit::ResetPhonemeTiming => Key::EditResetPhonemeTiming,
        Edit::SetScoop(..) => Key::EditScoop,
        Edit::SetFall(..) => Key::EditFall,
        Edit::SetVibrato(..) => Key::EditVibrato,
        Edit::ResetOrnaments => Key::EditResetOrnaments,
        Edit::SetFrameHop => Key::EditSetFrameHop,
        Edit::SetSingerVoice => Key::EditSetSingerVoice,
        Edit::SetSingerSpeaker => Key::EditSetSingerSpeaker,
        Edit::Sing => Key::EditSing,
        Edit::LintFix => Key::EditLintFix,
        Edit::LintSuppression => Key::EditLintSuppression,
        Edit::AddEffect => Key::EditAddEffect,
        Edit::RemoveEffect => Key::EditRemoveEffect,
        Edit::BypassEffect => Key::EditBypassEffect,
        Edit::ReorderEffects => Key::EditReorderEffects,
        Edit::SetEffectSidechain => Key::EditSetEffectSidechain,
        Edit::AdjustParameter(_) => Key::EditAdjustParameter,
        Edit::WriteAutomation(_) => Key::EditWriteAutomation,
        Edit::EraseAutomation => Key::EditEraseAutomation,
        Edit::WriteBend(_) => Key::EditWriteBend,
        Edit::EraseBend => Key::EditEraseBend,
        // The wheel is named, because everybody knows what it is; any other controller is named by
        // its kind, because "the modulation" over a pedal movement would be a menu that lies.
        Edit::WriteController(number, _) if number == CC_MODULATION => Key::EditWriteModulation,
        Edit::EraseController(number) if number == CC_MODULATION => Key::EditEraseModulation,
        Edit::WriteController(..) => Key::EditWriteController,
        Edit::EraseController(_) => Key::EditEraseController,
        Edit::ClearAutomation => Key::EditClearAutomation,
        Edit::ImportAudio => Key::EditImportAudio,
        Edit::RecordTake => Key::EditRecordTake,
        Edit::ImportSoundFont => Key::EditImportSoundFont,
        Edit::LoadSample => Key::EditLoadSample,
        Edit::EditSampleMap => Key::EditSampleMap,
        Edit::ChoosePreset | Edit::ApplySoundPreset => Key::EditChoosePreset,
        Edit::SetPluginState => Key::EditSetPluginState,
        Edit::SetKey => Key::EditSetKey,
        Edit::SetChord => Key::EditSetChord,
        Edit::MoveChord => Key::EditMoveChord,
        Edit::ClearHarmony => Key::EditClearHarmony,
        Edit::SetSection => Key::EditSetSection,
        Edit::MoveSection => Key::EditMoveSection,
        Edit::SetLyricLine => Key::EditSetLyricLine,
        Edit::MoveLyricLine => Key::EditMoveLyricLine,
        Edit::SetComment => Key::EditSetComment,
        Edit::MoveComment => Key::EditMoveComment,
        Edit::SetGlissando => Key::EditSetGlissando,
        Edit::BakeGlissando => Key::EditBakeGlissando,
        Edit::StampProgression => Key::EditStampProgression,
        Edit::ComposeCue => Key::EditComposeCue,
        Edit::GenerateClip => Key::EditGenerateClip,
        Edit::FreezeClip => Key::EditFreezeClip,
        Edit::SetClipTransforms(_) => Key::EditSetClipTransforms,
        Edit::FreezeClipTransforms => Key::EditFreezeClipTransforms,
        Edit::Compose => Key::EditCompose,
        Edit::BalanceLevels => Key::EditBalanceLevels,
    }
}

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

/// A session error, in the user's language.
///
/// Workspace-owned errors are translated variant by variant. Details supplied by a decoder,
/// device driver, parser, or the operating system keep their original text.
pub fn error_text(error: &SessionError, language: Language) -> String {
    let with = |key: Key, detail: String| messages::detailed(language, key.get(language), &detail);
    match error {
        SessionError::SoundNameUnavailable => Key::SoundNameUnavailable.get(language).to_string(),
        SessionError::SoundLibraryChanged => Key::SoundLibraryChanged.get(language).to_string(),
        SessionError::InvalidRhythm => Key::ErrorRhythm.get(language).to_string(),
        SessionError::SongLyrics(detail) => with(Key::SongLyricsMatch, detail.clone()),
        SessionError::SongSource(detail) => with(Key::SongSourceUnavailable, detail.clone()),
        SessionError::StaleBalance => Key::BalanceChanged.get(language).to_string(),
        SessionError::InvalidDrumRecipe(detail)
        | SessionError::MixNormalization(detail)
        | SessionError::InvalidNotes(detail)
        | SessionError::TrackConversion(detail)
        | SessionError::RenderSource(detail)
        | SessionError::OutputPreview(detail)
        | SessionError::Timeline(detail)
        | SessionError::InvalidDrumAssignment(detail)
        | SessionError::SoundPreset(detail)
        | SessionError::PluginState(detail)
        | SessionError::SampleMap(detail)
        | SessionError::DrumAnalysis(detail)
        | SessionError::PluginDiscovery(detail)
        | SessionError::MusicAnalysis(detail) => with(Key::ErrorDocument, detail.clone()),
        SessionError::InvalidAutomation(detail) => with(Key::ErrorDocument, detail.clone()),
        SessionError::InvalidVersionName => Key::ErrorVersionName.get(language).to_string(),
        SessionError::VersionNameTaken(name) => with(Key::ErrorVersionNameTaken, name.clone()),
        SessionError::UnknownVersion(name) => with(Key::ErrorUnknownVersion, name.clone()),
        SessionError::ExternalChanges(_) => Key::ExternalChangeConflict.get(language).to_string(),
        SessionError::UnsafeExportDestination { path, .. } => match language {
            Language::English => error.to_string(),
            Language::Japanese => format!(
                "プロジェクトで使用中のファイルを保護するため、この書き出し先は使用できません。別の空の場所を選んでください: {}",
                path.display()
            ),
        },
        SessionError::EditInProgress => Key::ErrorEditInProgress.get(language).to_string(),
        SessionError::RecoveryWouldDiscardChanges => {
            Key::ErrorRecoveryWouldDiscard.get(language).to_string()
        }
        SessionError::RecoveryUnavailable(_) => {
            Key::ErrorRecoveryUnavailable.get(language).to_string()
        }
        SessionError::Io(inner) => with(Key::ErrorFile, io_error_text(inner, language)),
        SessionError::SoundFontLibrary(detail) => with(Key::ErrorFile, detail.clone()),
        SessionError::Engine(inner) => with(Key::ErrorEngine, engine_error_text(inner, language)),
        // The plugin's own words: it names a file, an id or a refusal that came from somebody
        // else's binary, and paraphrasing that would lose the only part worth reading.
        SessionError::Clap(inner) => with(Key::ErrorPlugin, inner.to_string()),
        SessionError::Vst3(inner) => with(Key::ErrorPlugin, inner.to_string()),
        SessionError::Core(inner) => with(Key::ErrorDocument, core_error_text(inner, language)),
        // A parser's own words, like a plugin's: it names the line of somebody else's file.
        SessionError::Tuning(inner) => with(Key::ErrorDocument, inner.to_string()),
        SessionError::NeedsTwelveTone { steps } => messages::needs_twelve_tone(language, steps),
        SessionError::TuningFileTooLarge { .. } => with(Key::ErrorFile, error.to_string()),
        SessionError::UnknownPlugin(id) => messages::unknown_plugin(language, id),
        SessionError::UntrustedPlugin(path) => match language {
            Language::English => error.to_string(),
            Language::Japanese => format!(
                "{} はプラグインフォルダの外にあるため読み込みませんでした。使うには、そのフォルダをプラグインフォルダに追加してください",
                path.display()
            ),
        },
        SessionError::UnknownTrack(_) => Key::ErrorUnknownTrack.get(language).to_string(),
        SessionError::UnknownClip(_) => Key::ErrorUnknownClip.get(language).to_string(),
        SessionError::UnknownPerformanceSlot(_) => match language {
            Language::Japanese => "その演奏スロットは見つかりませんでした".to_string(),
            Language::English => "That performance slot no longer exists".to_string(),
        },
        SessionError::UnknownPerformancePreset(_) => {
            Key::ErrorUnknownPerformancePreset.get(language).to_string()
        }
        SessionError::PerformancePreset(refusal) => {
            use auris_session::performance_presets::KeepRefusal;
            match refusal {
                KeepRefusal::BadName => Key::ErrorPresetName,
                KeepRefusal::BuiltinName => Key::ErrorPresetBuiltinName,
                KeepRefusal::Exists => Key::ErrorPresetExists,
                KeepRefusal::LongDescription => Key::ErrorPresetDescription,
                KeepRefusal::Full => Key::ErrorPresetFull,
                KeepRefusal::Builtin => Key::ErrorPresetBuiltin,
            }
            .get(language)
            .to_string()
        }
        SessionError::UnknownComment(_) => Key::ErrorUnknownComment.get(language).to_string(),
        SessionError::UnknownMixerNode(_) => Key::ErrorUnknownMixerNode.get(language).to_string(),
        SessionError::EmptyComment => Key::ErrorEmptyComment.get(language).to_string(),
        SessionError::UnknownGlissando(_) => Key::ErrorUnknownGlissando.get(language).to_string(),
        SessionError::Glissando(_) => Key::ErrorGlissando.get(language).to_string(),
        SessionError::NotANoteClip(_) => Key::ErrorNotANoteClip.get(language).to_string(),
        SessionError::LintStale => Key::ErrorLintStale.get(language).to_string(),
        SessionError::UnknownNote { .. } => Key::ErrorUnknownNote.get(language).to_string(),
        // The one vocal error a person can *fix* gets the sentence naming the fix; the others
        // carry the loader's or the frontend's own words, which name the folder or the text.
        SessionError::Vocal(VocalError::NeedsDictionary { .. }) => {
            Key::ErrorNeedsDictionary.get(language).to_string()
        }
        SessionError::Vocal(inner @ VocalError::Dictionary { .. }) => {
            with(Key::ErrorDictionary, inner.to_string())
        }
        SessionError::Vocal(inner) => with(Key::ErrorLyric, inner.to_string()),
        SessionError::Sing(inner) => with(Key::ErrorSing, inner.to_string()),
        SessionError::Video(auris_session::VideoError::FfmpegMissing(command)) => {
            messages::ffmpeg_missing(language, command, auris_session::ffmpeg_install_page())
        }
        SessionError::Video(inner) => with(Key::ErrorVideo, inner.to_string()),
        SessionError::SingerFramesFileTooLarge { .. } | SessionError::SingerFramesLimit { .. } => {
            with(Key::ErrorSing, error.to_string())
        }
        SessionError::SingerLyric {
            note, lyric, issue, ..
        } => {
            let key = match issue {
                auris_session::LyricIssue::Unreadable => Key::ErrorSingerLyricUnreadable,
                auris_session::LyricIssue::MissingVowel => Key::ErrorSingerLyricMissingVowel,
                auris_session::LyricIssue::TooShort => Key::ErrorSingerLyricTooShort,
            };
            messages::singer_lyric_error(language, note + 1, lyric, key.get(language))
        }
        SessionError::NoVoice(_) => Key::ErrorNoVoice.get(language).to_string(),
        // The names it offers are the model's own and read the same in every language; the
        // sentence joining them is ours and is translated here.
        SessionError::NoSuchSpeaker { name, offered } => {
            messages::no_such_speaker(language, name, offered.join(", "))
        }
        SessionError::SingingNeedsFolder => Key::ErrorSingingNeedsFolder.get(language).to_string(),
        SessionError::NothingToSing(_) => Key::ErrorNothingToSing.get(language).to_string(),
        SessionError::UnknownOutput { .. } => Key::ErrorUnknownOutput.get(language).to_string(),
        SessionError::DuplicateOutput { .. } => Key::ErrorDuplicateOutput.get(language).to_string(),
        SessionError::NotABus(_) => Key::ErrorNotABus.get(language).to_string(),
        SessionError::RoutingLoop { .. } => Key::ErrorRoutingLoop.get(language).to_string(),
        SessionError::UnknownSoundFont(_) => Key::ErrorUnknownSoundFont.get(language).to_string(),
        SessionError::ShippedSoundFont(_) => Key::ErrorShippedSoundFont.get(language).to_string(),
        SessionError::LibraryMissing => Key::ErrorLibraryMissing.get(language).to_string(),
        SessionError::UnknownProgression(name) => messages::unknown_progression(language, name),
        SessionError::CannotSplit(_) => Key::ErrorCannotSplit.get(language).to_string(),
        SessionError::CannotJoin(refusal) => match refusal {
            JoinRefusal::TooFew => Key::ErrorJoinTooFew,
            JoinRefusal::Audio => Key::ErrorJoinAudio,
            JoinRefusal::DifferentTracks => Key::ErrorJoinDifferentTracks,
            JoinRefusal::MixedMute => Key::ErrorJoinMixedMute,
            JoinRefusal::DifferentTransforms => Key::ErrorJoinDifferentTransforms,
        }
        .get(language)
        .to_string(),
        SessionError::GenerationPositionOccupied => Key::ErrorGenerationPositionOccupied
            .get(language)
            .to_string(),
        SessionError::NotAudio(_) => Key::ErrorNotAudio.get(language).to_string(),
        SessionError::NotFinite(_) => Key::ErrorNotFinite.get(language).to_string(),
        SessionError::NotGenerated(_) => Key::ErrorNotGenerated.get(language).to_string(),
        SessionError::NothingToAccompany(_) => {
            Key::ErrorNothingToAccompany.get(language).to_string()
        }
        SessionError::WrongTrackKind { .. } => Key::ErrorWrongTrackKind.get(language).to_string(),
        SessionError::NoPath => Key::ErrorNoPath.get(language).to_string(),
        SessionError::EmptySample(_) => Key::ErrorEmptySample.get(language).to_string(),
        SessionError::RecordingNeedsFolder => {
            Key::ErrorRecordingNeedsFolder.get(language).to_string()
        }
        SessionError::NothingToRecordOnto => {
            Key::ErrorNothingToRecordOnto.get(language).to_string()
        }
        SessionError::AlreadyRecording => Key::ErrorAlreadyRecording.get(language).to_string(),
        SessionError::NothingToStem => Key::ErrorNothingToStem.get(language).to_string(),
        SessionError::NotOverlapping => Key::ErrorNotOverlapping.get(language).to_string(),
        SessionError::TooManyMonitors { limit } => messages::too_many_monitors(language, *limit),
        SessionError::TooManyRangeSpeakers { limit, offered } => {
            messages::too_many_range_speakers(language, *limit, *offered)
        }
        SessionError::RecordingInProgress => {
            Key::ErrorRecordingInProgress.get(language).to_string()
        }
        SessionError::NotRecording => Key::ErrorNotRecording.get(language).to_string(),
        SessionError::SettingsWrite { path, source } => messages::settings_write_failed(
            language,
            path.display().to_string(),
            source.to_string(),
        ),
        SessionError::AudioRestart(reason) => messages::audio_restart_failed(language, reason),
        SessionError::MissingAudio(paths) => messages::missing_audio_files(language, paths.len()),
        // Reaches a status line only when a host did not ask; the desktop app turns this one into
        // a sheet before it ever gets here.
        SessionError::WouldReplace(path) => {
            messages::would_replace(language, path.display().to_string())
        }
        SessionError::CalibrationBusy => Key::ErrorCalibrationBusy.get(language).to_string(),
        SessionError::CalibrationHeardNothing => {
            Key::ErrorCalibrationHeardNothing.get(language).to_string()
        }
        SessionError::CalibrationUnsteady { spread_ms } => {
            messages::calibration_unsteady(language, *spread_ms)
        }
        SessionError::CalibrationStalled => Key::ErrorCalibrationStalled.get(language).to_string(),
    }
}

fn translated(language: Language, english: String, japanese: String) -> String {
    match language {
        Language::English => english,
        Language::Japanese => japanese,
    }
}

fn core_error_text(error: &CoreError, language: Language) -> String {
    let (english, japanese) = match error {
        CoreError::RaggedChannels {
            channel,
            found,
            expected,
        } => (
            format!("channel {channel} has {found} frames but the buffer has {expected}"),
            format!("チャンネル{channel}は{found}フレームですが、バッファは{expected}フレームです"),
        ),
        CoreError::NoChannels => (
            "audio buffer must have at least one channel".to_string(),
            "オーディオバッファには1つ以上のチャンネルが必要です".to_string(),
        ),
        CoreError::LayoutMismatch(detail) => (
            format!("buffer layout mismatch: {detail}"),
            format!("バッファのレイアウトが一致しません: {detail}"),
        ),
        CoreError::UnknownPlugin(id) => (
            format!("unknown plugin id `{id}`"),
            format!("不明なプラグインIDです: `{id}`"),
        ),
        CoreError::UnknownId { kind, id } => (
            format!("unknown {kind} id {id}"),
            format!("不明な{kind} IDです: {id}"),
        ),
        CoreError::InvalidTempoMap(detail) => (
            format!("invalid tempo map: {detail}"),
            format!("テンポマップが不正です: {detail}"),
        ),
        CoreError::InvalidTimeSignature(value) => (
            format!("`{value}` is not a time signature like 4/4"),
            format!("`{value}`は4/4のような拍子記号ではありません"),
        ),
        CoreError::InvalidAutomationLane(detail) => (
            format!("invalid automation lane: {detail}"),
            format!("オートメーションレーンが不正です: {detail}"),
        ),
        CoreError::LoopPassLimit {
            clip,
            passes,
            limit,
        } => (
            format!(
                "clip {clip} requests {passes} loop passes, above the {limit}-pass limit; shorten its loop or increase its content length"
            ),
            format!(
                "クリップ{clip}のループは{passes}回展開され、上限{limit}回を超えています。ループを短くするか、内容を長くしてください"
            ),
        ),
        CoreError::LoopNoteLimit {
            clip,
            notes_per_pass,
            passes,
            instances,
            limit,
        } => (
            format!(
                "clip {clip} may expand {notes_per_pass} notes over {passes} passes into {instances} performed notes, above the {limit}-note limit; reduce its notes or repeats"
            ),
            format!(
                "クリップ{clip}は1回あたり{notes_per_pass}ノートを{passes}回展開し、演奏ノートが{instances}個になる可能性があります。上限{limit}個を超えるため、ノート数または繰り返しを減らしてください"
            ),
        ),
        CoreError::UnsupportedSampleRate { rate, min, max } => (
            format!(
                "the project's sample rate {rate} Hz is outside the supported {min}–{max} Hz range"
            ),
            format!("プロジェクトのサンプルレート{rate} Hzは、対応範囲（{min}〜{max} Hz）の外です"),
        ),
        // The detail names tracks and bars in the agent's own words; only agents place excerpts.
        CoreError::InvalidExcerpt(detail) => (
            detail.clone(),
            format!("別の曲の小節を配置できません: {detail}"),
        ),
    };
    translated(language, english, japanese)
}

fn engine_error_text(error: &EngineError, language: Language) -> String {
    let (english, japanese) = match error {
        EngineError::HostUnavailable(host) => (
            format!("audio driver `{host}` is not available"),
            format!("オーディオドライバー `{host}` は利用できません"),
        ),
        EngineError::OpenTimedOut { seconds } => (
            format!("the audio device did not answer within {seconds} seconds"),
            format!("オーディオデバイスが{seconds}秒以内に応答しませんでした"),
        ),
        EngineError::NoOutputDevice => (
            "no default audio output device is available".to_string(),
            "既定のオーディオ出力デバイスがありません".to_string(),
        ),
        EngineError::NoInputDevice => (
            "no audio input device is available".to_string(),
            "オーディオ入力デバイスがありません".to_string(),
        ),
        EngineError::CaptureChannelsTooWide { channels, limit } => (
            format!(
                "the input device reports {channels} channels, above the realtime capture limit of {limit}"
            ),
            format!(
                "入力デバイスは{channels}チャンネルを報告しました。リアルタイム収録の上限は{limit}チャンネルです"
            ),
        ),
        EngineError::UnsupportedSampleFormat(format) => (
            format!("unsupported sample format `{format}`"),
            format!("未対応のサンプル形式です: `{format}`"),
        ),
        EngineError::Midi(detail) => (
            format!("MIDI input: {detail}"),
            format!("MIDI入力: {detail}"),
        ),
        EngineError::Backend(detail) => (
            format!("audio backend error: {detail}"),
            format!("オーディオバックエンドのエラー: {detail}"),
        ),
        EngineError::Core(inner) => return core_error_text(inner, language),
        EngineError::InvalidRange { start, end } => (
            format!("invalid render range: start {start} is past end {end}"),
            format!("レンダー範囲が不正です: 開始{start}が終了{end}を超えています"),
        ),
        EngineError::InvalidSampleRate(rate) => (
            format!("invalid sample rate {rate}"),
            format!("サンプルレートが不正です: {rate}"),
        ),
        EngineError::MonitorConfiguration {
            input_rate,
            output_rate,
            block_frames,
            limit,
        } => (
            format!(
                "input monitoring cannot safely bridge {input_rate} Hz input to {output_rate} Hz output in {block_frames}-frame blocks within its {limit}-frame buffer"
            ),
            format!(
                "入力{input_rate} Hzから出力{output_rate} Hzへのモニターを、{block_frames}フレーム単位・上限{limit}フレームのバッファでは安全に処理できません"
            ),
        ),
        EngineError::RenderTooLong { frames, limit } => (
            format!("render span of {frames} frames exceeds the {limit} frame limit"),
            format!("{frames}フレームのレンダー範囲が上限{limit}フレームを超えています"),
        ),
        EngineError::RenderBufferTooLarge {
            frames,
            channels,
            limit_bytes,
        } => (
            format!(
                "a {frames}-frame, {channels}-channel render exceeds the {limit_bytes}-byte in-memory limit; export it directly to a file"
            ),
            format!(
                "{frames}フレーム・{channels}チャンネルのレンダーはメモリ上限{limit_bytes}バイトを超えます。ファイルへ直接書き出してください"
            ),
        ),
        EngineError::RenderBufferAllocation { frames, channels } => (
            format!(
                "could not reserve memory for a {frames}-frame, {channels}-channel render; export it directly to a file"
            ),
            format!(
                "{frames}フレーム・{channels}チャンネルのレンダー用メモリを確保できませんでした。ファイルへ直接書き出してください"
            ),
        ),
        EngineError::ScheduleTooLarge {
            clip,
            events,
            limit,
        } => (
            format!(
                "clip {clip} would grow this track schedule to {events} events, above the {limit}-event limit; reduce its notes, curves, or repeats"
            ),
            format!(
                "クリップ{clip}によってトラックのスケジュールが{events}イベントになり、上限{limit}件を超えます。ノート、カーブ、または繰り返しを減らしてください"
            ),
        ),
        EngineError::ScheduleAllocation { clip, events } => (
            format!(
                "could not reserve {events} events while preparing clip {clip}; reduce its notes, curves, or repeats"
            ),
            format!(
                "クリップ{clip}の準備中に{events}イベント分のメモリを確保できませんでした。ノート、カーブ、または繰り返しを減らしてください"
            ),
        ),
        EngineError::ProjectScheduleTooLarge { events, limit } => (
            format!(
                "the project would retain {events} scheduled events, above the {limit}-event limit; reduce its notes, curves, or repeats"
            ),
            format!(
                "プロジェクト全体のスケジュールが{events}イベントになり、上限{limit}件を超えます。ノート、カーブ、または繰り返しを減らしてください"
            ),
        ),
        EngineError::ProjectAudioScheduleTooLarge { windows, limit } => (
            format!(
                "the project would retain {windows} audio loop windows, above the {limit}-window limit; reduce its audio clips or repeats"
            ),
            format!(
                "プロジェクト全体でオーディオのループ区間が{windows}個になり、上限{limit}個を超えます。オーディオクリップ数または繰り返しを減らしてください"
            ),
        ),
        EngineError::AudioScheduleAllocation { clip, windows } => (
            format!(
                "could not reserve {windows} audio loop windows while preparing clip {clip}; reduce its audio clips or repeats"
            ),
            format!(
                "クリップ{clip}の準備中にオーディオのループ区間{windows}個分のメモリを確保できませんでした。オーディオクリップ数または繰り返しを減らしてください"
            ),
        ),
        EngineError::CommandQueueFull => (
            "the engine command queue is full".to_string(),
            "エンジンのコマンドキューがいっぱいです".to_string(),
        ),
        EngineError::NotRunning => (
            "the audio engine is not running".to_string(),
            "オーディオエンジンが動作していません".to_string(),
        ),
        EngineError::RenderCancelled => (
            "the render was cancelled".to_string(),
            "レンダーはキャンセルされました".to_string(),
        ),
    };
    translated(language, english, japanese)
}

fn io_error_text(error: &IoError, language: Language) -> String {
    let (english, japanese) = match error {
        IoError::FileNotFound(path) => (
            format!("file not found: {}", path.display()),
            format!("ファイルが見つかりません: {}", path.display()),
        ),
        IoError::UnsupportedFormat(detail) => (
            format!("unsupported audio format: {detail}"),
            format!("未対応のオーディオ形式です: {detail}"),
        ),
        IoError::Decode(detail) => (
            format!("failed to decode audio: {detail}"),
            format!("オーディオをデコードできませんでした: {detail}"),
        ),
        IoError::Resample(detail) => (
            format!("failed to resample audio: {detail}"),
            format!("オーディオをリサンプルできませんでした: {detail}"),
        ),
        IoError::WavWrite(detail) => (
            format!("failed to write WAV file: {detail}"),
            format!("WAVファイルを書き込めませんでした: {detail}"),
        ),
        IoError::FlacWrite(detail) => (
            format!("failed to write FLAC file: {detail}"),
            format!("FLACファイルを書き込めませんでした: {detail}"),
        ),
        IoError::Mp3Write(detail) => (
            format!("failed to write MP3 file: {detail}"),
            format!("MP3ファイルを書き込めませんでした: {detail}"),
        ),
        IoError::OggWrite(detail) => (
            format!("failed to write Ogg Vorbis file: {detail}"),
            format!("Ogg Vorbisファイルを書き込めませんでした: {detail}"),
        ),
        IoError::ExportCancelled => (
            "audio export cancelled".to_string(),
            "オーディオの書き出しを中止しました".to_string(),
        ),
        IoError::ExportDestinationExists(path) => (
            format!(
                "{} already exists; choose an empty or different folder",
                path.display()
            ),
            format!(
                "{} は既に存在します。空のフォルダーまたは別のフォルダーを選んでください",
                path.display()
            ),
        ),
        IoError::MidiParse(detail) => (
            format!("failed to read MIDI file: {detail}"),
            format!("MIDIファイルを読み込めませんでした: {detail}"),
        ),
        IoError::MidiFileTooLarge {
            path,
            observed,
            limit,
        } => (
            format!(
                "MIDI file is too large to import: {} is at least {observed} bytes; the limit is {limit} bytes",
                path.display()
            ),
            format!(
                "MIDIファイルが大きすぎます: {}は{observed}バイト以上あります。読み込み上限は{limit}バイトです",
                path.display()
            ),
        ),
        IoError::MidiDataTooLarge { observed, limit } => (
            format!(
                "MIDI data is too large to import: {observed} bytes were supplied; the limit is {limit} bytes"
            ),
            format!(
                "MIDIデータが大きすぎます: {observed}バイトあります。読み込み上限は{limit}バイトです"
            ),
        ),
        IoError::MidiImportTooLarge {
            resource,
            observed,
            limit,
        } => (
            format!(
                "MIDI import contains too many {resource}: at least {observed}; the limit is {limit}"
            ),
            format!(
                "MIDIファイルを展開したデータが多すぎます: {observed}件以上あります。読み込み上限は{limit}件です"
            ),
        ),
        IoError::MidiExportTooLarge {
            resource,
            observed,
            limit,
        } => (
            format!(
                "MIDI export contains too many {resource}: at least {observed}; the limit is {limit}"
            ),
            format!(
                "MIDI書き出しで展開されるデータが多すぎます: {observed}件以上あります。書き出し上限は{limit}件です"
            ),
        ),
        IoError::MidiWrite(detail) => (
            format!("failed to write MIDI file: {detail}"),
            format!("MIDIファイルを書き込めませんでした: {detail}"),
        ),
        IoError::MidiTimecode { fps, subframe } => (
            format!(
                "this MIDI file counts time in SMPTE frames ({fps} fps, {subframe} subframes) rather than in beats, so it has no musical positions to import"
            ),
            format!(
                "このMIDIファイルは拍ではなくSMPTEフレーム（{fps} fps、{subframe}サブフレーム）で時間を数えるため、読み込める音楽的位置がありません"
            ),
        ),
        IoError::SoundFontFileTooLarge {
            path,
            observed,
            limit,
        } => (
            format!(
                "SoundFont is too large to import: {} is at least {observed} bytes; the limit is {limit} bytes",
                path.display()
            ),
            format!(
                "SoundFontが大きすぎます: {}は{observed}バイト以上あります。読み込み上限は{limit}バイトです",
                path.display()
            ),
        ),
        IoError::ProjectFileTooLarge {
            path,
            observed,
            limit,
        } => (
            format!(
                "project file is too large to open: {} is at least {observed} bytes; the limit is {limit} bytes",
                path.display()
            ),
            format!(
                "プロジェクトファイルが大きすぎます: {}は{observed}バイト以上あります。読み込み上限は{limit}バイトです",
                path.display()
            ),
        ),
        IoError::Json(detail) => (
            format!("project JSON error: {detail}"),
            format!("プロジェクトJSONのエラー: {detail}"),
        ),
        IoError::ProjectVersionMismatch { found, supported } => (
            format!(
                "project format version {found} does not match the supported version {supported}; open this project with a build supporting its format"
            ),
            format!(
                "プロジェクト形式のバージョン{found}は対応バージョン{supported}と異なります。この形式に対応したビルドで開いてください"
            ),
        ),
        IoError::ProjectIdsExhausted => (
            "project object ids have exhausted their supported range".to_string(),
            "プロジェクトのオブジェクトIDが対応範囲を使い切りました".to_string(),
        ),
        IoError::ProjectIdConflict(id) => (
            format!("project object id {id} is used more than once"),
            format!("プロジェクト内でオブジェクトID {id}が重複しています"),
        ),
        IoError::Core(inner) => return core_error_text(inner, language),
        IoError::Filesystem { path, source } => (
            format!("I/O error on {}: {source}", path.display()),
            format!("{}でI/Oエラーが発生しました: {source}", path.display()),
        ),
    };
    translated(language, english, japanese)
}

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
    use auris_session::plugin_catalogue;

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
