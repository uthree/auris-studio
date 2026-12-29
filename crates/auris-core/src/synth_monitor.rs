//! Bounded, lock-free live observation for multi-oscillator modular synthesisers.
//!
//! One producer (the audio callback thread) publishes fixed-size snapshots without allocating or
//! waiting for readers; frontends poll at display refresh rate to animate wavetable positions,
//! LFO phases, envelope progress and modulation rings around knobs. Observation never alters DSP
//! state.

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

/// Oscillators reported per frame.
pub const SYNTH_OSC_COUNT: usize = 3;
/// Envelopes reported per frame.
pub const SYNTH_ENV_COUNT: usize = 3;
/// LFO / MSEG generators reported per frame.
pub const SYNTH_LFO_COUNT: usize = 4;
/// Random / chaos modulators reported per frame.
pub const SYNTH_RANDOM_COUNT: usize = 2;
/// Filters reported per frame.
pub const SYNTH_FILTER_COUNT: usize = 2;
/// Modulation matrix slots reported per frame.
pub const SYNTH_MOD_SLOTS: usize = 32;
/// Waveform preview samples per frame (one cycle).
pub const SYNTH_WAVE_POINTS: usize = 64;

const WORDS: usize = 1 // active_voices
    + SYNTH_OSC_COUNT * 3 // position, warp, level
    + SYNTH_ENV_COUNT // env_level
    + SYNTH_LFO_COUNT * 2 // lfo_phase, lfo_value
    + SYNTH_RANDOM_COUNT // random_value
    + SYNTH_FILTER_COUNT * 2 // filter_cutoff_hz, filter_resonance
    + SYNTH_MOD_SLOTS // mod_outputs
    + SYNTH_WAVE_POINTS; // wave_preview

/// Coherent, fixed-size telemetry snapshot of a synthesiser's internal modulation state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SynthFrame {
    /// Total voices currently sounding.
    pub active_voices: usize,
    /// Effective wavetable frame position (0..=1) per oscillator after modulation.
    pub osc_position: [f32; SYNTH_OSC_COUNT],
    /// Effective warp amount (0..=1) per oscillator after modulation.
    pub osc_warp: [f32; SYNTH_OSC_COUNT],
    /// Effective output level (0..=1) per oscillator after modulation.
    pub osc_level: [f32; SYNTH_OSC_COUNT],
    /// Current level (0..=1) of each envelope on the representative voice.
    pub env_level: [f32; SYNTH_ENV_COUNT],
    /// Current phase (0..=1) of each LFO / MSEG generator.
    pub lfo_phase: [f32; SYNTH_LFO_COUNT],
    /// Current output value (-1..=1 or 0..=1) of each LFO / MSEG generator.
    pub lfo_value: [f32; SYNTH_LFO_COUNT],
    /// Current output value (-1..=1) of each random / chaos modulator.
    pub random_value: [f32; SYNTH_RANDOM_COUNT],
    /// Effective cutoff frequency in Hz of each filter on the representative voice.
    pub filter_cutoff_hz: [f32; SYNTH_FILTER_COUNT],
    /// Effective resonance (0..=1) of each filter on the representative voice.
    pub filter_resonance: [f32; SYNTH_FILTER_COUNT],
    /// Live applied modulation offset (-1..=1) for each active matrix slot.
    pub mod_outputs: [f32; SYNTH_MOD_SLOTS],
    /// Single-cycle waveform preview of the representative voice.
    pub wave_preview: [f32; SYNTH_WAVE_POINTS],
}

impl Default for SynthFrame {
    fn default() -> Self {
        Self {
            active_voices: 0,
            osc_position: [0.0; SYNTH_OSC_COUNT],
            osc_warp: [0.0; SYNTH_OSC_COUNT],
            osc_level: [0.0; SYNTH_OSC_COUNT],
            env_level: [0.0; SYNTH_ENV_COUNT],
            lfo_phase: [0.0; SYNTH_LFO_COUNT],
            lfo_value: [0.0; SYNTH_LFO_COUNT],
            random_value: [0.0; SYNTH_RANDOM_COUNT],
            filter_cutoff_hz: [0.0; SYNTH_FILTER_COUNT],
            filter_resonance: [0.0; SYNTH_FILTER_COUNT],
            mod_outputs: [0.0; SYNTH_MOD_SLOTS],
            wave_preview: [0.0; SYNTH_WAVE_POINTS],
        }
    }
}

/// Reader handle for optional live synthesiser modulation telemetry.
#[derive(Debug)]
pub struct SynthMonitor {
    enabled: AtomicBool,
    version: AtomicU32,
    words: [AtomicU32; WORDS],
}

impl SynthMonitor {
    /// Enables or disables telemetry publication so unwatched synths do zero extra work.
    pub fn watch(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }

