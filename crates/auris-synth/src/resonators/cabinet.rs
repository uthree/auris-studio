//! Guitar loudspeaker cabinets: wooden baffles, paper-cone breakup, spider excursion and mic axis.
//!
//! A distorted electric guitar played straight into headphones carries harmonics past ten
//! kilohertz and sounds like a swarm of wasps. A real guitar speaker cabinet removes almost
//! everything above four or five kilohertz, adds the resonant thump of air trapped behind a
//! twelve-inch paper cone (or the airy dipole cancellation of an open back), compresses hard
//! palm-muted transients slightly as the voice coil approaches the limits of its spider
//! suspension, and shapes upper-midrange bite according to where the microphone sits between the
//! hard dust cap and the soft cone edge.
//!
//! Watched, it publishes [`ResonanceKind::Cabinet`]: the modes of the box and their frequencies,
//! the response at the microphone, and in the values which of [`CabinetKind::ALL`] it is, where
//! the microphone stands from the dust cap at zero to the edge at one, the size, the drive, the
//! room, the width, and how far the left and the right cone are swinging, where one is a
//! full-scale signal through a suspension that gives way to it.

use std::borrow::Cow;
use std::f32::consts::{FRAC_1_SQRT_2, TAU};
use std::sync::Arc;

use auris_core::param::{ParamUnit, ParamValueCurve, db_to_gain};
use auris_core::resonance::{
    RESONANCE_RESPONSE, ResonanceCapture, ResonanceFrame, ResonanceKind, ResonanceMonitor,
    response_hz,
};
use auris_core::{
    AudioBuffer, Effect, ParamDescriptor, ParamId, Parameterized, PluginCategory, PluginDescriptor,
    PrepareContext, ProcessContext,
};
use auris_dsp::{Biquad, BiquadCoefficients};

use super::{Level, PUBLISH_TICKS, TICK, finite, sane_rate};
use crate::ParamBank;
use crate::physical::body::{BodySpec, Crowd, Radiator, Signature};

/// Guitar speaker cabinet enclosures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CabinetKind {
    /// American 1x12 open-back combo: airy dipole low end, lively pine panels, bright top chime.
    Open1x12,
    /// British 2x12 open-back combo: fuller low-mid bark and wider twin-driver modal spread.
    Open2x12,
    /// Sealed 4x12 slant stack: tight 116 Hz Helmholtz chest thump and focused 2.4 kHz rock bite.
    Closed4x12,
    /// Small 1x10 vintage tweed box: punchy 142 Hz fundamental and focused midrange lead voice.
    Vintage1x10,
}

impl CabinetKind {
    /// Every cabinet model in parameter-choice order.
    pub const ALL: [Self; 4] = [
        Self::Open1x12,
        Self::Open2x12,
        Self::Closed4x12,
        Self::Vintage1x10,
    ];

    fn of(value: f32) -> Self {
        Self::ALL[(value.round().max(0.0) as usize).min(Self::ALL.len() - 1)]
    }

    fn index(self) -> usize {
        Self::ALL.iter().position(|kind| *kind == self).unwrap_or(0)
    }

    fn spec(self) -> &'static BodySpec {
        match self {
            Self::Open1x12 => &CAB_1X12_OPEN,
            Self::Open2x12 => &CAB_2X12_OPEN,
            Self::Closed4x12 => &CAB_4X12_CLOSED,
            Self::Vintage1x10 => &CAB_1X10_VINTAGE,
        }
    }

    /// Frequency above which the paper cone and dust cap stop radiating Pistons-in-phase air,
    /// measured on-axis at the dust cap before `size` or off-axis microphone placement scales it.
    fn cone_hz(self) -> f32 {
        match self {
            Self::Open1x12 => 4_850.0,
            Self::Open2x12 => 4_550.0,
            Self::Closed4x12 => 4_150.0,
            Self::Vintage1x10 => 4_350.0,
        }
    }

    /// Presence centre frequency of the dust cap on-axis.
    fn cap_hz(self) -> f32 {
        match self {
            Self::Open1x12 => 3_100.0,
            Self::Open2x12 => 2_750.0,
            Self::Closed4x12 => 2_450.0,
            Self::Vintage1x10 => 2_650.0,
        }
    }
}

const CABINET_CHOICES: [Cow<'static, str>; 4] = [
    Cow::Borrowed("1x12 Open"),
    Cow::Borrowed("2x12 Open"),
    Cow::Borrowed("4x12 Closed"),
    Cow::Borrowed("1x10 Vintage"),
];

/// What is left of a cone's swing after a tick with nothing pushing it. Slower than a level
/// meter, so that a low note's swing stands still between one push and the next.
const CONE_FALL: f32 = 0.985;

