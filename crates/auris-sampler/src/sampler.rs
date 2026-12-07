//! The sampler: one instrument that plays a SoundFont or the project's own recordings.
//!
//! A SoundFont and a folder of recordings are the same thing to somebody playing them — samples
//! laid across the keyboard — and the controls a player reaches for are the same too: a level, a
//! fine tune, an envelope. So they are one instrument, [`Sampler`], with one set of controls, and
//! what differs is only the *source*: a preset of a font, played through rustysynth, or a map of
//! [`SampleZone`](crate::SampleZone)s, played by the crate's own recordings player. A track keeps its
//! level and its envelope when its source changes, because they were never the source's.
//!
//! # Which source plays
//!
//! A state holding a map of recordings — even an empty one — plays its recordings; any other plays
//! its SoundFont preset, or, naming none, the first font loaded. [`store_zones`] and
//! [`store_preset`] each forget what the other wrote, so a state never names both. An empty map
//! is a sampler waiting for its files, and stays silent rather than falling back to a piano.
//!
//! # What the envelope controls mean
//!
//! **The shape itself**: attack, decay and release in seconds and a sustain level, played exactly.
//! A recording has no envelope of its own, so on recordings that is simply the envelope. A font's
//! regions each declare one, and a font keeps its own unless the **Envelope** switch is on; with
//! the switch on, every note takes the controls' shape in place of the font's, through rustysynth's
//! `EnvelopeOverride`. Off is the default, and renders the font exactly as it comes.
//!
//! The switch is there because neither alternative works. Adding the controls to the font's times
//! and scaling its sustain was tried, and on a piano — regions decaying for ten seconds or more
//! towards a sustain of silence — the decay and sustain controls did nothing audible. Replacing the
//! font's envelope whenever a control moved from its default would make the first nudge of a
//! control the largest change it ever makes. So replacing is a decision, made once, and its cost
//! is stated by what it does: a font's keyboard tracking — low notes ringing longer than high ones
//! — is set aside while the switch is on.
//!
//! Key tracking and the loop belong to recordings alone: a font maps its own keys and loops its
//! own samples. The switch belongs to a font alone, and the four envelope controls do nothing to a
//! font while it is off. [`param_applies`] is what a frontend asks before showing any of them.
//!
//! # Realtime behaviour
//!
//! Only the half that plays is prepared, and the other is never called from the audio thread:
//! which half that is changes only in [`Parameterized::load_state`], and the graph prepares an
//! instrument after loading it.

use std::sync::Arc;

use auris_core::AudioBuffer;
use auris_core::param::{ParamDescriptor, ParamId};
use auris_core::plugin::{
    Instrument, NoteEvent, Parameterized, PluginCategory, PluginDescriptor, PluginState,
    PrepareContext, ProcessContext,
};
use auris_core::registry::PluginRegistry;
use rustysynth::EnvelopeOverride;

use crate::audio::{
    ATTACK, AudioSampler, DECAY, DRUM_SAMPLER_ID, ENVELOPE, ENVELOPE_KEY, LEVEL, RELEASE, SUSTAIN,
    SharedSamples, TUNE,
};
use crate::bank::SharedSoundFonts;
use crate::font::{FontPlayer, store_preset};
use crate::zones::{plays_recordings, store_zones};

/// The sampler's plugin id, as a project file stores it.
pub const SAMPLER_ID: &str = "auris.sampler";

/// Registers the sampler, giving it the banks it reads fonts and recordings from.
///
/// Not a [`PluginPack`](auris_core::registry::PluginPack) like the other built-ins: a pack
/// registers itself from a static method and so has nothing to hand its plugins, whereas every
/// sampler needs the same banks. The closure captures them, which is the whole reason this
/// function exists.
pub fn register_sampler(
    registry: &mut PluginRegistry,
    fonts: SharedSoundFonts,
    samples: SharedSamples,
) {
    registry.register_instrument(move || {
        Box::new(Sampler::new(Arc::clone(&fonts), Arc::clone(&samples)))
    });
}

