//! Labels, values and available processors for both performance inspectors.
use auris_i18n::{Key, Language};
use auris_session::prelude::*;

/// The same explanation for desktop hover and touch disclosure.
pub(crate) fn parameter_help(language: Language, descriptor: &ParamDescriptor) -> Option<String> {
    (!descriptor.description.is_empty()).then(|| {
        auris_i18n::audio::parameter_description(&descriptor.description, language).to_owned()
    })
}

/// Pitch, harmoniser and arpeggiator processing are unavailable for drum clips.
pub(crate) fn available(is_drum: bool) -> impl Iterator<Item = PerformanceKind> {
    PerformanceKind::ALL.iter().copied().filter(move |kind| {
        !is_drum
            || !matches!(
                kind,
                PerformanceKind::Pitch | PerformanceKind::Harmonize | PerformanceKind::Arpeggiate
            )
    })
}

/// Display name for one built-in performance processor kind.
pub(crate) fn performance_kind_label(language: Language, kind: PerformanceKind) -> &'static str {
    match (kind, language) {
        (PerformanceKind::Swing, Language::Japanese) => "スイング",
        (PerformanceKind::Swing, Language::English) => "Swing",
        (PerformanceKind::Gate, Language::Japanese) => "音の長さ（ゲート）",
        (PerformanceKind::Gate, Language::English) => "Note Length",
        (PerformanceKind::Pedal, Language::Japanese) => "サステインペダル",
        (PerformanceKind::Pedal, Language::English) => "Sustain Pedal",
        (PerformanceKind::Expression, Language::Japanese) => "ヒューマナイズ",
        (PerformanceKind::Expression, Language::English) => "Humanize",
        (PerformanceKind::Interpretation, Language::Japanese) => "自動ニュアンス",
        (PerformanceKind::Interpretation, Language::English) => "Auto Phrasing",
        (PerformanceKind::Dynamics, Language::Japanese) => "強弱記号",
        (PerformanceKind::Dynamics, Language::English) => "Dynamic Marks",
        (PerformanceKind::Strum, Language::Japanese) => "ストローク",
        (PerformanceKind::Strum, Language::English) => "Strum",
        (PerformanceKind::Ghost, Language::Japanese) => "ゴーストノート",
        (PerformanceKind::Ghost, Language::English) => "Ghost Notes",
        (PerformanceKind::Harmonize, Language::Japanese) => "ハーモナイザー",
        (PerformanceKind::Harmonize, Language::English) => "Harmonizer",
        (PerformanceKind::Arpeggiate, Language::Japanese) => "アルペジオ",
        (PerformanceKind::Arpeggiate, Language::English) => "Arpeggiator",
        (PerformanceKind::NoteRepeat, Language::Japanese) => "連打",
        (PerformanceKind::NoteRepeat, Language::English) => "Note Repeat",
        (PerformanceKind::Pitch, Language::Japanese) => "ピッチ表現",
        (PerformanceKind::Pitch, Language::English) => "Pitch Expression",
    }
}

/// Display name for one performance slot, including drum-voice scopes.
pub(crate) fn performance_slot_label(language: Language, slot: &PerformanceSlot) -> String {
    transform_label(language, &slot.transform)
}

fn transform_label(language: Language, transform: &NoteTransform) -> String {
    if let Some(kind) = PerformanceKind::of(transform) {
        return performance_kind_label(language, kind).to_string();
    }
    match transform {
        NoteTransform::ForDrumVoice { voice, .. } => match language {
            Language::Japanese => format!("ドラムパート: {voice}"),
            Language::English => format!("Drum Voice: {voice}"),
        },
        _ => String::new(),
    }
}

/// Ordered, read-only contents of a named drum writer.
pub(crate) fn drum_contents(language: Language, slot: &PerformanceSlot) -> Vec<String> {
    let NoteTransform::ForDrumVoice { transforms, .. } = &slot.transform else {
        return Vec::new();
    };
    transforms
        .iter()
        .enumerate()
        .map(|(i, transform)| {
            let label = transform_label(language, transform);
            format!("{}. {label}", i + 1)
        })
        .collect()
}