const CABINET: u32 = 0;
const MIC_POS: u32 = 1;
const SPEAKER_DRIVE: u32 = 2;
const SIZE: u32 = 3;
const AIR: u32 = 4;
const MIX: u32 = 5;
const WIDTH: u32 = 6;
const OUTPUT: u32 = 7;

/// American 1x12 open-back pine combo enclosure.
static CAB_1X12_OPEN: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 98.0,
            q: 5.2,
            db: 4.0,
            lean: 0.0,
        },
        Signature {
            hz: 192.0,
            q: 8.5,
            db: 1.5,
            lean: 0.12,
        },
        Signature {
            hz: 345.0,
            q: 11.0,
            db: -2.2,
            lean: 0.25,
        },
        Signature {
            hz: 540.0,
            q: 11.0,
            db: 1.2,
            lean: -0.28,
        },
        Signature {
            hz: 1_520.0,
            q: 5.8,
            db: 3.2,
            lean: 0.22,
        },
        Signature {
            hz: 2_750.0,
            q: 4.8,
            db: 4.2,
            lean: -0.35,
        },
    ],
    crowd: Crowd {
        span: (680.0, 5_000.0),
        spacing: (58.0, 175.0),
        q: (9.5, 15.0),
        lean: 0.48,
        seed: 0x1120_CAFE,
        variation: 0.0,
    },
    tilt: &[
        (55.0, -18.0),
        (92.0, -1.5),
        (210.0, 0.0),
        (1_250.0, 0.0),
        (2_850.0, 2.5),
        (4_300.0, -5.5),
        (6_000.0, -20.0),
        (9_000.0, -36.0),
    ],
    direct_db: -19.0,
    direct_span: (115.0, 1_300.0),
    floor_hz: 78.0,
    ceiling_hz: 0.0,
    reference: (100.0, 4_000.0),
};

/// British 2x12 open-back birch combo with twin-cone midrange richness.
static CAB_2X12_OPEN: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 88.0,
            q: 4.8,
            db: 4.5,
            lean: 0.0,
        },
        Signature {
            hz: 168.0,
            q: 7.2,
            db: 2.2,
            lean: -0.18,
        },
        Signature {
            hz: 430.0,
            q: 10.0,
            db: -2.0,
            lean: 0.32,
        },
        Signature {
            hz: 1_240.0,
            q: 5.2,
            db: 3.6,
            lean: -0.26,
        },
        Signature {
            hz: 2_380.0,
            q: 4.6,
            db: 4.4,
            lean: 0.38,
        },
    ],
    crowd: Crowd {
        span: (620.0, 4_800.0),
        spacing: (52.0, 165.0),
        q: (9.0, 14.5),
        lean: 0.62,
        seed: 0x2120_AC30,
        variation: 0.0,
    },
    tilt: &[
        (55.0, -16.0),
        (86.0, -1.0),
        (190.0, 0.5),
        (1_150.0, 0.8),
        (2_500.0, 2.8),
        (4_100.0, -6.5),
        (5_800.0, -21.0),
        (9_000.0, -37.0),
    ],
    direct_db: -18.5,
    direct_span: (105.0, 1_250.0),
    floor_hz: 72.0,
    ceiling_hz: 0.0,
    reference: (95.0, 3_800.0),
};

/// Sealed 4x12 slant rock cabinet: air-spring low-end thump and crisp upper-mid presence.
static CAB_4X12_CLOSED: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 116.0,
            q: 4.4,
            db: 6.0,
            lean: 0.0,
        },
        Signature {
            hz: 215.0,
            q: 7.5,
            db: 1.2,
            lean: 0.14,
        },
        Signature {
            hz: 385.0,
            q: 8.5,
            db: -3.4,
            lean: -0.22,
        },
        Signature {
            hz: 1_360.0,
            q: 5.5,
            db: 2.8,
            lean: 0.25,
        },
        Signature {
            hz: 2_360.0,
            q: 4.5,
            db: 5.2,
            lean: -0.34,
        },
        Signature {
            hz: 3_180.0,
            q: 5.8,
            db: 2.6,
            lean: 0.40,
        },
    ],
    crowd: Crowd {
        span: (640.0, 4_600.0),
        spacing: (55.0, 170.0),
        q: (8.5, 13.5),
        lean: 0.56,
        seed: 0x4120_C105,
        variation: 0.0,
    },
    tilt: &[
        (50.0, -22.0),
        (82.0, -4.0),
        (118.0, 2.2),
        (240.0, 0.0),
        (420.0, -2.0),
        (1_300.0, 0.5),
        (2_450.0, 3.4),
        (3_900.0, -5.0),
        (5_400.0, -22.0),
        (8_500.0, -40.0),
    ],
    direct_db: -20.0,
    direct_span: (110.0, 1_150.0),
    floor_hz: 70.0,
    ceiling_hz: 0.0,
    reference: (95.0, 3_600.0),
};

