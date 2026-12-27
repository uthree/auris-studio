//! A complete synthesized kit in one instrument and one voice pool.

use std::borrow::Cow;

use auris_core::motion::{
    MOTION_VOICES, MotionCapture, MotionFrame, MotionGeometry, TOUCH_CONTROLLER,
};
use auris_core::param::db_to_gain;
use auris_core::{
    AudioBuffer, Instrument, NoteEvent, ParamDescriptor, ParamId, ParamUnit, Parameterized,
    PluginCategory, PluginDescriptor, PrepareContext, ProcessContext,
};
use auris_dsp::adsr::SILENCE_LEVEL;
use auris_dsp::{Adsr, Biquad, BiquadCoefficients};

use crate::params::{ParamBank, finite_or};
use crate::render::{SegmentRenderer, render_segments};
use crate::voice::{VoiceAllocator, VoiceState};

mod acoustics;
mod calibration;
mod lines;
mod model;
mod style;
use acoustics::{Acoustics, BAND_HZ};
use lines::{Lines, Rng};
use model::{Projection, Resonators};
use style::{Body, KitStyle, Sweep, Texture, Voicing};

const BANDS: usize = BAND_HZ.len();

const VOICE_COUNT: usize = 24;
const PAD_COUNT: usize = 7;

const P_LEVEL: u32 = 0;
const P_HARDNESS: u32 = 1;
const P_POSITION: u32 = 2;
const P_DAMPING: u32 = 3;
const P_DECAY: u32 = 4;
const P_CYMBAL_DECAY: u32 = 5;
const P_CYMBAL_LEVEL: u32 = 6;
const P_KICK_TUNE: u32 = 7;
const P_KICK_DECAY: u32 = 8;
const P_KICK_CLICK: u32 = 9;
const P_SNARE_TUNE: u32 = 10;
const P_SNARE_WIRES: u32 = 11;
const P_ROOM: u32 = 12;
const P_DRIVE: u32 = 13;
const P_TOM_TUNE: u32 = 14;
const P_TOM_DECAY: u32 = 15;
const P_KIT_MODE: u32 = 16;
const P_CYMBAL_CHOKE: u32 = 17;

/// The choices of `kit_mode`, in [`KitStyle`]'s order.
const KIT_STYLES: &[Cow<'static, str>] = &[
    Cow::Borrowed("Stick"),
    Cow::Borrowed("Brush"),
    Cow::Borrowed("Orchestra"),
];

/// MIDI Foot Controller (CC 4): continuous hi-hat pedal closure (`0.0` = open, `1.0` = closed).
const CC_HAT_PEDAL: u8 = 4;

/// Seconds above which a band's second decay represents room/ring rather than a stick transient.
const ROOM_SECOND_T30_MIN: f32 = 0.15;
/// Centre frequency and sharpness of the kick beater click burst.
const KICK_CLICK_HZ: f32 = 3_200.0;
const KICK_CLICK_Q: f32 = 1.1;
const KICK_CLICK_WIDTH: f32 = 0.0035;
const KICK_CLICK_GAIN: f32 = 3.8;
/// Seconds each band of a cymbal takes to fall 30 dB between a drummer's fingers, on top of what
/// the plate loses by itself. The flesh stops the short waves at the edge first and the plate's
/// slow bending last. Set, not measured: no choke is among the captures the kit is fitted to.
const GRIP_T30: [f32; BANDS] = [0.16, 0.15, 0.13, 0.11, 0.09, 0.07, 0.055, 0.045, 0.04];
/// How far velocity moves the beater hardness of a membrane, around a velocity of 0.75.
const VELOCITY_HARDNESS: f32 = 0.5;
/// How far each line of a cymbal varies from one strike to the next, in decibels.
const LINE_JITTER_DB: f32 = 1.5;
/// How much faster than velocity a membrane's diffuse field grows, per octave above 250 Hz.
const FIELD_VELOCITY_TILT: f32 = 0.3;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pad {
    Kick,
    Snare,
    ClosedHat,
    OpenHat,
    Crash,
    Ride,
    Tom,
}

impl Pad {
    const ALL: [Self; PAD_COUNT] = [
        Self::Kick,
        Self::Snare,
        Self::ClosedHat,
        Self::OpenHat,
        Self::Crash,
        Self::Ride,
        Self::Tom,
    ];

    fn at_key(key: u8) -> Option<Self> {
        Some(match key {
            35 | 36 => Self::Kick,
            37..=40 => Self::Snare,
            42 | 44 => Self::ClosedHat,
            46 => Self::OpenHat,
            49 | 52 | 55 | 57 => Self::Crash,
            51 | 53 | 59 => Self::Ride,
            41 | 43 | 45 | 47 | 48 | 50 => Self::Tom,
            _ => return None,
        })
    }

    fn is_hat(self) -> bool {
        matches!(self, Self::ClosedHat | Self::OpenHat)
    }

    /// The plate a hand stops when it takes hold of the cymbal `key` plays, by the lowest key
    /// that strikes it: the ride's bow, bell and edge are one cymbal, each crash is its own.
    /// A hi-hat is stopped by its other half, and a drum by nothing.
    fn plate(key: u8) -> Option<u8> {
        match Self::at_key(key)? {
            Self::Crash => Some(key),
            Self::Ride => Some(51),
            _ => None,
        }
    }

    fn geometry(self) -> MotionGeometry {
        if self.is_metal() {
            MotionGeometry::Plate
        } else {
            MotionGeometry::Membrane
        }
    }

    fn is_metal(self) -> bool {
        matches!(
            self,
            Self::ClosedHat | Self::OpenHat | Self::Crash | Self::Ride
        )
    }

    fn profile(self) -> Profile {
        match self {
            Self::Kick => Profile {
                tone: 42.0,
                body: 0.95,
                glide: 0.30,
            },
            Self::Snare => Profile {
                tone: 190.0,
                body: 0.9,
                glide: 0.04,
            },
            Self::ClosedHat | Self::OpenHat => Profile {
                tone: 7_200.0,
                body: 0.2,
                glide: 0.0,
            },
            Self::Crash => Profile {
                tone: 900.0,
                body: 0.15,
                glide: 0.0,
            },
            Self::Ride => Profile {
                tone: 2_650.0,
                body: 0.65,
                glide: 0.0,
            },
            Self::Tom => Profile {
                tone: 103.0,
                body: 0.85,
                glide: 0.12,
            },
        }
    }

    /// The pad's measured bands; a tom's lie between the low and the high tom's.
    fn acoustics(self, pitch: u8) -> Acoustics {
        match self {
            Self::Kick => acoustics::KICK,
            Self::Snare => acoustics::SNARE,
            Self::ClosedHat => acoustics::CLOSEDHAT,
            Self::OpenHat => acoustics::OPENHAT,
            Self::Crash => acoustics::CRASH,
            Self::Ride => acoustics::RIDE,
            Self::Tom => {
                let (low, high) = (acoustics::TOMLOW, acoustics::TOMHIGH);
                let at = tom_register(pitch);
                // Decay times mix as ratios, levels as decibels.
                let mix = |a: [f32; BANDS], b: [f32; BANDS]| -> [f32; BANDS] {
                    std::array::from_fn(|band| a[band] + (b[band] - a[band]) * at)
                };
                let ratio = |a: [f32; BANDS], b: [f32; BANDS]| -> [f32; BANDS] {
                    std::array::from_fn(|band| {
                        (a[band].max(1e-4).ln() * (1.0 - at) + b[band].max(1e-4).ln() * at).exp()
                    })
                };
                Acoustics {
                    t30: ratio(low.t30, high.t30),
                    bloom: mix(low.bloom, high.bloom),
                    field_db: mix(low.field_db, high.field_db),
                    second_t30: ratio(low.second_t30, high.second_t30),
                    second_db: mix(low.second_db, high.second_db),
                    // A drum head's field is all noise.
                    ..low
                }
            }
        }
    }
}

/// How much faster every loss runs at `damping` than at the factory 0.35.
fn damping_scale(damping: f32) -> f32 {
    (0.5 + damping * 2.0) / 1.2
}

/// Where a tom key sits between the low tom (41) and the high tom (50) the captures hold.
fn tom_register(pitch: u8) -> f32 {
    ((f32::from(pitch) - 41.0) / 9.0).clamp(-0.5, 1.5)
}

/// A tom's settled pitch. The captured low and high toms settle at 63 and 135 Hz, a little over
/// an octave across nine keys: a kit's toms are spread wider than the keys that name them.
fn tom_tone(pitch: u8) -> f32 {
    63.0 * (135.0_f32 / 63.0).powf(tom_register(pitch))
}

#[derive(Clone, Copy, Debug)]
struct Profile {
    /// The lowest mode, once the head has settled.
    tone: f32,
    /// Level of the modes against the diffuse field.
    body: f32,
    /// How far above `tone` a full-velocity strike starts, as a fraction: tension modulation.
    glide: f32,
}

/// The band below `hz` and how far `hz` lies towards the next octave centre.
fn band_position(hz: f32) -> (usize, f32) {
    let position = (hz.max(1.0) / BAND_HZ[0])
        .log2()
        .clamp(0.0, (BANDS - 1) as f32);
    let below = (position as usize).min(BANDS - 2);
    (below, position - below as f32)
}

/// Seconds a band takes to fall 30 dB, read at `hz` between the measured octave centres.
fn t30_at(table: &[f32; BANDS], hz: f32) -> f32 {
    let (below, fraction) = band_position(hz);
    // Interpolate the logarithm: a decay time is a ratio, not a level.
    (table[below].ln() * (1.0 - fraction) + table[below + 1].ln() * fraction).exp()
}

/// A level in decibels, read at `hz` between the measured octave centres.
fn db_at(table: &[f32; BANDS], hz: f32) -> f32 {
    let (below, fraction) = band_position(hz);
    table[below] * (1.0 - fraction) + table[below + 1] * fraction
}

/// Sharpness of each of the stick's two bandpasses: the captured burst falls 12 dB half an
/// octave either side of its centre.
const STICK_Q: f32 = 2.0;

/// A second decay this far down is no second decay at all.
const NO_SECOND_DB: f32 = -100.0;

/// Amplitude of a band's second decay against its first.
fn second_gain(db: f32) -> f32 {
    if db <= NO_SECOND_DB {
        0.0
    } else {
        db_to_gain(db)
    }
}

/// Per-sample amplitude factor of a fall of 30 dB in `seconds`.
fn t30_loss(seconds: f32, rate: f32) -> f32 {
    (-1.5 * std::f32::consts::LN_10 / (seconds.max(1e-3) * rate)).exp()
}

#[derive(Clone, Debug)]
struct Hit {
    pad: Pad,
    pitch: u8,
    profile: Profile,
    /// Attack, choke and steal ramps only; the hit's own losses decide how long it rings.
    amplitude: Adsr,
    resonators: Resonators,
    shell: Biquad,
    /// The diffuse field: snare wires, shell and beater noise, and a cymbal's unresolved modes.
    field: [Biquad; BANDS],
    field_gain: [f32; BANDS],
    field_level: [f32; BANDS],
    field_loss: [f32; BANDS],
    /// What is still to bloom in each band, falling from its depth to zero.
    bloom: [f32; BANDS],
    bloom_loss: [f32; BANDS],
    /// The second decay of each band's field: a drum's ring and room, a cymbal's stick transient.
    second_gain: [f32; BANDS],
    second_level: [f32; BANDS],
    second_loss: [f32; BANDS],
    /// Whether each band's second decay carries room/ring energy (scaled by `room`).
    second_is_room: [bool; BANDS],
    /// The share of the field a cymbal rings on as resolved modes rather than noise.
    lines: Lines,
    /// The slowest of the hit's losses: once it is 80 dB down, the hit is over.
    tail: f32,
    tail_loss: f32,
    noise_state: u32,
    clap_time: f32,
    clap_step: f32,
    /// The stick: a windowed noise burst some milliseconds after the strike, apart from the
    /// plate. Samples since the strike, where the window starts, how long it is, its filter.
    stick_clock: u32,
    stick_delay: u32,
    stick_width: u32,
    stick_gain: f32,
    stick: [Biquad; 2],
    velocity: f32,
    contact: f32,
    /// Stereo placement from drummer/overhead perspective (-1 left .. +1 right).
    pan: f32,
    /// What the key's style made of it, beyond its bands.
    voicing: Voicing,
    /// How far a contact that takes time has arrived, from zero to one, and its advance per
    /// frame. A stick has no advance: it is on the head at once and never enters this.
    onset: f32,
    onset_step: f32,
    /// A brush drawn across the head, where the key is one.
    sweep: Sweep,
    /// Whether a hand is already on the cymbal.
    gripped: bool,
}

impl Hit {
    fn prepared(
        style: KitStyle,
        pad: Pad,
        pitch: u8,
        sample_rate: f32,
        projection: &Projection,
    ) -> Self {
        let mut profile = pad.profile();
        if pad == Pad::Tom {
            profile.tone = tom_tone(pitch);
            // Looser, lower heads bend further when struck.
            profile.glide *= (0.5 - tom_register(pitch)).exp2();
        }
        let mut bands = pad.acoustics(pitch);
        let voicing = style.voice(pad, pitch, &mut profile, &mut bands);
        Self::from_profile(pad, pitch, sample_rate, projection, profile, bands, voicing)
    }

    /// Whether the hit takes the path only a brush or a mallet needs: a contact that arrives
    /// over milliseconds, a sweep, or a level of its own in its kit. Never true of a stick.
    fn is_styled(&self) -> bool {
        self.onset_step > 0.0 || self.sweep.is_prepared() || self.voicing.trim != 1.0
    }

    // Calibrated against Salamander, VCSL claps and Fischer 808 hits. See drum_variants.py.
    fn voice_alternate(pitch: u8, profile: &mut Profile, bands: &mut Acoustics) {
        // Tune the resonant body separately from the diffuse wash. Scale the field
        // before splitting its power between noise and beating pairs.
        let (tone, body, wash, length) = match pitch {
            35 => (49.0, 0.90, 0.65, 1.30),
            37 => (296.0, 0.34, 1.30, 0.39),
            39 => (1012.0, 0.018, 3.4, 0.86),
            40 => (172.0, 0.50, 2.0, 1.0),
            44 => (3100.0, 0.055, 0.86, 0.91),
            52 => (1800.0, 0.14, 1.10, 0.24),
            53 => (1687.0, 0.25, 0.90, 0.27),
            55 => (1063.0, 0.48, 0.70, 0.245),
            57 => (765.0, 0.19, 1.0, 0.70),
            59 => (310.0, 0.26, 1.0, 1.0),
            _ => (profile.tone, profile.body, 1.0_f32, 1.0),
        };
        profile.tone = tone;
        profile.body = body;
        if matches!(pitch, 37 | 39 | 40) {
            profile.glide = 0.0;
        }
        for band in 0..BANDS {
            bands.field_db[band] += 20.0 * wash.log10();
            bands.t30[band] *= length;
            bands.second_t30[band] *= length;
        }
        // Octave balance of the overhead captures, relative to the parent pad.
        match pitch {
            37 => {
                bands.field_db[6] += 4.0;
            }

            39 => {
                bands.field_db[3] += 6.0;
                bands.field_db[4] += 17.0;
                for t in &mut bands.second_t30 {
                    *t *= 0.68;
                }
                bands.field_db[6] -= 2.0;
                bands.field_db[7] += 3.0;
            }
            40 => {
                // Gated noise has no acoustic room return.
                bands.second_db = [-120.0; BANDS];
                bands.t30 = [0.121; BANDS];
                bands.field_db[3] -= 12.0;
                bands.field_db[5] -= 6.0;
                bands.field_db[6] += 3.0;
                bands.field_db[7] += 10.0;
            }
            44 => {
                bands.field_db[2] += 4.0;
                bands.second_db = [-34.0; BANDS];
                bands.second_t30 = [0.58; BANDS];
                bands.bloom[6..].fill(0.005);
            }
            52 | 55 => {
                bands.field_db[3] -= 18.0;
                bands.field_db[4] = if pitch == 55 { 8.0 } else { -2.0 };
                bands.stick_db -= 14.0;
                if pitch == 52 {
                    // The bright wash dies quickly but the room still rings at two seconds.
                    bands.second_db = [-24.0; BANDS];
                    bands.second_t30 = [1.75; BANDS];
                } else {
                    bands.stick_delay *= 0.5;
                    bands.stick_db -= 12.0;
                }
            }
            53 | 59 => {
                bands.field_db[5] = 0.0;
                bands.field_db[6] += 4.0;
                bands.field_db[7] -= 5.0;
                bands.field_db[8] -= 5.0;
                if pitch == 59 {
                    bands.field_db[2] += 9.0;
                    bands.field_db[4] += 3.0;
                }
                if pitch == 53 {
                    bands.t30[3] *= 2.25;
                    bands.t30[4] *= 1.7;
                    bands.field_db[3] -= 5.0;
                    bands.field_db[4] -= 6.0;
                    bands.field_db[6] += 2.0;
                    bands.second_t30 = [0.055; BANDS];
                    bands.second_db[6] += 6.0;
                    bands.second_db[7] += 5.0;
                }
            }

            _ => {}
        }
    }

