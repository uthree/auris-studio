//! Localized session failures shared by desktop and Android.
use auris_i18n::{Key, Language, messages};
use auris_session::prelude::*;
use auris_session::{CoreError, EngineError, IoError, SessionError};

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
        SessionError::UnknownDynamicMark(_) => {
            Key::ErrorUnknownDynamicMark.get(language).to_string()
        }
        SessionError::Dynamics(_) => Key::ErrorDynamics.get(language).to_string(),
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