/// Vintage 1x10 tweed cabinet: tight bass, woody midrange punch and smooth top roll-off.
static CAB_1X10_VINTAGE: BodySpec = BodySpec {
    signature: &[
        Signature {
            hz: 142.0,
            q: 5.0,
            db: 4.2,
            lean: 0.0,
        },
        Signature {
            hz: 265.0,
            q: 8.5,
            db: 1.4,
            lean: 0.15,
        },
        Signature {
            hz: 780.0,
            q: 6.0,
            db: 2.8,
            lean: -0.20,
        },
        Signature {
            hz: 1_820.0,
            q: 5.0,
            db: 3.8,
            lean: 0.28,
        },
    ],
    crowd: Crowd {
        span: (720.0, 4_700.0),
        spacing: (64.0, 185.0),
        q: (9.5, 14.5),
        lean: 0.42,
        seed: 0x1100_7EED,
        variation: 0.0,
    },
    tilt: &[
        (65.0, -20.0),
        (135.0, 0.5),
        (650.0, 1.2),
        (1_900.0, 2.4),
        (4_000.0, -5.5),
        (5_800.0, -21.0),
        (9_000.0, -37.0),
    ],
    direct_db: -18.5,
    direct_span: (140.0, 1_350.0),
    floor_hz: 96.0,
    ceiling_hz: 0.0,
    reference: (130.0, 3_800.0),
};

/// Active tuning key for cached radiator & filter setup.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Configured {
    kind: CabinetKind,
    size: f32,
    mic: f32,
}

/// Short early-reflection room delay line for studio air around the cabinet.
#[derive(Clone, Debug, Default)]
struct RoomAir {
    line: Vec<f32>,
    write: usize,
    taps: [usize; 3],
    damp: f32,
    pole: f32,
}

impl RoomAir {
    fn prepare(&mut self, rate: f32) {
        let cap = ((0.018 * rate) as usize + 8).max(32);
        self.line.clear();
        self.line.resize(cap, 0.0);
        self.write = 0;
        self.taps = [
            ((0.0037 * rate).round() as usize).clamp(1, cap - 2),
            ((0.0079 * rate).round() as usize).clamp(2, cap - 2),
            ((0.0133 * rate).round() as usize).clamp(3, cap - 2),
        ];
        self.damp = 0.0;
        self.pole = (-TAU * 3_000.0 / rate).exp();
    }

    fn reset(&mut self) {
        self.line.fill(0.0);
        self.write = 0;
        self.damp = 0.0;
    }

    #[inline]
    fn step(&mut self, mid: f32) -> (f32, f32) {
        let cap = self.line.len();
        if cap == 0 {
            return (0.0, 0.0);
        }
        let at = |back: usize| self.line[(self.write + cap - back) % cap];
        let (t0, t1, t2) = (at(self.taps[0]), at(self.taps[1]), at(self.taps[2]));
        self.damp = (1.0 - self.pole) * mid + self.pole * self.damp;
        if self.damp.abs() < 1.0e-30 {
            self.damp = 0.0;
        }
        self.line[self.write] = self.damp;
        self.write = (self.write + 1) % cap;
        (0.55 * t0 + 0.35 * t2, 0.75 * t1 - 0.55 * t2)
    }
}

/// Physical guitar speaker cabinet resonator with spider compliance, paper-cone breakup cliff
/// and continuous on/off-axis microphone placement.
pub struct GuitarCabinet {
    params: ParamBank,
    bodies: Vec<Radiator>,
    active: Option<Configured>,
    rate: f32,
    phase: usize,
    ticks: u32,
    mix: f32,
    gain: f32,
    drive: f32,
    air: f32,
    /// How hard the mid and the side have been pushing the suspension, for its sag.
    excursion: [f32; 2],
    /// How far the left and the right cone have been swinging, kept only while somebody is
    /// looking.
    cones: [f32; 2],
    /// Per-channel (mid, side) mic proximity + dust-cap presence + 2-stage paper-cone cliff.
    mic: [[Biquad; 2]; 2],
    cone: [[Biquad; 2]; 2],
    mic_coeffs: [BiquadCoefficients; 2],
    cone_coeff: BiquadCoefficients,
    room: RoomAir,
    input: Level,
    output: Level,
    response: [f32; RESONANCE_RESPONSE],
    response_stale: bool,
    capture: ResonanceCapture,
}

impl Default for GuitarCabinet {
    fn default() -> Self {
        Self::new()
    }
}

