//! General MIDI orchestral accents and environmental sounds. Each program has its
//! own plugin identity so MIDI export can recover it even after parameter edits.

mod scene;
mod stage;

use crate::{
    params::{ParamBank, finite_or, sounding_pitch},
    render::{SegmentRenderer, downmix_to_extra_channels, render_segments},
    voice::VoiceAllocator,
};
use auris_core::{
    AudioBuffer, Instrument, NoteEvent, ParamDescriptor, ParamId, Parameterized, PluginCategory,
    PluginDescriptor, PrepareContext, ProcessContext, param::db_to_gain,
};

const VOICES: usize = 12;

struct Sound {
    program: u8,
    id: &'static str,
    name: &'static str,
    description: &'static str,
    trim_db: f32,
}

const SOUNDS: &[Sound] = &[
    Sound {
        program: 55,
        id: "auris.synth.gm_orchestra_hit",
        name: "Orchestra Hit",
        description: "A pitched orchestral accent with a layered attack and tail",
        trim_db: -2.25,
    },
    Sound {
        program: 119,
        id: "auris.synth.gm_reverse_cymbal",
        name: "Reverse Cymbal",
        description: "A rising metallic swell that peaks before the cut",
        trim_db: -6.96,
    },
    Sound {
        program: 120,
        id: "auris.synth.gm_guitar_fret_noise",
        name: "Guitar Fret Noise",
        description: "Finger friction across wound guitar strings",
        trim_db: -1.45,
    },
    Sound {
        program: 121,
        id: "auris.synth.gm_breath_noise",
        name: "Breath Noise",
        description: "An airy breath shaped by vocal tract resonances",
        trim_db: -5.68,
    },
    Sound {
        program: 122,
        id: "auris.synth.gm_seashore",
        name: "Seashore",
        description: "Rolling surf and foaming water while the key is held",
        trim_db: -2.18,
    },
    Sound {
        program: 123,
        id: "auris.synth.gm_bird_tweet",
        name: "Bird Tweet",
        description: "Short bird calls with a sweeping pitch",
        trim_db: -18.5,
    },
    Sound {
        program: 124,
        id: "auris.synth.gm_telephone_ring",
        name: "Telephone Ring",
        description: "A repeating telephone bell while the key is held",
        trim_db: -10.76,
    },
    Sound {
        program: 125,
        id: "auris.synth.gm_helicopter",
        name: "Helicopter",
        description: "Pulsing rotor and engine noise while the key is held",
        trim_db: -3.58,
    },
    Sound {
        program: 126,
        id: "auris.synth.gm_applause",
        name: "Applause",
        description: "A crowd of overlapping hand claps while the key is held",
        trim_db: 3.73,
    },
    Sound {
        program: 127,
        id: "auris.synth.gm_gunshot",
        name: "Gunshot",
        description: "A sharp report followed by a fading rumble",
        trim_db: -4.66,
    },
];

/// Stable plugin IDs and their zero-based General MIDI program numbers.
pub const PROGRAMS: [(&str, u8); SOUNDS.len()] = {
    let mut pairs = [("", 0); SOUNDS.len()];
    let mut i = 0;
    while i < SOUNDS.len() {
        pairs[i] = (SOUNDS[i].id, SOUNDS[i].program);
        i += 1;
    }
    pairs
};

pub(crate) fn register(registry: &mut auris_core::PluginRegistry) {
    for sound in SOUNDS {
        registry.register_instrument(move || Box::new(Effects::new(sound)));
    }
}

// Both variants live inline in a pool allocated at prepare time. Boxing either
// would require allocating on the audio thread at every attack.
#[allow(clippy::large_enum_variant)]
enum Source {
    Stage(stage::Stage),
    Scene(scene::Scene),
}

struct Voice {
    source: Source,
    gain: f32,
    remaining: Option<u32>,
}

struct Effects {
    sound: &'static Sound,
    params: ParamBank,
    voices: Vec<Option<Voice>>,
    allocator: VoiceAllocator,
    rate: f32,
    serial: u32,
    volume: f32,
    bend: f32,
}

impl Effects {
    fn new(sound: &'static Sound) -> Self {
        Self {
            sound,
            params: ParamBank::new(vec![
                ParamDescriptor::percent(0, "width", "Stereo Width", 1.0),
                ParamDescriptor::decibels(1, "level", "Level", -60.0, 6.0, 0.0),
            ]),
            voices: Vec::new(),
            allocator: VoiceAllocator::new(),
            rate: 48000.0,
            serial: 0,
            volume: 1.0,
            bend: 0.0,
        }
    }