    fn from_profile(
        pad: Pad,
        pitch: u8,
        sample_rate: f32,
        projection: &Projection,
        profile: Profile,
        bands: Acoustics,
        voicing: Voicing,
    ) -> Self {
        let mut amplitude = Adsr::new();
        amplitude.set_sample_rate(sample_rate);
        amplitude.set_adsr(0.001, 0.0, 1.0, 0.002);
        // White noise of a fixed variance spreads thinner per hertz at a higher rate.
        let density = (sample_rate / 48_000.0).sqrt();
        let audible = |band: usize| BAND_HZ[band] < sample_rate * 0.45;
        let longest = (0..BANDS)
            .map(|band| {
                if second_gain(bands.second_db[band]) > 0.0 {
                    bands.t30[band].max(bands.second_t30[band])
                } else {
                    bands.t30[band]
                }
            })
            .fold(0.0, f32::max);
        let field_gain: [f32; BANDS] = std::array::from_fn(|band| {
            if audible(band) {
                db_to_gain(bands.field_db[band]) * density
            } else {
                0.0
            }
        });
        // What the band's noise would carry: uniform noise of variance 1/3 through a bandpass
        // of Q sqrt(2), whose noise bandwidth is pi/2 times f/Q. The lines take their share of it.
        let line_power: [f32; BANDS] = std::array::from_fn(|band| {
            let bandwidth = std::f32::consts::FRAC_PI_2 * BAND_HZ[band] / std::f32::consts::SQRT_2;
            bands.line_share[band] * field_gain[band].powi(2) / 3.0 * 2.0 * bandwidth / sample_rate
        });
        let lines = Lines::prepared(
            sample_rate,
            &bands.lines,
            &line_power,
            bands.line_spread_db,
            voicing.split_hz,
            |hz| t30_at(&bands.t30, hz),
            (pad as u32 + 1).wrapping_mul(0x9e37_79b9) ^ voicing.line_seed,
        );
        let mode_t30 = |hz| t30_at(&bands.t30, hz);
        let mode_second = |hz| {
            let (below, _) = band_position(hz);
            // Between a band with a second decay and one without, the one that has it.
            let db = if bands.second_db[below] <= NO_SECOND_DB {
                bands.second_db[below + 1]
            } else if bands.second_db[below + 1] <= NO_SECOND_DB {
                bands.second_db[below]
            } else {
                db_at(&bands.second_db, hz)
            };
            (t30_at(&bands.second_t30, hz), second_gain(db))
        };
        Self {
            pad,
            pitch,
            profile,
            amplitude,
            resonators: match voicing.body {
                Body::Circuits => Resonators::electronic_snare(sample_rate, profile.tone),
                Body::Kettle => {
                    Resonators::kettle(projection, sample_rate, profile.tone, mode_t30, mode_second)
                }
                Body::Modes => Resonators::prepared(
                    projection,
                    sample_rate,
                    profile.tone,
                    mode_t30,
                    mode_second,
                ),
            },
            shell: Biquad::new(BiquadCoefficients::bandpass(
                sample_rate as f64,
                (profile.tone * 0.8).min(sample_rate * 0.4),
                0.9,
            )),
            field: std::array::from_fn(|band| {
                Biquad::new(if audible(band) {
                    BiquadCoefficients::bandpass(
                        f64::from(sample_rate),
                        BAND_HZ[band],
                        std::f32::consts::SQRT_2,
                    )
                } else {
                    BiquadCoefficients::identity()
                })
            }),
            field_gain: std::array::from_fn(|band| {
                if lines.carries(band) {
                    field_gain[band] * (1.0 - bands.line_share[band].clamp(0.0, 1.0)).sqrt()
                } else {
                    field_gain[band]
                }
            }),
            field_level: [1.0; BANDS],
            second_gain: std::array::from_fn(|band| {
                field_gain[band] * second_gain(bands.second_db[band])
            }),
            second_level: [1.0; BANDS],
            second_loss: std::array::from_fn(|band| t30_loss(bands.second_t30[band], sample_rate)),
            second_is_room: std::array::from_fn(|band| {
                second_gain(bands.second_db[band]) > 0.0
                    && bands.second_t30[band] >= ROOM_SECOND_T30_MIN
            }),
            field_loss: std::array::from_fn(|band| t30_loss(bands.t30[band], sample_rate)),
            bloom: bands.bloom_depth,
            bloom_loss: std::array::from_fn(|band| {
                let rise = bands.bloom[band];
                if rise > 0.0 {
                    (-1.0 / (rise * sample_rate)).exp()
                } else {
                    0.0
                }
            }),
            lines,
            tail: 1.0,
            tail_loss: t30_loss(longest, sample_rate),
            noise_state: 1,
            clap_time: 0.0,
            clap_step: 1000.0 / sample_rate,
            velocity: 0.0,
            contact: 0.6,
            pan: 0.0,
            stick_clock: 0,
            stick_delay: (bands.stick_delay * sample_rate) as u32,
            stick_width: (bands.stick_width * sample_rate).max(1.0) as u32,
            stick_gain: if bands.stick_db <= NO_SECOND_DB || bands.stick_hz >= sample_rate * 0.45 {
                0.0
            } else {
                // White noise of a fixed variance spreads thinner per hertz at a higher rate.
                db_to_gain(bands.stick_db) * density
            },
            stick: std::array::from_fn(|_| {
                Biquad::new(BiquadCoefficients::bandpass(
                    f64::from(sample_rate),
                    bands.stick_hz.min(sample_rate * 0.4),
                    voicing.burst_q,
                ))
            }),
            voicing,
            onset: 1.0,
            onset_step: 0.0,
            sweep: if voicing.sweep {
                Sweep::prepared(sample_rate, profile.tone)
            } else {
                Sweep::none()
            },
            gripped: false,
        }
    }

    ///Mean level of the diffuse field, for the motion display.
    fn field_energy(&self) -> f32 {
        self.field_level
            .iter()
            .zip(&self.bloom)
            .map(|(level, bloom)| level * (1.0 - bloom))
            .sum::<f32>()
            / BANDS as f32
    }

    /// Absorbs part of an already ringing plate's energy continuously when the stick strikes the
    /// same cymbal again or the foot closes the hi-hat pedal, preventing wash buildup without clicks.
    fn absorb_contact(&mut self, extra_exponent: f32, extra_t30: f32, rate: f32) {
        let power = 1.0 + extra_exponent.max(0.0);
        for band in 0..BANDS {
            self.field_loss[band] = self.field_loss[band].powf(power);
            self.second_loss[band] = self.second_loss[band].powf(power);
        }
        self.tail_loss = self.tail_loss.powf(power);
        self.lines.dampen(extra_exponent);
        self.resonators.dampen(extra_t30, rate);
    }

    /// Closes a hand on a ringing cymbal. Every band dies at the rate the fingers take it, from
    /// where it is, so the wash is stopped rather than cut.
    fn grip(&mut self, rate: f32) {
        if std::mem::replace(&mut self.gripped, true) {
            return;
        }
        for (band, &t30) in GRIP_T30.iter().enumerate() {
            let loss = t30_loss(t30, rate);
            self.field_loss[band] *= loss;
            self.second_loss[band] *= loss;
        }
        self.tail_loss *= t30_loss(GRIP_T30[0], rate);
        self.lines.grip(&GRIP_T30, rate);
        self.resonators.dampen(GRIP_T30[3], rate);
    }

    fn next_stereo(&mut self) -> (f32, f32) {
        if !self.amplitude.is_active() {
            return (0.0, 0.0);
        }
        let body = self.resonators.next();
        let body = if self.pad.is_metal() {
            body
        } else {
            // A lossy cavity takes its excitation from the moving head, not a second oscillator.
            body + self.shell.process_sample(body) * 0.18
        };
        self.noise_state ^= self.noise_state << 13;
        self.noise_state ^= self.noise_state >> 17;
        self.noise_state ^= self.noise_state << 5;
        let noise = (self.noise_state >> 8) as f32 / 8_388_608.0 - 1.0;
        // Head motion drives intermittent wire contact. Keep a diffuse floor
        // so the wires ring freely once the head has settled.
        let free = noise;
        let noise = match self.voicing.texture {
            Texture::Wires => noise * (0.78 + 0.68 * (body.abs() * self.velocity * 2.5).min(1.0)),
            Texture::Clap => {
                // Staggered palm contacts followed by a diffuse room tail.
                let ms = self.clap_time;
                self.clap_time += self.clap_step;
                let pulse = |at: f32| (1.0 - (ms - at).abs() / 6.0).max(0.0);
                noise
                    * (0.48
                        + 0.12 * pulse(4.0)
                        + 0.92 * pulse(19.0)
                        + 0.82 * pulse(27.0)
                        + 3.1 * pulse(52.0))
            }
            Texture::Plain => noise,
        };
        let styled = self.is_styled();
        // The contact itself, where it is heard apart from the vibration it starts.
        let mut contact = 0.0;
        let mut field = 0.0;
        let mut width_field = 0.0;
        let metal = self.pad.is_metal();
        for band in 0..BANDS {
            let gain = self.field_gain[band];
            let second = self.second_gain[band];
            if gain == 0.0 && second == 0.0 {
                continue;
            }
            self.field_level[band] *= self.field_loss[band];
            self.bloom[band] *= self.bloom_loss[band];
            self.second_level[band] *= self.second_loss[band];
            let drive = noise
                * (gain * self.field_level[band] * (1.0 - self.bloom[band])
                    + second * self.second_level[band]);
            let band_out = self.field[band].process_sample(drive);
            field += band_out;
            if metal {
                // Alternating bands lean gently left/right so cymbals have natural stereo shimmer
                // while summing cleanly back to mono.
                let lean = if band.is_multiple_of(2) { -0.22 } else { 0.22 };
                width_field += band_out * lean;
            }
        }
        if self.stick_gain > 0.0 {
            let since = self.stick_clock.wrapping_sub(self.stick_delay);
            let window = if self.stick_clock >= self.stick_delay && since < self.stick_width {
                (std::f32::consts::PI * since as f32 / self.stick_width as f32)
                    .sin()
                    .powi(2)
            } else {
                0.0
            };
            // Kept running after the window so the filter rings down rather than stops.
            let burst = self.stick[0].process_sample(noise * self.stick_gain * window);
            let burst = self.stick[1].process_sample(burst);
            if styled {
                contact = burst;
            } else {
                field += burst;
            }
            self.stick_clock = self.stick_clock.saturating_add(1);
        }
        if !self.lines.is_empty() {
            let blooming = std::array::from_fn(|band| 1.0 - self.bloom[band]);
            field += self.lines.next(&blooming);
        }
        self.tail *= self.tail_loss;
        // Once: a ramp restarted every sample shrinks geometrically and never reaches zero.
        // A stroke still crossing the head is not over, however short the controls made its ring.
        if self.tail < SILENCE_LEVEL && !self.amplitude.is_releasing() && self.sweep.is_done() {
            self.amplitude.kill();
        }
        let env = self.amplitude.process() * self.velocity;
        let mut mono = (body * self.profile.body + field) * env;
        let mut side = width_field * env;
        if styled {
            // What the contact set ringing arrives as the contact does; the bristles, the
            // rush of air or the sweep is the contact, and is there from the start.
            let arrived = self.onset * self.onset * (3.0 - 2.0 * self.onset);
            self.onset = (self.onset + self.onset_step).min(1.0);
            let (swept, travel) = self.sweep.next(free);
            mono = (mono * arrived + (contact + swept) * env) * self.voicing.trim;
            side = (side * arrived + travel * env) * self.voicing.trim;
        }
        let norm = 1.0 / (1.0 + self.pan * self.pan).sqrt();
        (
            mono * (1.0 - self.pan) * norm - side,
            mono * (1.0 + self.pan) * norm + side,
        )
    }
}

#[derive(Clone, Debug)]
struct KitVoice {
    current: Hit,
    // A stolen hit retains its modal state and filters during the envelope's de-click ramp.
    retiring: Hit,
}

/// A sample-free physical kit with struck membranes, snappy wires and bending metal plates.
///
/// General MIDI percussion keys select pads; unassigned keys are silent. Every pad shares the
/// voice pool, and either hat closes previous hats without cutting kicks, snares or cymbals.
/// Hits ring through note-off, except that with `cymbal_choke` on, letting go of a crash or ride
/// key closes a hand on that cymbal. All-sound-off fades them using the common ADSR de-click ramp.
///
/// All filters and envelopes are prepared off the audio thread. Starting a hit copies a fixed
/// prepared voice; processing, choking, stealing and reset allocate nothing and take no locks.
///
/// `kit_mode` chooses what the keys play. *Stick* is the drum set. *Brush* is the same set
/// under fanned wire brushes, where keys 38, 39 and 40 are General MIDI's brush tap, slap and
/// swirl. *Orchestra* is the percussion section: a concert bass drum on 35 and 36, a concert
/// snare on 38 and 40, castanets on 39, hand cymbals on 49 and 57, a suspended cymbal under
/// mallets on 55, and a kettledrum tuned to its own key where each tom was. Every key the style
/// does not name plays what it does under sticks, and a hit already ringing keeps the style it
/// was struck in. All three are prepared together, so the choice costs nothing to change.
#[derive(Clone, Debug)]
pub struct DrumKit {
    params: ParamBank,
    /// The prepared hits of each style, in [`KitStyle`]'s order, each sorted by key.
    templates: [Vec<Hit>; KitStyle::COUNT],
    projections: Vec<Projection>,
    voices: Vec<KitVoice>,
    allocator: VoiceAllocator,
    strike: u32,
    gain: f32,
    rate: f32,
    motion: MotionCapture,
    motion_frames: usize,
    /// Where on the head a frontend touched, from the centre out, waiting for its strike.
    touch: Option<f32>,
    /// Continuous hi-hat pedal closure from CC 4 (`0.0` = open, `1.0` = tightly closed), or `None`
    /// when no pedal controller has been sent so standard GM keys 42/44/46 retain exact defaults.
    hat_pedal: Option<f32>,
    pad_audio: [[Vec<f32>; PAD_COUNT]; 2],
    radiation: [[[Biquad; 12]; PAD_COUNT]; 2],
    radiation_kill: [usize; PAD_COUNT],
}

impl Default for DrumKit {
    fn default() -> Self {
        Self::new()
    }
}