impl GuitarCabinet {
    /// Stable plugin identifier stored in projects.
    pub const ID: &str = "auris.fx.cabinet";

    /// Creates a guitar speaker cabinet defaulted to the sealed 4x12 rock enclosure at 100% wet.
    pub fn new() -> Self {
        let params = ParamBank::new(vec![
            ParamDescriptor::new(CABINET, "cabinet", "Cabinet", 0.0, 3.0, 2.0)
                .with_choices(&CABINET_CHOICES)
                .with_description("Guitar speaker enclosure model: 1x12 Open, 2x12 Open, 4x12 Closed, or 1x10 Vintage."),
            ParamDescriptor::percent(MIC_POS, "mic_position", "Mic Position", 0.30)
                .with_description("Radial microphone placement from the bright dust cap (0%) to the warmer cone edge (100%)."),
            ParamDescriptor::percent(SPEAKER_DRIVE, "speaker_drive", "Speaker Drive", 0.25)
                .with_description("Voice-coil spider excursion compression and subtle paper-cone edge breakup under heavy attack."),
            ParamDescriptor::new(SIZE, "size", "Size", 0.7, 1.4, 1.0)
                .with_unit(ParamUnit::Ratio)
                .with_curve(ParamValueCurve::Logarithmic)
                .with_description("Scales the cabinet baffle and air volume; larger values shift resonances lower."),
            ParamDescriptor::percent(AIR, "air", "Room Air", 0.15)
                .with_description("Short studio-room early reflections around the speaker cabinet."),
            ParamDescriptor::percent(MIX, "mix", "Mix", 1.0)
                .with_description("Dry/wet balance between direct amp signal (0%) and speaker cabinet output (100%)."),
            ParamDescriptor::percent(WIDTH, "width", "Width", 0.55)
                .with_description("Stereo spread of baffle modes and early room reflections from mono (0%) to wide stereo (100%)."),
            ParamDescriptor::decibels(OUTPUT, "output_db", "Output", -24.0, 12.0, 0.0)
                .with_description("Post-cabinet output level trim in dB."),
        ]);
        Self {
            params,
            bodies: Vec::new(),
            active: None,
            rate: 48_000.0,
            phase: 0,
            ticks: 0,
            mix: 1.0,
            gain: 1.0,
            drive: 0.25,
            air: 0.15,
            excursion: [0.0; 2],
            cones: [0.0; 2],
            mic: Default::default(),
            cone: Default::default(),
            mic_coeffs: [BiquadCoefficients::identity(); 2],
            cone_coeff: BiquadCoefficients::identity(),
            room: RoomAir::default(),
            input: Level::default(),
            output: Level::default(),
            response: [0.0; RESONANCE_RESPONSE],
            response_stale: true,
            capture: ResonanceCapture::default(),
        }
    }

    fn wanted(&self) -> Configured {
        Configured {
            kind: CabinetKind::of(self.params.at(CABINET)),
            size: self.params.at(SIZE).clamp(0.5, 2.0),
            mic: self.params.at(MIC_POS).clamp(0.0, 1.0),
        }
    }

    fn arrange(&mut self) {
        let next = self.wanted();
        if self.active == Some(next) {
            return;
        }
        let switched = self.active.map(|a| a.kind) != Some(next.kind);
        let resized = self.active.map(|a| (a.kind, a.size)) != Some((next.kind, next.size));
        let Some(radiator) = self.bodies.get_mut(next.kind.index()) else {
            return;
        };
        if switched {
            radiator.reset();
        }
        if resized {
            radiator.rescale(1.0 / next.size.max(0.05));
        }
        let rate = f64::from(self.rate);
        let scale = 1.0 / next.size.max(0.05);
        // Moving the mic from the dust cap (0.0) toward the surround (1.0) averages short
        // wavelengths across the cone diameter and adds close-mic proximity low shelf.
        let proximity_db = 2.4 * next.mic;
        let cap_presence_db = 2.6 - 5.2 * next.mic;
        let cap_hz = (next.kind.cap_hz() * scale).clamp(400.0, self.rate * 0.42);
        let cone_cutoff =
            (next.kind.cone_hz() * scale * (1.0 - 0.30 * next.mic)).clamp(900.0, self.rate * 0.45);
        self.mic_coeffs = [
            BiquadCoefficients::low_shelf(
                rate,
                (165.0 * scale).min(self.rate * 0.4),
                0.707,
                proximity_db,
            ),
            BiquadCoefficients::peaking(rate, cap_hz, 0.95, cap_presence_db),
        ];
        self.cone_coeff = BiquadCoefficients::lowpass(rate, cone_cutoff, FRAC_1_SQRT_2);
        for channel in &mut self.mic {
            for (filter, coeff) in channel.iter_mut().zip(self.mic_coeffs) {
                filter.set_coefficients(coeff);
                if switched {
                    filter.reset();
                }
            }
        }
        for channel in &mut self.cone {
            for filter in channel.iter_mut() {
                filter.set_coefficients(self.cone_coeff);
                if switched {
                    filter.reset();
                }
            }
        }
        self.active = Some(next);
        self.response_stale = true;
    }