/// `true` for both instruments that can hold a map of the project's own recordings: the sampler
/// and the drum sampler.
///
/// They store the map the same way and are edited by the same commands. Whether one is playing
/// its map right now, rather than a font, is [`plays_project_recordings`]'s question.
pub fn takes_recordings(instrument_id: &str) -> bool {
    instrument_id == SAMPLER_ID || instrument_id == DRUM_SAMPLER_ID
}

/// `true` when an instrument with this id and state plays a map of the project's recordings.
///
/// The drum sampler always does; the sampler does when its state holds a map, even an empty
/// one, rather than a SoundFont preset.
pub fn plays_project_recordings(instrument_id: &str, state: &PluginState) -> bool {
    instrument_id == DRUM_SAMPLER_ID || (instrument_id == SAMPLER_ID && plays_recordings(state))
}

/// `true` when an instrument with this id and state plays a SoundFont.
///
/// A sampler whose state names no preset still does: it plays the first font loaded.
pub fn plays_soundfont(instrument_id: &str, state: &PluginState) -> bool {
    instrument_id == SAMPLER_ID && !plays_recordings(state)
}

/// `true` for an instrument that is silent until a file has been chosen for it.
///
/// Both samplers are: a sampler with no preset and no font loaded, and a drum sampler with no
/// sample, are registered instruments that make no sound. Anything choosing an instrument *for*
/// somebody — a fallback, a timbre search, a composer filling a track — must skip them.
pub fn needs_asset(instrument_id: &str) -> bool {
    takes_recordings(instrument_id)
}

/// Keys of the controls that only recordings answer.
const RECORDINGS_ONLY: [&str; 4] = [
    crate::audio::KEY_TRACKING_KEY,
    crate::audio::LOOP_KEY,
    "loop_start",
    "loop_end",
];

/// Keys of the controls that shape a font only while its envelope switch is on.
const ENVELOPE_SHAPE: [&str; 4] = ["attack", "decay", "sustain", "release"];

/// Whether a sampler with this state answers the control `key`.
///
/// Every control but the envelope switch applies to recordings. A SoundFont maps its own keys and
/// loops its own samples, so key tracking and the loop mean nothing to it; and it plays its own
/// envelope until the switch is turned on, so until then the four envelope controls mean nothing
/// either. Showing a control that does nothing invites a change that does nothing.
pub fn param_applies(state: &PluginState, key: &str) -> bool {
    if plays_recordings(state) {
        return key != ENVELOPE_KEY;
    }
    if RECORDINGS_ONLY.contains(&key) {
        return false;
    }
    if ENVELOPE_SHAPE.contains(&key) {
        return state.params.get(ENVELOPE_KEY).is_some_and(|on| *on >= 0.5);
    }
    true
}

/// Which half of the sampler plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Font,
    Recordings,
}

/// Plays a SoundFont preset or a map of the project's recordings, with one set of controls.
///
/// See the [module documentation](self) for which source plays and what the controls mean.
pub struct Sampler {
    font: FontPlayer,
    recordings: AudioSampler,
    source: Source,
}

impl Sampler {
    /// A sampler reading fonts from `fonts` and recordings from `samples`.
    pub fn new(fonts: SharedSoundFonts, samples: SharedSamples) -> Self {
        let mut sampler = Self {
            font: FontPlayer::new(fonts),
            recordings: AudioSampler::new(samples),
            source: Source::Font,
        };
        for index in [LEVEL, TUNE, ATTACK] {
            sampler.forward(index);
        }
        sampler
    }

    /// `true` while the sampler plays its recordings rather than a SoundFont.
    pub fn plays_recordings(&self) -> bool {
        self.source == Source::Recordings
    }

    /// The envelope the font half plays in place of the font's own, if the switch is on.
    fn envelope(&self) -> Option<EnvelopeOverride> {
        let value = |index: usize| self.recordings.param(ParamId(index as u32));
        (value(ENVELOPE) >= 0.5).then(|| EnvelopeOverride {
            attack: value(ATTACK),
            decay: value(DECAY),
            sustain: value(SUSTAIN),
            release: value(RELEASE),
        })
    }