impl DrumKit {
    /// Stable plugin id stored in project files.
    pub const ID: &'static str = "auris.synth.drumkit";

    /// A kit with its default pad balance and a six-decibel output attenuation.
    pub fn new() -> Self {
        let params = ParamBank::new(vec![
            ParamDescriptor::decibels(P_LEVEL, "level", "Level", -60.0, 6.0, -1.6),
            ParamDescriptor::percent(P_HARDNESS, "hardness", "Beater hardness", 0.65),
            ParamDescriptor::percent(P_POSITION, "position", "Strike position", 0.6),
            ParamDescriptor::percent(P_DAMPING, "damping", "Damping", 0.35),
            ParamDescriptor::new(P_DECAY, "decay", "Resonance decay", 0.25, 2.0, 1.0)
                .with_unit(ParamUnit::Percent),
            ParamDescriptor::new(
                P_CYMBAL_DECAY,
                "cymbal_decay",
                "Cymbal Decay",
                0.2,
                2.0,
                1.0,
            )
            .with_unit(ParamUnit::Percent),
            ParamDescriptor::decibels(
                P_CYMBAL_LEVEL,
                "cymbal_level",
                "Cymbal Level",
                -12.0,
                6.0,
                0.0,
            ),
            ParamDescriptor::new(P_KICK_TUNE, "kick_tune", "Kick Tune", -6.0, 12.0, 0.0)
                .with_unit(ParamUnit::Semitones),
            ParamDescriptor::new(P_KICK_DECAY, "kick_decay", "Kick Decay", 0.25, 2.0, 1.0)
                .with_unit(ParamUnit::Percent),
            ParamDescriptor::percent(P_KICK_CLICK, "kick_click", "Kick Click", 0.0),
            ParamDescriptor::new(P_SNARE_TUNE, "snare_tune", "Snare Tone", -6.0, 12.0, 0.0)
                .with_unit(ParamUnit::Semitones),
            ParamDescriptor::new(P_SNARE_WIRES, "snare_wires", "Snare Snap", 0.0, 2.0, 1.0)
                .with_unit(ParamUnit::Percent),
            ParamDescriptor::new(P_ROOM, "room", "Room", 0.0, 1.5, 1.0)
                .with_unit(ParamUnit::Percent),
            ParamDescriptor::percent(P_DRIVE, "drive", "Drive", 0.0),
            ParamDescriptor::new(P_TOM_TUNE, "tom_tune", "Tom Tune", -6.0, 10.0, 0.0)
                .with_unit(ParamUnit::Semitones),
            ParamDescriptor::new(P_TOM_DECAY, "tom_decay", "Tom Decay", 0.25, 2.0, 1.0)
                .with_unit(ParamUnit::Percent),
            // Last, so that no parameter a project already stores by index moves.
            ParamDescriptor::new(P_KIT_MODE, "kit_mode", "Kit Style", 0.0, 2.0, 0.0)
                .with_choices(KIT_STYLES)
                .with_description(
                    "Stick plays the standard drum kit, Brush excites coated heads and cymbals \
                     with fanned wire bristles and snare sweeps, Orchestra voices a concert bass \
                     drum, concert snare, hand piatti and timpani-tuned toms.",
                ),
            ParamDescriptor::toggle(P_CYMBAL_CHOKE, "cymbal_choke", "Cymbal Choke", false)
                .with_description(
                    "Lets a crash or ride ring only as long as its note: the end of the note is \
                     a hand closing on the cymbal. Off, every hit rings out whatever its length.",
                ),
        ]);
        let gain = db_to_gain(params.at(P_LEVEL));
        Self {
            params,
            templates: std::array::from_fn(|_| Vec::new()),
            projections: Vec::new(),
            voices: Vec::new(),
            allocator: VoiceAllocator::new(),
            strike: 0,
            gain,
            rate: 48_000.0,
            motion: MotionCapture::default(),
            motion_frames: 0,
            touch: None,
            hat_pedal: None,
            pad_audio: std::array::from_fn(|_| std::array::from_fn(|_| Vec::new())),
            radiation: std::array::from_fn(|_| {
                std::array::from_fn(|_| std::array::from_fn(|_| Biquad::default()))
            }),
            radiation_kill: [0; PAD_COUNT],
        }
    }

    /// The kit the keys play now.
    fn style(&self) -> KitStyle {
        KitStyle::from_param(self.params.at(P_KIT_MODE))
    }

    /// The output gain: the level control, trimmed so every style is as loud as the sticks.
    fn output_gain(&self) -> f32 {
        let gain = db_to_gain(self.params.at(P_LEVEL));
        match self.style() {
            KitStyle::Stick => gain,
            style => gain * style.trim(),
        }
    }

    /// Overhead stereo placement (-1 left .. +1 right) for a pad and MIDI key.
    fn pad_pan(pad: Pad, pitch: u8) -> f32 {
        match pad {
            Pad::Kick => 0.0,
            Pad::Snare => -0.10,
            Pad::ClosedHat | Pad::OpenHat => -0.38,
            Pad::Tom => 0.38 - 0.68 * tom_register(pitch).clamp(0.0, 1.0),
            Pad::Crash => {
                if matches!(pitch, 52 | 57) {
                    0.45
                } else {
                    -0.45
                }
            }
            Pad::Ride => 0.40,
        }
    }

    fn note_on(&mut self, pitch: u8, velocity: f32) {
        let Some(pad) = Pad::at_key(pitch) else {
            return;
        };
        let velocity = finite_or(velocity, 0.0).clamp(0.0, 1.0);
        if velocity <= 0.0 {
            return;
        }
        self.radiation_kill[pad as usize] = 0;
        let style = self.style();
        let templates = &self.templates[style as usize];
        let Ok(index) = templates.binary_search_by_key(&pitch, |hit| hit.pitch) else {
            return;
        };
        let template = &templates[index];
        let voicing = template.voicing;
        if pad.is_hat() {
            for voice in &mut self.voices {
                for hit in [&mut voice.current, &mut voice.retiring] {
                    if hit.pad.is_hat() {
                        hit.amplitude.kill();
                    }
                }
            }
        } else if matches!(pad, Pad::Crash | Pad::Ride) || voicing.absorbs {
            // When a stick lands again on an already vibrating cymbal, physical contact absorbs
            // part of the previous wash so eighth-note riding does not pile up unbounded energy.
            // A mallet does the same to a concert bass drum or a kettledrum, which is one head
            // however many times it is struck.
            let extra = 0.75 + 0.65 * velocity;
            let extra_t30 = 0.45 - 0.20 * velocity;
            for voice in &mut self.voices {
                if voice.current.amplitude.is_active() && voice.current.pitch == pitch {
                    voice.current.absorb_contact(extra, extra_t30, self.rate);
                }
            }
        }
        let Some(assignment) = self.allocator.note_on(pitch, velocity) else {
            return;
        };
        let Some(voice) = self.voices.get_mut(assignment.index) else {
            return;
        };
        voice.retiring = voice.current.clone();
        voice.retiring.amplitude.kill();
        voice.current = template.clone();
        self.strike = self.strike.wrapping_add(1);
        voice.current.noise_state = self.strike.wrapping_mul(0x9e37_79b9) | 1;
        voice.current.velocity = velocity;
        voice.current.pitch = pitch;
        voice.current.pan = Self::pad_pan(pad, pitch);
        let calibrated = calibration::profile(pad);
        let membrane = !pad.is_metal();
        let mut rng = Rng(voice.current.noise_state ^ 0x5bd1_e995);
        if pitch == 39 {
            voice.current.clap_step *= 0.94 + 0.12 * rng.uniform();
        }
        // Alternating-hand micro-variation breaks machine-gun uniformity on rolls while staying
        // completely deterministic across resets and block sizes.
        let hand = if self.strike.is_multiple_of(2) {
            1.0
        } else {
            -1.0
        };
        let (pos_jitter, hard_jitter) = match pad {
            Pad::Snare | Pad::Tom | Pad::ClosedHat | Pad::OpenHat => (
                0.025 * hand + 0.015 * (2.0 * rng.uniform() - 1.0),
                0.03 * hand + 0.015 * (2.0 * rng.uniform() - 1.0),
            ),
            _ => (0.0, 0.0),
        };
        // A harder blow flattens the felt or the stick tip for less time: the head or plate is
        // struck by a harder beater, and its upper modes and high-frequency wash grow faster.
        let blow = if membrane {
            VELOCITY_HARDNESS * (velocity - 0.75)
        } else {
            0.35 * (velocity - 0.75)
        };
        let (tip, radius) = (voicing.tip, voicing.radius);
        let hardness =
            (tip + self.params.at(P_HARDNESS) - 0.65 + calibrated.hardness + blow + hard_jitter)
                .clamp(0.0, 1.0);
        let position = match self.touch.take() {
            // A touch says where the stick landed; the calibration only says where it usually does.
            Some(at) => finite_or(at, 0.5).clamp(0.0, 0.95),
            None => (radius + self.params.at(P_POSITION) - 0.6 + calibrated.position + pos_jitter)
                .clamp(0.0, 1.0),
        };
        let damping = (self.params.at(P_DAMPING) - 0.35 + calibrated.damping).clamp(0.0, 1.0);
        voice.current.contact = position;
        let hat_factor = match (pad, self.hat_pedal) {
            (Pad::ClosedHat, Some(pedal)) if pitch != 44 => {
                // Lifting the hi-hat pedal opens a closed-hat key continuously toward half/full open.
                let openness = (1.0 - pedal).clamp(0.0, 1.0);
                1.0 + 3.6 * openness * openness
            }
            (Pad::OpenHat, Some(pedal)) => {
                // Pressing the pedal tightens an open-hat strike down toward a closed chick.
                let openness = (1.0 - pedal).clamp(0.0, 1.0);
                0.15 + 0.85 * openness * openness
            }
            _ => 1.0,
        };
        let pad_decay = if pad.is_metal() {
            self.params.at(P_CYMBAL_DECAY) * hat_factor
        } else if pad == Pad::Kick {
            self.params.at(P_KICK_DECAY)
        } else if pad == Pad::Tom {
            self.params.at(P_TOM_DECAY)
        } else {
            1.0
        };
        let decay = self.params.at(P_DECAY) * calibrated.decay * pad_decay;
        // Every loss shortens with damping and lengthens with decay; neither moves a pitch.
        let exponent = damping_scale(damping) / decay;
        let room = self.params.at(P_ROOM);
        let snare_wires = self.params.at(P_SNARE_WIRES);
        let kick_click = self.params.at(P_KICK_CLICK);
        let bloom_exponent = if pad.is_metal() && pad_decay < 1.0 {
            pad_decay.clamp(0.2, 1.0).powf(-0.75)
        } else {
            1.0
        };
        let hit = &mut voice.current;
        for band in 0..BANDS {
            hit.field_loss[band] = hit.field_loss[band].powf(exponent);
            hit.second_loss[band] = hit.second_loss[band].powf(exponent);
            if bloom_exponent != 1.0 && hit.bloom_loss[band] > 0.0 {
                hit.bloom_loss[band] = hit.bloom_loss[band].powf(bloom_exponent);
            }
            if hit.second_is_room[band] && (room - 1.0).abs() > 1e-6 {
                hit.second_gain[band] *= room;
            }
            if membrane {
                let octaves = (BAND_HZ[band] / 250.0).log2().clamp(0.0, 5.0);
                hit.field_gain[band] *= velocity.powf(FIELD_VELOCITY_TILT * octaves);
                if voicing.wired && band >= 4 {
                    hit.field_gain[band] *= snare_wires;
                }
            } else {
                // Soft cymbal hits stay dark and tip-focused; loud strikes open the upper wash,
                // anchored around velocity 0.8 so reference tuning and role spectra hold steady.
                let octaves = (BAND_HZ[band] / 1_000.0).log2().clamp(0.0, 4.0);
                hit.field_gain[band] *= (velocity / 0.8).max(0.1).powf(0.28 * octaves);
            }
        }
        let semitones = match pad {
            Pad::Kick => self.params.at(P_KICK_TUNE),
            Pad::Snare if voicing.tuned => self.params.at(P_SNARE_TUNE),
            Pad::Tom => self.params.at(P_TOM_TUNE),
            _ => 0.0,
        };
        let onset = voicing.onset_seconds(velocity);
        if onset > 0.0 {
            hit.onset = 0.0;
            hit.onset_step = 1.0 / (onset * self.rate).max(1.0);
            if voicing.burst_span > 0.0 {
                // The bristles, or the air between two plates, are heard for as long as the
                // contact takes and a little after.
                hit.stick_width = (onset * voicing.burst_span * self.rate).max(1.0) as u32;
            }
        }
        if hit.sweep.is_prepared() {
            // Alternate strokes cross the head in opposite directions, as a hand circling does.
            hit.sweep.start(velocity, self.rate, hand, &mut rng);
        }
        if semitones.abs() > 1e-6 {
            let ratio = (semitones / 12.0).exp2();
            hit.resonators.retune(ratio, self.rate);
            if hit.sweep.is_prepared() {
                hit.sweep.retune(ratio, self.rate);
            }
            let shell_hz = (hit.profile.tone * ratio * 0.8).clamp(20.0, self.rate * 0.4);
            hit.shell.set_coefficients(BiquadCoefficients::bandpass(
                f64::from(self.rate),
                shell_hz,
                0.9,
            ));
        }
        if membrane && (room - 1.0).abs() > 1e-6 {
            hit.resonators.scale_second(room);
        }
        let click = style.click();
        if pad == Pad::Kick && kick_click > 0.0 && click.hz < self.rate * 0.45 {
            let density = (self.rate / 48_000.0).sqrt();
            hit.stick_delay = 0;
            hit.stick_width = (click.width * self.rate).max(1.0) as u32;
            hit.stick_gain = kick_click * click.gain * density * (0.6 + 0.4 * velocity);
            let coeffs = BiquadCoefficients::bandpass(
                f64::from(self.rate),
                click.hz.min(self.rate * 0.4),
                KICK_CLICK_Q,
            );
            for filter in &mut hit.stick {
                filter.set_coefficients(coeffs);
                filter.reset();
            }
        }
        hit.tail_loss = hit.tail_loss.powf(exponent);
        hit.lines.strike(exponent, LINE_JITTER_DB, &mut rng);
        let click_glide = if pad == Pad::Kick {
            1.0 + 0.65 * kick_click
        } else {
            1.0
        };
        let glide = hit.profile.glide * click_glide * velocity * velocity;
        hit.resonators
            .strike(hardness, position, damping_scale(damping), decay, glide);
        if pad == Pad::Ride && pitch != 53 {
            voice.current.resonators.soften_ride_strike();
        }
        voice.current.amplitude.trigger();
    }

    /// Takes hold of the cymbal `key` plays, unless another key is still holding it open.
    fn choke(&mut self, key: u8) {
        let Some(plate) = Pad::plate(key) else {
            return;
        };
        let same = |pitch: u8| Pad::plate(pitch) == Some(plate);
        if self
            .allocator
            .slots()
            .iter()
            .any(|slot| slot.state == VoiceState::Held && same(slot.pitch))
        {
            return;
        }
        for voice in &mut self.voices {
            if voice.current.amplitude.is_active() && same(voice.current.pitch) {
                voice.current.grip(self.rate);
            }
        }
    }

