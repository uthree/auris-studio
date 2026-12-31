//! Common model fields for desktop and document-tree voice setup.
use auris_i18n::{Key, Language, messages};
use auris_session::DiffSingerSetup;

/// Keep the two setup sections in keyboard order. Android's folder row is read-only.
pub(crate) fn setup_rows<T, E>(
    [folder, phonemes, acoustic, vocoder, rate, hop, bins, base]: [T; 8],
    heading: impl Fn(Key) -> E,
    mut input: impl FnMut(T, Key) -> E,
) -> [E; 10] {
    [
        heading(Key::VoiceSetupFiles),
        input(folder, Key::VoiceSetupFolder),
        input(phonemes, Key::VoiceSetupPhonemes),
        input(acoustic, Key::VoiceSetupAcoustic),
        input(vocoder, Key::VoiceSetupVocoder),
        heading(Key::VoiceSetupModel),
        input(rate, Key::VoiceSetupSampleRate),
        input(hop, Key::VoiceSetupHopSize),
        input(bins, Key::VoiceSetupMelBins),
        input(base, Key::VoiceSetupMelBase),
    ]
}

pub(crate) struct Fields<T> {
    pub folder: T,
    pub phonemes: T,
    pub acoustic: T,
    pub vocoder: T,
    pub sample_rate: T,
    pub hop: T,
    pub mel_bins: T,
    pub mel_base: T,
    switches: [bool; 4],
}

impl<T> Fields<T> {
    pub fn new(setup: DiffSingerSetup, field: impl Fn(String) -> T) -> Self {
        Self {
            folder: field(setup.folder.display().to_string()),
            phonemes: field(setup.phonemes),
            acoustic: field(setup.acoustic),
            vocoder: field(setup.vocoder),
            sample_rate: field(setup.sample_rate.to_string()),
            hop: field(setup.hop_size.to_string()),
            mel_bins: field(setup.num_mel_bins.to_string()),
            mel_base: field(setup.mel_base),
            switches: [
                setup.use_continuous_acceleration,
                setup.use_variable_depth,
                setup.use_key_shift_embed,
                setup.use_speed_embed,
            ],
        }
    }

    pub fn toggles(&self) -> impl Iterator<Item = (Key, bool, usize)> {
        [
            Key::VoiceSetupContinuous,
            Key::VoiceSetupVariableDepth,
            Key::VoiceSetupKeyShift,
            Key::VoiceSetupSpeed,
        ]
        .into_iter()
        .zip(self.switches)
        .enumerate()
        .map(|(i, (label, on))| (label, on, i))
    }

    pub fn toggle(&mut self, index: usize) {
        self.switches[index] = !self.switches[index];
    }

    pub fn parse(
        &self,
        language: Language,
        text: fn(&T) -> &str,
    ) -> Result<DiffSingerSetup, String> {
        let invalid = |key: Key| messages::voice_setup_invalid_field(language, key.get(language));
        Ok(DiffSingerSetup {
            folder: text(&self.folder).trim().into(),
            phonemes: text(&self.phonemes).trim().into(),
            acoustic: text(&self.acoustic).trim().into(),
            vocoder: text(&self.vocoder).trim().into(),
            sample_rate: text(&self.sample_rate)
                .trim()
                .parse()
                .map_err(|_| invalid(Key::VoiceSetupSampleRate))?,
            hop_size: text(&self.hop)
                .trim()
                .parse()
                .map_err(|_| invalid(Key::VoiceSetupHopSize))?,
            num_mel_bins: text(&self.mel_bins)
                .trim()
                .parse()
                .map_err(|_| invalid(Key::VoiceSetupMelBins))?,
            mel_base: text(&self.mel_base).trim().into(),
            use_continuous_acceleration: self.switches[0],
            use_variable_depth: self.switches[1],
            use_key_shift_embed: self.switches[2],
            use_speed_embed: self.switches[3],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn files_and_model_sections_follow_the_focus_order() {
        let rows = setup_rows(
            [0, 1, 2, 3, 4, 5, 6, 7],
            |key| (None, key),
            |index, key| (Some(index), key),
        );
        assert_eq!(rows[0], (None, Key::VoiceSetupFiles));
        assert_eq!(rows[1], (Some(0), Key::VoiceSetupFolder));
        assert_eq!(rows[4], (Some(3), Key::VoiceSetupVocoder));
        assert_eq!(rows[5], (None, Key::VoiceSetupModel));
        assert_eq!(rows[6], (Some(4), Key::VoiceSetupSampleRate));
        assert_eq!(rows[9], (Some(7), Key::VoiceSetupMelBase));
    }

    #[test]
    fn diffsinger_form_round_trips_each_switch_and_reports_bad_hops() {
        let mut form = Fields::new(DiffSingerSetup::default(), std::convert::identity);
        for index in 0..4 {
            form.toggle(index);
            let setup = form.parse(Language::English, String::as_str).unwrap();
            let updated = Fields::new(setup, std::convert::identity);
            assert_eq!(updated.switches, form.switches);
            assert!(updated.switches[index]);
        }
        form.hop = "oops".into();
        assert!(form.parse(Language::English, String::as_str).is_err());
    }
}