    /// Tells the font half about a control the recordings half has just taken.
    ///
    /// The recordings half holds every value, clamped, so the font half is always told the value
    /// that was kept rather than the one that was asked for.
    fn forward(&mut self, index: usize) {
        let value = self.recordings.param(ParamId(index as u32));
        match index {
            // The font half's own one parameter has the same id and the same range.
            LEVEL => self.font.set_param(ParamId(0), value),
            TUNE => self.font.set_tune(value),
            ATTACK | DECAY | SUSTAIN | RELEASE | ENVELOPE => {
                self.font.set_envelope(self.envelope())
            }
            _ => {}
        }
    }
}

impl Parameterized for Sampler {
    fn parameters(&self) -> &[ParamDescriptor] {
        self.recordings.parameters()
    }

    fn param(&self, id: ParamId) -> f32 {
        self.recordings.param(id)
    }

    fn set_param(&mut self, id: ParamId, value: f32) {
        self.recordings.set_param(id, value);
        self.forward(id.index());
    }

    fn save_state(&self) -> PluginState {
        let mut state = self.recordings.save_state();
        match self.source {
            Source::Recordings => store_zones(&mut state, self.recordings.zones()),
            Source::Font => {
                if let Some(preset) = self.font.preset() {
                    store_preset(&mut state, preset);
                }
            }
        }
        state
    }

    fn load_state(&mut self, state: &PluginState) {
        self.recordings.load_state(state);
        self.font.load_state(state);
        self.source = match plays_recordings(state) {
            true => Source::Recordings,
            false => Source::Font,
        };
        for index in [LEVEL, TUNE, ATTACK] {
            self.forward(index);
        }
    }
}

impl Instrument for Sampler {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::instrument(
            SAMPLER_ID,
            "Sampler",
            "Plays a SoundFont, or recordings across the keyboard",
            PluginCategory::Sampler,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        match self.source {
            Source::Font => self.font.prepare(ctx),
            Source::Recordings => self.recordings.prepare(ctx),
        }
    }

    fn reset(&mut self) {
        match self.source {
            Source::Font => self.font.reset(),
            Source::Recordings => self.recordings.reset(),
        }
    }

    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext) {
        match self.source {
            Source::Font => self.font.process(events, out, ctx),
            Source::Recordings => self.recordings.process(events, out, ctx),
        }
    }

    fn active_voices(&self) -> usize {
        match self.source {
            Source::Font => self.font.active_voices(),
            Source::Recordings => self.recordings.active_voices(),
        }
    }
}