    /// Spider/surround excursion stiffness: unity small-signal slope, gentle symmetric soft
    /// compression under heavy excursion so palm-mutes bloom naturally without harshness.
    #[inline]
    fn spider(sample: f32, drive: f32, env: &mut f32) -> f32 {
        if drive <= 1.0e-4 {
            return sample;
        }
        let abs = sample.abs();
        let coeff = if abs > *env { 0.08 } else { 0.0015 };
        *env += (abs - *env) * coeff;
        if *env < 1.0e-30 {
            *env = 0.0;
        }
        let k = 1.6 * drive;
        let pushed = sample * (1.0 + 0.35 * drive);
        // Smooth rational compliance curve `(x / sqrt(1 + (k*x)^2))` preserves unity slope at
        // zero (apart from the gentle makeup `1 + 0.35*drive` when driven) and adds smooth odd
        // cone-breakup harmonics that the paper-cone filter immediately shapes.
        let compressed = pushed / (1.0 + (k * pushed) * (k * pushed)).sqrt();
        // Dynamic voice-coil thermal/excursion sag trims sustained walls slightly less than peaks.
        compressed / (1.0 + 0.22 * drive * *env)
    }

    fn publish(&mut self) {
        let Some(cfg) = self.active else {
            return;
        };
        let rate = f64::from(self.rate);
        let Some(radiator) = self.bodies.get(cfg.kind.index()) else {
            return;
        };
        if std::mem::take(&mut self.response_stale) {
            for (index, db) in self.response.iter_mut().enumerate() {
                let hz = response_hz(index);
                *db = radiator.response_db(hz)
                    + self.mic_coeffs[0].magnitude_db(hz, rate)
                    + self.mic_coeffs[1].magnitude_db(hz, rate)
                    + 2.0 * self.cone_coeff.magnitude_db(hz, rate);
            }
        }
        let mut frame = ResonanceFrame {
            kind: ResonanceKind::Cabinet,
            input: self.input.get(),
            output: self.output.get(),
            response: self.response,
            values: [
                cfg.kind.index() as f32,
                cfg.mic,
                cfg.size,
                self.drive,
                self.air,
                self.params.at(WIDTH),
                self.cones[0],
                self.cones[1],
            ],
            ..ResonanceFrame::default()
        };
        radiator.observe(&mut frame.modes);
        for (index, hz) in frame.mode_hz.iter_mut().enumerate() {
            *hz = if index < radiator.len() {
                radiator.mode_hz(index)
            } else {
                0.0
            };
        }
        self.capture.publish(&frame);
    }
}

impl Parameterized for GuitarCabinet {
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

impl Effect for GuitarCabinet {
    fn descriptor(&self) -> PluginDescriptor {
        PluginDescriptor::effect(
            Self::ID,
            "Guitar Cabinet",
            "Physical guitar speaker enclosures with paper-cone breakup, spider compliance and mic placement",
            PluginCategory::Distortion,
        )
    }

    fn prepare(&mut self, ctx: &PrepareContext) {
        self.rate = sane_rate(ctx.sample_rate);
        self.bodies = CabinetKind::ALL
            .iter()
            .map(|kind| {
                let mut radiator = Radiator::default();
                radiator.prepare(kind.spec(), 1.0, self.rate);
                radiator
            })
            .collect();
        self.room.prepare(self.rate);
        self.active = None;
        self.reset();
    }

    fn reset(&mut self) {
        for radiator in &mut self.bodies {
            radiator.reset();
        }
        for filter in self
            .mic
            .iter_mut()
            .flatten()
            .chain(self.cone.iter_mut().flatten())
        {
            filter.reset();
        }
        self.room.reset();
        self.excursion = [0.0; 2];
        self.cones = [0.0; 2];
        self.phase = 0;
        self.ticks = 0;
        self.mix = self.params.at(MIX);
        self.gain = db_to_gain(self.params.at(OUTPUT));
        self.drive = self.params.at(SPEAKER_DRIVE);
        self.air = self.params.at(AIR);
        self.input.reset();
        self.output.reset();
    }

