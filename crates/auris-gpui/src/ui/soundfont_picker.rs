use auris_i18n::{Key, Language};
use auris_session::prelude::SoundFontPreset;

/// MIDI's percussion bank, which a General MIDI font keeps its kits in.
pub(super) const PERCUSSION_BANK: i32 = 128;

/// Name a bank consistently in the library and in preset descriptions.
pub(super) fn bank_label(bank: i32, language: Language) -> String {
    if bank == PERCUSSION_BANK {
        Key::BrowserPercussionBank.get(language).to_owned()
    } else {
        format!("{} {bank}", Key::BrowserBank.get(language))
    }
}

/// The sounds of one font, split into the banks it declares, in bank order.
pub(super) fn by_bank(presets: Vec<SoundFontPreset>) -> Vec<(i32, Vec<SoundFontPreset>)> {
    let mut banks: Vec<(i32, Vec<SoundFontPreset>)> = Vec::new();
    for preset in presets {
        match banks.iter_mut().find(|(bank, _)| *bank == preset.bank) {
            Some((_, members)) => members.push(preset),
            None => banks.push((preset.bank, vec![preset])),
        }
    }
    banks.sort_by_key(|(bank, _)| *bank);
    banks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bank_labels_keep_the_number_except_for_percussion() {
        assert_eq!(bank_label(0, Language::English), "Bank 0");
        assert_eq!(bank_label(42, Language::Japanese), "バンク 42");
        assert_eq!(bank_label(128, Language::Japanese), "パーカッション");
    }
}