impl std::fmt::Debug for Sampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sampler")
            .field("source", &self.source)
            .field("font", &self.font)
            .field("recordings", &self.recordings)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bank::SoundFontBank;
    use crate::font::stored_preset;
    use crate::test_support::{ROOT_KEY, piano_like_font, two_tone_font};
    use crate::zones::{SampleZone, stored_zones};
    use crate::{SampleBank, register_drum_sampler};
    use auris_core::{PresetRef, SoundFontId, SourceId};

    const RATE: f64 = 48_000.0;
    const BLOCK: usize = 512;
    const FONT: SoundFontId = SoundFontId(1);

    fn fonts() -> SharedSoundFonts {
        let bank = SoundFontBank::shared();
        bank.insert(FONT, two_tone_font(RATE as i32));
        bank
    }

    fn font_state() -> PluginState {
        let mut state = PluginState::empty();
        store_preset(
            &mut state,
            PresetRef {
                font: FONT,
                bank: 0,
                patch: 0,
            },
        );
        state
    }

    /// A sampler playing the test font, with `controls` set before it is prepared.
    fn on_font(controls: &[(&str, f32)]) -> Sampler {
        let mut sampler = Sampler::new(fonts(), SampleBank::shared());
        sampler.load_state(&font_state());
        for (key, value) in controls {
            sampler.set_param_by_key(key, *value);
        }
        sampler.prepare(&PrepareContext::new(RATE, BLOCK, 2));
        sampler
    }

    fn note_on(key: u8) -> NoteEvent {
        NoteEvent::NoteOn {
            frame: 0,
            key,
            pitch: f32::from(key),
            velocity: 1.0,
        }
    }

    /// The left channel of `blocks` blocks, with `events` in block 0 and a note-off for `release`
    /// at the start of the block of that number.
    fn play(instrument: &mut dyn Instrument, blocks: usize, release: Option<usize>) -> Vec<f32> {
        let ctx = ProcessContext::realtime(RATE, BLOCK, 0, 120.0, true);
        let mut out = AudioBuffer::new(2, BLOCK, RATE);
        let mut left = Vec::new();
        for block in 0..blocks {
            let events: Vec<NoteEvent> = match block {
                0 => vec![note_on(ROOT_KEY)],
                _ if Some(block) == release => vec![NoteEvent::NoteOff {
                    frame: 0,
                    key: ROOT_KEY,
                }],
                _ => Vec::new(),
            };
            instrument.process(&events, &mut out, &ctx);
            left.extend_from_slice(out.channel(0));
        }
        left
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0, |peak, s| peak.max(s.abs()))
    }

    /// Frequency from rising zero crossings, which is plenty for a clean sine.
    fn frequency(samples: &[f32]) -> f64 {
        let crossings: Vec<usize> = samples
            .windows(2)
            .enumerate()
            .filter(|(_, pair)| pair[0] <= 0.0 && pair[1] > 0.0)
            .map(|(index, _)| index)
            .collect();
        let (first, last) = (crossings[0], *crossings.last().unwrap());
        (crossings.len() - 1) as f64 * RATE / (last - first) as f64
    }

    #[test]
    fn the_sampler_registers_itself_under_the_id_projects_store() {
        let mut registry = PluginRegistry::new();
        register_sampler(&mut registry, SoundFontBank::shared(), SampleBank::shared());
        register_drum_sampler(&mut registry, SampleBank::shared());
        let sampler = registry.create_instrument(SAMPLER_ID).expect("registered");
        assert_eq!(sampler.descriptor().id, SAMPLER_ID);
        assert_eq!(sampler.descriptor().category, PluginCategory::Sampler);
        assert!(registry.has_instrument(DRUM_SAMPLER_ID));
        for (index, param) in sampler.parameters().iter().enumerate() {
            assert_eq!(param.id.index(), index, "control {index} is out of place");
        }
    }

    #[test]
    fn the_source_decides_what_a_sampler_plays() {
        let font = font_state();
        let mut recordings = PluginState::empty();
        store_zones(&mut recordings, &[]);
        let empty = PluginState::empty();
        assert!(plays_soundfont(SAMPLER_ID, &font));
        assert!(
            plays_soundfont(SAMPLER_ID, &empty),
            "no preset still plays the first font"
        );
        assert!(!plays_soundfont(SAMPLER_ID, &recordings));
        assert!(!plays_soundfont(DRUM_SAMPLER_ID, &empty));
        assert!(plays_project_recordings(SAMPLER_ID, &recordings));
        assert!(!plays_project_recordings(SAMPLER_ID, &font));
        assert!(plays_project_recordings(DRUM_SAMPLER_ID, &empty));
        assert!(!plays_project_recordings(
            "auris.synth.chiptune",
            &recordings
        ));
    }

    #[test]
    fn only_the_samplers_need_a_file() {
        assert!(needs_asset(SAMPLER_ID));
        assert!(needs_asset(DRUM_SAMPLER_ID));
        assert!(!needs_asset("auris.synth.chiptune"));
    }

    #[test]
    fn the_recordings_only_keys_are_the_recordings_only_controls() {
        use crate::audio::{KEY_TRACKING, LOOP, LOOP_END, LOOP_START};
        let sampler = Sampler::new(SoundFontBank::shared(), SampleBank::shared());
        let mut keys: Vec<&str> = [KEY_TRACKING, LOOP, LOOP_START, LOOP_END]
            .iter()
            .map(|&index| &*sampler.parameters()[index].key)
            .collect();
        keys.sort_unstable();
        let mut named = RECORDINGS_ONLY;
        named.sort_unstable();
        assert_eq!(keys, named);
    }

    #[test]
    fn a_font_shows_the_controls_it_answers() {
        let font = font_state();
        let mut shaped = font_state();
        shaped.params.insert(ENVELOPE_KEY.into(), 1.0);
        let mut recordings = PluginState::empty();
        store_zones(&mut recordings, &[]);
        for key in ["key_tracking", "loop", "loop_start", "loop_end"] {
            assert!(!param_applies(&font, key), "{key} shown for a font");
            assert!(!param_applies(&shaped, key), "{key} shown for a font");
            assert!(
                param_applies(&recordings, key),
                "{key} hidden for recordings"
            );
        }
        // The envelope controls do nothing to a font until its switch is on.
        for key in ENVELOPE_SHAPE {
            assert!(
                !param_applies(&font, key),
                "{key} shown with the switch off"
            );
            assert!(
                param_applies(&shaped, key),
                "{key} hidden with the switch on"
            );
            assert!(
                param_applies(&recordings, key),
                "{key} hidden for recordings"
            );
        }
        // And the switch is a font's alone: recordings always play the controls.
        assert!(param_applies(&font, ENVELOPE_KEY));
        assert!(!param_applies(&recordings, ENVELOPE_KEY));
        for key in ["level", "tune"] {
            assert!(param_applies(&font, key), "{key} hidden for a font");
            assert!(
                param_applies(&recordings, key),
                "{key} hidden for recordings"
            );
        }
    }

    #[test]
    fn the_drum_sampler_offers_no_envelope_switch() {
        let mut registry = PluginRegistry::new();
        register_drum_sampler(&mut registry, SampleBank::shared());
        let drums = registry.create_instrument(DRUM_SAMPLER_ID).unwrap();
        assert!(drums.parameters().iter().all(|p| p.key != ENVELOPE_KEY));
    }

    #[test]
    fn a_preset_and_a_map_each_forget_the_other() {
        let mut state = font_state();
        store_zones(&mut state, &[SampleZone::new(SourceId(3), 60)]);
        assert!(plays_recordings(&state));
        assert_eq!(stored_preset(&state), None);
        store_preset(
            &mut state,
            PresetRef {
                font: FONT,
                bank: 0,
                patch: 42,
            },
        );
        assert!(!plays_recordings(&state));
        assert!(stored_zones(&state).is_empty());
    }

    #[test]
    fn the_source_and_the_controls_survive_a_save_and_load() {
        let mut sampler = on_font(&[("attack", 0.25), ("tune", -0.5)]);
        let saved = sampler.save_state();
        assert_eq!(stored_preset(&saved).map(|p| p.font), Some(FONT));
        let mut again = Sampler::new(fonts(), SampleBank::shared());
        again.load_state(&saved);
        assert!(!again.plays_recordings());
        assert_eq!(again.save_state(), saved);

        // An empty map is still recordings: a sampler waiting for its files, silent.
        let mut waiting = PluginState::empty();
        store_zones(&mut waiting, &[]);
        sampler.load_state(&waiting);
        assert!(sampler.plays_recordings());
        assert!(plays_recordings(&sampler.save_state()));
        sampler.prepare(&PrepareContext::new(RATE, BLOCK, 2));
        assert_eq!(peak(&play(&mut sampler, 4, None)), 0.0);
    }

    #[test]
    fn every_control_at_its_default_is_the_font_exactly_as_it_comes() {
        let mut sampler = on_font(&[]);
        let mut alone = FontPlayer::new(fonts());
        alone.load_state(&font_state());
        alone.prepare(&PrepareContext::new(RATE, BLOCK, 2));
        let ours = play(&mut sampler, 40, Some(20));
        assert!(peak(&ours) > 0.1, "the font did not sound");
        assert_eq!(ours, play(&mut alone, 40, Some(20)));
    }

    /// A sampler playing a piano-shaped font — a ten-second decay towards silence — with
    /// `controls` set before it is prepared.
    fn on_piano(controls: &[(&str, f32)]) -> Sampler {
        let bank = SoundFontBank::shared();
        bank.insert(FONT, piano_like_font(RATE as i32));
        let mut sampler = Sampler::new(bank, SampleBank::shared());
        sampler.load_state(&font_state());
        for (key, value) in controls {
            sampler.set_param_by_key(key, *value);
        }
        sampler.prepare(&PrepareContext::new(RATE, BLOCK, 2));
        sampler
    }

    #[test]
    fn with_the_switch_off_a_font_keeps_its_own_envelope_whatever_the_controls_say() {
        let shape = [
            ("attack", 0.2),
            ("decay", 0.05),
            ("sustain", 0.25),
            ("release", 1.0),
        ];
        let plain = play(&mut on_piano(&[]), 30, Some(20));
        assert!(peak(&plain) > 0.1, "the font did not sound");
        assert_eq!(play(&mut on_piano(&shape), 30, Some(20)), plain);
    }

    #[test]
    fn with_the_switch_on_a_piano_takes_the_decay_and_sustain_it_is_given() {
        // The case an envelope added to the font's could not reach: the font's own sustain is
        // silence, so no share of it was ever audible, and a tenth of a second on a ten-second
        // decay is the same piano.
        let plain = play(&mut on_piano(&[]), 30, None);
        let shaped = play(
            &mut on_piano(&[(ENVELOPE_KEY, 1.0), ("decay", 0.05), ("sustain", 0.25)]),
            30,
            None,
        );
        let start = peak(&plain[..BLOCK]);
        let late = 25 * BLOCK; // about a quarter of a second in
        // The font alone has barely begun to fall.
        assert!(
            peak(&plain[late..]) > 0.7 * start,
            "{}",
            peak(&plain[late..])
        );
        // The override has fallen to the sustain level it was given and holds there.
        let ratio = peak(&shaped[late..]) / start;
        assert!((ratio - 0.25).abs() < 0.03, "{ratio}");
    }

    #[test]
    fn with_the_switch_on_attack_and_release_are_the_times_given() {
        let shaped = |controls: &[(&str, f32)]| {
            let mut all = vec![(ENVELOPE_KEY, 1.0)];
            all.extend_from_slice(controls);
            play(&mut on_font(&all), 40, Some(20))
        };
        // The control's own default is a tenth of a second, so the shortest is asked for.
        let quick = shaped(&[("release", 0.0)]);
        let slow = shaped(&[("attack", 0.2), ("release", 0.0)]);
        let early = 480;
        assert!(peak(&slow[..early]) < 0.1 * peak(&quick[..early]));
        // Released at block 20; the shortest release is over a block later, a third of a second
        // is still most of the way up.
        let long = shaped(&[("release", 0.3)]);
        let held = peak(&quick[10 * BLOCK..20 * BLOCK]);
        let window = |samples: &[f32]| peak(&samples[22 * BLOCK..23 * BLOCK]);
        assert!(window(&quick) < 1e-3 * held, "{} of {held}", window(&quick));
        assert!(window(&long) > 0.3 * held, "{} of {held}", window(&long));
    }

    #[test]
    fn turning_the_switch_off_gives_the_font_its_own_envelope_back() {
        let mut sampler = on_font(&[(ENVELOPE_KEY, 1.0), ("attack", 0.2)]);
        sampler.set_param_by_key(ENVELOPE_KEY, 0.0);
        let back = play(&mut sampler, 2, None);
        let plain = play(&mut on_font(&[]), 2, None);
        assert_eq!(back, plain);
    }

    #[test]
    fn fine_tune_reaches_a_font() {
        let tuned = play(&mut on_font(&[("tune", 1.0)]), 20, None);
        let hz = frequency(&tuned[4 * BLOCK..]);
        let expected = 440.0 * 2f64.powf(1.0 / 12.0);
        assert!((hz - expected).abs() < 1.0, "{hz} Hz against {expected}");
    }

    #[test]
    fn a_control_moved_on_a_font_reaches_the_next_note() {
        let mut sampler = on_font(&[(ENVELOPE_KEY, 1.0)]);
        sampler.set_param_by_key("attack", 0.2);
        let slow = play(&mut sampler, 2, None);
        let plain = play(&mut on_font(&[(ENVELOPE_KEY, 1.0)]), 2, None);
        assert!(peak(&slow[..480]) < 0.1 * peak(&plain[..480]));
    }
}