    fn process(&mut self, buffer: &mut AudioBuffer, ctx: &ProcessContext) {
        if self.bodies.is_empty() {
            return;
        }
        self.arrange();
        let Some(cfg) = self.active else {
            return;
        };
        let frames = buffer.frame_count().min(ctx.block_frames);
        let stereo = buffer.channel_count() >= 2;
        let width = self.params.at(WIDTH).clamp(0.0, 1.0);
        let mix_target = self.params.at(MIX).clamp(0.0, 1.0);
        let gain_target = db_to_gain(self.params.at(OUTPUT));
        let drive_target = self.params.at(SPEAKER_DRIVE).clamp(0.0, 1.0);
        let air_target = self.params.at(AIR).clamp(0.0, 1.0);
        let watching = self.capture.is_watched();

        let mut start = 0;
        while start < frames {
            let length = (TICK - self.phase).min(frames - start);
            let (mut mid, mut side) = ([0.0_f32; TICK], [0.0_f32; TICK]);
            let mut heard = 0.0_f32;
            {
                let channels = buffer.channels_mut();
                for offset in 0..length {
                    let left = channels[0][start + offset];
                    let right = if stereo {
                        channels[1][start + offset]
                    } else {
                        left
                    };
                    let (left, right) = (finite(left), finite(right));
                    heard = heard.max(left.abs()).max(right.abs());
                    mid[offset] = 0.5 * (left + right);
                    side[offset] = 0.5 * (right - left);
                }
            }
            let (gain_from, mix_from, drive_from, air_from) =
                (self.gain, self.mix, self.drive, self.air);
            self.mix += 0.25 * (mix_target - self.mix);
            self.gain += 0.25 * (gain_target - self.gain);
            self.drive += 0.25 * (drive_target - self.drive);
            self.air += 0.25 * (air_target - self.air);

            let (dry_mid, dry_side) = (mid, side);
            for offset in 0..length {
                let ramp = (offset + 1) as f32 / length as f32;
                let drv = drive_from + (self.drive - drive_from) * ramp;
                mid[offset] = Self::spider(mid[offset], drv, &mut self.excursion[0]);
                side[offset] = Self::spider(side[offset], drv, &mut self.excursion[1]);
            }
            if watching {
                // Past the suspension and before the box, which is where the cones are.
                for (cone, way) in self.cones.iter_mut().zip([-1.0, 1.0]) {
                    let swing = mid[..length]
                        .iter()
                        .zip(&side[..length])
                        .fold(0.0_f32, |swing, (mid, side)| {
                            swing.max((mid + way * side).abs())
                        });
                    *cone = cone.max(swing);
                }
            }
            if let Some(radiator) = self.bodies.get_mut(cfg.kind.index()) {
                radiator.process(&mut mid[..length], &mut side[..length], 1.0, width);
            }
            let [mid_mic, side_mic] = &mut self.mic;
            let [mid_cone, side_cone] = &mut self.cone;
            for offset in 0..length {
                let ramp = (offset + 1) as f32 / length as f32;
                let mix = mix_from + (self.mix - mix_from) * ramp;
                let air = air_from + (self.air - air_from) * ramp;

                let mut wet_mid = mid_mic
                    .iter_mut()
                    .chain(mid_cone.iter_mut())
                    .fold(mid[offset], |s, f| f.process_sample(s));
                let mut wet_side = side_mic
                    .iter_mut()
                    .chain(side_cone.iter_mut())
                    .fold(side[offset], |s, f| f.process_sample(s));
                let (room_mid, room_side) = self.room.step(wet_mid);
                wet_mid += air * 0.16 * room_mid;
                wet_side += air * width * 0.24 * room_side;

                mid[offset] = (1.0 - mix) * dry_mid[offset] + mix * wet_mid;
                side[offset] = (1.0 - mix) * dry_side[offset] + mix * wet_side;
            }
            let mut out = 0.0_f32;
            let channels = buffer.channels_mut();
            for offset in 0..length {
                let ramp = (offset + 1) as f32 / length as f32;
                let gain = gain_from + (self.gain - gain_from) * ramp;
                let (left, right) = (
                    (mid[offset] - side[offset]) * gain,
                    (mid[offset] + side[offset]) * gain,
                );
                out = out.max(left.abs()).max(right.abs());
                if stereo {
                    channels[0][start + offset] = left;
                    channels[1][start + offset] = right;
                } else {
                    channels[0][start + offset] = mid[offset] * gain;
                }
            }
            self.input.feed(heard);
            self.output.feed(out);
            self.phase += length;
            start += length;
            if self.phase == TICK {
                self.phase = 0;
                if let Some(radiator) = self.bodies.get_mut(cfg.kind.index()) {
                    radiator.tick();
                }
                self.ticks = self.ticks.wrapping_add(1);
                if watching {
                    if self.ticks.is_multiple_of(PUBLISH_TICKS) {
                        self.publish();
                    }
                    for cone in &mut self.cones {
                        *cone *= CONE_FALL;
                    }
                }
            }
        }
    }