    fn publish_motion(&mut self) {
        let mut frame = MotionFrame {
            geometry: MotionGeometry::Membrane,
            expression: 1.0,
            ..Default::default()
        };
        let mut selected: [Option<usize>; MOTION_VOICES] = [None; MOTION_VOICES];
        for (index, voice) in self.voices.iter().enumerate() {
            if !voice.current.amplitude.is_active() {
                continue;
            }
            frame.active += 1;
            for rank in 0..MOTION_VOICES {
                if selected[rank].is_none_or(|previous| {
                    self.allocator.slots()[previous].age < self.allocator.slots()[index].age
                }) {
                    selected[rank..].rotate_right(1);
                    selected[rank] = Some(index);
                    break;
                }
            }
        }
        for (observed, index) in frame.voices.iter_mut().zip(selected) {
            let Some(index) = index else {
                break;
            };
            let hit = &self.voices[index].current;
            observed.geometry = Some(hit.pad.geometry());
            observed.pitch = f32::from(hit.pitch);
            observed.level = hit.amplitude.level() * hit.velocity;
            observed.contact = hit.contact;
            observed.excitation = hit.field_energy() * observed.level;
            self.projections[usize::from(hit.pad.is_metal())].observe(
                &hit.resonators,
                observed.level,
                observed,
            );
        }
        self.motion.publish(&frame);
    }
}

impl Parameterized for DrumKit {
    fn parameters(&self) -> &[ParamDescriptor] {
        self.params.descriptors()
    }

    fn param(&self, id: ParamId) -> f32 {
        self.params.get(id)
    }

    fn set_param(&mut self, id: ParamId, value: f32) {
        if self.params.set(id, value) {
            self.gain = self.output_gain();
        }
    }
}

impl SegmentRenderer for DrumKit {
    fn handle_event(&mut self, event: &NoteEvent) {
        match *event {
            NoteEvent::NoteOn {
                key: pitch,
                velocity,
                ..
            } => self.note_on(pitch, velocity),
            NoteEvent::NoteOff { key: pitch, .. } => {
                self.allocator.note_off(pitch);
                if self.params.at(P_CYMBAL_CHOKE) >= 0.5 {
                    self.choke(pitch);
                }
            }
            NoteEvent::AllNotesOff { .. } => {
                self.allocator.release_all();
            }
            NoteEvent::AllSoundOff { .. } => {
                self.allocator.release_all();
                self.radiation_kill
                    .fill((self.rate * 0.002).ceil() as usize);
                for voice in &mut self.voices {
                    voice.current.amplitude.kill();
                    voice.retiring.amplitude.kill();
                }
            }
            NoteEvent::Controller {
                number: TOUCH_CONTROLLER,
                value,
                ..
            } => self.touch = Some(value),
            NoteEvent::Controller {
                number: CC_HAT_PEDAL,
                value,
                ..
            } => {
                let pedal = finite_or(value, 0.0).clamp(0.0, 1.0);
                self.hat_pedal = Some(pedal);
                if pedal > 0.35 {
                    let squeeze = (pedal - 0.35) / 0.65;
                    let extra = 2.5 * squeeze * squeeze;
                    let extra_t30 = (0.18 - 0.14 * squeeze).max(0.03);
                    for voice in &mut self.voices {
                        if voice.current.amplitude.is_active() && voice.current.pad.is_hat() {
                            voice.current.absorb_contact(extra, extra_t30, self.rate);
                        }
                    }
                }
            }
            NoteEvent::PitchBend { .. } | NoteEvent::Controller { .. } => {}
        }
    }

    fn render_segment(&mut self, out: &mut AudioBuffer, start: usize, end: usize) {
        let channels = out.channel_count();
        if channels == 0 || end > out.frame_count() {
            return;
        }
        for channel in out.channels_mut() {
            if let Some(dst) = channel.get_mut(start..end) {
                dst.fill(0.0);
            }
        }
        if self
            .pad_audio
            .iter()
            .flatten()
            .any(|audio| audio.len() < end)
        {
            return;
        }
        for channel_audio in &mut self.pad_audio {
            for audio in channel_audio {
                audio[start..end].fill(0.0);
            }
        }
        for (index, voice) in self.voices.iter_mut().enumerate() {
            if !voice.current.amplitude.is_active() && !voice.retiring.amplitude.is_active() {
                continue;
            }
            for frame in start..end {
                let (cl, cr) = voice.current.next_stereo();
                let current_pad = voice.current.pad as usize;
                self.pad_audio[0][current_pad][frame] += cl;
                self.pad_audio[1][current_pad][frame] += cr;
                let (rl, rr) = voice.retiring.next_stereo();
                let retiring_pad = voice.retiring.pad as usize;
                self.pad_audio[0][retiring_pad][frame] += rl;
                self.pad_audio[1][retiring_pad][frame] += rr;
            }
            self.allocator.set_level(
                index,
                voice.current.amplitude.level() * voice.current.velocity,
            );
            if voice.current.amplitude.is_finished() && voice.retiring.amplitude.is_finished() {
                self.allocator.retire(index);
            }
        }
        // Sum each family before its linear radiation bank, including stolen/choked
        // hits. Storage and coefficients are prepared; these loops never allocate.
        let kill_frames = (self.rate * 0.002).ceil();
        let cymbal_gain = db_to_gain(self.params.at(P_CYMBAL_LEVEL));
        let drive = self.params.at(P_DRIVE);
        let out_channels = out.channels_mut();
        for pad in Pad::ALL {
            let pad_index = pad as usize;
            let [rad_l, rad_r] = &mut self.radiation;
            let sections_l = &mut rad_l[pad_index];
            let sections_r = &mut rad_r[pad_index];
            let remaining = &mut self.radiation_kill[pad_index];
            let metal = pad.is_metal();
            let pad_gain =
                calibration::profile(pad).normalization * if metal { cymbal_gain } else { 1.0 };
            let pad_drive = if metal { drive * 0.12 } else { drive };
            let drive_gain = 1.0 + pad_drive * 4.5;
            let drive_norm = if pad_drive > 0.0 {
                1.0 / drive_gain.tanh()
            } else {
                1.0
            };
            for frame in start..end {
                let fade = if *remaining == 0 {
                    1.0
                } else {
                    *remaining as f32 / kill_frames
                };
                let mut left = pad_gain
                    * fade
                    * sections_l
                        .iter_mut()
                        .fold(self.pad_audio[0][pad_index][frame], |value, section| {
                            section.process_sample(value)
                        });
                let mut right = pad_gain
                    * fade
                    * sections_r
                        .iter_mut()
                        .fold(self.pad_audio[1][pad_index][frame], |value, section| {
                            section.process_sample(value)
                        });
                if pad_drive > 0.0 {
                    left = (left * drive_gain).tanh() * drive_norm;
                    right = (right * drive_gain).tanh() * drive_norm;
                }
                left *= self.gain;
                right *= self.gain;
                if channels == 1 {
                    out_channels[0][frame] += 0.5 * (left + right);
                } else {
                    out_channels[0][frame] += left;
                    out_channels[1][frame] += right;
                    if channels > 2 {
                        let mono = 0.5 * (left + right);
                        for extra in &mut out_channels[2..] {
                            extra[frame] += mono;
                        }
                    }
                }
                if *remaining > 0 {
                    *remaining -= 1;
                    if *remaining == 0 {
                        for section in sections_l.iter_mut().chain(sections_r.iter_mut()) {
                            section.reset();
                        }
                    }
                }
            }
        }
    }
}

