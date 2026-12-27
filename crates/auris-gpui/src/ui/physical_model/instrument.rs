//! Instrument layouts shared by the editor and read-only track tiles.
//! Coordinates are in a 1000 by 440 drawing, including all hit regions.
//!
//! [`Kind`] is the picture a model gets, and a model is several instruments: its `instrument`,
//! `bar`, `bell` or `registration` selector chooses one and `technique` how it is played. Both
//! arrive as a [`Choice`], so a viola is strung as a viola and a rolled drum is held, not struck.
//! The pictures themselves are in the modules beside this one, one per family.
use super::super::{paint, physical_bodies::polygon};
use super::kit::KitStyle;
use super::*;
use gpui::{App, Window, point, size};

/// Which bowed instrument is strung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bowing {
    Section,
    Violin,
    Viola,
    Cello,
    Contrabass,
    Erhu,
    MorinKhuur,
    HurdyGurdy,
}

/// The plucked instruments that are stopped along a neck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lutes {
    Shamisen,
    Ukulele,
    Sitar,
    Banjo,
    Oud,
}

/// What the mallets strike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bars {
    Marimba,
    Vibraphone,
    Xylophone,
    Glockenspiel,
    Tine,
    ToyPiano,
}

/// What an electric piano's keys set going.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pianos {
    Tine,
    Reed,
    Clavinet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Bells {
    Cast,
    Tubular,
    Hand,
    Bowl,
}

