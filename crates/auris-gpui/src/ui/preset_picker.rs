//! Shared performance preset labels and stack matching.
use auris_i18n::{Key, Language};
use auris_session::{Session, performance_presets::ListedPreset, prelude::*};

/// The name of an instrument family in the interface.
pub fn family_key(family: PresetFamily) -> Key {
    match family {
        PresetFamily::Keys => Key::PresetFamilyKeys,
        PresetFamily::Guitar => Key::PresetFamilyGuitar,
        PresetFamily::Bass => Key::PresetFamilyBass,
        PresetFamily::Drums => Key::PresetFamilyDrums,
        PresetFamily::Strings => Key::PresetFamilyStrings,
        PresetFamily::Brass => Key::PresetFamilyBrass,
        PresetFamily::Woodwinds => Key::PresetFamilyWoodwinds,
        PresetFamily::Synth => Key::PresetFamilySynth,
        PresetFamily::Other => Key::PresetFamilyOther,
    }
}

/// The translated name of a built-in preset, by its stable identifier.
pub fn builtin_key(name: &str) -> Option<Key> {
    Some(match name {
        "piano_ballad" => Key::PresetPianoBallad,
        "piano_pop_comp" => Key::PresetPianoPopComp,
        "electric_piano_soul" => Key::PresetElectricPianoSoul,
        "acoustic_strum" => Key::PresetAcousticStrum,
        "rock_rhythm_guitar" => Key::PresetRockRhythmGuitar,
        "funk_cutting_guitar" => Key::PresetFunkCuttingGuitar,
        "lead_guitar" => Key::PresetLeadGuitar,
        "finger_bass" => Key::PresetFingerBass,
        "funk_bass" => Key::PresetFunkBass,
        "synth_bass_tight" => Key::PresetSynthBassTight,
        "pop_drums" => Key::PresetPopDrums,
        "funk_drums" => Key::PresetFunkDrums,
        "machine_drums" => Key::PresetMachineDrums,
        "string_legato" => Key::PresetStringLegato,
        "brass_section" => Key::PresetBrassSection,
        "woodwind_solo" => Key::PresetWoodwindSolo,
        "synth_lead" => Key::PresetSynthLead,
        "synth_pad" => Key::PresetSynthPad,
        "chiptune" => Key::PresetChiptune,
        _ => return None,
    })
}

pub(crate) fn label(listed: &ListedPreset, language: Language) -> String {
    match builtin_key(&listed.preset.name).filter(|_| listed.builtin) {
        Some(key) => key.get(language).to_owned(),
        None => listed.preset.name.clone(),
    }
}

pub(crate) fn matching(
    session: &Session,
    clip: ClipId,
    stack: &[NoteTransform],
) -> Option<ListedPreset> {
    if stack.is_empty() {
        return None;
    }
    session.performance_presets().into_iter().find(|listed| {
        session
            .performance_preset_stack(clip, &listed.preset)
            .is_ok_and(|(candidate, _)| candidate == stack)
    })
}

/// Family suggested by the instrument playing the clip.
pub(crate) fn suggested_family(session: &Session, clip: ClipId) -> PresetFamily {
    let project = session.project();
    project
        .midi_clip(clip)
        .and_then(|(track, _)| project.track(track))
        .map_or(
            PresetFamily::Other,
            auris_session::performance_presets::family_hint,
        )
}

/// Show the name of an exact match, distinguishing empty and edited performances.
pub(crate) fn current_label(
    session: &Session,
    clip: ClipId,
    stack: &[NoteTransform],
    language: Language,
) -> String {
    match matching(session, clip, stack) {
        Some(listed) => label(&listed, language),
        None if stack.is_empty() => Key::PerformPresetNone.get(language).to_owned(),
        None => Key::PerformPresetCustom.get(language).to_owned(),
    }
}