    fn start(&mut self, key: u8, pitch: f32, velocity: f32) {
        let velocity = finite_or(velocity, 0.0).clamp(0.0, 1.0);
        let Some(slot) = self.allocator.note_on(key, velocity) else {
            return;
        };
        let program = self.sound.program;
        let note = (sounding_pitch(key, pitch) + self.bend)
            .round()
            .clamp(0.0, 127.0) as u8;
        self.serial = self.serial.wrapping_add(1);
        let seed = self.serial.wrapping_mul(0x9e37_79b9) ^ u32::from(note);
        let source = if program <= 121 {
            Source::Stage(stage::Stage::new(program, note, self.rate, seed.max(1)))
        } else {
            Source::Scene(scene::Scene::new(program, note, self.rate, seed.max(1)))
        };
        let remaining = match program {
            122 | 124..=126 => None,
            _ => Some((4.0 * self.rate) as u32),
        };
        self.voices[slot.index] = Some(Voice {
            source,
            gain: velocity,
            remaining,
        });
    }

    fn release(&mut self, index: usize, force: bool) {
        if let Some(v) = &mut self.voices[index] {
            let fade = (self.rate * 0.08) as u32;
            if force || v.remaining.is_none() {
                v.remaining = Some(v.remaining.unwrap_or(fade).min(fade));
            }
        }
    }
}

impl Parameterized for Effects {
    fn parameters(&self) -> &[ParamDescriptor] {
        self.params.descriptors()
    }
    fn param(&self, id: ParamId) -> f32 {
        self.params.get(id)
    }
    fn set_param(&mut self, id: ParamId, value: f32) {
        self.params.set(id, value);
    }
}

impl SegmentRenderer for Effects {
    fn handle_event(&mut self, event: &NoteEvent) {
        match *event {
            NoteEvent::NoteOn {
                key,
                pitch,
                velocity,
                ..
            } if velocity > 0.0 => self.start(key, pitch, velocity),
            NoteEvent::NoteOff { key, .. } | NoteEvent::NoteOn { key, .. } => {
                for i in self.allocator.note_off(key) {
                    self.release(i, false)
                }
            }
            NoteEvent::AllNotesOff { .. } => {
                for i in self.allocator.release_all() {
                    self.release(i, true)
                }
            }
            NoteEvent::AllSoundOff { .. } => {
                self.voices.fill_with(|| None);
                self.allocator.clear();
            }
            NoteEvent::Controller {
                number: 7, value, ..
            } => self.volume = finite_or(value, 1.0).clamp(0.0, 1.0).powi(2),
            NoteEvent::PitchBend { semitones, .. } => self.bend = finite_or(semitones, 0.0),
            _ => {}
        }
    }

    fn render_segment(&mut self, out: &mut AudioBuffer, start: usize, end: usize) {
        let Some((left, rest)) = out.channels_mut().split_first_mut() else {
            return;
        };
        let mut right = rest.first_mut();
        let width = if right.is_some() {
            self.params.at(0)
        } else {
            0.0
        };
        let gain = self.volume * db_to_gain(self.sound.trim_db + self.params.at(1));
        let fade = 1.0 / (self.rate * 0.08);
        left[start..end].fill(0.0);
        if let Some(r) = right.as_mut() {
            r[start..end].fill(0.0);
        }
        for i in self.allocator.active_mask() {
            let Some(v) = self.voices[i].as_mut() else {
                continue;
            };
            for frame in start..end {
                let (l, r) = match &mut v.source {
                    Source::Stage(s) => s.next(),
                    Source::Scene(s) => s.next(),
                };
                let mut amp = gain * v.gain;
                if let Some(n) = &mut v.remaining {
                    amp *= (*n as f32 * fade).min(1.0);
                    *n -= 1;
                }
                let mid = (l + r) * 0.5;
                let side = (l - r) * 0.5 * width;
                left[frame] += (mid + side) * amp;
                if let Some(dst) = right.as_mut() {
                    dst[frame] += (mid - side) * amp;
                }
                if v.remaining == Some(0) {
                    break;
                }
            }
            if v.remaining == Some(0) {
                self.voices[i] = None;
                self.allocator.retire(i);
            }
        }
        downmix_to_extra_channels(out, start, end);
    }
}

