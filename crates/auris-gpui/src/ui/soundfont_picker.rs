use auris_session::prelude::SoundFontPreset;

/// MIDI's percussion bank, which a General MIDI font keeps its kits in.
pub(super) const PERCUSSION_BANK: i32 = 128;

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