/// Display label for one parameter of a performance processor.
pub(crate) fn performance_param_label(
    language: Language,
    kind: PerformanceKind,
    descriptor: &ParamDescriptor,
) -> String {
    if language == Language::English {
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
        (PerformanceKind::Interpretation, "register") => "音域バランス",
        (PerformanceKind::Dynamics, "amount") => "効き具合",
        (PerformanceKind::Dynamics, "contrast") => "強弱の幅",
        (PerformanceKind::Dynamics, "continuous") => "持続音 (CC11)",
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
        (PerformanceKind::Harmonize, "mode") => "基準",
        (PerformanceKind::Harmonize, "interval") => "音程",
        (PerformanceKind::Harmonize, "velocity") => "ハモリの強さ",
        (PerformanceKind::Harmonize, "keep_original") => "原音を残す",
        (PerformanceKind::Harmonize, "spread_ms") => "タイミングずれ",
        (PerformanceKind::Arpeggiate, "rate") => "速さ",
        (PerformanceKind::Arpeggiate, "pattern") => "パターン",
        (PerformanceKind::Arpeggiate, "octaves") => "オクターブ",
        (PerformanceKind::Arpeggiate, "gate") => "音の長さ",
        (PerformanceKind::Arpeggiate, "reset") => "開始基準",
        (PerformanceKind::NoteRepeat, "rate") => "連打間隔",
        (PerformanceKind::NoteRepeat, "min_length") => "対象の最小長",
        (PerformanceKind::NoteRepeat, "gate") => "音の長さ",
        (PerformanceKind::NoteRepeat, "curve") => "強弱カーブ",
        (PerformanceKind::NoteRepeat, "sync_to_grid") => "拍グリッドに同期",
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
    language: Language,
    kind: PerformanceKind,
    key: &str,
    choice: &str,
) -> String {
    if language == Language::English {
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
        (PerformanceKind::Harmonize, "mode", "Scale") => "スケール",
        (PerformanceKind::Harmonize, "mode", "Chord") => "コード",
        (PerformanceKind::Harmonize, "mode", "Chromatic") => "固定半音",
        (PerformanceKind::Harmonize, "interval", "-8va") => "1オクターブ下",
        (PerformanceKind::Harmonize, "interval", "-7th") => "7度下",
        (PerformanceKind::Harmonize, "interval", "-6th") => "6度下",
        (PerformanceKind::Harmonize, "interval", "-5th") => "5度下",
        (PerformanceKind::Harmonize, "interval", "-4th") => "4度下",
        (PerformanceKind::Harmonize, "interval", "-3rd") => "3度下",
        (PerformanceKind::Harmonize, "interval", "-2nd") => "2度下",
        (PerformanceKind::Harmonize, "interval", "+2nd") => "2度上",
        (PerformanceKind::Harmonize, "interval", "+3rd") => "3度上",
        (PerformanceKind::Harmonize, "interval", "+4th") => "4度上",
        (PerformanceKind::Harmonize, "interval", "+5th") => "5度上",
        (PerformanceKind::Harmonize, "interval", "+6th") => "6度上",
        (PerformanceKind::Harmonize, "interval", "+7th") => "7度上",
        (PerformanceKind::Harmonize, "interval", "+8va") => "1オクターブ上",
        (PerformanceKind::Arpeggiate | PerformanceKind::NoteRepeat, "rate", "1/4") => "4分音符",
        (PerformanceKind::Arpeggiate | PerformanceKind::NoteRepeat, "rate", "1/8") => "8分音符",
        (PerformanceKind::Arpeggiate | PerformanceKind::NoteRepeat, "rate", "1/8T") => "8分三連",
        (PerformanceKind::Arpeggiate | PerformanceKind::NoteRepeat, "rate", "1/16") => "16分音符",
        (PerformanceKind::Arpeggiate | PerformanceKind::NoteRepeat, "rate", "1/16T") => "16分三連",
        (PerformanceKind::Arpeggiate | PerformanceKind::NoteRepeat, "rate", "1/32") => "32分音符",
        (PerformanceKind::Arpeggiate, "pattern", "Up") => "上昇",
        (PerformanceKind::Arpeggiate, "pattern", "Down") => "下降",
        (PerformanceKind::Arpeggiate, "pattern", "Up-Down") => "往復 (上昇→下降)",
        (PerformanceKind::Arpeggiate, "pattern", "Down-Up") => "逆往復 (下降→上昇)",
        (PerformanceKind::Arpeggiate, "pattern", "Random") => "ランダム",
        (PerformanceKind::Arpeggiate, "reset", "Beat Sync") => "拍に同期",
        (PerformanceKind::Arpeggiate, "reset", "Chord Change") => "和音ごとにリセット",
        (PerformanceKind::NoteRepeat, "min_length", "All") => "すべて",
        (PerformanceKind::NoteRepeat, "min_length", "1/8+") => "8分音符以上",
        (PerformanceKind::NoteRepeat, "min_length", "1/4+") => "4分音符以上",
        (PerformanceKind::NoteRepeat, "min_length", "1/2+") => "2分音符以上",
        (PerformanceKind::NoteRepeat, "curve", "Flat") => "一定",
        (PerformanceKind::NoteRepeat, "curve", "Crescendo") => "だんだん強く",
        (PerformanceKind::NoteRepeat, "curve", "Decrescendo") => "だんだん弱く",
        (PerformanceKind::NoteRepeat, "curve", "Beat Accent") => "拍頭アクセント",
        _ => return choice.to_string(),
    }
    .to_string()
}

/// Formatted value readout for one performance parameter.
pub(crate) fn format_performance_param(
    language: Language,
    kind: PerformanceKind,
    descriptor: &ParamDescriptor,
    value: f32,
) -> String {
    match descriptor.unit {
        ParamUnit::Choice => {
            let raw = descriptor.format(value);
            performance_choice_label(language, kind, &descriptor.key, &raw)
        }
        ParamUnit::Toggle => (if value >= 0.5 {
            Key::ValueOn
        } else {
            Key::ValueOff
        })
        .get(language)
        .to_string(),
        _ => descriptor.format(value),
    }
}

/// Keep other processors open for comparison, even when slot IDs repeat across clips.
pub(crate) fn toggle_expanded(
    expanded: &mut std::collections::HashSet<(ClipId, PerformanceSlotId)>,
    clip: ClipId,
    slot: PerformanceSlotId,
) {
    if !expanded.remove(&(clip, slot)) {
        expanded.insert((clip, slot));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closing_a_slot_preserves_its_neighbour_and_the_same_id_on_another_clip() {
        let mut expanded = std::collections::HashSet::new();
        for (clip, slot) in [(1, 1), (1, 2), (2, 1), (1, 1)] {
            toggle_expanded(&mut expanded, ClipId(clip), PerformanceSlotId(slot));
        }
        assert_eq!(
            expanded,
            std::collections::HashSet::from([
                (ClipId(1), PerformanceSlotId(2)),
                (ClipId(2), PerformanceSlotId(1))
            ])
        );
    }
}