impl Instrument for Effects {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::instrument(
            self.sound.id,
            self.sound.name,
            self.sound.description,
            PluginCategory::Synth,
        )
    }
    fn prepare(&mut self, ctx: &PrepareContext) {
        self.rate = crate::sample_rate_f32(ctx.sample_rate).clamp(8000.0, 192000.0);
        self.voices.resize_with(VOICES, || None);
        self.allocator.prepare(VOICES);
        self.reset();
    }
    fn reset(&mut self) {
        self.voices.fill_with(|| None);
        self.allocator.clear();
        self.volume = 1.0;
        self.bend = 0.0;
        self.serial = 0;
    }
    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext) {
        render_segments(self, events, out, ctx.block_frames.min(out.frame_count()));
    }
    fn active_voices(&self) -> usize {
        self.allocator.active_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Rig, count_allocations};

    // Broad guards on the balances found with the recording set. A single
    // centroid missed the excess bass in the rotor even when it matched.
    #[test]
    fn middle_c_keeps_the_recorded_band_balance() {
        use auris_dsp::{Biquad, BiquadCoefficients};
        for sound in SOUNDS {
            let (low, high) = match sound.program {
                55 => (0.02..0.60, 0.01..0.45),
                119 => (0.0..0.10, 0.72..1.0),
                120 => (0.0..0.25, 0.15..0.52),
                121 => (0.0..0.25, 0.05..0.46),
                122 => (0.04..0.32, 0.10..0.40),
                124 => (0.0..0.04, 0.75..1.0),
                125 => (0.35..0.78, 0.0..0.05),
                126 => (0.0..0.08, 0.10..0.40),
                127 => (0.08..0.45, 0.08..0.50),
                _ => continue,
            };
            let mut rig = Rig::new(Box::new(Effects::new(sound)), 48_000.0, 256, 1);
            let samples = rig.render(144_000, &[NoteEvent::note_on(0, 60, 0.8)]);
            let power = |x: f32| f64::from(x).powi(2);
            let total = samples.iter().copied().map(power).sum::<f64>();
            let fraction = |coefficients| {
                let mut filter = Biquad::new(coefficients);
                samples
                    .iter()
                    .map(|&x| power(filter.process_sample(x)))
                    .sum::<f64>()
                    / total
            };
            let bass = fraction(BiquadCoefficients::lowpass(48_000.0, 250.0, 0.707));
            let treble = fraction(BiquadCoefficients::highpass(48_000.0, 2_000.0, 0.707));
            assert!(
                low.contains(&bass) && high.contains(&treble),
                "{}: bass {bass:.3}, treble {treble:.3}",
                sound.name
            );
        }
    }

    #[test]
    fn a_short_trigger_finishes_a_hit_but_releases_a_loop() {
        for sound in SOUNDS {
            let play = |block, release| {
                let mut rig = Rig::new(Box::new(Effects::new(sound)), 48000.0, block, 2);
                rig.render_stereo(
                    24000,
                    &[
                        NoteEvent::note_on(3, 60, 0.8),
                        NoteEvent::NoteOff {
                            frame: release,
                            key: 60,
                        },
                    ],
                )
            };
            let short = play(257, 128);
            assert_eq!(short, play(64, 128), "{}", sound.name);
            let held = play(512, 23000);
            if matches!(sound.program, 122 | 124..=126) {
                assert!(short.0[4000..].iter().all(|&x| x == 0.0), "{}", sound.name);
                assert!(
                    held.0[4000..].iter().any(|&x| x.abs() > 1e-6),
                    "{}",
                    sound.name
                );
            } else {
                assert_eq!(short, held, "{}", sound.name);
            }
        }
    }

    #[test]
    fn attacks_steals_and_panic_are_allocation_free() {
        for sound in SOUNDS {
            let mut synth = Effects::new(sound);
            synth.prepare(&PrepareContext::new(48000.0, 128, 2));
            let mut buffer = AudioBuffer::stereo(128, 48000.0);
            let ctx = ProcessContext::realtime(48000.0, 128, 0, 120.0, true);
            let allocations = count_allocations(|| {
                for i in 0..20 {
                    synth.process(&[NoteEvent::note_on(0, 50 + i, 0.7)], &mut buffer, &ctx);
                }
                synth.process(&[NoteEvent::AllSoundOff { frame: 12 }], &mut buffer, &ctx);
            });
            assert_eq!(allocations, 0, "{}", sound.name);
            assert_eq!(synth.active_voices(), 0);
            assert!(buffer.channel(0)[12..].iter().all(|&x| x == 0.0));
        }
    }
}
