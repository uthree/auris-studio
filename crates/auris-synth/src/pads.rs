//! What each key of a modelled kit plays, for a frontend that draws the kit.
//!
//! A kit's keys choose sounds rather than pitches, and several keys usually choose the same one:
//! General MIDI names four crash cymbals and this crate's [`DrumKit`] has one. A picture that
//! lights a pad only on the one key it was drawn for therefore stays dark for most of what a
//! track plays. [`kit_pads`] is the whole map instead: every pad a kit has, every key that
//! plays it, and the kind of body its motion is published as.
//!
//! The tables are written out rather than derived, because the order of a kit's pads is the
//! order a picture lays them out in and the first key of each is the one it is struck on. The
//! tests hold every table to what its kit does when a key is played.

use auris_core::motion::MotionGeometry;

use crate::{AuxPercussion, BotanicalKit, DrumKit};

/// One thing a kit plays, and the keys that play it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KitPad {
    /// Every key that plays this pad, the one a picture strikes it on first.
    pub keys: &'static [u8],
    /// The pad's English name. A frontend looks its translation up by this and shows it as it
    /// stands when it has none.
    pub name: &'static str,
    /// The kind of body the pad's motion is published as, which is how its points are laid out:
    /// a grid for a membrane or a plate, a line for a bar, a perimeter for a shell.
    pub geometry: MotionGeometry,
}

impl KitPad {
    /// The key a touch on the pad plays.
    pub fn key(&self) -> u8 {
        self.keys.first().copied().unwrap_or_default()
    }

    /// Whether `key` plays this pad.
    pub fn answers(&self, key: u8) -> bool {
        self.keys.contains(&key)
    }
}

const fn pad(name: &'static str, geometry: MotionGeometry, keys: &'static [u8]) -> KitPad {
    KitPad {
        keys,
        name,
        geometry,
    }
}

use MotionGeometry::{Bar, Membrane, Plate, Shell};

/// [`DrumKit`]: one head for each General MIDI tom, since each is tuned to its own key.
const DRUMS: [KitPad; 12] = [
    pad("Kick", Membrane, &[36, 35]),
    pad("Snare", Membrane, &[38, 37, 39, 40]),
    pad("Closed Hat", Plate, &[42, 44]),
    pad("Open Hat", Plate, &[46]),
    pad("Crash", Plate, &[49, 52, 55, 57]),
    pad("Ride", Plate, &[51, 53, 59]),
    pad("Low Floor Tom", Membrane, &[41]),
    pad("High Floor Tom", Membrane, &[43]),
    pad("Low Tom", Membrane, &[45]),
    pad("Low-Mid Tom", Membrane, &[47]),
    pad("High-Mid Tom", Membrane, &[48]),
    pad("High Tom", Membrane, &[50]),
];

/// [`AuxPercussion`], which answers every key: the keys under General MIDI's are hand drums and
/// the keys over them bells.
const PERCUSSION: [KitPad; 19] = [
    pad("Gran Cassa", Membrane, &[35]),
    pad("Cajon Bass", Membrane, &[36]),
    pad("Cajon Snare", Membrane, &[38, 40]),
    pad("Side Click", Bar, &[37]),
    pad("Hand Clap", Membrane, &[39]),
    pad(
        "Hand Drum",
        Membrane,
        &[
            47, 41, 43, 45, 48, 50, 60, 61, 64, 65, 66, 78, 79, 86, 87, 0, 1, 2, 3, 4, 5, 6, 7, 8,
            9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29, 30,
            31, 32, 33, 34,
        ],
    ),
    pad("Mute Conga", Membrane, &[62]),
    pad("Open Conga", Membrane, &[63]),
    pad("Shaker", Bar, &[82, 42]),
    pad("Maracas", Bar, &[70]),
    pad("Cabasa", Bar, &[69, 44, 58, 73, 74]),
    pad("Tambourine", Plate, &[54, 46]),
    pad("Sleigh Bells", Plate, &[83, 52]),
    pad("Claves", Bar, &[75]),
    pad("Woodblock", Bar, &[76, 77, 85]),
    pad(
        "Cowbell",
        Plate,
        &[
            56, 53, 67, 68, 71, 72, 88, 89, 90, 91, 92, 93, 94, 95, 96, 97, 98, 99, 100, 101, 102,
            103, 104, 105, 106, 107, 108, 109, 110, 111, 112, 113, 114, 115, 116, 117, 118, 119,
            120, 121, 122, 123, 124, 125, 126, 127,
        ],
    ),
    pad("Mute Triangle", Plate, &[80]),
    pad("Open Triangle", Plate, &[81, 51, 59]),
    pad("Wind Chimes", Bar, &[84, 49, 55, 57]),
];

