//! The modelled kits, each pad drawn as the thing it is and lit by every key that plays it.
//!
//! Which keys play which pad, and what kind of body a pad publishes, is the kit's own account:
//! [`kit_pads`]. This module only says where each pad is drawn and what it looks like. A pad is
//! found by its place in that list, so the two are held together by a test rather than by hope.
use super::super::paint;
use super::instrument::{Drawing, Layout};
use super::*;
use auris_session::{KitPad, kit_pads};
use gpui::{App, Window};

/// Which of the modelled kits is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KitStyle {
    /// The drum kit: heads and cymbals where a drummer has them.
    Drums,
    /// Hand percussion: skins, wood and shakers, metal.
    Percussion,
    /// Foley: water and glass, wood, leaves and small machines.
    Botanical,
}

/// What a pad is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Glyph {
    /// A skin on a hoop.
    Head,
    /// The front of a box drum.
    Board,
    /// A cymbal or any other disc of metal.
    Disc,
    /// A steel rod bent into a triangle.
    Triangle,
    /// A length of wood.
    Stick,
    /// A block with a slot cut along it.
    Block,
    /// Something hollow with seeds or beads in it.
    Shaker,
    /// Rods hanging in a row.
    Rods,
    /// Anything round and hollow, seen as its rim.
    Rim,
}

/// A pad's place: its centre, its half-width and what it is.
type Spot = (f32, f32, f32, Glyph);

use Glyph::*;

const DRUMS: [Spot; 12] = [
    (500., 322., 109., Head),
    (282., 300., 84., Head),
    (88., 252., 82., Disc),
    (107., 91., 69., Disc),
    (315., 70., 65., Disc),
    (876., 100., 95., Disc),
    (870., 314., 106., Head),
    (685., 321., 70., Head),
    (635., 166., 66., Head),
    (493., 130., 73., Head),
    (366., 164., 49., Head),
    (716., 63., 51., Head),
];

/// Skins along the top, wood and shakers in the middle, metal along the bottom.
const PERCUSSION: [Spot; 19] = [
    (80., 78., 66., Head),
    (220., 78., 60., Board),
    (360., 78., 60., Board),
    (150., 222., 62., Stick),
    (500., 78., 52., Head),
    (640., 78., 60., Head),
    (780., 78., 58., Head),
    (920., 78., 62., Head),
    (570., 222., 62., Shaker),
    (710., 222., 62., Shaker),
    (850., 222., 62., Shaker),
    (150., 366., 62., Disc),
    (290., 366., 62., Disc),
    (290., 222., 62., Stick),
    (430., 222., 62., Block),
    (430., 366., 58., Disc),
    (570., 366., 62., Triangle),
    (710., 366., 62., Triangle),
    (850., 366., 62., Rods),
];

/// Water and glass along the top, wood in the middle, leaves and small machines below.
const BOTANICAL: [Spot; 18] = [
    (110., 78., 62., Rim),
    (266., 78., 54., Rim),
    (422., 78., 48., Rim),
    (110., 222., 66., Rim),
    (266., 222., 62., Stick),
    (734., 222., 54., Rim),
    (890., 222., 58., Rim),
    (422., 222., 62., Stick),
    (578., 222., 62., Stick),
    (110., 366., 58., Rim),
    (266., 366., 62., Shaker),
    (422., 366., 62., Shaker),
    (578., 366., 62., Shaker),
    (890., 78., 50., Rim),
    (578., 78., 62., Rods),
    (734., 78., 58., Rim),
    (734., 366., 56., Rim),
    (890., 366., 58., Rim),
];

/// The most of the drawing's height a pad's name takes, at any size it is drawn.
const LABEL_HEIGHT: f32 = 30.;
/// The space left between two names, and between a name and the edge of the drawing.
const LABEL_GAP: f32 = 6.;
/// The smallest a name is drawn before it is cut short instead.
const LABEL_MIN: Pixels = px(8.);

/// The top of the name of the pad at `spot`: on a body with room for it, under one without.
fn label_top(&(_, y, r, glyph): &Spot) -> f32 {
    y + r * if matches!(glyph, Stick | Block | Shaker) {
        0.5
    } else {
        0.3
    }
}

/// How far either side of its pad's centre the name of pad `index` may reach: half way to any
/// name on the same line, and not off the drawing.
fn label_reach(spots: &[Spot], index: usize) -> f32 {
    let spot = &spots[index];
    let edge = spot.0.min(1000. - spot.0) - LABEL_GAP / 2.;
    spots
        .iter()
        .enumerate()
        .filter(|(other, place)| {
            *other != index && (label_top(place) - label_top(spot)).abs() < LABEL_HEIGHT
        })
        .map(|(_, place)| ((place.0 - spot.0).abs() - LABEL_GAP) / 2.)
        .fold(edge, f32::min)
        .max(0.)
}