/// Tuned shells played with the hands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pans {
    Handpan,
    TongueDrum,
    GlassHarp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Drums {
    Timpani,
    Taiko,
    Tom,
    Synth,
    Agogo,
    Woodblock,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Winds {
    Clarinet,
    Oboe,
    CorAnglais,
    Bassoon,
    AltoSax,
    TenorSax,
    SopranoSax,
    BaritoneSax,
    Bagpipe,
    Shanai,
    Duduk,
    Whistle,
    Flute,
    Piccolo,
    Shakuhachi,
    Dizi,
    PanFlute,
    Ocarina,
    Bottle,
    Xun,
    Trumpet,
    Horn,
    Trombone,
    Tuba,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Organs {
    Tonewheel,
    Pipe,
    Accordion,
    Harmonica,
    Melodica,
    Cathedral,
    Combo,
    House,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Bass,
    /// A bowed instrument, and whether it is being plucked instead.
    Bowed(Bowing, bool),
    Harp,
    Koto,
    Lute(Lutes),
    Dulcimer,
    Mallet(Bars),
    Electric(Pianos),
    /// A bell, and whether it is rubbed rather than struck.
    Bell(Bells, bool),
    /// A tuned shell, and whether it is rubbed rather than struck.
    Pan(Pans, bool),
    /// A drum, and whether it is rolled.
    Drum(Drums, bool),
    Kit(KitStyle),
    Pads,
    /// A wind instrument, and the mute in its bell where it is brass.
    Wind(Winds, u8),
    Organ(Organs),
    Choir,
    /// An oscillator, and the note its keyboard is centred on.
    Synth(u8),
}
use Kind::*;

const PADS: [u8; 12] = [36, 35, 38, 39, 37, 42, 46, 49, 51, 56, 41, 45];
/// A koto in *hira-joshi*, string one nearest the player.
pub(super) const KOTO: [u8; 13] = [62, 55, 57, 58, 62, 63, 67, 69, 70, 74, 75, 79, 81];
/// The fixed bridge a koto is plucked beside, and the sounding length of its lowest string.
const KOTO_BRIDGE: f32 = 900.;
const KOTO_LENGTH: f32 = 780.;

/// The note an oscillator's keyboard is centred on: a bass patch is played two octaves down.
pub(crate) fn audition_low(id: &str) -> u8 {
    if id.ends_with(".bass") || id.contains("_bass") {
        36
    } else {
        60
    }
}

impl Kind {
    pub(super) fn of(id: &str, choice: Choice) -> Option<Self> {
        let pick = choice.instrument;
        let second = choice.technique == 1;
        Some(match id {
            "auris.physical.bass" => Bass,
            "auris.physical.violin" => Bowed(
                match pick {
                    0 => Bowing::Section,
                    1 => Bowing::Violin,
                    2 => Bowing::Viola,
                    3 => Bowing::Cello,
                    _ => Bowing::Contrabass,
                },
                second,
            ),
            "auris.physical.erhu" => Bowed(
                match pick {
                    0 => Bowing::Erhu,
                    1 => Bowing::MorinKhuur,
                    _ => Bowing::HurdyGurdy,
                },
                second,
            ),
            "auris.physical.harp" => Harp,
            "auris.physical.koto" => match pick {
                0 => Koto,
                1 => Lute(Lutes::Shamisen),
                _ => Lute(Lutes::Ukulele),
            },
            "auris.physical.sitar" => Lute(match pick {
                0 => Lutes::Sitar,
                1 => Lutes::Banjo,
                _ => Lutes::Oud,
            }),
            "auris.physical.hammered_dulcimer" => Dulcimer,
            "auris.physical.mallet" => Mallet(match pick {
                0 => Bars::Marimba,
                1 => Bars::Vibraphone,
                2 => Bars::Xylophone,
                3 => Bars::Glockenspiel,
                4 => Bars::Tine,
                _ => Bars::ToyPiano,
            }),
            "auris.physical.electric_piano" => Electric(match pick {
                0 => Pianos::Tine,
                1 => Pianos::Reed,
                _ => Pianos::Clavinet,
            }),
            "auris.physical.bell" => Bell(
                match pick {
                    0 => Bells::Cast,
                    1 => Bells::Tubular,
                    2 => Bells::Hand,
                    _ => Bells::Bowl,
                },
                second,
            ),
            "auris.physical.handpan" => Pan(
                match pick {
                    0 => Pans::Handpan,
                    1 => Pans::TongueDrum,
                    _ => Pans::GlassHarp,
                },
                second,
            ),
            "auris.physical.timpani" => Drum(Drums::Timpani, second),
            "auris.physical.taiko" => Drum(
                match pick {
                    0 => Drums::Taiko,
                    1 => Drums::Tom,
                    2 => Drums::Synth,
                    3 => Drums::Agogo,
                    _ => Drums::Woodblock,
                },
                second,
            ),
            "auris.physical.clarinet" => Wind(
                match pick {
                    0 => Winds::Clarinet,
                    1 => Winds::Oboe,
                    2 => Winds::CorAnglais,
                    _ => Winds::Bassoon,
                },
                0,
            ),
            "auris.physical.saxophone" => Wind(
                match pick {
                    0 => Winds::AltoSax,
                    1 => Winds::TenorSax,
                    2 => Winds::SopranoSax,
                    _ => Winds::BaritoneSax,
                },
                0,
            ),
            "auris.physical.bagpipe" => Wind(
                match pick {
                    0 => Winds::Bagpipe,
                    1 => Winds::Shanai,
                    _ => Winds::Duduk,
                },
                0,
            ),
            "auris.physical.tin_whistle" => Wind(
                match pick {
                    0 => Winds::Whistle,
                    1 => Winds::Flute,
                    _ => Winds::Piccolo,
                },
                0,
            ),
            "auris.physical.shakuhachi" => Wind(
                match pick {
                    0 => Winds::Shakuhachi,
                    1 => Winds::Dizi,
                    _ => Winds::PanFlute,
                },
                0,
            ),
            "auris.physical.ocarina" => Wind(
                match pick {
                    0 => Winds::Ocarina,
                    1 => Winds::Bottle,
                    _ => Winds::Xun,
                },
                0,
            ),
            "auris.physical.brass" => Wind(
                match pick {
                    0 => Winds::Trumpet,
                    1 => Winds::Horn,
                    2 => Winds::Trombone,
                    _ => Winds::Tuba,
                },
                choice.mute.min(3),
            ),
            "auris.physical.organ" => Organ(match pick {
                0 => Organs::Tonewheel,
                1 => Organs::Pipe,
                2 => Organs::Accordion,
                3 => Organs::Harmonica,
                4 => Organs::Melodica,
                5 => Organs::Cathedral,
                6 => Organs::Combo,
                _ => Organs::House,
            }),
            "auris.physical.choir" => Choir,
            id if is_electro_kit(id) => Pads,
            id if is_oscillator_model(id) => Synth(audition_low(id)),
            id => Kit(KitStyle::of(id)?),
        })
    }
    fn aspect(self) -> Option<f32> {
        match self {
            Bass => Some(1.25),
            Bowed(Bowing::Erhu | Bowing::MorinKhuur | Bowing::HurdyGurdy, _) => Some(1.4),
            Bowed(..) => Some(1.7),
            Harp => Some(4.),
            Koto => Some(3.2),
            Lute(Lutes::Shamisen | Lutes::Banjo) => Some(1.),
            Lute(Lutes::Ukulele) => Some(1.25),
            Lute(Lutes::Sitar | Lutes::Oud) => Some(1.5),
            Dulcimer => Some(2.2),
            _ => None,
        }
    }
    /// The open strings of an instrument stopped along a neck, lowest first. A section plays
    /// the instrument of the register its octave buttons have chosen.
    pub(super) fn tuning(self, shift: i8) -> &'static [u8] {
        const VIOLIN: [u8; 4] = [55, 62, 69, 76];
        const VIOLA: [u8; 4] = [48, 55, 62, 69];
        const CELLO: [u8; 4] = [36, 43, 50, 57];
        const CONTRABASS: [u8; 4] = [28, 33, 38, 43];
        match self {
            Bass => &CONTRABASS,
            Bowed(bowing, _) => match bowing {
                Bowing::Section => match shift {
                    0.. => &VIOLIN,
                    -12..=-1 => &VIOLA,
                    -24..=-13 => &CELLO,
                    _ => &CONTRABASS,
                },
                Bowing::Violin => &VIOLIN,
                Bowing::Viola => &VIOLA,
                Bowing::Cello => &CELLO,
                Bowing::Contrabass => &CONTRABASS,
                Bowing::Erhu => &[62, 69],
                Bowing::MorinKhuur => &[53, 58],
                Bowing::HurdyGurdy => &[67],
            },
            Lute(lute) => match lute {
                Lutes::Shamisen => &[48, 53, 60],
                Lutes::Ukulele => &[60, 64, 67, 69],
                Lutes::Sitar => &[37, 42, 49, 54],
                Lutes::Banjo => &[50, 55, 59, 62],
                Lutes::Oud => &[36, 41, 45, 50, 55, 60],
            },
            _ => &[],
        }
    }
    pub(super) fn has_keys(self) -> bool {
        matches!(
            self,
            Synth(_) | Organ(_) | Electric(_) | Bell(..) | Pan(..) | Drum(..) | Wind(..) | Choir
        )
    }
    /// Whether the picture is moved by octaves: a keyboard is, and so is a section, whose
    /// octave chooses which of its instruments is strung.
    pub(super) fn has_octaves(self) -> bool {
        self.has_keys() || matches!(self, Bowed(Bowing::Section, _))
    }
    /// How far the picture may be moved from where it opens, in semitones: a keyboard between the
    /// second octave MIDI has and the last whose keys it still counts.
    fn shifts(self) -> std::ops::RangeInclusive<i8> {
        if matches!(self, Bowed(Bowing::Section, _)) {
            return -36..=0;
        }
        let low = self.low() as i8;
        12 - low..=96 - low
    }
    /// Whether the octave buttons may bring the picture to `shift` semitones from where it opens.
    pub(super) fn reaches(self, shift: i8) -> bool {
        self.shifts().contains(&shift)
    }
    /// The shift nearest `shift` that the picture reaches.
    pub(super) fn nearest_shift(self, shift: i8) -> i8 {
        let shifts = self.shifts();
        shift.clamp(*shifts.start(), *shifts.end())
    }
    /// The lowest key under the picture when it is moved `shift` semitones.
    pub(super) fn lowest_key(self, shift: i8) -> u8 {
        self.low()
            .saturating_add_signed(shift)
            .min(127)
            .saturating_sub(12)
    }
    pub(super) fn low(self) -> u8 {
        match self {
            Synth(n) => n,
            Drum(Drums::Timpani | Drums::Taiko, _) => 36,
            Drum(Drums::Tom | Drums::Synth, _) => 48,
            Wind(Winds::Bassoon | Winds::BaritoneSax | Winds::Tuba, _) => 36,
            Wind(Winds::TenorSax | Winds::Trombone | Winds::Horn | Winds::CorAnglais, _) => 48,
            Wind(Winds::Piccolo, _) => 72,
            _ => 60,
        }
    }
    /// Whether a press pulls a string aside and the note starts when it is let go.
    pub(super) fn plucked(self) -> bool {
        matches!(self, Bass | Harp | Koto | Lute(_) | Bowed(_, true))
    }
    pub(super) fn courses(self) -> (u8, usize) {
        match self {
            Harp => (24, 80),
            Dulcimer => (43, 37),
            Koto => (0, KOTO.len()),
            _ => (48, 37),
        }
    }
    /// The note course `lane` plays.
    fn course_pitch(self, lane: usize) -> u8 {
        match self {
            Koto => KOTO[lane.min(KOTO.len() - 1)],
            _ => self.courses().0 + lane as u8,
        }
    }
    pub(super) fn hit(self, x: f32, y: f32, selected: u8, shift: i8) -> Option<Touch> {
        let mut t = Touch {
            pitch: selected,
            lane: 0,
            at: 0.5,
            pull: 0.65,
            sounding: !self.plucked(),
        };
        match self {
            Bass | Bowed(..) | Lute(_) => {
                let open = self.tuning(shift);
                let (first, gap) = string_rows(open.len());
                let top = first - gap * (open.len() - 1) as f32 - gap / 2.;
                if !(115. ..=851.).contains(&x) || y < top || y >= first + gap / 2. {
                    return None;
                }
                t.lane = ((first - y) / gap)
                    .round()
                    .clamp(0., (open.len() - 1) as f32) as usize;
                let n = if x < 140. || x > stop(20) {
                    0
                } else {
                    (1..=20).find(|&n| stop(n) >= x)?
                };
                t.pitch = open[t.lane] + n;
                t.at = if x > stop(20) {
                    ((850. - x) / 710.).clamp(0.02, 0.45)
                } else {
                    0.16
                };
                t.pull = if matches!(self, Bowed(_, false)) {
                    0.7
                } else {
                    ((first - gap * t.lane as f32 - y) / (gap / 2.)).clamp(-1., 1.)
                };
            }
            Harp | Dulcimer | Mallet(_) => {
                let (low, n) = self.courses();
                if !(30. ..970.).contains(&x) {
                    return None;
                }
                t.lane = (((x - 30.) / 940.) * n as f32) as usize;
                let (mid, top, end) = course(self, t.lane);
                if y < top - 6. || y > end + 6. {
                    return None;
                }
                t.pitch = low + t.lane as u8;
                t.at = ((end - y) / (end - top)).clamp(0.02, 0.98);
                if self == Harp {
                    t.pull = ((x - mid) / 7.).clamp(-1., 1.);
                }
            }
            Koto => {
                let lane = ((y - koto_row(0)) / 24.).round();
                if !(0. ..=12.).contains(&lane) {
                    return None;
                }
                t.lane = lane as usize;
                let length = koto_length(KOTO[t.lane]);
                if x < KOTO_BRIDGE - length || x > KOTO_BRIDGE + 5. {
                    return None;
                }
                t.pitch = KOTO[t.lane];
                t.at = ((KOTO_BRIDGE - x) / length).clamp(0.02, 0.98);
                t.pull = ((koto_row(t.lane) - y) / 12.).clamp(-1., 1.);
            }
            Kit(style) => {
                let (lane, pitch, at) = style.hit(x, y)?;
                (t.lane, t.pitch, t.at) = (lane, pitch, at);
            }
            Pads => {
                if !(12. ..988.).contains(&x) || !(10. ..430.).contains(&y) {
                    return None;
                }
                let u = (x - 12.) / 244.;
                let v = (y - 10.) / 140.;
                if u.fract() > 0.96 || v.fract() > 0.94 {
                    return None;
                }
                t.lane = u as usize + 4 * v as usize;
                t.pitch = PADS[t.lane];
                t.at = v.fract();
            }
            _ if y >= 290. => {
                t.pitch = keyboard(self.low().saturating_add_signed(shift))
                    .filter(|k| k.contains(x, y))
                    .max_by_key(|k| k.black)?
                    .pitch;
                t.at = 0.25;
            }
            Electric(piano) => {
                let (lane, at) = super::struck::electric_hit(piano, x, y)?;
                t.lane = lane;
                t.pitch = self.lowest_key(shift).saturating_add(lane as u8).min(127);
                t.at = at;
            }
            Pan(pan, rubbed) => {
                let (lane, pitch, at) = super::struck::pan_hit(pan, rubbed, x, y, shift)?;
                (t.lane, t.pitch, t.at) = (lane, pitch, at);
            }
            Drum(drum, _) => {
                let middle = self.low().saturating_add_signed(shift);
                let (lane, pitch, at) = super::struck::drum_hit(drum, x, y, selected, middle)?;
                (t.lane, t.pitch, t.at) = (lane, pitch, at);
            }
            Bell(..) => {
                let (dx, dy) = (x - 500., y - 141.);
                if dx.hypot(dy) > 128. {
                    return None;
                }
                t.at = dx.atan2(-dy).rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
            }
            _ => {
                if !(24. ..976.).contains(&x) || !(12. ..276.).contains(&y) {
                    return None;
                }
                t.at = (x - 24.) / 952.;
                t.pull = ((141. - y) / 128.).clamp(-1., 1.);
            }
        }
        Some(t)
    }
}
/// Where fret `n` stops a string that runs from the nut at 140 to the bridge at 850.
pub(super) fn stop(n: u8) -> f32 {
    850. - 710. * (-f32::from(n) / 12.).exp2()
}
/// The height of the lowest of `count` strings along a neck, and the gap to the next.
pub(super) fn string_rows(count: usize) -> (f32, f32) {
    let gap = match count {
        0 | 1 => 48.,
        2 => 40.,
        3 | 4 => 32.,
        5 => 27.,
        _ => 22.,
    };
    (220. + gap * (count.max(1) - 1) as f32 / 2., gap)
}
fn koto_row(lane: usize) -> f32 {
    64. + 24. * lane as f32
}
/// How much of a koto's string sounds at `pitch`: the movable bridge stands that far from the
/// fixed one.
fn koto_length(pitch: u8) -> f32 {
    KOTO_LENGTH * (-(f32::from(pitch) - 55.) / 12.).exp2()
}
/// The koto string a note is played on: its own if one is tuned to it, and otherwise the
/// nearest below, which the left hand presses sharp.
pub(super) fn koto_string(pitch: u8) -> usize {
    KOTO.iter()
        .enumerate()
        .filter(|(_, open)| **open <= pitch)
        .max_by_key(|(lane, open)| (**open, *lane))
        .map_or(1, |(lane, _)| lane)
}
pub(super) fn course(kind: Kind, i: usize) -> (f32, f32, f32) {
    let (_, n) = kind.courses();
    let t = (i as f32 + 0.5) / n as f32;
    let x = 30. + 940. * t;
    match kind {
        Harp => (x, 58. + 50. * (t * 5.).sin() + 62. * t, 399. - 242. * t),
        Dulcimer => (x, 27. + 83. * t, 412. - 83. * t),
        // Bars over their resonators, and tines standing on the comb they are clamped in.
        Mallet(Bars::Marimba) => (x, 24. + 62. * t, 280. - 62. * t),
        Mallet(Bars::Vibraphone) => (x, 34. + 44. * t, 270. - 44. * t),
        Mallet(Bars::Xylophone) => (x, 40. + 66. * t, 264. - 66. * t),
        Mallet(Bars::Glockenspiel) => (x, 92. + 62. * t, 348. - 62. * t),
        Mallet(Bars::Tine) => (x, 60. + 236. * t, 372.),
        Mallet(Bars::ToyPiano) => (x, 46. + 196. * t, 330.),
        _ => (x, 32. + 105. * t, 405. - 105. * t),
    }
}
pub(super) struct KeyRect {
    pub(super) pitch: u8,
    pub(super) x: f32,
    pub(super) black: bool,
}
impl KeyRect {
    fn width(&self) -> f32 {
        if self.black { 27. } else { 44. }
    }
    fn height(&self) -> f32 {
        if self.black { 85. } else { 140. }
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        (self.x - x).abs() <= self.width() / 2. && y < 290. + self.height()
    }
}
pub(super) fn keyboard(low: u8) -> impl Iterator<Item = KeyRect> {
    let mut left = 16.;
    (low.saturating_sub(12)..=low.saturating_add(24).min(127)).map(move |pitch| {
        let black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
        let x = if black {
            left
        } else {
            left += 44.;
            left - 22.
        };
        KeyRect { pitch, x, black }
    })
}
fn coords(b: Bounds<Pixels>, pos: Point<Pixels>) -> (f32, f32) {
    let (x, y) = paint::unit_of(b, pos);
    (x * 1000., (1. - y) * 440.)
}
fn begin(app: &mut AurisApp, track: TrackId, t: Touch) {
    app.physical_view.pitch = t.pitch;
    if t.sounding {
        app.session
            .touch_instrument(track, t.pitch, t.at, touch_velocity(t.pull));
    }
    app.physical_view.touch = Some(t);
}
pub(super) fn drag(
    app: &mut AurisApp,
    track: TrackId,
    kind: Kind,
    pos: Point<Pixels>,
    cx: &mut Context<AurisApp>,
) {
    let (Some(b), Some(mut old)) = (
        app.physical_view.instrument_bounds.get(),
        app.physical_view.touch,
    ) else {
        return;
    };
    let (x, y) = coords(b, pos);
    let shift = app.physical_view.key_shift;
    // Interpolate in keyboard space, so the exposed white fronts skip accidentals.
    if let Some((a, b)) = app.physical_view.key_pointer {
        app.physical_view.key_pointer = Some((x, y));
        let steps = ((x - a).abs().max((y - b).abs()) / 6.).ceil().max(1.) as usize;
        for step in 1..=steps {
            let t = step as f32 / steps as f32;
            let py = b + (y - b) * t;
            let next = if py >= 290. {
                kind.hit(a + (x - a) * t, py, old.pitch, shift)
            } else {
                None
            };
            if old.sounding.then_some(old.pitch) == next.map(|touch| touch.pitch) {
                continue;
            }
            if old.sounding {
                app.session.note_off(track, old.pitch);
            }
            if let Some(touch) = next {
                begin(app, track, touch);
                old = touch;
            } else {
                old.sounding = false;
                app.physical_view.touch = Some(old);
            }
        }
        cx.notify();
        return;
    }
    let Some(next) = kind.hit(x, y, old.pitch, shift) else {
        return;
    };
    if old.pitch == next.pitch {
        if !old.sounding {
            app.physical_view.touch = Some(next);
            cx.notify();
        }
        return;
    }
    match kind {
        // Every course on the way sounds: a glissando.
        Harp | Koto | Dulcimer | Mallet(_) => {
            let (mut lane, mut pitch) = (old.lane, old.pitch);
            while lane != next.lane {
                if old.sounding {
                    app.session.note_off(track, pitch);
                } else {
                    app.session.touch_instrument(track, pitch, old.at, 0.75);
                    app.physical_view.swept.insert(pitch);
                }
                lane = if next.lane > lane { lane + 1 } else { lane - 1 };
                pitch = kind.course_pitch(lane);
                if old.sounding && lane != next.lane {
                    app.session.touch_instrument(track, pitch, old.at, 0.7);
                }
            }
        }
        // A string left for another is let go, and sounds.
        _ if kind.plucked() => {
            app.session.touch_instrument(track, old.pitch, old.at, 0.75);
            app.physical_view.swept.insert(old.pitch);
        }
        _ if old.sounding => app.session.note_off(track, old.pitch),
        _ => {}
    }
    begin(app, track, next);
    cx.notify();
}

pub(super) struct Picture {
    pub(super) kind: Kind,
    pub(super) frame: MotionFrame,
    pub(super) theme: Theme,
    pub(super) gain: f32,
    pub(super) selected: u8,
    pub(super) shift: i8,
    pub(super) touch: Option<Touch>,
    pub(super) cycle: Vec<f32>,
    pub(super) language: Language,
    pub(super) surface: Option<Surface>,
    pub(super) effects: bool,
    /// An organ's four groups of stops, each from pushed in to drawn out.
    pub(super) dials: [f32; 4],
}
/// Where an organ's stops stand until its track says otherwise.
pub(super) const DIALS: [f32; 4] = [0.55, 0.9, 0.45, 0.22];

#[allow(clippy::too_many_arguments)]
pub(super) fn view(
    kind: Kind,
    frame: MotionFrame,
    view: &PhysicalView,
    theme: &Theme,
    cycle: Vec<f32>,
    dials: [f32; 4],
    language: Language,
    cx: &mut Context<AurisApp>,
) -> AnyElement {
    let layout = view.instrument_bounds.clone();
    let picture = Picture {
        kind,
        frame,
        theme: theme.clone(),
        gain: view.gain,
        selected: view.pitch,
        shift: view.key_shift,
        touch: view.touch,
        cycle,
        language,
        surface: (!matches!(kind, Synth(_) | Organ(_) | Choir | Pads | Kit(_)))
            .then(|| Surface::new(view, &frame, kind.aspect())),
        effects: !view.effects_disabled,
        dials,
    };
    let mut panel = div()
        .id("physical-motion")
        .debug_selector(|| "physical-motion".into())
        .w_full()
        .flex_shrink_0()
        .child(
            canvas(
                move |b, _, _| layout.set(Some(b)),
                move |b, _, w, cx| picture.draw(b, w, cx),
            )
            .size_full(),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |app, event: &MouseDownEvent, _, cx| {
                let Some(b) = app.physical_view.instrument_bounds.get() else {
                    return;
                };
                let (x, y) = coords(b, event.position);
                let Some(t) = kind.hit(x, y, app.physical_view.pitch, app.physical_view.key_shift)
                else {
                    return;
                };
                let Some((track, _)) = app.physical_view.source.as_ref() else {
                    return;
                };
                let track = *track;
                if !app.acquire_audio(cx) {
                    return;
                }
                app.release_physical_preview();
                if kind.has_keys() && y >= 290. {
                    app.physical_view.key_pointer = Some((x, y));
                }
                begin(app, track, t);
                cx.notify();
                cx.stop_propagation();
            }),
        )
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|app, _: &MouseUpEvent, _, cx| app.release_physical_body(cx)),
        );
    panel.style().aspect_ratio = Some(1000. / 440.);
    panel.into_any_element()
}
pub(super) fn thumbnail(
    kind: Kind,
    frame: MotionFrame,
    theme: Theme,
    language: Language,
) -> AnyElement {
    let picture = Picture {
        kind,
        frame,
        theme,
        gain: 24.,
        selected: kind.low(),
        shift: 0,
        touch: None,
        cycle: vec![],
        language,
        surface: kind.aspect().map(|a| Surface::board(&frame, 24., a)),
        effects: true,
        dials: DIALS,
    };
    canvas(
        |_, _, _| {},
        move |b, _, w, cx| {
            let width = b.size.width.min(b.size.height / 0.44);
            picture.draw(
                Bounds::new(
                    b.center() - point(width / 2., width * 0.22),
                    size(width, width * 0.44),
                ),
                w,
                cx,
            );
        },
    )
    .size_full()
    .into_any_element()
}