    /// Whether any frontend is currently watching this monitor.
    pub fn is_watched(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Reads a coherent frame, or returns `None` if three consecutive attempts overlapped writes.
    pub fn read(&self) -> Option<SynthFrame> {
        for _ in 0..3 {
            let version = self.version.load(Ordering::SeqCst);
            if version & 1 != 0 {
                continue;
            }
            let words =
                std::array::from_fn::<_, WORDS, _>(|i| self.words[i].load(Ordering::SeqCst));
            if self.version.load(Ordering::SeqCst) != version {
                continue;
            }
            let mut cursor = 0;
            let mut next_u32 = || {
                let value = words[cursor];
                cursor += 1;
                value
            };
            let mut frame = SynthFrame {
                active_voices: next_u32() as usize,
                ..Default::default()
            };
            for slot in &mut frame.osc_position {
                *slot = f32::from_bits(next_u32());
            }
            for slot in &mut frame.osc_warp {
                *slot = f32::from_bits(next_u32());
            }
            for slot in &mut frame.osc_level {
                *slot = f32::from_bits(next_u32());
            }
            for slot in &mut frame.env_level {
                *slot = f32::from_bits(next_u32());
            }
            for slot in &mut frame.lfo_phase {
                *slot = f32::from_bits(next_u32());
            }
            for slot in &mut frame.lfo_value {
                *slot = f32::from_bits(next_u32());
            }
            for slot in &mut frame.random_value {
                *slot = f32::from_bits(next_u32());
            }
            for slot in &mut frame.filter_cutoff_hz {
                *slot = f32::from_bits(next_u32());
            }
            for slot in &mut frame.filter_resonance {
                *slot = f32::from_bits(next_u32());
            }
            for slot in &mut frame.mod_outputs {
                *slot = f32::from_bits(next_u32());
            }
            for slot in &mut frame.wave_preview {
                *slot = f32::from_bits(next_u32());
            }
            debug_assert_eq!(cursor, WORDS);
            return Some(frame);
        }
        None
    }
}

/// Single-writer telemetry producer owned by an instrument instance.
///
/// Cloning creates an independent monitor so cloned instruments never race on one seqlock.
#[derive(Debug)]
pub struct SynthCapture(Arc<SynthMonitor>);

impl Default for SynthCapture {
    fn default() -> Self {
        Self(Arc::new(SynthMonitor {
            enabled: AtomicBool::new(false),
            version: AtomicU32::new(0),
            words: std::array::from_fn(|_| AtomicU32::new(0)),
        }))
    }
}

impl Clone for SynthCapture {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl SynthCapture {
    /// Returns a reader handle off the audio thread.
    pub fn monitor(&self) -> Arc<SynthMonitor> {
        Arc::clone(&self.0)
    }

    /// Whether a reader has asked for live updates.
    pub fn is_watched(&self) -> bool {
        self.0.is_watched()
    }

    /// Publishes `frame` without allocation, locking or blocking.
    pub fn publish(&mut self, frame: &SynthFrame) {
        let mut words = [0_u32; WORDS];
        let mut cursor = 0;
        let mut push_u32 = |value: u32| {
            words[cursor] = value;
            cursor += 1;
        };
        push_u32(frame.active_voices as u32);
        for value in frame.osc_position {
            push_u32(value.to_bits());
        }
        for value in frame.osc_warp {
            push_u32(value.to_bits());
        }
        for value in frame.osc_level {
            push_u32(value.to_bits());
        }
        for value in frame.env_level {
            push_u32(value.to_bits());
        }
        for value in frame.lfo_phase {
            push_u32(value.to_bits());
        }
        for value in frame.lfo_value {
            push_u32(value.to_bits());
        }
        for value in frame.random_value {
            push_u32(value.to_bits());
        }
        for value in frame.filter_cutoff_hz {
            push_u32(value.to_bits());
        }
        for value in frame.filter_resonance {
            push_u32(value.to_bits());
        }
        for value in frame.mod_outputs {
            push_u32(value.to_bits());
        }
        for value in frame.wave_preview {
            push_u32(value.to_bits());
        }
        debug_assert_eq!(cursor, WORDS);

        self.0.version.fetch_add(1, Ordering::SeqCst);
        for (dest, value) in self.0.words.iter().zip(words) {
            dest.store(value, Ordering::SeqCst);
        }
        self.0.version.fetch_add(1, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synth_frame_round_trips_through_seqlock() {
        let mut writer = SynthCapture::default();
        let monitor = writer.monitor();
        assert!(!monitor.is_watched());
        monitor.watch(true);
        assert!(writer.is_watched());

        let mut frame = SynthFrame {
            active_voices: 5,
            osc_position: [0.1, 0.5, 0.9],
            osc_warp: [0.2, 0.4, 0.6],
            osc_level: [0.8, 0.7, 0.3],
            env_level: [0.95, 0.4, 0.1],
            lfo_phase: [0.12, 0.34, 0.56, 0.78],
            lfo_value: [-0.5, 0.25, 0.9, -1.0],
            random_value: [0.33, -0.77],
            filter_cutoff_hz: [1_200.0, 4_800.0],
            filter_resonance: [0.45, 0.2],
            mod_outputs: [0.0; SYNTH_MOD_SLOTS],
            wave_preview: [0.0; SYNTH_WAVE_POINTS],
        };
        frame.mod_outputs[0] = 0.65;
        frame.mod_outputs[SYNTH_MOD_SLOTS - 1] = -0.25;
        frame.wave_preview[0] = -1.0;
        frame.wave_preview[SYNTH_WAVE_POINTS - 1] = 1.0;

        writer.publish(&frame);
        assert_eq!(monitor.read(), Some(frame));
    }

    #[test]
    fn concurrent_readers_never_observe_torn_frames() {
        let mut writer = SynthCapture::default();
        let monitor = writer.monitor();
        let other = writer.clone();
        assert!(!Arc::ptr_eq(&monitor, &other.monitor()));

        let thread = std::thread::spawn(move || {
            for count in 1..2000 {
                let mut frame = SynthFrame {
                    active_voices: count,
                    ..Default::default()
                };
                frame.mod_outputs.fill(count as f32);
                frame.wave_preview.fill(-(count as f32));
                writer.publish(&frame);
            }
        });
        for _ in 0..4000 {
            if let Some(frame) = monitor.read() {
                let expected = frame.active_voices as f32;
                assert!(frame.mod_outputs.iter().all(|v| *v == expected));
                assert!(frame.wave_preview.iter().all(|v| *v == -expected));
            }
        }
        thread.join().unwrap();
        assert_eq!(monitor.read().unwrap().active_voices, 1999);
    }
}