/// `name` as it is written in `room`: at `size` if it fits, smaller if that is enough, and
/// otherwise cut short with an ellipsis.
fn fit_label(
    name: &str,
    size: Pixels,
    room: Pixels,
    measure: impl Fn(&str, Pixels) -> Pixels,
) -> (String, Pixels) {
    let width = measure(name, size);
    if width <= room {
        return (name.to_owned(), size);
    }
    // A hair under the exact ratio, which rounding would put back over it.
    let size = (size * (room / width * 0.99)).max(LABEL_MIN.min(size));
    if measure(name, size) <= room {
        return (name.to_owned(), size);
    }
    let mut kept = name.to_owned();
    while kept.pop().is_some() {
        let cut = format!("{}…", kept.trim_end());
        if measure(&cut, size) <= room {
            return (cut, size);
        }
    }
    (String::new(), size)
}

impl KitStyle {
    /// The kit `id` names, or `None` for an instrument that is not a modelled kit.
    pub(crate) fn of(id: &str) -> Option<Self> {
        match id {
            "auris.synth.drumkit" => Some(Self::Drums),
            "auris.synth.percussion" => Some(Self::Percussion),
            "auris.synth.botanical_kit" => Some(Self::Botanical),
            _ => None,
        }
    }

    /// The instrument this is the picture of.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Drums => "auris.synth.drumkit",
            Self::Percussion => "auris.synth.percussion",
            Self::Botanical => "auris.synth.botanical_kit",
        }
    }

    /// The kit's pads, in the order they are laid out.
    pub(crate) fn pads(self) -> &'static [KitPad] {
        kit_pads(self.id())
    }

    fn spots(self) -> &'static [Spot] {
        match self {
            Self::Drums => &DRUMS,
            Self::Percussion => &PERCUSSION,
            Self::Botanical => &BOTANICAL,
        }
    }

    /// The pad under a point of the drawing: its place in the kit, the key it is struck on and
    /// how far from its centre the point is, from zero to one.
    pub(super) fn hit(self, x: f32, y: f32) -> Option<(usize, u8, f32)> {
        let (index, distance) = self
            .spots()
            .iter()
            .enumerate()
            .map(|(index, &(a, b, r, _))| (index, (x - a).hypot(y - b) / r))
            .filter(|(_, distance)| *distance <= 1.)
            .min_by(|a, b| a.1.total_cmp(&b.1))?;
        Some((index, self.pads().get(index)?.key(), distance))
    }
}

/// The pad of the kit `id` that `key` plays.
pub(crate) fn pad_of(id: &str, key: u8) -> Option<&'static KitPad> {
    kit_pads(id).iter().find(|pad| pad.answers(key))
}

/// A pad's name in `language`. A name this build has no translation for is shown as the kit
/// gives it, which is in English.
pub(crate) fn pad_label(pad: &KitPad, language: Language) -> &'static str {
    let key = match pad.name {
        "Kick" => Key::RoleKick,
        "Snare" => Key::RoleSnare,
        "Closed Hat" => Key::DrumClosedHat,
        "Open Hat" => Key::DrumOpenHat,
        "Crash" => Key::RoleCrash,
        "Ride" => Key::DrumRide,
        "Low Floor Tom" => Key::PadLowFloorTom,
        "High Floor Tom" => Key::PadHighFloorTom,
        "Low Tom" => Key::PadLowTom,
        "Low-Mid Tom" => Key::PadLowMidTom,
        "High-Mid Tom" => Key::PadHighMidTom,
        "High Tom" => Key::DrumHighTom,
        "Gran Cassa" => Key::PadGranCassa,
        "Cajon Bass" => Key::PadCajonBass,
        "Cajon Snare" => Key::PadCajonSnare,
        "Side Click" => Key::PadSideClick,
        "Hand Clap" => Key::DrumClap,
        "Hand Drum" => Key::PadHandDrum,
        "Mute Conga" => Key::PadMuteConga,
        "Open Conga" => Key::PadOpenConga,
        "Shaker" => Key::PadShaker,
        "Maracas" => Key::PadMaracas,
        "Cabasa" => Key::PadCabasa,
        "Tambourine" => Key::PadTambourine,
        "Sleigh Bells" => Key::PadSleighBells,
        "Claves" => Key::PadClaves,
        "Woodblock" => Key::PadWoodblock,
        "Cowbell" => Key::DrumCowbell,
        "Mute Triangle" => Key::PadMuteTriangle,
        "Open Triangle" => Key::PadOpenTriangle,
        "Wind Chimes" => Key::PadWindChimes,
        "Low Water Drop" => Key::PadLowWaterDrop,
        "High Water Drop" => Key::PadHighWaterDrop,
        "Bubble Pop" => Key::PadBubblePop,
        "Log Thud" => Key::PadLogThud,
        "Bamboo Knock" => Key::PadBambooKnock,
        "Pebble Tap" => Key::PadPebbleTap,
        "Finger Snap" => Key::PadFingerSnap,
        "Twig Snap" => Key::PadTwigSnap,
        "Branch Crack" => Key::PadBranchCrack,
        "Seed Pod" => Key::PadSeedPod,
        "Leaves Rustle" => Key::PadLeavesRustle,
        "Gravel Step" => Key::PadGravelStep,
        "Rainstick" => Key::PadRainstick,
        "Marble Click" => Key::PadMarbleClick,
        "Glass Chimes" => Key::PadGlassChimes,
        "Crystal Bell" => Key::PadCrystalBell,
        "Clockwork Tick" => Key::PadClockworkTick,
        "Shutter Click" => Key::PadShutterClick,
        _ => return pad.name,
    };
    key.get(language)
}