/// [`BotanicalKit`], which answers General MIDI's percussion keys and nothing outside them.
const BOTANICAL: [KitPad; 18] = [
    pad("Low Water Drop", Shell, &[47, 41, 43, 45]),
    pad("High Water Drop", Shell, &[48, 50, 78, 79]),
    pad("Bubble Pop", Shell, &[71, 72, 76, 77]),
    pad("Log Thud", Shell, &[36, 35]),
    pad("Bamboo Knock", Bar, &[60, 61, 64]),
    pad("Pebble Tap", Shell, &[62, 63, 65, 66]),
    pad("Finger Snap", Shell, &[38, 40]),
    pad("Twig Snap", Bar, &[37, 39]),
    pad("Branch Crack", Bar, &[52, 58]),
    pad("Seed Pod", Shell, &[42, 44]),
    pad("Leaves Rustle", Bar, &[46, 74]),
    pad("Gravel Step", Bar, &[70, 82]),
    pad("Rainstick", Bar, &[69, 83]),
    pad("Marble Click", Shell, &[51, 53, 59]),
    pad("Glass Chimes", Bar, &[49, 57, 81, 84]),
    pad("Crystal Bell", Shell, &[55, 67, 68, 80]),
    pad("Clockwork Tick", Shell, &[54, 75]),
    pad("Shutter Click", Shell, &[56, 73]),
];

/// The pads of the modelled kit `id` in the order a picture lays them out, or nothing for an
/// instrument that is not one.
///
/// A key belongs to at most one pad, and a key no pad lists is one the kit does not answer.
pub fn kit_pads(id: &str) -> &'static [KitPad] {
    if id == DrumKit::ID {
        &DRUMS
    } else if id == AuxPercussion::ID {
        &PERCUSSION
    } else if id == BotanicalKit::ID {
        &BOTANICAL
    } else {
        &[]
    }
}

#[cfg(test)]
mod tests {
    use auris_core::{Instrument, NoteEvent};

    use super::*;
    use crate::test_support::{Rig, peak};

    const RATE: f64 = 48_000.0;
    /// One display frame's worth of audio and a little more, so a watched kit has published,
    /// and a strike late enough in it that the shortest pad is still sounding when it does.
    const LOOK: usize = 2_048;
    const STRIKE: u32 = 1_800;
    const KITS: [&str; 3] = [DrumKit::ID, AuxPercussion::ID, BotanicalKit::ID];

    fn kit(id: &str) -> Rig {
        let instrument: Box<dyn Instrument> = if id == DrumKit::ID {
            Box::new(DrumKit::new())
        } else if id == AuxPercussion::ID {
            Box::new(AuxPercussion::new())
        } else {
            Box::new(BotanicalKit::new())
        };
        Rig::new(instrument, RATE, 512, 2)
    }