    fn tail_frames(&self) -> usize {
        (self.rate * 0.6) as usize
    }

    fn resonance_monitor(&self) -> Option<Arc<ResonanceMonitor>> {
        Some(self.capture.monitor())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{count_allocations, goertzel, rms};

    const RATE: f64 = 48_000.0;

    fn prepared() -> GuitarCabinet {
        let mut cab = GuitarCabinet::new();
        cab.prepare(&PrepareContext::new(RATE, 512, 2));
        cab
    }

    fn render_impulse(cab: &mut GuitarCabinet, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let mut left = Vec::with_capacity(frames);
        let mut right = Vec::with_capacity(frames);
        let mut start = 0;
        while start < frames {
            let block = 256.min(frames - start);
            let mut buffer = AudioBuffer::stereo(block, RATE);
            if start == 0 {
                buffer.channel_mut(0)[0] = 0.8;
                buffer.channel_mut(1)[0] = 0.8;
            }
            cab.process(
                &mut buffer,
                &ProcessContext::realtime(RATE, block, start as u64, 120.0, true),
            );
            left.extend_from_slice(buffer.channel(0));
            right.extend_from_slice(buffer.channel(1));
            start += block;
        }
        (left, right)
    }

    #[test]
    fn closed_4x12_tames_high_frequency_fizz_and_punches_sealed_low_end() {
        let mut closed = prepared();
        closed.set_param(ParamId(CABINET), 2.0); // 4x12 Closed
        closed.set_param(ParamId(SPEAKER_DRIVE), 0.0);
        closed.set_param(ParamId(AIR), 0.0);
        closed.reset();
        let (l_closed, r_closed) = render_impulse(&mut closed, 16_384);
        let mid_closed: Vec<f32> = l_closed
            .iter()
            .zip(&r_closed)
            .map(|(l, r)| 0.5 * (l + r))
            .collect();

        let mut open = prepared();
        open.set_param(ParamId(CABINET), 0.0); // 1x12 Open
        open.set_param(ParamId(SPEAKER_DRIVE), 0.0);
        open.set_param(ParamId(AIR), 0.0);
        open.reset();
        let (l_open, r_open) = render_impulse(&mut open, 16_384);
        let mid_open: Vec<f32> = l_open
            .iter()
            .zip(&r_open)
            .map(|(l, r)| 0.5 * (l + r))
            .collect();

        let at = |sig: &[f32], hz: f64| goertzel(sig, RATE, hz);
        // Steep paper-cone cliff strips harsh distortion fizz at 9 kHz by >25 dB relative to 2.4 kHz.
        assert!(
            at(&mid_closed, 2_360.0) > at(&mid_closed, 9_000.0) * 20.0,
            "2.36k={} vs 9k={}",
            at(&mid_closed, 2_360.0),
            at(&mid_closed, 9_000.0)
        );
        // 4x12 sealed Helmholtz thump around 116 Hz stands noticeably stronger than 1x12 open back.
        assert!(
            at(&mid_closed, 116.0) / at(&mid_closed, 600.0).max(1.0e-9)
                > at(&mid_open, 116.0) / at(&mid_open, 600.0).max(1.0e-9) * 1.25
        );
    }

    #[test]
    fn moving_mic_toward_cone_edge_softens_top_bite_and_warms_proximity_lows() {
        let measure = |mic: f32| {
            let mut cab = prepared();
            cab.set_param(ParamId(MIC_POS), mic);
            cab.set_param(ParamId(SPEAKER_DRIVE), 0.0);
            cab.set_param(ParamId(AIR), 0.0);
            cab.reset();
            let (l, r) = render_impulse(&mut cab, 12_000);
            let mid: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect();
            goertzel(&mid, RATE, 4_200.0) / goertzel(&mid, RATE, 140.0).max(1.0e-9)
        };
        let cap_ratio = measure(0.0);
        let edge_ratio = measure(1.0);
        assert!(
            edge_ratio < cap_ratio * 0.55,
            "off-axis cone edge mic must tame high bite relative to proximity lows: cap={cap_ratio}, edge={edge_ratio}"
        );
    }

    #[test]
    fn stereo_spread_folds_cleanly_to_mono_and_allocates_nothing() {
        let mut wide = prepared();
        wide.set_param(ParamId(WIDTH), 1.0);
        wide.set_param(ParamId(AIR), 0.4);
        wide.reset();
        let (wl, wr) = render_impulse(&mut wide, 8_192);
        let side: Vec<f32> = wl.iter().zip(&wr).map(|(l, r)| l - r).collect();
        assert!(
            rms(&side) > 1.0e-4,
            "baffle modes and room air should widen stereo"
        );

        let mut mono = prepared();
        mono.set_param(ParamId(WIDTH), 0.0);
        mono.set_param(ParamId(AIR), 0.4);
        mono.reset();
        let (ml, mr) = render_impulse(&mut mono, 8_192);
        for ((l, r), (nl, nr)) in wl.iter().zip(&wr).zip(ml.iter().zip(&mr)) {
            assert!((nl - nr).abs() < 1.0e-6);
            assert!(((l + r) - (nl + nr)).abs() < 1.0e-5);
        }

        let mut buffer = AudioBuffer::stereo(256, RATE);
        let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
        let allocations = count_allocations(|| {
            for choice in 0..4 {
                wide.set_param(ParamId(CABINET), choice as f32);
                wide.set_param(ParamId(MIC_POS), choice as f32 * 0.3);
                wide.process(&mut buffer, &ctx);
            }
        });
        assert_eq!(allocations, 0);
    }

    #[test]
    fn watched_cabinet_publishes_live_modes_and_response_curve() {
        let mut cab = prepared();
        let monitor = cab.resonance_monitor().unwrap();
        monitor.watch(true);
        let _ = render_impulse(&mut cab, 2_048);
        let frame = monitor.read().unwrap();
        assert_eq!(frame.kind, ResonanceKind::Cabinet);
        assert!(
            (frame.mode_hz[0] - 116.0).abs() < 1.0,
            "{}",
            frame.mode_hz[0]
        );
        assert!(frame.modes.iter().any(|m| *m != 0.0));
        assert!(
            frame.response[RESONANCE_RESPONSE - 1] < frame.response[RESONANCE_RESPONSE / 2] - 20.0
        );
    }

    /// Two seconds of a steady hum, louder on the left, and the last frame of it.
    fn hum(cab: &mut GuitarCabinet, watch: bool) -> (Vec<f32>, Option<ResonanceFrame>) {
        let monitor = cab.resonance_monitor().unwrap();
        monitor.watch(watch);
        let mut heard = Vec::new();
        for block in 0..375 {
            let mut buffer = AudioBuffer::stereo(256, RATE);
            for (samples, level) in buffer.channels_mut().iter_mut().zip([0.8, 0.2]) {
                for (n, sample) in samples.iter_mut().enumerate() {
                    let t = (block * 256 + n) as f32 / RATE as f32;
                    *sample = (TAU * 110.0 * t).sin() * level;
                }
            }
            let ctx = ProcessContext::realtime(RATE, 256, 0, 120.0, true);
            cab.process(&mut buffer, &ctx);
            heard.extend(buffer.channels().iter().flatten());
        }
        (heard, monitor.read())
    }

    #[test]
    fn a_watched_cabinet_says_which_it_is_how_it_is_miked_and_how_far_its_cones_go() {
        for (index, drive) in [(0, 0.0), (1, 0.5), (3, 1.0)] {
            let mut cab = prepared();
            for (id, value) in [
                (CABINET, index as f32),
                (MIC_POS, 0.75),
                (SPEAKER_DRIVE, drive),
                (SIZE, 1.2),
                (AIR, 0.4),
                (WIDTH, 0.6),
            ] {
                cab.set_param(ParamId(id), value);
            }
            cab.reset();
            let (_, frame) = hum(&mut cab, true);
            let [kind, mic, size, driven, room, width, left, right] = frame.unwrap().values;
            assert_eq!(CabinetKind::of(kind), CabinetKind::ALL[index]);
            assert_eq!(
                [mic, size, driven, room, width],
                [0.75, 1.2, drive, 0.4, 0.6]
            );
            assert!(left > 2.0 * right && right > 0.0, "{left} and {right}");
            if drive == 0.0 {
                // A suspension that does not resist lets a cone go as far as it is pushed.
                assert!((left - 0.8).abs() < 0.05 && (right - 0.2).abs() < 0.05);
            } else {
                // One that does holds it back from where the makeup would have sent it.
                assert!(left < 0.9 * 0.8 * (1.0 + 0.35 * drive), "{left}");
            }
        }
    }

    #[test]
    fn watching_a_cabinet_changes_nothing_it_plays() {
        let (alone, unwatched) = hum(&mut prepared(), false);
        assert_eq!(unwatched, None);
        let (watched, frame) = hum(&mut prepared(), true);
        assert!(frame.is_some());
        assert!(
            alone
                .iter()
                .zip(&watched)
                .all(|(a, b)| a.to_bits() == b.to_bits())
        );
    }
}