pub(super) struct Drawing<'a> {
    pub(super) p: &'a Picture,
    pub(super) b: Bounds<Pixels>,
    pub(super) s: Pixels,
}
impl Picture {
    fn draw(&self, b: Bounds<Pixels>, w: &mut Window, cx: &mut App) {
        if b.size.width < px(2.) {
            return;
        }
        let d = Drawing {
            p: self,
            b,
            s: b.size.width / 1000.,
        };
        paint::clipped(w, b, |w| match self.kind {
            Bass | Bowed(..) | Lute(_) => d.strings(w, cx),
            Harp | Mallet(_) | Dulcimer => d.courses(w, cx),
            Koto => d.koto(w, cx),
            Kit(style) => d.kit(w, cx, style),
            Pads => d.pads(w, cx),
            kind => {
                match kind {
                    Electric(piano) => d.electric(w, piano),
                    Bell(bell, rubbed) => d.bell(w, bell, rubbed),
                    Pan(pan, rubbed) => d.pan(w, cx, pan, rubbed),
                    Drum(drum, rolled) => d.drum(w, drum, rolled),
                    Wind(wind, mute) => d.wind(w, wind, mute),
                    Organ(organ) => d.organ(w, cx, organ),
                    _ => d.solo(w),
                }
                d.keys(w, cx);
            }
        });
    }
}
impl Drawing<'_> {
    pub(super) fn pt(&self, x: f32, y: f32) -> Point<Pixels> {
        point(self.b.left() + self.s * x, self.b.top() + self.s * y)
    }
    pub(super) fn rect(&self, x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
        Bounds::new(self.pt(x, y), size(self.s * width, self.s * height))
    }
    pub(super) fn fill(&self, w: &mut Window, r: [f32; 4], radius: f32, color: Hsla) {
        paint::rounded_rect(w, self.rect(r[0], r[1], r[2], r[3]), self.s * radius, color);
    }
    pub(super) fn dot(&self, w: &mut Window, x: f32, y: f32, r: f32, color: Hsla) {
        self.fill(w, [x - r, y - r, r * 2., r * 2.], r, color);
    }
    pub(super) fn line(&self, w: &mut Window, pts: &[(f32, f32)], width: f32, color: Hsla) {
        let path: Vec<_> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        paint::polyline(w, &path, (self.s * width).max(px(0.6)), color);
    }
    /// A filled outline.
    pub(super) fn poly(&self, w: &mut Window, pts: &[(f32, f32)], color: Hsla) {
        let path: Vec<_> = pts.iter().map(|&(x, y)| self.pt(x, y)).collect();
        polygon(w, &path, color);
    }
    /// The outline of an ellipse, as points.
    pub(super) fn oval(x: f32, y: f32, rx: f32, ry: f32) -> Vec<(f32, f32)> {
        (0..=48)
            .map(|i| {
                let a = i as f32 * std::f32::consts::TAU / 48.;
                (x + rx * a.cos(), y + ry * a.sin())
            })
            .collect()
    }
    /// A circle drawn as a line.
    pub(super) fn ring(&self, w: &mut Window, x: f32, y: f32, r: f32, width: f32, color: Hsla) {
        self.line(w, &Self::oval(x, y, r, r), width, color);
    }
    pub(super) fn label(
        &self,
        w: &mut Window,
        cx: &mut App,
        pos: (f32, f32),
        name: String,
        color: Hsla,
    ) {
        if self.s >= px(0.43) {
            paint::label(
                w,
                cx,
                self.pt(pos.0, pos.1),
                name,
                (self.s * 20.).clamp(px(9.), px(14.)),
                color,
            );
        }
    }
    pub(super) fn color(&self, pitch: u8) -> Hsla {
        surface::color(&self.p.theme, f32::from(pitch))
    }
    pub(super) fn voice(&self, n: u8) -> Option<&MotionVoice> {
        self.p
            .frame
            .voices
            .iter()
            .find(|v| active(v) && v.pitch.round() as u8 == n)
    }
    /// The newest sounding voice.
    pub(super) fn newest(&self) -> Option<&MotionVoice> {
        self.p.frame.voices.iter().find(|v| active(v))
    }
    pub(super) fn lit(&self, n: u8) -> bool {
        self.voice(n).is_some()
            || self
                .p
                .touch
                .is_some_and(|t| t.pitch == n && (t.sounding || self.p.kind.plucked()))
    }
    pub(super) fn wave(
        &self,
        w: &mut Window,
        values: &[f32],
        ink: Hsla,
        map: impl Fn(f32, f32) -> (f32, f32),
    ) {
        if values.len() < 2 {
            return;
        }
        let pts: Vec<_> = values
            .iter()
            .enumerate()
            .map(|(i, &v)| map(i as f32 / (values.len() - 1) as f32, v))
            .collect();
        if self.p.effects {
            self.line(w, &pts, 11., ink.opacity(0.18));
        }
        self.line(w, &pts, 3.4, ink);
    }
    /// A voice's motion in the layout its body publishes: a grid for a membrane or a plate, a
    /// perimeter for a shell, a line for anything with a length. `r` is the half-width of the
    /// place it is drawn in, round or square.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn motion(
        &self,
        w: &mut Window,
        x: f32,
        y: f32,
        r: f32,
        square: bool,
        v: &MotionVoice,
        ink: Hsla,
    ) {
        match Layout::of(v.geometry.unwrap_or(self.p.frame.geometry)) {
            Layout::Grid => {
                for row in 0..8 {
                    for col in 0..8 {
                        let dx = (col as f32 - 3.5) / 4.;
                        let dy = (row as f32 - 3.5) / 4.;
                        if !square && dx * dx + dy * dy > 0.86 {
                            continue;
                        }
                        let value = displayed_motion(v.points[row * 8 + col], self.p.gain);
                        self.dot(
                            w,
                            x + dx * r,
                            y + dy * r,
                            r * 0.12,
                            ink.opacity(value.abs()),
                        );
                    }
                }
            }
            Layout::Perimeter => {
                let count = v.points.len();
                let rim: Vec<_> = (0..=count)
                    .map(|i| {
                        let a = i as f32 * std::f32::consts::TAU / count as f32;
                        let reach =
                            r * (0.74 + 0.22 * displayed_motion(v.points[i % count], self.p.gain));
                        (x + reach * a.sin(), y - reach * a.cos())
                    })
                    .collect();
                if self.p.effects {
                    self.line(w, &rim, 9., ink.opacity(0.18));
                }
                self.line(w, &rim, 3., ink);
            }
            Layout::Line => {
                let values = body_points(v, MotionGeometry::Bar, self.p.gain);
                self.wave(w, &values, ink, |t, d| {
                    (x - r * 0.82 + r * 1.64 * t, y - r * 0.4 * d)
                });
            }
        }
    }
    pub(super) fn keys(&self, w: &mut Window, cx: &mut App) {
        for black in [false, true] {
            for k in keyboard(self.p.kind.low().saturating_add_signed(self.p.shift))
                .filter(|k| k.black == black)
            {
                let active = self.lit(k.pitch);
                let color = if active {
                    self.color(k.pitch)
                } else if black {
                    gpui::rgb(0x262832).into()
                } else {
                    gpui::rgb(0xe4e3de).into()
                };
                let width = k.width() - 2.;
                self.fill(
                    w,
                    [k.x - width / 2., 290., width, k.height()],
                    4.,
                    gpui::rgb(0x121417).into(),
                );
                self.fill(
                    w,
                    [
                        k.x - width / 2.,
                        290.,
                        width,
                        k.height() - if active { 2. } else { 7. },
                    ],
                    4.,
                    color,
                );
                if !black && k.pitch.is_multiple_of(12) {
                    self.label(
                        w,
                        cx,
                        (k.x - 14., 390.),
                        midi_name(k.pitch.into()),
                        gpui::rgb(0x282a32).into(),
                    );
                }
            }
        }
    }
    /// The partials dying away behind a body that has a keyboard under it.
    pub(super) fn backdrop(&self, w: &mut Window) {
        if let Some(surface) = &self.p.surface {
            surface.paint(
                w,
                &[self.pt(18., 16.), self.pt(982., 16.)],
                |_, _| self.pt(0., 269.).y,
                self.p.theme.atelier.colors.accent,
            );
        }
    }
    /// The grid an oscillator's cycles are drawn on, and the cycles.
    pub(super) fn scope(&self, w: &mut Window, area: [f32; 4]) {
        let c = &self.p.theme.atelier.colors;
        let [x, y, width, height] = area;
        self.fill(w, area, 16., c.sunken);
        let columns = (width / 60.).round().max(2.) as usize;
        for i in 1..columns {
            let at = x + i as f32 * width / columns as f32;
            self.line(w, &[(at, y + 9.), (at, y + height - 11.)], 1., c.grid);
        }
        for i in 1..8 {
            let at = y + 1. + i as f32 * (height - 6.) / 8.;
            self.line(w, &[(x + 6., at), (x + width - 8., at)], 1., c.grid);
        }
        let middle = y + height / 2.;
        let half = height * 0.4;
        let map = |t: f32, v: f32| (x + 14. + (width - 28.) * t, middle - half * v);
        if self.newest().is_none() {
            self.wave(w, &self.p.cycle, c.accent, map);
        }
        for v in self.p.frame.voices.iter().filter(|v| active(v)) {
            self.wave(w, &v.points, self.color(v.pitch.round() as u8), |t, d| {
                map(t, d.clamp(-1., 1.))
            });
        }
    }
    fn solo(&self, w: &mut Window) {
        if let Synth(_) = self.p.kind {
            self.scope(w, [14., 9., 972., 262.]);
            return;
        }
        self.backdrop(w);
        let voice = self.newest();
        let n = voice.map_or(self.p.selected, |v| v.pitch.round() as u8);
        let samples = voice.map_or_else(
            || vec![0.; 64],
            |v| body_points(v, self.p.frame.geometry, self.p.gain),
        );
        let mut plot = BodyPlot::new(
            Shape::Tract(tract_areas(voice)),
            samples,
            self.color(n),
            &self.p.theme,
        );
        if voice.is_none() && self.p.touch.is_none() {
            plot = plot.inactive();
        }
        plot.paint(w, self.rect(16., 25., 968., 232.));
    }
    fn pads(&self, w: &mut Window, cx: &mut App) {
        let c = &self.p.theme.atelier.colors;
        for (i, &pitch) in PADS.iter().enumerate() {
            let voice = self.voice(pitch);
            let ink = self.color(pitch);
            let x = 12. + 244. * (i % 4) as f32;
            let y = 10. + 140. * (i / 4) as f32;
            self.fill(
                w,
                [x, y, 234., 131.],
                13.,
                if self.lit(pitch) { ink } else { c.grid },
            );
            self.fill(w, [x + 3., y + 3., 228., 125.], 11., c.sunken);
            self.fill(w, [x + 14., y + 13., 35., 6.], 3., ink);
            self.label(
                w,
                cx,
                (x + 14., y + 92.),
                pad_name(pitch, true, self.p.language).to_owned(),
                c.text,
            );
            let values = voice.map(|v| v.points.as_slice()).unwrap_or(if i == 0 {
                self.p.cycle.as_slice()
            } else {
                &[]
            });
            self.wave(w, values, ink, |t, d| {
                (x + 14. + 204. * t, y + 57. - 34. * d)
            });
        }
    }

    fn courses(&self, w: &mut Window, cx: &mut App) {
        let c = &self.p.theme.atelier.colors;
        let kind = self.p.kind;
        let wood = gpui::hsla(0.084, 0.6, 0.58, 1.);
        let (low, n) = kind.courses();
        let upper: Vec<_> = (0..n)
            .map(|i| {
                let (x, y, _) = course(kind, i);
                self.pt(x, y)
            })
            .collect();
        let lower: Vec<_> = (0..n)
            .map(|i| {
                let (x, _, y) = course(kind, i);
                self.pt(x, y)
            })
            .collect();
        let bars = match kind {
            Mallet(bars) => Some(bars),
            _ => None,
        };
        if let Some(bars) = bars {
            if let Some(surface) = &self.p.surface {
                surface.paint(w, &upper, |_, _| self.pt(0., 395.).y, c.accent);
            }
            self.frame_of(w, bars);
        } else {
            let mut rim = upper.clone();
            rim.extend(lower.iter().rev());
            polygon(w, &rim, c.sunken);
            if let Some(surface) = &self.p.surface {
                surface.paint(
                    w,
                    &upper,
                    |x, _| {
                        let t = (x - self.b.left()) / self.b.size.width;
                        self.pt(
                            0.,
                            if kind == Harp {
                                399. - 242. * t
                            } else {
                                412. - 83. * t
                            },
                        )
                        .y
                    },
                    c.accent,
                );
            }
            for path in [&upper, &lower] {
                paint::polyline(w, path, self.s * 20., wood);
                paint::polyline(w, path, self.s * 10., c.sunken);
            }
            self.line(w, &[(33., 54.), (33., 399.)], 19., wood);
            if kind == Dulcimer {
                self.line(w, &[(965., 111.), (965., 329.)], 15., wood);
            }
        }
        for i in 0..n {
            let pitch = low + i as u8;
            let (x, a, b) = course(kind, i);
            let ink = self.color(pitch);
            let lit = self.lit(pitch);
            let black = matches!(pitch % 12, 1 | 3 | 6 | 8 | 10);
            let rest = if pitch.is_multiple_of(12) {
                gpui::rgb(0xd26256).into()
            } else if pitch % 12 == 5 {
                gpui::rgb(0x519ecb).into()
            } else {
                c.text_faint
            };
            if let Some(bars) = bars {
                self.bar(w, bars, (x, a, b), black, lit.then_some(ink));
            } else {
                self.line(
                    w,
                    &[(x, a), (x, b)],
                    if black { 1.2 } else { 2.1 },
                    if lit { ink } else { rest },
                );
                self.dot(w, x, a, 3.4, rest);
            }
            if pitch.is_multiple_of(12) {
                self.label(w, cx, (x - 10., b + 10.), midi_name(pitch.into()), c.text);
            }
            let map = |t: f32, d: f32| (x + d * 11., b - t * (b - a));
            if let Some(v) = self.voice(pitch) {
                self.wave(
                    w,
                    &body_points(v, self.p.frame.geometry, self.p.gain),
                    ink,
                    map,
                );
                self.dot(w, x, b - v.contact * (b - a), 6., ink);
            }
            if let Some(t) = self.p.touch.filter(|t| t.pitch == pitch) {
                if kind == Harp {
                    self.wave(w, &pulled_string(t.at, t.pull), ink, map);
                }
                self.dot(w, x, b - t.at * (b - a), 8., ink);
            }
        }
    }
    /// A koto from above: thirteen strings over a long board, each tuned by where its movable
    /// bridge stands, and plucked beside the fixed bridge at the player's end.
    fn koto(&self, w: &mut Window, cx: &mut App) {
        let c = &self.p.theme.atelier.colors;
        let wood = gpui::hsla(0.09, 0.46, 0.66, 1.);
        let silk = gpui::rgb(0xe2d6a8).into();
        let ivory: Hsla = gpui::rgb(0xf1ece0).into();
        let board = [(20., 48.), (980., 36.), (980., 380.), (20., 368.)];
        self.poly(w, &board, c.sunken);
        self.poly(w, &board, wood.opacity(0.3));
        let mut edge = board.to_vec();
        edge.push(board[0]);
        self.line(w, &edge, 7., wood);
        if let Some(surface) = &self.p.surface {
            surface.paint(
                w,
                &[self.pt(26., 52.), self.pt(974., 42.)],
                |_, _| self.pt(0., 372.).y,
                c.accent,
            );
        }
        // The fixed bridges: the tail's, and the one the tsume plucks beside.
        self.fill(w, [38., 50., 9., 318.], 3., wood);
        self.fill(w, [KOTO_BRIDGE - 5., 44., 11., 330.], 3., ivory);
        for (lane, &open) in KOTO.iter().enumerate() {
            let y = koto_row(lane);
            let bridge = KOTO_BRIDGE - koto_length(open);
            let lit = self.lit(open) || self.sounding_on(lane).is_some();
            self.line(w, &[(42., y), (KOTO_BRIDGE + 60., y)], 1.8, silk);
            // The movable bridge: a ji, standing under its string.
            self.poly(
                w,
                &[
                    (bridge - 9., y + 10.),
                    (bridge, y - 9.),
                    (bridge + 9., y + 10.),
                ],
                if lit { self.color(open) } else { ivory },
            );
            self.label(
                w,
                cx,
                (KOTO_BRIDGE + 66., y - 11.),
                midi_name(open.into()),
                c.text,
            );
        }
        for v in self.p.frame.voices.iter().filter(|v| active(v)) {
            let pitch = v.pitch.round() as u8;
            let lane = self
                .p
                .touch
                .filter(|t| t.pitch == pitch)
                .map_or_else(|| koto_string(pitch), |t| t.lane);
            let (y, length) = (koto_row(lane), koto_length(KOTO[lane]));
            let ink = self.color(pitch);
            self.wave(
                w,
                &body_points(v, MotionGeometry::String, self.p.gain),
                ink,
                |t, d| (KOTO_BRIDGE - t * length, y - 11. * d),
            );
            self.dot(w, KOTO_BRIDGE - v.contact * length, y, 6., ink);
        }
        if let Some(t) = self.p.touch {
            let (y, length) = (koto_row(t.lane), koto_length(KOTO[t.lane]));
            let ink = self.color(t.pitch);
            if let Some(pulled) = t.pulled() {
                self.wave(w, &pulled, ink, |u, d| {
                    (KOTO_BRIDGE - u * length, y - 11. * d)
                });
            }
            self.dot(w, KOTO_BRIDGE - t.at * length, y, 8., ink);
        }
    }
    /// The voice sounding on koto string `lane`, if one is.
    fn sounding_on(&self, lane: usize) -> Option<&MotionVoice> {
        self.p
            .frame
            .voices
            .iter()
            .find(|v| active(v) && koto_string(v.pitch.round() as u8) == lane)
    }
}