    #[test]
    fn every_kit_has_the_pads_it_is_documented_to_have() {
        assert_eq!(kit_pads(DrumKit::ID).len(), 12);
        assert_eq!(kit_pads(AuxPercussion::ID).len(), 19);
        assert_eq!(kit_pads(BotanicalKit::ID).len(), 18);
        assert!(kit_pads("auris.synth.noisedrum").is_empty());
        assert!(kit_pads("auris.physical.piano").is_empty());
        for id in KITS {
            let pads = kit_pads(id);
            for (index, pad) in pads.iter().enumerate() {
                assert!(!pad.keys.is_empty(), "{id}: {} has no key", pad.name);
                assert_eq!(pad.key(), pad.keys[0]);
                assert!(
                    pads[..index].iter().all(|other| other.name != pad.name),
                    "{id}: two pads are called {}",
                    pad.name
                );
            }
            // A drum track's own map plays keys the picture has a pad for.
            let map = crate::authored_drum_map(id).unwrap();
            for key in map.voices.values() {
                assert!(
                    pads.iter().any(|pad| pad.answers(*key)),
                    "{id}: nothing is drawn for key {key}"
                );
            }
        }
    }

    #[test]
    fn every_key_a_kit_answers_belongs_to_one_pad() {
        for id in KITS {
            let pads = kit_pads(id);
            let mut rig = kit(id);
            let monitor = rig.instrument.motion_monitor().unwrap();
            monitor.watch(true);
            for key in 0..=127_u8 {
                rig.instrument.reset();
                let heard = rig.render(LOOK, &[NoteEvent::note_on(STRIKE, key, 1.0)]);
                let owners: Vec<&KitPad> = pads.iter().filter(|pad| pad.answers(key)).collect();
                if peak(&heard) == 0.0 {
                    assert!(
                        owners.is_empty(),
                        "{id}: key {key} is silent and {} lists it",
                        owners[0].name
                    );
                    continue;
                }
                assert_eq!(
                    owners.len(),
                    1,
                    "{id}: key {key} sounds and {} pads list it",
                    owners.len()
                );
                // What the kit says it struck is what the pad is drawn as, on the key it lights.
                let frame = monitor.read().unwrap();
                let voice = frame
                    .voices
                    .iter()
                    .find(|voice| voice.level > 0.0 && voice.pitch.round() as u8 == key)
                    .unwrap_or_else(|| panic!("{id}: key {key} sounds and shows nothing"));
                assert_eq!(
                    voice.geometry.unwrap_or(frame.geometry),
                    owners[0].geometry,
                    "{id}: key {key} on {}",
                    owners[0].name
                );
            }
        }
    }

    #[test]
    fn keys_of_one_pad_share_a_body_and_keys_of_two_do_not_share_a_pad() {
        for id in KITS {
            let pads = kit_pads(id);
            for key in 0..=127_u8 {
                assert!(
                    pads.iter().filter(|pad| pad.answers(key)).count() <= 1,
                    "{id}: key {key} is on two pads"
                );
            }
            for pad in pads {
                let mut seen = pad.keys.to_vec();
                seen.sort_unstable();
                seen.dedup();
                assert_eq!(
                    seen.len(),
                    pad.keys.len(),
                    "{id}: {} repeats a key",
                    pad.name
                );
            }
        }
    }

    #[test]
    fn watching_a_kit_never_changes_what_it_plays() {
        for id in KITS {
            let events: Vec<NoteEvent> = kit_pads(id)
                .iter()
                .enumerate()
                .map(|(index, pad)| NoteEvent::note_on(index as u32 * 700, pad.key(), 0.9))
                .collect();
            let frames = events.len() * 700 + 4_000;
            let mut plain = kit(id);
            let mut watched = kit(id);
            let monitor = watched.instrument.motion_monitor().unwrap();
            monitor.watch(true);
            let heard = watched.render_stereo(frames, &events);
            assert!(peak(&heard.0) > 0.01, "{id} is silent");
            assert_eq!(heard, plain.render_stereo(frames, &events), "{id}");
            assert!(monitor.read().is_some_and(|frame| frame.active > 0), "{id}");
        }
    }
}
