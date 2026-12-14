//! Common model fields for desktop and document-tree voice setup.
use auris_i18n::{Key, Language, messages};
use auris_session::DiffSingerSetup;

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