impl Instrument for DrumKit {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::instrument(
            Self::ID,
            "Physical Drums",
            "Struck membranes, snappy wires and metal plates with shared hat choking",
            PluginCategory::Drum,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        let sample_rate = crate::sample_rate_f32(ctx.sample_rate).clamp(8_000.0, 192_000.0);
        self.rate = sample_rate;
        self.projections = vec![Projection::new(false), Projection::new(true)];
        // Keep templates sorted by MIDI key for allocation-free lookup on the audio thread, and
        // every style's ready, so that choosing another on the audio thread prepares nothing.
        let templates = KitStyle::ALL.map(|style| -> Vec<Hit> {
            (0..=127)
                .filter_map(|key| Pad::at_key(key).map(|pad| (pad, key)))
                .map(|(pad, key)| {
                    Hit::prepared(
                        style,
                        pad,
                        key,
                        sample_rate,
                        &self.projections[usize::from(pad.is_metal())],
                    )
                })
                .collect()
        });
        self.voices = (0..VOICE_COUNT)
            .map(|_| KitVoice {
                current: templates[0][0].clone(),
                retiring: templates[0][0].clone(),
            })
            .collect();
        self.templates = templates;
        self.pad_audio =
            std::array::from_fn(|_| std::array::from_fn(|_| vec![0.0; ctx.max_block_frames]));
        for side in &mut self.radiation {
            for pad in Pad::ALL {
                for (index, (section, gain)) in side[pad as usize]
                    .iter_mut()
                    .zip(calibration::profile(pad).gains)
                    .enumerate()
                {
                    let hz = 90.0_f32 * (10_000.0_f32 / 90.0).powf(index as f32 / 11.0);
                    section.set_coefficients(if hz < sample_rate * 0.45 {
                        BiquadCoefficients::peaking(f64::from(sample_rate), hz, 0.9, gain)
                    } else {
                        BiquadCoefficients::identity()
                    });
                    section.reset();
                }
            }
        }
        self.allocator.prepare(VOICE_COUNT);
        self.strike = 0;
        self.motion_frames = 0;
        self.radiation_kill.fill(0);
        self.publish_motion();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.current.amplitude.silence();
            voice.retiring.amplitude.silence();
        }
        self.allocator.clear();
        self.radiation_kill.fill(0);
        for section in self.radiation.iter_mut().flatten().flatten() {
            section.reset();
        }
        self.touch = None;
        self.hat_pedal = None;
        self.strike = 0;
        self.motion_frames = 0;
        self.publish_motion();
    }

    fn process(&mut self, events: &[NoteEvent], out: &mut AudioBuffer, ctx: &ProcessContext) {
        let frames = ctx.block_frames.min(out.frame_count());
        render_segments(self, events, out, frames);
        if self.motion.is_watched() {
            self.motion_frames = self.motion_frames.saturating_add(frames);
            if self.motion_frames >= (self.rate / 30.0) as usize {
                self.motion_frames = 0;
                self.publish_motion();
            }
        }
    }

    fn active_voices(&self) -> usize {
        self.allocator.active_count()
    }

    fn motion_monitor(&self) -> Option<std::sync::Arc<auris_core::motion::MotionMonitor>> {
        Some(self.motion.monitor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{Rig, band_amplitude, peak, rms};

    fn hit(frame: u32, pitch: u8) -> NoteEvent {
        NoteEvent::note_on(frame, pitch, 1.0)
    }

    /// The level the absolute amplitudes below were measured at, before the kit's default was
    /// trimmed to the other instruments' loudness.
    const MEASURED_LEVEL: f32 = -6.0;
    const VARIANTS: [u8; 10] = [35, 37, 39, 40, 44, 52, 53, 55, 57, 59];
    const TOM_KEYS: [u8; 6] = [41, 43, 45, 47, 48, 50];
    const PAD_KEYS: [u8; PAD_COUNT] = [36, 38, 42, 46, 49, 51, 47];

    fn rig(block: usize) -> Rig {
        let mut rig = Rig::new(Box::new(DrumKit::new()), 48_000.0, block, 2);
        rig.set_param("level", MEASURED_LEVEL);
        rig
    }

    fn sound(pitch: u8) -> Vec<f32> {
        rig(512).render(48_000, &[hit(0, pitch)])
    }

    #[test]
    fn alternate_hits_change_the_attack_and_ring() {
        for key in VARIANTS {
            let base = PAD_KEYS[Pad::at_key(key).unwrap() as usize];
            let original = sound(base);
            let variant = sound(key);
            let tail = |audio: &[f32]| rms(&audio[4800..]) / rms(&audio[..4800]);
            let ratio = tail(&variant) / tail(&original);
            assert!((ratio - 1.0).abs() > 0.05, "key {key}: tail ratio {ratio}");
        }
        let clap = sound(39);
        let window = |ms: usize| rms(&clap[ms * 48..(ms + 10) * 48]);
        assert!(window(17) > window(36) * 1.5);
        assert!(window(47) > window(36) * 1.5);
        assert!(window(47) > window(75) * 2.0);
        assert!(rms(&sound(55)[24000..]) < rms(&sound(49)[24000..]) * 0.5);
    }

    #[test]
    fn electronic_snare_has_two_resonances_and_a_short_tail() {
        let snare = sound(40);
        let band = |hz| band_amplitude(&snare[..4800], 48000.0, hz);
        assert!(band(172.0) > band(250.0) * 3.0);
        assert!(band(339.0) > band(500.0) * 2.0);
        assert!(rms(&snare[9600..14400]) < rms(&snare[..4800]) * 0.005);
    }

    #[test]
    fn the_snare_head_carries_the_strike_and_the_wires_outlast_it() {
        // The captured snares put their first 20 ms in the head's 250 Hz octave, 19 dB above
        // the 2 kHz one, and their wires take twice as long as the head to fall 30 dB.
        let snare = sound(38);
        let attack = &snare[..960];
        let late = &snare[4_800..9_600];
        let head = |audio: &[f32]| band_amplitude(audio, 48_000.0, 250.0);
        let wires = |audio: &[f32]| band_amplitude(audio, 48_000.0, 2_000.0);
        assert!(
            head(attack) > wires(attack) * 2.0,
            "head {} wires {}",
            head(attack),
            wires(attack)
        );
        assert!(
            wires(late) / head(late) > wires(attack) / head(attack) * 2.0,
            "the wires died with the head: attack {}, late {}",
            wires(attack) / head(attack),
            wires(late) / head(late),
        );
    }

    #[test]
    fn a_snare_rings_on_once_its_strike_has_fallen() {
        // The captured snares' 250 Hz octave holds 41-47 dB below its first 50 ms between
        // 0.2 and 0.5 s: the head and the room ring on long after the strike has fallen 30 dB.
        let snare = sound(38);
        let level = |from: f64, to: f64| {
            band_amplitude(
                &snare[(48_000.0 * from) as usize..(48_000.0 * to) as usize],
                48_000.0,
                250.0,
            )
        };
        let ring = 20.0 * (level(0.2, 0.5) / level(0.0, 0.05)).log10();
        assert!((-55.0..-35.0).contains(&ring), "{ring} dB");
    }

    #[test]
    fn a_crash_stick_lands_ten_milliseconds_after_the_strike() {
        // The captured crashes hold a burst at 400-630 Hz from 9 to 16 ms, 15-20 dB over the
        // lull between 4 and 8 ms; the plate alone fills that lull and misses the burst.
        let crash = sound(49);
        let level = |from: f64, to: f64| {
            let window = &crash[(48.0 * from) as usize..(48.0 * to) as usize];
            band_amplitude(window, 48_000.0, 480.0)
        };
        let burst = 20.0 * (level(9.0, 15.0) / level(3.0, 8.0)).log10();
        // 14 dB with the stick, 6 without it.
        assert!(burst > 10.0, "{burst} dB");
    }

    #[test]
    fn the_cymbals_ring_on_lines_not_noise() {
        // In the captured tails, the strongest 0.5% of 2 Hz bins between 3 and 5 kHz stand
        // 20 dB or more above the median one; band-limited noise reaches about 10.
        for (key, from) in [(49, 0.3), (46, 0.1), (51, 0.3)] {
            let audio = &rig(512).render(48_000, &[hit(0, key)])[(48_000.0 * from) as usize..];
            // Hann-windowed, so a strong line does not leak into the bins between.
            let tail: Vec<f32> = audio[..24_000]
                .iter()
                .enumerate()
                .map(|(n, x)| x * (std::f32::consts::PI * n as f32 / 24_000.0).sin().powi(2))
                .collect();
            let mut power: Vec<f64> = (1_500..2_500)
                .map(|bin| {
                    crate::test_support::goertzel(&tail, 48_000.0, f64::from(bin) * 2.0).powi(2)
                })
                .collect();
            power.sort_by(f64::total_cmp);
            let standing = 10.0 * (power[995] / power[500]).log10();
            assert!(standing > 15.0, "key {key}: lines stand {standing} dB");
        }
    }

    #[test]
    fn a_ride_rings_for_seconds_at_every_rate() {
        // The captured rides fall 30 dB in two to three seconds across 1-4 kHz.
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let mut rig = Rig::new(Box::new(DrumKit::new()), rate, 256, 2);
            rig.set_param("level", MEASURED_LEVEL);
            let audio = rig.render((rate * 3.0) as usize, &[hit(0, 51)]);
            let window = |at: f64| &audio[(rate * at) as usize..(rate * (at + 0.2)) as usize];
            let ping = band_amplitude(window(0.05), rate, 2_650.0);
            let ringing = rms(window(2.0)) / rms(window(0.05));
            assert!(ping > 1e-4, "{rate}: lost the ping");
            assert!(
                (0.03..0.6).contains(&ringing),
                "{rate}: two seconds on, {ringing}"
            );
        }
    }

    #[test]
    fn kicks_have_a_low_body_and_cymbals_have_high_frequency_energy() {
        use auris_dsp::drum_analysis::analyze_drum_audio;
        let centroid = |key| {
            let audio = AudioBuffer::from_planar(vec![sound(key)], 48_000.0).unwrap();
            analyze_drum_audio(&audio).unwrap().spectrum.centroid_hz
        };
        let kick = sound(36);
        assert!(
            band_amplitude(&kick, 48_000.0, 45.0)
                > band_amplitude(&kick, 48_000.0, 10_000.0) * 100.0
        );
        // The captures' spectral centroids: kick 54-61 Hz, snare 400-580 Hz, closed hat 7 kHz.
        // The kit is close but not equal; these bands are where each drum stops being itself.
        assert!(centroid(36) < 150.0, "kick {}", centroid(36));
        assert!(
            (250.0..1_500.0).contains(&centroid(38)),
            "snare {}",
            centroid(38)
        );
        assert!(centroid(42) > 5_000.0, "closed hat {}", centroid(42));
        for key in [46, 49, 51] {
            assert!(centroid(key) > 2_000.0, "cymbal {key}: {}", centroid(key));
        }
    }

    #[test]
    fn each_pad_has_an_audible_attack_and_a_finite_one_shot_tail() {
        // A ride's bell rings longest: its 500 Hz octave takes over five seconds to fall 30 dB
        // in the captures. The hit ends when its slowest band is 80 dB down.
        let seconds = 30 * 48_000;
        for key in PAD_KEYS.into_iter().chain(VARIANTS) {
            let mut rig = rig(512);
            let audio = rig.render(seconds, &[hit(0, key)]);
            assert!(peak(&audio[..4_800]) > 0.05, "key {key} is too quiet");
            assert!(audio.iter().all(|sample| sample.is_finite()));
            assert!(
                peak(&audio[seconds - 48_000..]) < 1e-7,
                "key {key} did not decay"
            );
            assert_eq!(
                rig.instrument.active_voices(),
                0,
                "key {key} kept its voice"
            );
        }
        assert!(rms(&sound(46)[9_600..14_400]) > rms(&sound(42)[9_600..14_400]) * 3.0);
        assert!(rms(&sound(49)[24_000..28_800]) > 0.001);
    }

    #[test]
    fn a_closed_hat_chokes_an_open_hat_but_leaves_a_crash_ringing() {
        let open = rig(512).render(24_000, &[hit(0, 46)]);
        let closed = rig(512).render(24_000, &[hit(0, 46), hit(4_800, 42)]);
        let alone = rig(512).render(24_000, &[hit(4_800, 42)]);
        assert!(rms(&open[9_600..]) > 0.001);
        // What is left is the closed hat alone: the open one was cut within its ramp.
        assert!(rms(&closed[9_600..]) < rms(&open[9_600..]) * 0.5);
        assert!(rms(&closed[9_600..]) < rms(&alone[9_600..]) * 1.3);
        assert!(peak(&closed[20_000..]) < peak(&open[20_000..]) * 0.05);
        let cymbal = rig(512).render(24_000, &[hit(0, 49), hit(4_800, 42)]);
        assert!(rms(&cymbal[9_600..]) > 0.01);
    }

    #[test]
    fn unassigned_keys_and_zero_velocity_do_not_claim_a_voice() {
        let mut rig = rig(512);
        let mut zero = hit(0, 36);
        if let NoteEvent::NoteOn { velocity, .. } = &mut zero {
            *velocity = 0.0;
        }
        let output = rig.render(512, &[hit(0, 0), hit(0, 60), hit(0, 127), zero]);
        assert_eq!(peak(&output), 0.0);
        assert_eq!(rig.instrument.active_voices(), 0);
    }

    #[test]
    fn timing_reset_and_block_sizes_do_not_change_a_groove() {
        let events = [hit(101, 36), hit(333, 46), hit(3_201, 38), hit(5_119, 42)];
        let expected = rig(512).render(16_000, &events);
        assert_eq!(peak(&expected[..101]), 0.0);
        assert!(peak(&expected[101..]) > 0.1);
        assert_eq!(expected, rig(127).render(16_000, &events));
        let mut again = rig(512);
        again.render(1_000, &[hit(0, 49)]);
        again.instrument.reset();
        assert_eq!(expected, again.render(16_000, &events));
    }

    #[test]
    fn note_off_keeps_a_hit_but_all_sound_off_fades_it() {
        let expected = sound(49);
        let released = rig(512).render(
            48_000,
            &[
                hit(0, 49),
                NoteEvent::NoteOff {
                    frame: 100,
                    key: 49,
                },
            ],
        );
        assert_eq!(expected, released);
        let stopped = rig(512).render(
            48_000,
            &[hit(0, 49), NoteEvent::AllSoundOff { frame: 4_800 }],
        );
        assert!(peak(&stopped[..4_800]) > 0.1);
        assert_eq!(peak(&stopped[5_000..]), 0.0);
    }

    #[test]
    fn a_choked_cymbal_is_stopped_by_the_hand_and_not_by_a_gate() {
        let off = |frame, key| NoteEvent::NoteOff { frame, key };
        let take = |choke: f32, events: &[NoteEvent]| {
            let mut rig = rig(512);
            rig.set_param("cymbal_choke", choke);
            rig.render(48_000, events)
        };
        let decibels = |ratio: f32| 20.0 * ratio.max(1.0e-9).log10();
        // Let go a quarter of a second in: against the open cymbal, a tenth of a second later.
        for key in [49, 51, 52, 53, 55, 57, 59] {
            let open = take(0.0, &[hit(0, key), off(12_000, key)]);
            let choked = take(1.0, &[hit(0, key), off(12_000, key)]);
            assert_eq!(open[..12_000], choked[..12_000], "key {key}");
            let left = decibels(rms(&choked[16_800..19_200]) / rms(&open[16_800..19_200]));
            assert!(left < -20.0, "key {key} still sounds at {left} dB");
            // Stopped, not cut: the first two milliseconds carry on from where they were.
            let first = decibels(rms(&choked[12_000..12_096]) / rms(&open[12_000..12_096]));
            assert!(first > -3.0, "key {key} was cut by {first} dB");
        }
        // The top goes before the bottom.
        let crash = take(1.0, &[hit(0, 49), off(12_000, 49)]);
        let lost = |hz| {
            let at = |from: usize| band_amplitude(&crash[from..from + 1_920], 48_000.0, hz);
            20.0 * (at(10_080) / at(14_400)).log10()
        };
        assert!(
            lost(8_000.0) > lost(500.0) + 6.0,
            "8 kHz lost {} dB, 500 Hz {} dB",
            lost(8_000.0),
            lost(500.0)
        );
        // Drums and hats have no hand on them, and the kit left alone plays as it always has.
        for key in [36, 38, 42, 46, 47] {
            assert_eq!(
                take(1.0, &[hit(0, key), off(4_800, key)]),
                sound(key),
                "key {key}"
            );
        }
        assert_eq!(take(0.0, &[hit(0, 49), off(4_800, 49)]), sound(49));
    }

    #[test]
    fn a_hand_takes_one_cymbal_and_only_when_every_key_on_it_is_up() {
        let off = |frame, key| NoteEvent::NoteOff { frame, key };
        let take = |events: &[NoteEvent]| {
            let mut rig = rig(512);
            rig.set_param("cymbal_choke", 1.0);
            rig.render(48_000, events)
        };
        // Letting the first crash go leaves the second ringing.
        let both = take(&[hit(0, 49), hit(0, 57), off(9_600, 49)]);
        let second = take(&[hit(0, 57)]);
        assert!(rms(&both[24_000..]) > rms(&second[24_000..]) * 0.9);
        // The ride's bow and bell are one plate: the bell's key still down holds it open.
        let held = take(&[hit(0, 51), hit(0, 53), off(9_600, 51)]);
        assert_eq!(held, take(&[hit(0, 51), hit(0, 53)]));
        let let_go = take(&[hit(0, 51), hit(0, 53), off(9_600, 51), off(9_600, 53)]);
        assert!(rms(&let_go[24_000..]) < rms(&held[24_000..]) * 0.05);
    }

    #[test]
    fn choking_a_cymbal_allocates_nothing() {
        let mut kit = DrumKit::new();
        kit.prepare(&PrepareContext::new(48_000.0, 512, 2));
        kit.set_param_by_key("cymbal_choke", 1.0);
        let mut output = AudioBuffer::stereo(512, 48_000.0);
        let context = ProcessContext::realtime(48_000.0, 512, 0, 120.0, true);
        kit.process(&[hit(0, 49), hit(0, 51)], &mut output, &context);
        let up = [49, 51].map(|key| NoteEvent::NoteOff { frame: 7, key });
        let allocations = crate::test_support::count_allocations(|| {
            kit.process(&up, &mut output, &context);
        });
        assert_eq!(allocations, 0);
    }

    #[test]
    fn velocity_brightens_both_drum_heads_and_cymbals() {
        let at = |key, velocity| rig(512).render(48_000, &[NoteEvent::note_on(0, key, velocity)]);
        use auris_dsp::drum_analysis::analyze_drum_audio;
        let centroid = |audio: Vec<f32>| {
            let audio = AudioBuffer::from_planar(vec![audio[..9_600].to_vec()], 48_000.0).unwrap();
            analyze_drum_audio(&audio).unwrap().spectrum.centroid_hz
        };
        // Harder strikes brighten drum heads and open the high-frequency wash on cymbals.
        for (key, factor) in [(36, 1.1), (38, 1.1), (49, 1.05)] {
            let (hard, soft) = (centroid(at(key, 1.0)), centroid(at(key, 0.35)));
            assert!(hard > soft * factor, "key {key}: hard {hard}, soft {soft}");
        }
        // Overhead stereo placement puts hi-hats left of centre and ride cymbals right.
        let (hat_l, hat_r) = rig(512).render_stereo(12_000, &[hit(0, 42)]);
        assert!(rms(&hat_l) > rms(&hat_r) * 1.4, "hat should pan left");
        let (ride_l, ride_r) = rig(512).render_stereo(12_000, &[hit(0, 51)]);
        assert!(rms(&ride_r) > rms(&ride_l) * 1.4, "ride should pan right");
    }

    #[test]
    fn a_struck_kick_starts_sharp_and_settles_onto_its_tuning() {
        // The captured kick reads 51 Hz in its first 60 ms and 41 Hz by 300 ms.
        let kick = sound(36);
        let strongest = |from: usize| {
            let window = &kick[from..from + 2_880];
            (30..90)
                .map(|hz| (hz, band_amplitude(window, 48_000.0, f64::from(hz))))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap()
                .0
        };
        assert!(
            strongest(0) > strongest(14_400) + 3,
            "{} -> {}",
            strongest(0),
            strongest(14_400)
        );
        assert!(
            (38..47).contains(&strongest(14_400)),
            "{}",
            strongest(14_400)
        );
    }

    #[test]
    fn dense_chokes_voice_steals_and_reset_allocate_nothing() {
        let mut kit = DrumKit::new();
        kit.prepare(&PrepareContext::new(48_000.0, 512, 2));
        kit.set_param_by_key("cymbal_decay", 0.35);
        kit.set_param_by_key("cymbal_level", -3.0);
        kit.set_param_by_key("kick_tune", 6.0);
        kit.set_param_by_key("kick_decay", 0.7);
        kit.set_param_by_key("kick_click", 0.6);
        kit.set_param_by_key("snare_tune", 3.0);
        kit.set_param_by_key("snare_wires", 1.5);
        kit.set_param_by_key("room", 0.25);
        kit.set_param_by_key("drive", 0.45);
        kit.motion_monitor().unwrap().watch(true);
        let mut output = AudioBuffer::stereo(512, 48_000.0);
        let context = ProcessContext::realtime(48_000.0, 512, 0, 120.0, true);
        let events: [NoteEvent; 80] =
            std::array::from_fn(|index| hit(index as u32 * 5, [36, 38, 46, 49, 42][index % 5]));
        let allocations = crate::test_support::count_allocations(|| {
            kit.process(&events, &mut output, &context);
            for _ in 0..4 {
                kit.process(&[], &mut output, &context);
            }
            kit.process(
                &[NoteEvent::AllSoundOff { frame: 0 }],
                &mut output,
                &context,
            );
            kit.reset();
        });
        assert_eq!(allocations, 0);
        assert!(output.channel(0).iter().all(|sample| sample.is_finite()));
        assert_eq!(kit.active_voices(), 0);
    }

    #[test]
    fn mixed_mechanical_observation_matches_live_modes_and_never_changes_audio() {
        let mut watched = rig(256);
        let mut plain = rig(256);
        let monitor = watched.instrument.motion_monitor().unwrap();
        monitor.watch(true);
        let events = [hit(0, 36), hit(100, 49), hit(200, 47)];
        assert_eq!(watched.render(2_000, &events), plain.render(2_000, &events));
        let frame = monitor.read().unwrap();
        assert_eq!(frame.active, 3);
        assert_eq!(frame.voices[0].pitch, 47.0);
        assert_eq!(frame.voices[0].geometry, Some(MotionGeometry::Membrane));
        assert_eq!(frame.voices[1].geometry, Some(MotionGeometry::Plate));
        for voice in frame.voices.iter().take(3) {
            assert!(voice.points.iter().any(|value| value.abs() > 1e-6));
            assert!(voice.modes.iter().any(|value| *value > 1e-6));
            assert!(voice.points.iter().all(|value| value.is_finite()));
        }
        monitor.watch(false);
        watched.render(2_000, &[]);
        assert_eq!(monitor.read(), Some(frame));
        watched.instrument.reset();
        let reset = monitor.read().unwrap();
        assert_eq!(reset.active, 0);
        assert!(reset.voices.iter().all(|voice| voice.points == [0.0; 64]));
    }

    const KIT_ROLES: [(u8, auris_core::DrumRole); 11] = [
        (36, auris_core::DrumRole::Kick),
        (38, auris_core::DrumRole::Snare),
        (42, auris_core::DrumRole::ClosedHat),
        (46, auris_core::DrumRole::OpenHat),
        (49, auris_core::DrumRole::Crash),
        (41, auris_core::DrumRole::Tom),
        (43, auris_core::DrumRole::Tom),
        (45, auris_core::DrumRole::Tom),
        (47, auris_core::DrumRole::Tom),
        (48, auris_core::DrumRole::Tom),
        (50, auris_core::DrumRole::Tom),
    ];

    #[test]
    fn acoustic_analysis_recognizes_the_generated_kit_roles_without_note_labels() {
        use auris_dsp::drum_analysis::analyze_drum_audio;
        // Every pad but the ride, whose role the analyzer leaves open: it reads the recorded
        // ride as an open hat too.
        for (pitch, role) in KIT_ROLES {
            let audio = rig(512).render(144_000, &[hit(0, pitch)]);
            let mut buffer = AudioBuffer::new(1, audio.len(), 48_000.0);
            buffer.channel_mut(0).copy_from_slice(&audio);
            let measured = analyze_drum_audio(&buffer).unwrap();
            let fitness = measured.fitness[&role];
            assert!(fitness > 0.6, "{role:?}: {fitness}");
            assert!(
                measured
                    .fitness
                    .iter()
                    .all(|(candidate, score)| *candidate == role || *score < fitness),
                "ambiguous {role:?}: {:?}",
                measured.fitness
            );
        }
    }

    #[test]
    fn drum_controls_change_excitation_and_decay_and_toms_keep_their_tuning() {
        let render = |key, parameter: &str, value| {
            let mut instrument = rig(256);
            instrument.set_param(parameter, value);
            instrument.render(48_000, &[hit(0, key)])
        };
        for key in [36, 38, 42, 49, 47] {
            for parameter in ["hardness", "position", "damping"] {
                let first = render(key, parameter, 0.15);
                let second = render(key, parameter, 0.85);
                assert!(
                    first.iter().zip(&second).any(|(a, b)| (a - b).abs() > 1e-4),
                    "{key} ignored {parameter}"
                );
            }
        }
        let damped = render(36, "damping", 1.0);
        let ringing = render(36, "damping", 0.0);
        assert!(rms(&ringing[4_800..9_600]) > rms(&damped[4_800..9_600]) * 1.1);
        let short = render(49, "decay", 0.5);
        let long = render(49, "decay", 2.0);
        assert!(rms(&long[24_000..]) > rms(&short[24_000..]) * 2.0);
        for key in TOM_KEYS {
            // After the glide has settled.
            let audio = &sound(key)[9_600..];
            let fundamental = f64::from(tom_tone(key));
            assert!(
                band_amplitude(audio, 48_000.0, fundamental)
                    > band_amplitude(audio, 48_000.0, fundamental * 1.15) * 2.0,
                "tom {key} lost its fundamental"
            );
        }
        assert!((tom_tone(41) - 63.0).abs() < 0.5 && (tom_tone(50) - 135.0).abs() < 0.5);
    }

    #[test]
    fn part_controls_isolate_cymbals_kick_snare_room_and_drive() {
        let render = |key, pairs: &[(&str, f32)], frames| {
            let mut instrument = rig(256);
            for &(parameter, value) in pairs {
                instrument.set_param(parameter, value);
            }
            instrument.render(frames, &[hit(0, key)])
        };
        let default_kick = render(36, &[], 48_000);
        let default_snare = render(38, &[], 48_000);
        let default_crash = render(49, &[], 96_000);

        // Shortening cymbal decay trims the crash tail without touching kick or snare.
        let short_crash = render(49, &[("cymbal_decay", 0.3)], 96_000);
        assert!(rms(&short_crash[24_000..]) < rms(&default_crash[24_000..]) * 0.45);
        assert_eq!(render(36, &[("cymbal_decay", 0.3)], 48_000), default_kick);
        assert_eq!(render(38, &[("cymbal_decay", 0.3)], 48_000), default_snare);

        // Cymbal level scales cymbals only.
        let quiet_crash = render(49, &[("cymbal_level", -6.0)], 48_000);
        let crash_ratio = rms(&quiet_crash) / rms(&default_crash[..48_000]);
        assert!((crash_ratio - 0.501).abs() < 0.03, "{crash_ratio}");
        assert_eq!(render(36, &[("cymbal_level", -6.0)], 48_000), default_kick);
        assert_eq!(render(38, &[("cymbal_level", -6.0)], 48_000), default_snare);

        // Kick tuning raises the settled fundamental from ~42 Hz to ~63 Hz at +7 st.
        let tuned_kick = render(36, &[("kick_tune", 7.0)], 48_000);
        let strongest = |audio: &[f32]| {
            let window = &audio[14_400..17_280];
            (30..90)
                .map(|hz| (hz, band_amplitude(window, 48_000.0, f64::from(hz))))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap()
                .0
        };
        assert!(
            strongest(&tuned_kick) > strongest(&default_kick) + 15,
            "{} -> {}",
            strongest(&default_kick),
            strongest(&tuned_kick)
        );
        assert_eq!(render(38, &[("kick_tune", 7.0)], 48_000), default_snare);

        // Kick decay shortens only the kick.
        let tight_kick = render(36, &[("kick_decay", 0.4)], 48_000);
        assert!(rms(&tight_kick[4_800..14_400]) < rms(&default_kick[4_800..14_400]) * 0.5);
        assert_eq!(render(49, &[("kick_decay", 0.4)], 96_000), default_crash);

        // Kick click adds high-frequency beater attack at 3.2 kHz.
        let clicky_kick = render(36, &[("kick_click", 0.8)], 48_000);
        assert!(
            band_amplitude(&clicky_kick[..960], 48_000.0, 3_200.0)
                > band_amplitude(&default_kick[..960], 48_000.0, 3_200.0) * 3.0
        );
        assert_eq!(render(38, &[("kick_click", 0.8)], 48_000), default_snare);

        // Snare tuning and wires adjust snare without affecting kick.
        let high_snare = render(38, &[("snare_tune", 4.0)], 48_000);
        assert!(
            band_amplitude(&high_snare[..4_800], 48_000.0, 240.0)
                > band_amplitude(&default_snare[..4_800], 48_000.0, 240.0) * 1.4
        );
        assert_eq!(render(36, &[("snare_tune", 4.0)], 48_000), default_kick);

        let snappy_snare = render(38, &[("snare_wires", 1.8)], 48_000);
        let dry_wires = render(38, &[("snare_wires", 0.2)], 48_000);
        assert!(
            band_amplitude(&snappy_snare[..9_600], 48_000.0, 4_000.0)
                > band_amplitude(&dry_wires[..9_600], 48_000.0, 4_000.0) * 3.0
        );
        assert_eq!(render(36, &[("snare_wires", 1.8)], 48_000), default_kick);

        // Lowering room trims the snare's long 250 Hz ring.
        let close_snare = render(38, &[("room", 0.0)], 48_000);
        assert!(
            band_amplitude(&close_snare[9_600..24_000], 48_000.0, 250.0)
                < band_amplitude(&default_snare[9_600..24_000], 48_000.0, 250.0) * 0.25
        );

        // Drive adds punch and harmonic density on membranes while staying bounded.
        let driven_kick = render(36, &[("drive", 0.7)], 48_000);
        assert!(rms(&driven_kick[..9_600]) > rms(&default_kick[..9_600]) * 1.1);
        assert!(driven_kick.iter().all(|sample| sample.is_finite()));
    }

    #[test]
    fn extreme_controls_rates_and_repeated_preparation_remain_finite() {
        for rate in [8_000.0, 22_050.0, 44_100.0, 96_000.0, 192_000.0] {
            let mut kit = DrumKit::new();
            kit.prepare(&PrepareContext::new(rate, 256, 2));
            let monitor = kit.motion_monitor().unwrap();
            monitor.watch(true);
            let mut out = AudioBuffer::stereo(256, rate);
            let context = ProcessContext::realtime(rate, 256, 0, 120.0, true);
            for value in [-10.0, 0.0, 1.0, 12.0, f32::NAN, f32::INFINITY] {
                for key in [
                    "hardness",
                    "position",
                    "damping",
                    "decay",
                    "cymbal_decay",
                    "cymbal_level",
                    "kick_tune",
                    "kick_decay",
                    "kick_click",
                    "snare_tune",
                    "snare_wires",
                    "room",
                    "drive",
                    "tom_tune",
                    "tom_decay",
                ] {
                    kit.set_param_by_key(key, value);
                }
                for key in PAD_KEYS {
                    kit.process(&[hit(0, key)], &mut out, &context);
                    assert!(out.channel(0).iter().all(|value| value.is_finite()));
                }
                let frame = monitor.read().unwrap();
                assert!(
                    frame
                        .voices
                        .iter()
                        .all(|voice| voice.points.iter().all(|value| value.is_finite()))
                );
            }
            kit.prepare(&PrepareContext::new(rate, 256, 2));
            assert_eq!(monitor.read().unwrap().active, 0);
        }
    }

    #[test]
    fn tom_controls_hihat_pedal_cc4_and_cymbal_restrike_damping_work() {
        // Tom tune and tom decay adjust toms without altering kick or snare.
        let default_tom = sound(45);
        let default_kick = sound(36);
        let mut tuned_kit = rig(256);
        tuned_kit.set_param("tom_tune", 5.0);
        tuned_kit.set_param("tom_decay", 0.35);
        let short_high_tom = tuned_kit.render(48_000, &[hit(0, 45)]);
        tuned_kit.instrument.reset();
        assert_eq!(tuned_kit.render(48_000, &[hit(0, 36)]), default_kick);
        assert!(rms(&short_high_tom[9_600..24_000]) < rms(&default_tom[9_600..24_000]) * 0.55);
        let peak_hz = |audio: &[f32]| {
            (55..220)
                .max_by(|a, b| {
                    band_amplitude(&audio[6_000..16_000], 48_000.0, f64::from(*a)).total_cmp(
                        &band_amplitude(&audio[6_000..16_000], 48_000.0, f64::from(*b)),
                    )
                })
                .unwrap()
        };
        assert!(peak_hz(&short_high_tom) > peak_hz(&default_tom) + 18);

        // CC 4 (Foot Controller) continuously varies hi-hat openness and tightens open hats.
        let hat_tail = |pedal: f32| {
            let mut hat_kit = rig(256);
            let audio = hat_kit.render(
                24_000,
                &[
                    NoteEvent::Controller {
                        frame: 0,
                        number: CC_HAT_PEDAL,
                        value: pedal,
                    },
                    hit(0, 42),
                ],
            );
            rms(&audio[6_000..18_000])
        };
        let open_pedal = hat_tail(0.0);
        let half_pedal = hat_tail(0.5);
        let tight_pedal = hat_tail(1.0);
        assert!(
            open_pedal > half_pedal * 1.4 && half_pedal > tight_pedal * 1.3,
            "CC4 should interpolate hi-hat sustain: open={open_pedal}, half={half_pedal}, tight={tight_pedal}"
        );

        // Repeated crash strikes absorb part of the previous wash rather than summing 8x power.
        let single_crash = rig(256).render(96_000, &[hit(0, 49)]);
        let eight_hits: Vec<NoteEvent> = (0..8).map(|i| hit(i * 6_000, 49)).collect();
        let repeated_crash = rig(256).render(96_000, &eight_hits);
        let tail_ratio = rms(&repeated_crash[48_000..72_000]) / rms(&single_crash[6_000..30_000]);
        assert!(
            tail_ratio < 1.85,
            "repeated cymbal wash accumulated excessively: ratio={tail_ratio:.2}"
        );
    }

    const STICK: f32 = 0.0;
    const BRUSH: f32 = 1.0;
    const ORCHESTRA: f32 = 2.0;
    const STYLES: [f32; 3] = [STICK, BRUSH, ORCHESTRA];

    /// Every key that plays a pad, lowest first.
    fn pad_keys() -> Vec<u8> {
        (0..=127)
            .filter(|key| Pad::at_key(*key).is_some())
            .collect()
    }

    fn styled(style: f32, block: usize) -> Rig {
        let mut rig = rig(block);
        rig.set_param("kit_mode", style);
        rig
    }

    fn stroke(style: f32, pitch: u8, velocity: f32, frames: usize) -> Vec<f32> {
        styled(style, 512).render(frames, &[NoteEvent::note_on(0, pitch, velocity)])
    }

    /// The level of each millisecond.
    fn envelope(audio: &[f32]) -> Vec<f32> {
        audio.chunks(48).map(rms).collect()
    }

    /// Milliseconds until the envelope first reaches half of its highest level.
    fn half_rise_ms(audio: &[f32]) -> usize {
        let envelope = envelope(audio);
        let top = envelope.iter().copied().fold(0.0, f32::max);
        envelope
            .iter()
            .position(|level| *level >= top * 0.5)
            .unwrap()
    }

    /// Milliseconds between the first and the last time the envelope is within 20 dB of its
    /// highest level.
    fn held_ms(audio: &[f32]) -> usize {
        let envelope = envelope(audio);
        let floor = envelope.iter().copied().fold(0.0, f32::max) * 0.1;
        let first = envelope.iter().position(|level| *level >= floor).unwrap();
        let last = envelope.iter().rposition(|level| *level >= floor).unwrap();
        last - first + 1
    }

    /// `audio` between `low` and `high` hertz: a fourth-order slope either side.
    fn between(audio: &[f32], low: f32, high: f32) -> Vec<f32> {
        let q = std::f32::consts::FRAC_1_SQRT_2;
        let mut sections = [
            Biquad::new(BiquadCoefficients::highpass(48_000.0, low, q)),
            Biquad::new(BiquadCoefficients::highpass(48_000.0, low, q)),
            Biquad::new(BiquadCoefficients::lowpass(48_000.0, high, q)),
            Biquad::new(BiquadCoefficients::lowpass(48_000.0, high, q)),
        ];
        audio
            .iter()
            .map(|sample| {
                sections
                    .iter_mut()
                    .fold(*sample, |value, section| section.process_sample(value))
            })
            .collect()
    }

    fn decibels(ratio: f64) -> f64 {
        20.0 * ratio.max(1e-12).log10()
    }

    /// The whole hertz between `from` and `to` at which `audio` is strongest.
    fn strongest_hz(audio: &[f32], from: u32, to: u32) -> u32 {
        (from..to)
            .map(|hz| (hz, band_amplitude(audio, 48_000.0, f64::from(hz))))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
            .0
    }

    /// The frequency between `from` and `to` hertz of the strongest single line in `audio`,
    /// to half a hertz.
    fn line_hz(audio: &[f32], from: f64, to: f64) -> f64 {
        let steps = ((to - from) * 2.0) as usize;
        (0..=steps)
            .map(|step| from + step as f64 * 0.5)
            .map(|hz| (hz, crate::test_support::goertzel(audio, 48_000.0, hz)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
            .0
    }

    fn centroid_hz(audio: &[f32]) -> f64 {
        use auris_dsp::drum_analysis::analyze_drum_audio;
        let audio = AudioBuffer::from_planar(vec![audio.to_vec()], 48_000.0).unwrap();
        analyze_drum_audio(&audio).unwrap().spectrum.centroid_hz
    }

    #[test]
    fn the_parameters_keep_the_places_projects_store_them_by() {
        let kit = DrumKit::new();
        let keys: Vec<&str> = kit.parameters().iter().map(|p| p.key.as_ref()).collect();
        assert_eq!(
            keys,
            [
                "level",
                "hardness",
                "position",
                "damping",
                "decay",
                "cymbal_decay",
                "cymbal_level",
                "kick_tune",
                "kick_decay",
                "kick_click",
                "snare_tune",
                "snare_wires",
                "room",
                "drive",
                "tom_tune",
                "tom_decay",
                "kit_mode",
                "cymbal_choke",
            ]
        );
        for (index, parameter) in kit.parameters().iter().enumerate() {
            assert_eq!(parameter.id.index(), index);
        }
        let mode = kit.descriptor_for_key("kit_mode").unwrap();
        assert_eq!(mode.name, "Kit Style");
        assert_eq!(mode.choices.as_ref(), ["Stick", "Brush", "Orchestra"]);
        assert_eq!((mode.min, mode.max, mode.default), (0.0, 2.0, 0.0));
        assert_eq!(mode.choice_label(kit.param(mode.id)), Some("Stick"));
        assert!(!mode.description.is_empty());
        // The trim that levels the other kits is not applied to this one.
        assert_eq!(kit.gain, db_to_gain(kit.params.at(P_LEVEL)));
    }

    #[test]
    fn the_stick_style_renders_what_the_kit_always_has() {
        let keys = pad_keys();
        let groove: Vec<NoteEvent> = keys
            .iter()
            .enumerate()
            .map(|(index, key)| {
                NoteEvent::note_on(index as u32 * 1_900 + 7, *key, 0.35 + 0.025 * index as f32)
            })
            .collect();
        let frames = 64_000;
        let expected = rig(256).render(frames, &groove);
        assert!(peak(&expected) > 0.1);
        // Naming the default changes nothing.
        assert_eq!(expected, styled(STICK, 256).render(frames, &groove));
        // Neither does having been another kit: choose it, play it, and come back.
        for style in [BRUSH, ORCHESTRA] {
            let mut rig = styled(style, 256);
            assert_ne!(expected, rig.render(frames, &groove), "style {style}");
            rig.instrument.reset();
            rig.set_param("kit_mode", STICK);
            assert_eq!(expected, rig.render(frames, &groove), "after style {style}");
        }
        // The controls reach the sticks as they did.
        let tuned = |style: Option<f32>| {
            let mut rig = rig(256);
            for (key, value) in [("kick_click", 0.7), ("snare_tune", 2.0), ("room", 0.4)] {
                rig.set_param(key, value);
            }
            if let Some(style) = style {
                rig.set_param("kit_mode", style);
            }
            rig.render(frames, &groove)
        };
        assert_eq!(tuned(None), tuned(Some(STICK)));
    }

    #[test]
    fn a_stick_never_takes_the_path_the_other_styles_add() {
        let mut kit = DrumKit::new();
        kit.prepare(&PrepareContext::new(48_000.0, 256, 2));
        let keys = pad_keys();
        for templates in &kit.templates {
            let prepared: Vec<u8> = templates.iter().map(|hit| hit.pitch).collect();
            assert_eq!(prepared, keys);
        }
        for hit in &kit.templates[KitStyle::Stick as usize] {
            let (key, voicing) = (hit.pitch, hit.voicing);
            assert!(!hit.is_styled(), "key {key}");
            assert_eq!((hit.onset, hit.onset_step), (1.0, 0.0), "key {key}");
            assert_eq!(voicing.onset, (0.0, 0.0), "key {key}");
            assert_eq!(voicing.trim, 1.0, "key {key}");
            assert_eq!(voicing.burst_q, STICK_Q, "key {key}");
            assert_eq!(voicing.split_hz, lines::SPLIT_HZ, "key {key}");
            assert_eq!(voicing.line_seed, 0, "key {key}");
            assert!(!voicing.sweep && !voicing.absorbs, "key {key}");
            assert_eq!(voicing.body == Body::Circuits, key == 40);
        }
        // A foot and a side stick are the same under brushes; every other key is brushed.
        for hit in &kit.templates[KitStyle::Brush as usize] {
            let styled = hit.voicing.onset.0 > 0.0 || hit.voicing.sweep;
            assert_eq!(styled, !matches!(hit.pitch, 37 | 44), "key {}", hit.pitch);
        }
        // The orchestra changes the keys it names and leaves the hats and rides alone.
        for hit in &kit.templates[KitStyle::Orchestra as usize] {
            let named =
                matches!(hit.pitch, 35 | 36 | 38..=40 | 49 | 55 | 57) || hit.pad == Pad::Tom;
            let stick = Voicing::stick(hit.pad, hit.pitch);
            let changed = hit.voicing.tip != stick.tip
                || hit.voicing.texture != stick.texture
                || hit.voicing.body != stick.body
                || hit.is_styled();
            assert_eq!(changed, named, "key {}", hit.pitch);
        }
    }

    #[test]
    fn a_brush_arrives_later_and_softer_than_a_stick() {
        // Snare, tom, hat and ride. A crash is left out only because a stick's own burst
        // lands on it late: its test is with the sizzle's.
        for key in [38, 45, 42, 51] {
            let stick = stroke(STICK, key, 0.8, 24_000);
            let brush = stroke(BRUSH, key, 0.8, 24_000);
            let (stick_rise, brush_rise) = (half_rise_ms(&stick), half_rise_ms(&brush));
            assert!(
                brush_rise >= stick_rise + 3,
                "key {key}: stick {stick_rise} ms, brush {brush_rise} ms"
            );
            // The first millisecond and a half is where a stick's crack is.
            let crack = decibels(f64::from(rms(&brush[..72]) / rms(&stick[..72])));
            assert!(crack < -12.0, "key {key}: {crack} dB");
        }
        // The crest of the transient: a brushed drum's highest sample stands lower.
        for key in [38, 45, 51] {
            let stick = peak(&stroke(STICK, key, 0.8, 24_000));
            let brush = peak(&stroke(BRUSH, key, 0.8, 24_000));
            assert!(brush < stick * 0.9, "key {key}: {brush} against {stick}");
        }
        // A fan opens as it falls: the softer the stroke, the longer it takes to arrive.
        let soft = half_rise_ms(&stroke(BRUSH, 38, 0.2, 24_000));
        let hard = half_rise_ms(&stroke(BRUSH, 38, 1.0, 24_000));
        assert!(soft >= hard + 2, "soft {soft} ms, hard {hard} ms");
        assert!((3..=18).contains(&hard) && (6..=18).contains(&soft));
    }

    #[test]
    fn brushed_heads_and_cymbals_carry_the_sizzle_of_the_wire() {
        // The bristles' own sound, against the drum they land on: 6 kHz over 250 Hz in the
        // first forty milliseconds.
        let sizzle = |style: f32, key: u8| {
            let audio = stroke(style, key, 0.8, 24_000);
            let attack = &audio[..1_920];
            decibels(
                band_amplitude(attack, 48_000.0, 6_000.0) / band_amplitude(attack, 48_000.0, 250.0),
            )
        };
        for key in [38, 41, 45, 50] {
            let (stick, brush) = (sizzle(STICK, key), sizzle(BRUSH, key));
            assert!(brush > stick + 6.0, "key {key}: {stick} dB, {brush} dB");
        }
        // It is a burst, gone with the contact: 3-11 kHz falls away within a tenth of a second.
        for key in [38, 45] {
            let wire = between(&stroke(BRUSH, key, 0.8, 24_000), 3_000.0, 11_000.0);
            let fall = decibels(f64::from(rms(&wire[7_200..9_600]) / rms(&wire[240..1_200])));
            assert!(fall < -20.0, "key {key}: {fall} dB");
        }
        // On metal the wire takes the stick's place: a crash loses the thwack at 480 Hz that
        // lands ten milliseconds after a stick, and a ride most of its ping.
        let thwack = |style: f32| {
            let crash = stroke(style, 49, 1.0, 4_800);
            decibels(
                band_amplitude(&crash[432..720], 48_000.0, 480.0)
                    / band_amplitude(&crash[144..384], 48_000.0, 480.0),
            )
        };
        assert!(thwack(BRUSH) < thwack(STICK) - 4.0);
        let ping = |style: f32| {
            let ride = stroke(style, 51, 0.8, 24_000);
            band_amplitude(&ride[2_400..12_000], 48_000.0, 2_650.0)
        };
        assert!(ping(BRUSH) < ping(STICK) * 0.7);
    }

    #[test]
    fn tap_slap_and_swirl_are_three_strokes() {
        let tap = stroke(BRUSH, 38, 0.8, 24_000);
        let slap = stroke(BRUSH, 39, 0.8, 24_000);
        let swirl = stroke(BRUSH, 40, 0.8, 24_000);
        // The slap is on the head at once, the tap as the fan opens, the swirl never strikes.
        let (slap_rise, tap_rise, swirl_rise) = (
            half_rise_ms(&slap),
            half_rise_ms(&tap),
            half_rise_ms(&swirl),
        );
        assert!(slap_rise < tap_rise && tap_rise + 20 < swirl_rise);
        // The slap barks where the tap only speaks, and snaps harder against the wires.
        let band = |audio: &[f32], hz: f64| band_amplitude(&audio[..2_400], 48_000.0, hz);
        let snap = |audio: &[f32]| peak(&between(audio, 3_000.0, 11_000.0)[..960]);
        assert!(band(&slap, 1_000.0) > band(&tap, 1_000.0) * 3.0);
        assert!(snap(&slap) > snap(&tap) * 2.0);
        assert!(rms(&slap[..4_800]) > rms(&tap[..4_800]) * 1.5);
        // Nothing hits the head in a swirl: its first thirty milliseconds have none of the
        // 185 Hz the tap opens with, and all of it lies far above either stroke.
        let head = |audio: &[f32]| band_amplitude(&audio[..1_440], 48_000.0, 185.0);
        assert!(head(&swirl) < head(&tap) * 0.1);
        assert!(centroid_hz(&swirl) > centroid_hz(&tap).max(centroid_hz(&slap)) * 2.5);
        // And none of them is the stick kit's snare, clap or electronic snare.
        for (key, brushed) in [(38, &tap), (39, &slap), (40, &swirl)] {
            assert_ne!(&stroke(STICK, key, 0.8, 24_000), brushed, "key {key}");
        }
    }

    #[test]
    fn a_swirl_is_a_swish_that_lasts_the_stroke() {
        // Friction, not a strike: the wire's 3-10 kHz stays within 20 dB of its height for
        // well over a tenth of a second, where the stick kit's key 40 is a gated burst.
        let wire = |style: f32, velocity: f32| {
            between(&stroke(style, 40, velocity, 48_000), 3_000.0, 10_000.0)
        };
        let (stick, brush) = (held_ms(&wire(STICK, 0.8)), held_ms(&wire(BRUSH, 0.8)));
        assert!(brush > 120, "the swish lasted {brush} ms");
        assert!(brush > stick + 50, "stick {stick} ms, brush {brush} ms");
        // It swells and fades: more in the middle of the stroke than at either end.
        let swish = wire(BRUSH, 0.8);
        let (start, middle, end) = (
            rms(&swish[..960]),
            rms(&swish[3_840..5_760]),
            rms(&swish[10_560..12_000]),
        );
        assert!(middle > start * 4.0 && middle > end * 4.0);
        // The bandpass follows the brush: 1.2 kHz as it sets off, most of the way to 6.5 kHz
        // at its fastest.
        let whole = stroke(BRUSH, 40, 1.0, 24_000);
        let tilt = |range: std::ops::Range<usize>| {
            decibels(
                band_amplitude(&whole[range.clone()], 48_000.0, 5_500.0)
                    / band_amplitude(&whole[range], 48_000.0, 1_300.0),
            )
        };
        assert!(tilt(2_880..4_800) > tilt(0..960) + 10.0);
        // A slow circle played softly, a quick flick played hard: 320 ms down to 160.
        let (soft, hard) = (held_ms(&wire(BRUSH, 0.1)), held_ms(&wire(BRUSH, 1.0)));
        assert!(soft > hard + 60, "soft {soft} ms, hard {hard} ms");
        assert!((120..=200).contains(&hard) && (200..=340).contains(&soft));
        // The head answers faintly underneath: its 185 Hz stands out of what lies beside it,
        // and the octave it is in carries a small share of what the wire does.
        let head = band_amplitude(&whole[2_400..7_200], 48_000.0, 185.0);
        let beside = band_amplitude(&whole[2_400..7_200], 48_000.0, 120.0);
        let share = rms(&between(&whole, 130.0, 260.0)[2_400..7_200])
            / rms(&between(&whole, 1_000.0, 10_000.0)[2_400..7_200]);
        assert!(head > beside * 2.0);
        assert!((0.02..0.35).contains(&share), "{share}");
        // The sweep travels: one stroke crosses the image, and the next comes back.
        let mut rig = styled(BRUSH, 256);
        let mut lean = || {
            let (left, right) = rig.render_stereo(24_000, &[hit(0, 40)]);
            let lean = |from: usize, to: usize| rms(&right[from..to]) / rms(&left[from..to]);
            (lean(480, 2_400), lean(5_280, 7_200))
        };
        let (first, second) = (lean(), lean());
        assert!(first.0 > first.1 * 1.5, "{first:?}");
        assert!(second.1 > second.0 * 1.5, "{second:?}");
    }

    #[test]
    fn a_swirl_finishes_whatever_the_decay_controls_say_and_then_ends() {
        let mut rig = styled(BRUSH, 256);
        rig.set_param("damping", 1.0);
        rig.set_param("decay", 0.25);
        let audio = rig.render(96_000, &[NoteEvent::note_on(0, 40, 0.3)]);
        // Thirty hundredths of a second of stroke at this velocity, with the ring cut to nothing.
        assert!(rms(&audio[9_600..12_000]) > rms(&audio[4_800..7_200]) * 0.2);
        assert!(peak(&audio[9_600..12_000]) > 1e-3);
        assert!(peak(&audio[48_000..]) < 1e-7);
        assert_eq!(rig.instrument.active_voices(), 0);
        // The snare's tuning moves the head under the brush as it does under a stick.
        let head = |semitones: f32| {
            let mut rig = styled(BRUSH, 256);
            rig.set_param("snare_tune", semitones);
            strongest_hz(&rig.render(24_000, &[hit(0, 40)])[2_400..7_200], 120, 330)
        };
        assert!(head(7.0) > head(0.0) + 60, "{} -> {}", head(0.0), head(7.0));
    }

    #[test]
    fn a_brushed_kick_is_felt_on_an_open_drum() {
        let stick = stroke(STICK, 36, 1.0, 48_000);
        let brush = stroke(BRUSH, 36, 1.0, 48_000);
        // A fourth higher once it has settled, and ringing on where the stick kit's has stopped.
        let settled = |audio: &[f32]| strongest_hz(&audio[14_400..17_280], 30, 90);
        assert!(settled(&brush) > settled(&stick) + 8);
        assert!((50..62).contains(&settled(&brush)), "{}", settled(&brush));
        let ring = |audio: &[f32]| rms(&audio[9_600..19_200]) / rms(&audio[..4_800]);
        assert!(ring(&brush) > ring(&stick) * 1.5);
        // Felt has no knock: less at a kilohertz in the strike, with or without the click.
        let knock = |audio: &[f32]| {
            decibels(
                band_amplitude(&audio[..960], 48_000.0, 1_000.0)
                    / band_amplitude(&audio[..4_800], 48_000.0, 55.0),
            )
        };
        assert!(knock(&brush) < knock(&stick) - 1.5);
        let clicked = |style: f32| {
            let mut rig = styled(style, 256);
            rig.set_param("kick_click", 0.8);
            rig.render(4_800, &[hit(0, 36)])
        };
        let click = |audio: &[f32], hz: f64| band_amplitude(&audio[..960], 48_000.0, hz);
        let (stick_click, brush_click) = (clicked(STICK), clicked(BRUSH));
        assert!(click(&brush_click, 3_200.0) < click(&stick_click, 3_200.0) * 0.5);
        assert!(click(&brush_click, 1_700.0) > click(&brush_click, 3_200.0));
    }

    #[test]
    fn the_gran_cassa_is_deeper_and_rings_longer_than_the_kick() {
        for key in [35, 36] {
            let kick = stroke(STICK, key, 0.8, 96_000);
            let cassa = stroke(ORCHESTRA, key, 0.8, 96_000);
            // Lower in every sense: the centre of its spectrum and the note it settles on.
            let (kick_centre, cassa_centre) = (centroid_hz(&kick), centroid_hz(&cassa));
            assert!(
                cassa_centre < kick_centre * 0.85,
                "key {key}: kick {kick_centre} Hz, gran cassa {cassa_centre} Hz"
            );
            let settled = strongest_hz(&cassa[24_000..36_000], 25, 90);
            assert!((34..=40).contains(&settled), "key {key}: {settled} Hz");
            // The sub rings for seconds where the kick is over in a fifth of one.
            let sub =
                |audio: &[f32], from: usize, to: usize| rms(&between(audio, 25.0, 80.0)[from..to]);
            let tail = decibels(f64::from(
                sub(&cassa, 24_000, 48_000) / sub(&kick, 24_000, 48_000),
            ));
            assert!(tail > 30.0, "key {key}: {tail} dB");
            let low = |audio: &[f32]| held_ms(&between(audio, 25.0, 80.0));
            assert!(low(&cassa) > low(&kick) * 3, "key {key}");
            assert!(
                rms(&cassa[72_000..96_000]) > 1e-4,
                "key {key} stopped ringing"
            );
            // Wool, not a beater: the strike builds over milliseconds and has no top.
            assert!(half_rise_ms(&cassa) > half_rise_ms(&kick), "key {key}");
            let top = |audio: &[f32]| {
                decibels(f64::from(
                    rms(&between(audio, 1_000.0, 8_000.0)[..2_400])
                        / rms(&between(audio, 25.0, 80.0)[..9_600]),
                ))
            };
            assert!(top(&cassa) < top(&kick) - 6.0, "key {key}");
        }
        // Struck hard, the head starts sharp and falls onto its note: 44 Hz down to 38.
        let hard = stroke(ORCHESTRA, 36, 1.0, 48_000);
        let (struck, settled) = (
            strongest_hz(&hard[..2_880], 25, 90),
            strongest_hz(&hard[24_000..36_000], 25, 90),
        );
        assert!(struck > settled && struck <= 46, "{struck} -> {settled}");
    }

    #[test]
    fn the_orchestra_plays_a_concert_snare_and_castanets() {
        let snare = stroke(STICK, 38, 0.8, 48_000);
        for key in [38, 40] {
            let concert = stroke(ORCHESTRA, key, 0.8, 48_000);
            // A tighter head, a fourth up, and more of the snares than of the head.
            let head = |audio: &[f32]| strongest_hz(&audio[..4_800], 120, 330);
            assert!(head(&concert) > head(&snare) + 25, "key {key}");
            assert!(
                centroid_hz(&concert) > centroid_hz(&snare) * 1.2,
                "key {key}"
            );
            // Cable snares stop when the head does: the top is gone sooner.
            let top = |audio: &[f32]| held_ms(&between(audio, 4_000.0, 12_000.0));
            assert!(top(&concert) < top(&snare), "key {key}");
        }
        // The two keys are one drum played in two places.
        assert_ne!(
            stroke(ORCHESTRA, 38, 0.8, 4_800),
            stroke(ORCHESTRA, 40, 0.8, 4_800)
        );
        // Wood on wood: over in a few hundredths of a second, all of it above a kilohertz,
        // and one clack rather than the stick kit's four palms.
        let castanets = stroke(ORCHESTRA, 39, 0.8, 48_000);
        assert!(held_ms(&castanets) < 45, "{} ms", held_ms(&castanets));
        assert!(centroid_hz(&castanets) > 1_500.0);
        let window = |ms: usize| rms(&castanets[ms * 48..(ms + 10) * 48]);
        assert!(window(0) > window(17) * 4.0 && window(17) > window(47));
        let low = band_amplitude(&castanets[..2_400], 48_000.0, 300.0);
        let wood = band_amplitude(&castanets[..2_400], 48_000.0, 2_800.0);
        assert!(wood > low * 10.0);
        // Nobody tunes castanets with the snare.
        let mut tuned = styled(ORCHESTRA, 512);
        tuned.set_param("snare_tune", 7.0);
        assert_eq!(
            tuned.render(48_000, &[NoteEvent::note_on(0, 39, 0.8)]),
            castanets
        );
    }

    #[test]
    fn piatti_clash_through_air_and_a_suspended_cymbal_swells() {
        for key in [49, 57] {
            let crash = stroke(STICK, key, 0.8, 144_000);
            let piatti = stroke(ORCHESTRA, key, 0.8, 144_000);
            // Air leaves before bronze meets: the first dozen milliseconds are a rush around
            // 1.5 kHz, where a stick leaves the lull before its own thwack.
            let rush = |audio: &[f32]| rms(&between(audio, 800.0, 3_000.0)[96..576]);
            assert!(rush(&piatti) > rush(&crash) * 2.0, "key {key}");
            // The plates take those milliseconds to roll together, softly played the longest.
            let rise = |velocity: f32| {
                half_rise_ms(&between(
                    &stroke(ORCHESTRA, key, velocity, 9_600),
                    3_000.0,
                    12_000.0,
                ))
            };
            assert!(rise(0.3) > rise(1.0), "key {key}");
            // Two heavy plates ring on after a crash has gone.
            let tail = rms(&piatti[96_000..]) / rms(&crash[96_000..]);
            assert!(tail > 1.5, "key {key}: {tail}");
        }
        // The two pairs are two pairs.
        assert_ne!(
            stroke(ORCHESTRA, 49, 0.8, 9_600),
            stroke(ORCHESTRA, 57, 0.8, 9_600)
        );
        // Yarn on a suspended cymbal: the top is not struck, it arrives.
        let splash = stroke(STICK, 55, 0.8, 144_000);
        let suspended = stroke(ORCHESTRA, 55, 0.8, 144_000);
        let top = between(&suspended, 4_000.0, 12_000.0);
        let swell = rms(&top[9_600..19_200]) / rms(&top[..1_920]);
        let struck = between(&splash, 4_000.0, 12_000.0);
        assert!(swell > 1.5, "{swell}");
        assert!(rms(&struck[9_600..19_200]) < rms(&struck[..1_920]));
        assert!(centroid_hz(&suspended[..48_000]) < centroid_hz(&splash[..48_000]));
        assert!(rms(&suspended[96_000..]) > rms(&splash[96_000..]) * 10.0);
    }

    #[test]
    fn the_toms_become_kettledrums_tuned_to_their_keys() {
        for key in TOM_KEYS {
            let tom = stroke(STICK, key, 0.8, 96_000);
            let timpani = stroke(ORCHESTRA, key, 0.8, 96_000);
            // The principal mode is the key's own pitch, and the fifth and the octave above it
            // are modes too: a note, where a tom has a thud.
            let principal = 440.0 * ((f64::from(key) - 69.0) / 12.0).exp2();
            let ringing = &timpani[9_600..48_000];
            for (harmonic, low, high) in [(1.0, 0.7, 1.25), (1.5, 1.3, 1.75), (2.0, 1.8, 2.3)] {
                let line = line_hz(ringing, principal * low, principal * high);
                assert!(
                    (line / principal / harmonic - 1.0).abs() < 0.055,
                    "key {key}: {line} Hz for harmonic {harmonic} of {principal}"
                );
            }
            // The note is the strongest thing in it.
            let heard = line_hz(ringing, 40.0, 400.0);
            assert!(
                (heard / principal - 1.0).abs() < 0.02,
                "key {key}: {heard} Hz, not {principal}"
            );
            // And it sustains: a second on, it is still far above the tom.
            let tail = rms(&timpani[48_000..72_000]) / rms(&tom[48_000..72_000]);
            assert!(tail > 4.0, "key {key}: {tail}");
        }
        // The tom controls still reach them.
        let tuned = |semitones: f32| {
            let mut rig = styled(ORCHESTRA, 256);
            rig.set_param("tom_tune", semitones);
            line_hz(&rig.render(48_000, &[hit(0, 45)])[9_600..], 60.0, 240.0)
        };
        assert!((tuned(0.0) - 110.0).abs() < 2.0, "{}", tuned(0.0));
        assert!((tuned(5.0) - 146.8).abs() < 3.0, "{}", tuned(5.0));
    }

    #[test]
    fn a_mallet_lands_on_the_ring_it_left() {
        // One head however often it is struck: eight strokes do not ring as eight drums.
        for key in [36, 45] {
            let once = styled(ORCHESTRA, 256).render(144_000, &[hit(0, key)]);
            let strokes: Vec<NoteEvent> = (0..8).map(|i| hit(i * 6_000, key)).collect();
            let mut rig = styled(ORCHESTRA, 256);
            let eight = rig.render(144_000, &strokes);
            let ratio = rms(&eight[48_000..72_000]) / rms(&once[6_000..30_000]);
            assert!(ratio < 1.6, "key {key}: {ratio}");
            assert!(eight.iter().all(|sample| sample.is_finite()));
        }
    }

    #[test]
    fn no_key_of_any_style_stands_out_of_the_kit() {
        // At full velocity, every key of the added kits peaks within the stick kit's range:
        // none louder than its loudest, none lost under its quietest.
        let peaks = |style: f32| -> Vec<(u8, f32)> {
            pad_keys()
                .into_iter()
                .map(|key| (key, peak(&stroke(style, key, 1.0, 24_000))))
                .collect()
        };
        let stick = peaks(STICK);
        let loudest = stick.iter().map(|(_, peak)| *peak).fold(0.0, f32::max);
        let quietest = stick.iter().map(|(_, peak)| *peak).fold(1.0, f32::min);
        for style in [BRUSH, ORCHESTRA] {
            let measured = peaks(style);
            for (key, peak) in measured {
                assert!(
                    peak < loudest * 1.12 && peak > quietest * 0.5,
                    "style {style}: key {key} peaks at {peak}, the sticks between {quietest} \
                     and {loudest}"
                );
            }
        }
    }

    #[test]
    fn every_style_ends_every_hit_it_starts() {
        for style in [BRUSH, ORCHESTRA] {
            for key in pad_keys() {
                let mut rig = styled(style, 512);
                let seconds = 30 * 48_000;
                let audio = rig.render(seconds, &[hit(0, key)]);
                assert!(
                    peak(&audio[..12_000]) > 0.02,
                    "style {style}: key {key} is too quiet"
                );
                assert!(audio.iter().all(|sample| sample.is_finite()));
                assert!(
                    peak(&audio[seconds - 48_000..]) < 1e-7,
                    "style {style}: key {key} did not decay"
                );
                assert_eq!(
                    rig.instrument.active_voices(),
                    0,
                    "style {style}: key {key} kept its voice"
                );
            }
        }
    }

    #[test]
    fn every_style_plays_and_changes_without_allocating() {
        let keys = pad_keys();
        for style in STYLES {
            let mut kit = DrumKit::new();
            kit.prepare(&PrepareContext::new(48_000.0, 512, 2));
            kit.set_param_by_key("kit_mode", style);
            kit.set_param_by_key("kick_click", 0.6);
            kit.set_param_by_key("snare_tune", 3.0);
            kit.set_param_by_key("tom_tune", -2.0);
            kit.set_param_by_key("room", 0.25);
            kit.set_param_by_key("drive", 0.45);
            kit.motion_monitor().unwrap().watch(true);
            let mut output = AudioBuffer::stereo(512, 48_000.0);
            let context = ProcessContext::realtime(48_000.0, 512, 0, 120.0, true);
            // Every key the kit has, more than three times over: chokes, steals and restrikes.
            let events: [NoteEvent; 80] =
                std::array::from_fn(|index| hit(index as u32 * 5, keys[index % keys.len()]));
            let mut heard = 0.0f32;
            let allocations = crate::test_support::count_allocations(|| {
                kit.process(&events, &mut output, &context);
                heard = peak(output.channel(0));
                for _ in 0..4 {
                    kit.process(&[], &mut output, &context);
                }
                // Another kit mid-song, over hits that are still ringing in this one.
                for other in STYLES {
                    kit.set_param_by_key("kit_mode", other);
                    kit.process(&events[..25], &mut output, &context);
                }
                kit.process(
                    &[NoteEvent::AllSoundOff { frame: 0 }],
                    &mut output,
                    &context,
                );
                kit.reset();
            });
            assert_eq!(allocations, 0, "style {style}");
            assert!(heard > 0.05, "style {style}: {heard}");
            assert!(output.channel(0).iter().all(|sample| sample.is_finite()));
            assert_eq!(kit.active_voices(), 0);
        }
    }

    #[test]
    fn every_style_is_the_same_groove_at_any_block_size_and_after_a_reset() {
        let keys = pad_keys();
        let events: Vec<NoteEvent> = (0..40u32)
            .map(|index| {
                NoteEvent::note_on(
                    101 + index * 577,
                    keys[(index as usize * 7) % keys.len()],
                    0.3 + 0.017 * index as f32,
                )
            })
            .collect();
        for style in STYLES {
            let expected = styled(style, 512).render(32_000, &events);
            assert_eq!(peak(&expected[..101]), 0.0);
            assert!(peak(&expected[101..]) > 0.1, "style {style}");
            for block in [1, 127, 480] {
                assert_eq!(
                    expected,
                    styled(style, block).render(32_000, &events),
                    "style {style}: blocks of {block}"
                );
            }
            let mut again = styled(style, 512);
            again.render(3_000, &[hit(0, 49), hit(10, 40), hit(20, 36), hit(30, 45)]);
            again.instrument.reset();
            assert_eq!(expected, again.render(32_000, &events), "style {style}");
        }
    }

    #[test]
    fn every_style_stays_finite_at_every_rate_and_extreme_of_its_controls() {
        let keys = pad_keys();
        for style in STYLES {
            for rate in [8_000.0, 11_025.0, 22_050.0, 44_100.0, 96_000.0, 192_000.0] {
                let mut kit = DrumKit::new();
                kit.prepare(&PrepareContext::new(rate, 256, 2));
                let monitor = kit.motion_monitor().unwrap();
                monitor.watch(true);
                let mut out = AudioBuffer::stereo(256, rate);
                let context = ProcessContext::realtime(rate, 256, 0, 120.0, true);
                for value in [-10.0, 0.0, 1.0, 12.0, f32::NAN, f32::INFINITY] {
                    for key in [
                        "hardness",
                        "position",
                        "damping",
                        "decay",
                        "cymbal_decay",
                        "cymbal_level",
                        "kick_tune",
                        "kick_decay",
                        "kick_click",
                        "snare_tune",
                        "snare_wires",
                        "room",
                        "drive",
                        "tom_tune",
                        "tom_decay",
                        "kit_mode",
                    ] {
                        kit.set_param_by_key(key, value);
                    }
                    // The extremes of the style control itself are clamped to a kit; then
                    // the one under test, with every other control still at its extreme.
                    kit.set_param_by_key("kit_mode", style);
                    for velocity in [0.01, 1.0, f32::NAN, 40.0] {
                        for &key in &keys {
                            kit.process(
                                &[NoteEvent::note_on(0, key, velocity)],
                                &mut out,
                                &context,
                            );
                            for channel in 0..2 {
                                assert!(
                                    out.channel(channel).iter().all(|value| value.is_finite()),
                                    "style {style} at {rate} Hz: key {key}"
                                );
                            }
                        }
                    }
                    let frame = monitor.read().unwrap();
                    assert!(
                        frame
                            .voices
                            .iter()
                            .all(|voice| voice.points.iter().all(|value| value.is_finite()))
                    );
                }
                kit.prepare(&PrepareContext::new(rate, 256, 2));
                assert_eq!(monitor.read().unwrap().active, 0);
            }
        }
    }

    #[test]
    fn every_style_plays_the_reference_beat_at_the_same_loudness() {
        use crate::level_reference::{REFERENCE_LUFS, beat, render};
        use auris_dsp::loudness::integrated_lufs;
        for (style, name) in ["Stick", "Brush", "Orchestra"].into_iter().enumerate() {
            let mut kit = DrumKit::new();
            assert!(kit.set_param_by_key("kit_mode", style as f32));
            let rendered = render(&mut kit, &beat(DrumKit::ID));
            let lufs = integrated_lufs(&rendered).unwrap();
            let peak = (0..2)
                .flat_map(|channel| rendered.channel(channel).iter())
                .fold(0.0f32, |acc, sample| acc.max(sample.abs()));
            let peak = 20.0 * peak.log10();
            assert!(
                (lufs - REFERENCE_LUFS).abs() <= 0.4,
                "{name}: {lufs} LUFS, not {REFERENCE_LUFS}"
            );
            assert!(peak < -1.0, "{name}: peak {peak} dBFS");
        }
    }
}