/// How a body's sixty-four points are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Layout {
    /// Eight rows of eight across a surface.
    Grid,
    /// Round a rim.
    Perimeter,
    /// Along a length.
    Line,
}

impl Layout {
    pub(super) fn of(geometry: MotionGeometry) -> Self {
        match geometry {
            MotionGeometry::Membrane | MotionGeometry::Plate => Self::Grid,
            MotionGeometry::Shell => Self::Perimeter,
            _ => Self::Line,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NO_CHOICE: Choice = Choice {
        instrument: 0,
        technique: 0,
        mute: 0,
    };

    #[test]
    fn every_course_and_pad_selects_its_drawn_note() {
        for kind in [
            Harp,
            Dulcimer,
            Mallet(Bars::Marimba),
            Mallet(Bars::Vibraphone),
            Mallet(Bars::Xylophone),
            Mallet(Bars::Glockenspiel),
            Mallet(Bars::Tine),
            Mallet(Bars::ToyPiano),
        ] {
            let (low, count) = kind.courses();
            for i in 0..count {
                let (x, a, b) = course(kind, i);
                assert!(a < b, "{kind:?} course {i} has no length");
                let hit = kind.hit(x, (a + b) / 2., 60, 0).unwrap();
                assert_eq!(hit.pitch, low + i as u8);
                assert!((hit.at - 0.5).abs() < 0.001);
            }
        }
        for (i, &pad) in PADS.iter().enumerate() {
            assert_eq!(
                Pads.hit(
                    130. + 244. * (i % 4) as f32,
                    75. + 140. * (i / 4) as f32,
                    36,
                    0
                )
                .unwrap()
                .pitch,
                pad
            );
        }
    }
    #[test]
    fn twelfth_position_sounds_an_octave_above_each_open_string() {
        let necks = [
            Bass,
            Bowed(Bowing::Violin, false),
            Bowed(Bowing::Viola, false),
            Bowed(Bowing::Cello, true),
            Bowed(Bowing::Contrabass, false),
            Bowed(Bowing::Erhu, false),
            Bowed(Bowing::MorinKhuur, false),
            Bowed(Bowing::HurdyGurdy, false),
            Lute(Lutes::Shamisen),
            Lute(Lutes::Ukulele),
            Lute(Lutes::Sitar),
            Lute(Lutes::Banjo),
            Lute(Lutes::Oud),
        ];
        for kind in necks {
            let open = kind.tuning(0);
            let (first, gap) = string_rows(open.len());
            for (i, &open) in open.iter().enumerate() {
                let y = first - gap * i as f32;
                assert_eq!(kind.hit(780., y, 60, 0).unwrap().pitch, open, "{kind:?}");
                let stopped = kind.hit(stop(12) - 2., y, 60, 0).unwrap();
                assert_eq!(stopped.pitch, open + 12, "{kind:?}");
                assert_eq!(stopped.lane, i, "{kind:?}");
                // A bow sounds at once; a finger lets go first.
                assert_eq!(stopped.sounding, !kind.plucked(), "{kind:?}");
            }
        }
    }
    #[test]
    fn every_string_family_is_strung_as_itself() {
        let strung = |id: &str, instrument: u8| {
            let choice = Choice {
                instrument,
                ..NO_CHOICE
            };
            Kind::of(id, choice).unwrap().tuning(0)
        };
        assert_eq!(strung("auris.physical.violin", 1), [55, 62, 69, 76]);
        assert_eq!(strung("auris.physical.violin", 2), [48, 55, 62, 69]);
        assert_eq!(strung("auris.physical.violin", 3), [36, 43, 50, 57]);
        assert_eq!(strung("auris.physical.violin", 4), [28, 33, 38, 43]);
        assert_eq!(strung("auris.physical.erhu", 0), [62, 69]);
        assert_eq!(strung("auris.physical.erhu", 1), [53, 58]);
        assert_eq!(strung("auris.physical.erhu", 2), [67]);
        assert_eq!(strung("auris.physical.koto", 1), [48, 53, 60]);
        assert_eq!(strung("auris.physical.koto", 2), [60, 64, 67, 69]);
        assert_eq!(strung("auris.physical.sitar", 0), [37, 42, 49, 54]);
        assert_eq!(strung("auris.physical.sitar", 1), [50, 55, 59, 62]);
        assert_eq!(strung("auris.physical.sitar", 2).len(), 6);
        // A section is whichever of its instruments its octave has chosen.
        let section = Kind::of("auris.physical.violin", NO_CHOICE).unwrap();
        assert_eq!(section.tuning(0), [55, 62, 69, 76]);
        assert_eq!(section.tuning(-12), [48, 55, 62, 69]);
        assert_eq!(section.tuning(-24), [36, 43, 50, 57]);
        assert_eq!(section.tuning(-36), [28, 33, 38, 43]);
        assert!(section.has_octaves() && !section.has_keys());
        assert!(section.reaches(-36) && !section.reaches(-48) && !section.reaches(12));
    }
    #[test]
    fn a_koto_string_plays_its_own_note_and_takes_the_notes_pressed_above_it() {
        for (lane, &open) in KOTO.iter().enumerate() {
            let x = KOTO_BRIDGE - koto_length(open) / 2.;
            let hit = Koto.hit(x, koto_row(lane), 60, 0).unwrap();
            assert_eq!((hit.lane, hit.pitch), (lane, open));
            assert!((hit.at - 0.5).abs() < 0.001);
            assert!(!hit.sounding, "a koto string is pulled before it sounds");
            // Behind the movable bridge the string does not sound.
            assert!(
                Koto.hit(KOTO_BRIDGE - koto_length(open) - 20., koto_row(lane), 60, 0)
                    .is_none()
            );
        }
        // Two strings are tuned to the same D; the nearer one to the notes above is used.
        assert_eq!(koto_string(62), 4);
        assert_eq!(koto_string(55), 1);
        // A note between two strings is the lower one pressed sharp, and a note under them
        // all is the lowest string.
        assert_eq!(koto_string(56), 1);
        assert_eq!(koto_string(64), 5);
        assert_eq!(koto_string(40), 1);
        assert_eq!(koto_string(100), 12);
    }
    #[test]
    fn a_bass_patch_is_auditioned_two_octaves_down() {
        for id in [
            "auris.synth.bass",
            "auris.synth.house_bass",
            "auris.synth.growl_bass",
            "auris.synth.reese_bass",
            "auris.synth.modern_bass",
        ] {
            assert_eq!(Kind::of(id, NO_CHOICE), Some(Synth(36)), "{id}");
        }
        for id in ["auris.synth.brass", "auris.synth.lead", "auris.synth.fm2"] {
            assert_eq!(Kind::of(id, NO_CHOICE), Some(Synth(60)), "{id}");
        }
    }
    #[test]
    fn a_body_is_drawn_in_the_layout_it_publishes() {
        assert_eq!(Layout::of(MotionGeometry::Membrane), Layout::Grid);
        assert_eq!(Layout::of(MotionGeometry::Plate), Layout::Grid);
        assert_eq!(Layout::of(MotionGeometry::Shell), Layout::Perimeter);
        assert_eq!(Layout::of(MotionGeometry::Bar), Layout::Line);
        assert_eq!(Layout::of(MotionGeometry::String), Layout::Line);
    }
}