impl Drawing<'_> {
    /// The newest voice sounding on any key of `pad`.
    fn pad_voice(&self, pad: &KitPad) -> Option<&MotionVoice> {
        self.p
            .frame
            .voices
            .iter()
            .find(|v| active(v) && pad.answers(v.pitch.round().clamp(0., 127.) as u8))
    }

    pub(super) fn kit(&self, w: &mut Window, cx: &mut App, style: KitStyle) {
        let c = &self.p.theme.atelier.colors;
        let brass: Hsla = gpui::rgb(0xc3944c).into();
        let wood = gpui::hsla(0.084, 0.6, 0.58, 1.);
        for (pad, &(x, y, r, glyph)) in style.pads().iter().zip(style.spots()) {
            let voice = self.pad_voice(pad);
            let ink = self.color(pad.key());
            let lit = voice.is_some() || self.p.touch.is_some_and(|t| pad.answers(t.pitch));
            let metal = Layout::of(pad.geometry) == Layout::Grid && glyph != Head && glyph != Board;
            let rest = match glyph {
                Head | Rim => c.text_faint,
                Disc | Triangle | Rods => brass,
                _ if metal => brass,
                _ => wood,
            };
            let edge = if lit { ink } else { rest };
            // Where the motion is drawn, and how wide.
            let mut body = (x, y, r - 6.);
            match glyph {
                Head => {
                    self.dot(w, x, y, r, edge);
                    self.dot(w, x, y, r - 5., c.sunken);
                    self.dot(w, x, y, r - 10., edge.opacity(0.1));
                }
                Board => {
                    self.fill(w, [x - r, y - r, 2. * r, 2. * r], 9., edge);
                    self.fill(
                        w,
                        [x - r + 5., y - r + 5., 2. * r - 10., 2. * r - 10.],
                        6.,
                        c.sunken,
                    );
                    self.dot(w, x + r * 0.5, y - r * 0.5, r * 0.16, edge.opacity(0.5));
                }
                Disc => {
                    self.dot(w, x, y, r, edge);
                    self.dot(w, x, y, r - 5., c.sunken);
                    for k in 1..=5 {
                        self.dot(
                            w,
                            x,
                            y,
                            (r - 6.) * (1. - k as f32 * 0.14),
                            edge.opacity(0.10),
                        );
                    }
                    self.dot(w, x, y, 10., edge);
                }
                Triangle => {
                    let corners = [
                        (x, y - r * 0.92),
                        (x + r * 0.9, y + r * 0.62),
                        (x - r * 0.62, y + r * 0.62),
                    ];
                    // Open at one corner, as a triangle is, so that it rings.
                    self.line(w, &corners, 7., edge);
                    self.line(w, &[corners[2], (x - r * 0.12, y - r * 0.6)], 7., edge);
                    body = (x + r * 0.05, y + r * 0.12, r * 0.5);
                }
                Stick => {
                    self.fill(w, [x - r, y - r * 0.2, 2. * r, r * 0.4], r * 0.2, edge);
                    self.fill(
                        w,
                        [x - r + 4., y - r * 0.2 + 4., 2. * r - 8., r * 0.4 - 8.],
                        r * 0.15,
                        c.sunken,
                    );
                }
                Block => {
                    self.fill(w, [x - r, y - r * 0.5, 2. * r, r], 8., edge);
                    self.fill(
                        w,
                        [x - r + 5., y - r * 0.5 + 5., 2. * r - 10., r - 10.],
                        5.,
                        c.sunken,
                    );
                    self.fill(w, [x - r * 0.78, y + r * 0.2, r * 1.56, r * 0.12], 3., edge);
                    body.1 = y - r * 0.12;
                }
                Shaker => {
                    self.fill(w, [x - r, y - r * 0.36, 2. * r, r * 0.72], r * 0.36, edge);
                    self.fill(
                        w,
                        [x - r + 5., y - r * 0.36 + 5., 2. * r - 10., r * 0.72 - 10.],
                        r * 0.3,
                        c.sunken,
                    );
                    for bead in 0..7 {
                        let t = bead as f32 / 6.;
                        self.dot(
                            w,
                            x - r * 0.66 + r * 1.32 * t,
                            y + r * 0.14 * (t * 19.).sin(),
                            2.6,
                            edge.opacity(0.5),
                        );
                    }
                }
                Rods => {
                    self.fill(w, [x - r, y - r * 0.82, 2. * r, 7.], 3., edge);
                    for rod in 0..9 {
                        let t = rod as f32 / 8.;
                        let at = x - r * 0.84 + r * 1.68 * t;
                        self.line(
                            w,
                            &[(at, y - r * 0.8), (at, y - r * 0.1 + r * 0.7 * (1. - t))],
                            3.,
                            edge.opacity(0.75),
                        );
                    }
                }
                Rim => {
                    self.dot(w, x, y, r, c.sunken);
                    self.ring(w, x, y, r - 3., 5., edge);
                    self.ring(w, x, y, r * 0.42, 1.5, edge.opacity(0.4));
                }
            }
            if let Some(voice) = voice {
                self.motion(w, body.0, body.1, body.2, glyph == Board, voice, ink);
            }
        }
        // The names after every body, so that no pad is drawn over its neighbour's.
        if self.s < px(0.43) {
            return;
        }
        let spots = style.spots();
        let size = (self.s * 20.).clamp(px(9.), px(14.));
        for (index, (pad, spot)) in style.pads().iter().zip(spots).enumerate() {
            let name = pad_label(pad, self.p.language);
            let room = self.s * (2. * label_reach(spots, index));
            let (name, size) = fit_label(name, size, room, |text, size| {
                paint::measure_label(w, text.to_owned(), size)
            });
            let width = paint::measure_label(w, name.clone(), size);
            let mut at = self.pt(spot.0, label_top(spot));
            at.x -= width / 2.;
            paint::label(w, cx, at, name, size, c.text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KITS: [KitStyle; 3] = [KitStyle::Drums, KitStyle::Percussion, KitStyle::Botanical];

    #[test]
    fn every_pad_of_every_kit_has_a_place_and_is_struck_on_its_own_key() {
        for style in KITS {
            assert_eq!(KitStyle::of(style.id()), Some(style));
            let (pads, spots) = (style.pads(), style.spots());
            assert_eq!(pads.len(), spots.len(), "{style:?}");
            for (index, (pad, &(x, y, r, _))) in pads.iter().zip(spots).enumerate() {
                assert_eq!(
                    style.hit(x, y),
                    Some((index, pad.key(), 0.)),
                    "{style:?}: {} is not struck at its centre",
                    pad.name
                );
                // No pad is drawn off the picture or over the middle of another.
                assert!(x - r >= 0. && x + r <= 1000. && y - r >= 0. && y + r <= 440.);
                for &(a, b, ..) in &spots[..index] {
                    assert!(
                        (x - a).hypot(y - b) > r,
                        "{style:?}: {} is covered",
                        pad.name
                    );
                }
            }
            assert_eq!(style.hit(999., 439.), None);
        }
        assert_eq!(KitStyle::of("auris.synth.electro_kit"), None);
        assert_eq!(KitStyle::of("auris.synth.noisedrum"), None);
    }

    #[test]
    fn no_pads_name_reaches_another_or_the_edge_of_the_drawing() {
        // Full-width letters are an em wide and the rest about six tenths of one.
        let measure = |text: &str, size: Pixels| {
            let ems: f32 = text
                .chars()
                .map(|c| if c.is_ascii() { 0.6 } else { 1. })
                .sum();
            size * ems
        };
        for scale in [0.43, 0.6, 1., 1.6] {
            let full = px(20. * scale).clamp(px(9.), px(14.));
            for style in KITS {
                let spots = style.spots();
                for language in [Language::English, Language::Japanese] {
                    let mut drawn: Vec<(f32, f32, f32, f32)> = Vec::new();
                    for (index, pad) in style.pads().iter().enumerate() {
                        let name = pad_label(pad, language);
                        let room = px(2. * label_reach(spots, index) * scale);
                        let (text, size) = fit_label(name, full, room, measure);
                        assert!(size >= LABEL_MIN && size <= full, "{name}: {size:?}");
                        assert!(text.chars().count() > 3 || text == name, "{name}: {text}");
                        let half = f32::from(measure(&text, size)) / scale / 2.;
                        let (left, right) = (spots[index].0 - half, spots[index].0 + half);
                        assert!(left >= 0. && right <= 1000., "{style:?}: {text} is cut off");
                        let top = label_top(&spots[index]);
                        let bottom = top + f32::from(size) * paint::LINE_HEIGHT / scale;
                        assert!(bottom - top <= LABEL_HEIGHT);
                        for &(a, b, c, d) in &drawn {
                            assert!(
                                right <= a || left >= b || bottom <= c || top >= d,
                                "{style:?} at {scale}: {text} is written over a neighbour"
                            );
                        }
                        drawn.push((left, right, top, bottom));
                    }
                }
            }
        }
    }

    #[test]
    fn a_name_shrinks_before_it_is_cut_short() {
        let measure = |text: &str, size: Pixels| size * text.chars().count() as f32;
        let fit = |name: &str, room: f32| fit_label(name, px(12.), px(room), measure);
        assert_eq!(fit("カホン", 36.), ("カホン".to_owned(), px(12.)));
        let (name, size) = fit("カホン", 30.);
        assert_eq!(name, "カホン");
        assert!(size < px(10.) && size > px(9.));
        assert_eq!(
            fit("ミュートトライアングル", 40.),
            ("ミュート…".to_owned(), px(8.))
        );
        assert_eq!(fit("カホン", 4.).0, "");
    }

    #[test]
    fn every_key_a_kit_plays_finds_the_pad_that_lights() {
        // The keys a percussion track's own map plays were the ones the old picture never lit.
        for (key, name) in [
            (82, "Shaker"),
            (54, "Tambourine"),
            (81, "Open Triangle"),
            (63, "Open Conga"),
        ] {
            assert_eq!(pad_of("auris.synth.percussion", key).unwrap().name, name);
        }
        // Every crash key is the one crash, and every key the percussion kit has is something.
        for key in [49, 52, 55, 57] {
            assert_eq!(pad_of("auris.synth.drumkit", key).unwrap().name, "Crash");
        }
        assert!((0..=127).all(|key| pad_of("auris.synth.percussion", key).is_some()));
        assert!(pad_of("auris.synth.drumkit", 60).is_none());
        assert!(pad_of("auris.synth.botanical_kit", 34).is_none());
        assert!(pad_of("auris.physical.piano", 36).is_none());
    }

    #[test]
    fn a_pad_is_drawn_as_the_kind_of_body_it_publishes() {
        for style in KITS {
            for (pad, &(.., glyph)) in style.pads().iter().zip(style.spots()) {
                let fits = match Layout::of(pad.geometry) {
                    // A surface has an area to lay a grid on.
                    Layout::Grid => matches!(glyph, Head | Board | Disc | Triangle),
                    // A rim goes round something.
                    Layout::Perimeter => glyph == Rim,
                    // A length is long.
                    Layout::Line => matches!(glyph, Stick | Block | Shaker | Rods),
                };
                assert!(fits, "{style:?}: {} is drawn as {glyph:?}", pad.name);
            }
        }
    }

    #[test]
    fn every_pad_has_a_name_in_both_languages() {
        for style in KITS {
            for pad in style.pads() {
                let japanese = pad_label(pad, Language::Japanese);
                assert_ne!(japanese, pad.name, "{} has no translation", pad.name);
                assert!(!pad_label(pad, Language::English).is_empty());
            }
        }
        let snare = pad_of("auris.synth.drumkit", 38).unwrap();
        assert_eq!(pad_label(snare, Language::Japanese), "スネア");
        let unknown = KitPad {
            keys: &[1],
            name: "Thunder Sheet",
            geometry: MotionGeometry::Plate,
        };
        assert_eq!(pad_label(&unknown, Language::Japanese), "Thunder Sheet");
    }
}
