//! Struck strings: a grand piano and a hammered dulcimer.
//!
//! A hammer is thrown at a unison of stiff strings, and the force between them for the few
//! milliseconds they touch is solved in `hammer`. That force sets every partial of every string
//! going; the strings of a note share a bridge, and `unison` has already taken them apart into
//! the motions that do not mix, so what rings afterwards is a bank of independent phasors — up
//! to ninety-six partials of three strings each on the piano. What they do to the bridge
//! drives the soundboard.
//!
//! A piano is more than its sounding strings. The blow itself knocks the case and the
//! keybed, which ring for a moment on their own; a damper falls on each string when its key
//! comes up, unless the
//! pedal is holding them all off; and every string whose damper is up answers the others —
//! the wash under a pedalled chord, and the faint ring of the top octaves, which have no
//! dampers at all. Each of those is here as the thing it is.
//!
//! How fast a piano's partials die across the keyboard — the strings' own loss, what the bridge
//! takes from the motion a unison shares, and the internal friction that takes the top — is
//! measured, not designed: the curves below were fitted to recordings of a Steinway B from the
//! University of Iowa Musical Instrument Samples, one value for each C.
//!
//! Those same curves set how loud each register is. A string can only give the bridge the
//! energy it loses, so the bridge moves in proportion to how fast the string decays and in
//! inverse proportion to how heavy it is: a treble string pulls harder on the bridge than a
//! middle one and moves it less.
//!
//! What is voiced is what a technician voices. The hammers' felt is needled against the same
//! recordings — the published felt, thrown at these strings, is a good deal harder than this
//! Steinway's, most of all in the fifth octave — and each register is brought up to where the
//! recorded one stands. Both are a number for each C, in [`FELT`] and [`REGISTER`]. The
//! whole-keyboard measure that found them is `tools/eval/piano_register.py`, and what it
//! reads on this piano is in `docs/physical-instruments.md`.

use std::f32::consts::{PI, TAU};

use auris_core::motion::{MOTION_BODY, MOTION_PARTIALS, MOTION_POINTS, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit};

use super::bars::Impact;
use super::body::{self, Radiator, seeded};
use super::calibration::dial;
#[cfg(feature = "physical-calibration")]
use super::coupled::{ContactMode, CoupledHammer};
use super::hammer::{Blow, FELT_GRAIN, Hammer, across_keys, grand};
use super::piano_radiation::{Blend, PianoRadiation, Sends};
use super::piano_table;
use super::rotors::{NEPERS_PER_DB, Rotor, Rotors, decay_rate, pole};
use super::stretch::{self, Stretch};
use super::strings::{Losses, material, partial_ratio};
use super::unison::{Normal, STRINGS, normals};
use super::{
    BODY_DISPLAY, Declick, Engine, Model, Mute, Note, Performance, Quality, TICK, dial_across,
    dials, hertz, touch_position,
};
use crate::ParamBank;

const P_HARDNESS: u32 = 0;
const P_POSITION: u32 = 1;
const P_DECAY: u32 = 2;
const P_DAMPING: u32 = 3;
const P_BODY: u32 = 4;
const P_RELEASE: u32 = 5;
const P_STIFFNESS: u32 = 6;
const P_DETUNE: u32 = 7;
const P_SYMPATHETIC: u32 = 8;
const P_DAMPER_NOISE: u32 = 9;
const P_PEDAL_NOISE: u32 = 10;
const P_KEY_NOISE: u32 = 11;

/// Most partials of one string of three. A hammer that strikes one string or two leaves room
/// in the same pool for half as many again, which is where a wound bass string needs them:
/// ninety-six partials of the lowest C end at three kilohertz, and a grand's bass does not.
const PARTIALS: usize = 96;
const ROTORS: usize = PARTIALS * STRINGS;
/// Where the partials past the ninety-sixth stop at Standard quality, in hertz. High has
/// them to the band's edge.
const BASS_REACH: f32 = 8_000.0;
/// Highest key with a damper, F6. Strings above it ring on after the key is released.
const HIGHEST_DAMPER: u8 = 89;
/// Below this a voice's phasors are taken to have stopped.
const FLOOR: f32 = 2.0e-6;
/// Scale of the picture a frontend draws.
const DISPLAY: f32 = 0.08;
/// The force a blow's picture is full scale at.
const BLOW_NEWTONS: f32 = 60.0;
/// The decay control's setting at which the piano follows the measured curves.
const NATURAL_DECAY: f32 = 10.0;
/// Hammer speed at full velocity, in metres per second: a fortissimo.
const FULL_SPEED: f32 = 4.6;
/// A piano hammer's speed at full velocity, in metres per second.
const GRAND_SPEED: f32 = 8.97;
/// Decibels of hammer speed the whole range of a key's velocity spans: each step of velocity
/// is the same number of decibels faster. With [`GRAND_SPEED`] it is read off the recorded
/// Steinway's three dynamics from C2 to C7, taken as velocities of 0.35, 0.65 and 0.95. A power
/// of velocity, which this replaced, cannot have them: the recording's fortissimo stands as
/// far over its mezzo-forte as its pianissimo stands under, 11 and 13 dB, and a power fitted
/// to the pianissimo left the fortissimo 7 dB over, with 2 to 8 kHz rising 6 dB too little.
const TOUCH: f32 = 32.0;
/// Brings a blow's impulse, in newton seconds, to the scale the rest of the instrument works at.
const DRIVE: f32 = 60.0;
/// How hard a blow knocks the case, against how hard it drives a string.
const KNOCK: f32 = 0.023;
/// Decibels added to the knock at each C. The treble's strings were brought up to the
/// recorded grand's level with [`REGISTER`], and the knock beneath them is voiced across the
/// keyboard so mechanical keybed and action impact stays natural without overpowering soft notes.
const KNOCK_REGISTER: [f32; 8] = [0.0, 0.0, 0.5, 1.5, 2.5, 5.5, 4.5, -2.0];
/// Time from note-on to keyframe impact, and half the impact pulse's duration at full velocity.
const KEYBED_DELAY_MS: f32 = 2.5;
const KEYBED_HALF_SECONDS: f32 = 0.000_35;
/// Extra pulse width multiplier for the softest keybed landing, where the key cushions into felt.
const KEYBED_SOFT_SPREAD: f32 = 2.0;
/// Modes of the case and keybed that a blow knocks, and the span they lie across, in hertz.
const CASE_MODES: usize = 56;
const CASE_SPAN: (f32, f32) = (50.0, 3_600.0);
/// Base decay of the wooden case and keybed, in decibels per second, plus frequency-proportional
/// wood damping so upper modes die as a woody knock rather than a bright click.
const CASE_DECAY: f32 = 170.0;
const CASE_HF_DECAY: f32 = 0.20;
/// Modes of the key-strike wooden soundboard/rim bloom (50–3,600 Hz) that supply the sustained
/// sub-fundamental and inter-partial wooden cloud heard on a concert grand without prolonging
/// pedal-stop knocks.
const BLOOM_MODES: usize = 64;
const BLOOM_SPAN: (f32, f32) = (50.0, 3_600.0);
const BLOOM_DECAY: f32 = 72.0;
const BLOOM_SLOW_DECAY: f32 = 52.0;
const BLOOM_HF_DECAY: f32 = 0.045;
const BLOOM_SLOW_HF_DECAY: f32 = 0.006;
const BLOOM_DRIVE: f32 = 0.28;
const BLOOM_BRIDGE_DRIVE: f32 = 0.008;
/// Share of a key strike's keybed/case impulse also injected into the soundboard before body
/// radiation.
const SOUNDBOARD_KNOCK: f32 = 0.25;
/// Corner above which case modes roll off in amplitude, preserving a woody keybed thud
/// without turning clicky or papery.
const CASE_ROLLOFF_HZ: f32 = 1_500.0;
/// Below this the case moves less air, down to a wooden rim floor so treble blows retain
/// their low-frequency thump without disturbing the 125–250 Hz band.
const CASE_FLOOR: f32 = 340.0;
const CASE_LOW_FLOOR: f32 = 0.14;
/// Velocity exponent applied to the case/keybed knock on top of hammer momentum. A small
/// positive exponent keeps soft keystrokes from sounding dominated by mechanical knock while
/// preserving realistic keybed weight at mezzo-forte and fortissimo.
const KNOCK_VELOCITY_EXPONENT: f32 = 0.15;
/// Modes of the duplex scale (aliquot string terminations beyond the bridge), agraffe/capo bar,
/// and cast-iron plate that supply the metallic hammer-strike ping and shimmer of a concert grand.
const DUPLEX_MODES: usize = 56;
const DUPLEX_SPAN: (f32, f32) = (1_400.0, 6_800.0);
/// Fast decay (metallic plate/capo/aliquot strike ping) and slow decay (subtle undamped
/// duplex-wire halo), in dB/s.
const DUPLEX_FAST_DECAY: f32 = 95.0;
const DUPLEX_SLOW_DECAY: f32 = 48.0;
const DUPLEX_FAST_HF_DECAY: f32 = 0.012;
const DUPLEX_SLOW_HF_DECAY: f32 = 0.006;
/// How strongly a blow excites the duplex/plate metallic modes relative to the hammer force,
/// how much high-passed force edge drives the metallic attack ping, and subtle continuous bridge
/// coupling into the undamped duplex wires.
const DUPLEX_DRIVE: f32 = 0.028;
const DUPLEX_EDGE_HZ: f32 = 1_500.0;
const DUPLEX_EDGE_GAIN: f32 = 3.0;
const DUPLEX_BRIDGE_DRIVE: f32 = 0.0014;
/// A key struck more softly than this does not throw its hammer as far as the strings: it
/// lifts the damper and nothing else, which is how a pianist takes a note silently to let
/// its strings answer others.
const SILENT: f32 = 0.012;

/// How loud a damper's felt hisses on strings it lands on while they move, against what they
/// are doing. Felt dragged across wire is a broad hiss, and the recorded Steinway C shows it
/// only above 8 kHz, where nothing of a note a second old is left to cover it: there its peak
/// stood 52 to 67 dB under the note just before, on the D4, A4, G3 and G2 that were let go
/// with the pedal up, and was lost in the room's noise on the wound A1 and C1. With the pedal
/// held it was not there. This is set so that the same band stands as far under on this
/// piano, at the control's middle.
const DAMPER_HISS: f32 = 0.05;
/// Band of the damper felt hiss, in hertz: below it the strings cover it, above it soft felt
/// rolls off rather than sounding like open white noise.
const HISS_FROM: f32 = 4_000.0;
const HISS_TO: f32 = 11_000.0;
/// How quickly the hiss follows the swing of the strings it rubs, and how gently the damper
/// settles onto them, in seconds.
const HISS_FOLLOW: f32 = 0.004;
const HISS_ENGAGE: f32 = 0.012;
/// The touch whose knock on the keybed a sustain pedal knocks the case as hard as, sent all
/// the way down: the pedal, its rod and the damper tray landing on their stops.
const PEDAL_TOUCH: f32 = 0.24;
/// How hard the trapwork knocks as the pedal comes back up, against as it goes down.
const PEDAL_UP: f32 = 0.7;
/// How loud the felt of every damper is as it comes off the strings together, against the
/// knock of the pedal: a brief rush of air and felt that the strings, freed by it, answer.
const SWOOSH: f32 = 0.0012;
/// How long that rush takes to come up and to die, in seconds.
const SWOOSH_RISE: f32 = 0.014;
const SWOOSH_FALL: f32 = 0.042;
/// Where the rush is cut off above and below, in hertz.
const SWOOSH_BAND: (f32, f32) = (250.0, 2_400.0);

/// The strings' own loss at the fundamental, in decibels per second, for each C from C1 to C8:
/// the rate of the aftersound.
const AFTERSOUND: [f32; 8] = [1.839, 1.345, 1.495, 1.737, 2.614, 5.659, 14.08, 42.86];
/// What the bridge takes from the motion a unison shares, in decibels per second.
///
/// C3 was fitted to the recorded Steinway at half what it is now, C4 at a quarter and C5 at
/// half, and the partials of every note between came out falling evenly by ten decibels a
/// second. The Steinway's fall by twenty or thirty in their first second and then hold or
/// swell again, beating as they go: the whole of its C4 loses 31 dB a second between a tenth
/// of a second and six tenths, and its C5 39, where these had 17 and 14. At these drains the
/// unison's shared motion goes in that first second and leaves the motions the bridge does not
/// feel to ring on. The measures that read a note's decay band by band, or partial by partial,
/// preferred the old ones; two blind listening rounds against the recording preferred three
/// times the old drain at C3 and C4, and the ear is what the measures are for. C3 then fell
/// twice as fast as the Steinway's, whose E3 and G3 fall at 25 and 16 dB a second and C3 at
/// 12, and it was brought back to twice. C4 was raised by three tenths more when the unisons
/// were given their second plane ([`ACROSS`]), which comes through before the first second is
/// out and had slowed the fall of the notes around middle C by a quarter. [`REGISTER`] takes
/// back the 1.4 dB the harder drain made them louder by.
const BRIDGE: [f32; 8] = [1.499, 6.62, 20.1, 64.86, 19.38, 10.5, 9.785, 13.3];
/// The loss the bridge's motion is scaled against: what a grand's middle C lost when the
/// strings' levels were calibrated, so that draining one register harder does not move every
/// other one.
const SCALE_LOSS: f32 = 16.63 + 1.737;
/// Exponent of the bridge's loss over partial number.
const BRIDGE_SLOPE: f32 = -0.1426;
/// Internal friction of the partials above the fundamental, in decibels per second per
/// kilohertz squared.
const FRICTION: f32 = 0.9172;
/// Where that friction stops growing as the square of frequency, in kilohertz, and levels
/// off towards what it is at the knee. Above [`HF_FRICTION_FROM`] kHz an extra high-frequency
/// damping term takes over so 5–14 kHz partials fade like the recorded Steinway without
/// speeding up the 2–4 kHz tail.
const FRICTION_KNEE: f32 = 5.0;
/// Frequency above which extra high-frequency internal damping starts, in kilohertz.
const HF_FRICTION_FROM: f32 = 3.5;
/// Slope of the extra high-frequency internal damping above [`HF_FRICTION_FROM`], in the same
/// units as `grown(khz)`.
const HF_FRICTION_SLOPE: f32 = 1.15;
/// How the hammers are voiced, for each C from C1 to C8: decades by which their felt is
/// softer or stiffer than the published measurements, at half a millimetre of compression.
/// A technician needles a grand's hammers until it sounds as it should, and these are needled
/// against the same Steinway: softest where the ear is keenest, in the fifth and sixth
/// octaves, and nearly as measured at either end. The two lowest were needled again against
/// the blows of its G1, C2 and G2, which had 6 to 20 dB more than these hammers gave between
/// one and eight kilohertz; they give within 11 dB of it now, at no cost to how each partial
/// stands. The upper middle and treble (C4 to C8) are voiced to keep upper harmonics open and
/// clear without metallic harshness.
const FELT: [f32; 8] = [-0.28, -0.35, -0.36, -0.72, -0.68, -0.76, -0.76, -0.38];
/// How much more steeply than measured the voiced felt stiffens as it is driven in, added to
/// the exponent of its force law. It is what makes a soft blow so much rounder than a hard one.
const FELT_SHAPE: f32 = 0.4;
/// Compression about which a change of exponent turns the felt's force law, in metres.
const FELT_PIVOT: f32 = 5.0e-4;
/// What each register is brought up by against the same recorded grand, in decibels: how far
/// the bridge moves follows from how fast the strings decay, but not all of how well the
/// soundboard then turns the treble's short strokes into sound.
///
/// Fitted to the level of the recording's first half second over the eighty-three notes of
/// `piano-character-captures.json` at *mezzo forte* and *fortissimo*, each C taking the median
/// of the notes within six semitones of it, and every note read against the notes from C3 to
/// B4 rather than against one key: the recorded C4 is among the dullest of its octave, and a
/// scale anchored to it alone had left the fifth octave six to nine decibels under the
/// recording while the fourth stood three over.
const REGISTER: [f32; 8] = [4.8, 2.0, 0.8, -6.4, 6.2, 5.7, 12.3, 13.0];
/// Damper time relative to the release control: bass dampers take longer to stop their strings.
const DAMPER: [f32; 8] = [2.5, 2.0, 1.4, 1.0, 0.8, 0.7, 0.6, 0.6];
/// Unison mistuning the hertz bound below applies to, in cents: a freshly tuned piano.
const TUNED: f32 = 0.258;
/// The beat rate a tuner leaves between the strings of a treble unison, in hertz.
const TUNED_BEAT: f32 = 0.092_23;
/// How many times further apart than a tuner leaves a unison the motions of the lowest strings
/// lie, at and below [`BASS_LOW`] hertz, falling to one at [`BASS_HIGH`]. A wound string's
/// two planes, and the two strings of a low pair, are not as nearly one as a treble unison:
/// a recorded grand's lowest notes fall nine or ten decibels in their first second and then
/// hardly at all, where strings in perfect agreement would go on falling as they began.
const BASS_APART: f64 = 3.5;
const BASS_LOW: f64 = 65.4;
const BASS_HIGH: f64 = 98.0;
/// The lowest fundamental, in hertz, whose key has three strings rather than two: F2 and up,
/// as on a concert grand. Two strings to F#3 left the third and fourth octaves a single beat
/// where the Steinway has two.
const TRIPLE_FROM: f32 = 85.0;
/// How far a tuner leaves each string of a unison from where the others stand, in cents: a
/// seeded draw for each key, about zero across its strings. Tuned exactly symmetrically, every
/// unison of the keyboard beat in the same pattern.
const SCATTER: f64 = 1.0;
/// The most [`SCATTER`] and [`SPREAD`] together set the strings of a unison apart at any one
/// partial, in hertz, as [`TUNED_BEAT`] holds the tuning they are laid over. Above
/// [`SCATTER_BEAT_TO`] it grows with the pitch.
///
/// The one grows with a partial's number and the other with its cube, for every partial of a
/// note alike, so that left to themselves they brought each partial to its first silence sooner
/// than the one below it. On C5 those silences drew a curve falling through the spectrum, the
/// second partial's at 0.46 seconds and the seventh's at 0.15. Held to this, partials 2 to 5
/// meet none in their first second.
const SCATTER_BEAT: f32 = 0.8;
/// The highest fundamental held to [`SCATTER_BEAT`] itself, in hertz: C5. Held to it as well,
/// the notes above F5 lost 5 dB more in their first second; and the recorded grand beats sooner
/// the higher its note, until from A5 up partials 2 to 5 all dip within 0.6 seconds.
const SCATTER_BEAT_TO: f32 = 523.25;
/// How far the bridge's own give at one partial may draw a string from its place there, in
/// hertz. It is drawn afresh for each partial and so lines nothing up, but the cents it is
/// drawn in come to eight hertz and more at the top of the spectrum.
const JITTER_BEAT: f32 = 4.0;
/// One cent, as a share of the frequency it is taken from.
const CENT: f64 = std::f64::consts::LN_2 / 1200.0;
/// How unequally the hammer strikes the strings of a unison.
const UNEVEN: f64 = 0.5198;
/// A single string's second polarisation: how it pulls on the bridge, how much of the blow it
/// takes, and how far the first is tuned from it, in cents.
const POLARISATION: [f64; 3] = [0.7, 0.743, 0.392];
/// What the bridge takes from a string's second plane, against what it takes from the first.
const PLANE_BRIDGE: f64 = 0.05;
/// How strongly a wound string's second plane is heard against its first, before
/// [`POLARISATION`]'s pull and share.
const PLANE_HEARD: f64 = 1.3;
/// What the bridge takes from a wound string's first plane, against what [`BRIDGE`] says it
/// takes from a unison's shared motion. [`BRIDGE`] was fitted to these notes when their two
/// planes shared one direction and decayed as one; apart, the first falls this much faster.
///
/// The three are read off the recorded Steinway's A0, C1, E1, G1 and A1 at three dynamics,
/// which fall 4 to 10 dB in their first second and then 2 or 3 dB a second. The planes as one
/// motion fell 4 or 5 dB a second from the start, and lost a further 9 to 12 dB between the
/// first second and the third where the recording loses 3 to 7.
const PLANE_FIRST: f64 = 4.5;
/// Partials followed in a unison's second plane, and the span over which they fade out, in
/// hertz.
///
/// The strings of a unison swing along the soundboard too, where the bridge takes next to
/// nothing from them ([`PLANE_BRIDGE`], as from a wound string), and that is what is left when
/// the motion the hammer drove has gone. What the strings do against each other is not enough:
/// it lasts only where the bridge holds them together more tightly than their tuning draws them
/// apart. Without this plane C4, E4 and G4 lost 20 to 31 dB between their first second and their
/// third, where the recorded Steinway loses 10 to 18.
const ACROSS: usize = 16;
const ACROSS_FADE: (f32, f32) = (3_500.0, 5_000.0);
/// How loud the second plane starts at the fundamental, in decibels against the whole of the
/// first, for each C from C1 to C8, and how much louder with every octave above it. Both are read
/// off the recorded fortissimo: how the partials from C4 up fall once their first motion has
/// gone, followed back to the blow. The third octave's own strings already ring on as long as
/// the recorded ones, and hardly need it.
const ACROSS_LEVEL: [f32; 8] = [-40.0, -40.0, -32.0, -22.0, -21.0, -21.0, -24.0, -40.0];
const ACROSS_TILT: f32 = 2.3;
/// How far a partial of the second plane may lie from that of the first, in hertz.
const ACROSS_APART: f32 = 0.1;
/// Wave impedance of one dulcimer wire, in kilograms per second: a fifth of a piano's.
/// How closely the bridge's loss of each partial follows the soundboard's modes: the power of
/// the board's conductance, against its trend, that multiplies the loss. A board's low modes
/// stand apart, so a bass partial on one dies quickly and locks its unison together while the
/// partial beside it rings on and beats; with every partial drained alike, the partials of a
/// low note fade in step and the note rings like a coil spring.
const JAGGED: f32 = 0.5;

/// How far the stiffness of the strings of one unison stands apart, as a share of it.
/// Kept modest so upper partials do not lock into a monotonic, phaser-like beating sweep;
/// per-partial bridge reactance jitter above 1.5 kHz supplies the independent beating
/// across upper partials instead.
const SPREAD: f32 = 0.05;

/// The first longitudinal mode of the strings of each key that has one worth hearing, and how
/// loud it is, in decibels, against what the products of the transverse partials alone would
/// make of it. Both are read off the recorded grand: the frequency as the peak that stands at
/// the same place however hard the key is struck and belongs to no transverse partial, the
/// level as the energy in every such peak against the energy in the partials. A wound string's
/// winding adds mass and no stiffness, so its longitudinal mode lies far lower than a plain
/// wire's would, and where it lies depends on how heavily each string is wound — which is why
/// neither column is smooth. Above the bass break (E3 upward) the plain steel wire's first
/// longitudinal mode follows `c_L / (2 L)` (~4.1 kHz at C4 to ~14.5 kHz at C6), supplying the
/// inharmonic phantom partials (sum and difference tones) beside each transverse partial.
const LONGITUDINAL: [(f32, f32, f32); 14] = [
    (21.0, 1_352.0, -5.0),
    (24.0, 1_359.0, -13.0),
    (28.0, 992.0, -7.0),
    (31.0, 949.0, 16.0),
    (33.0, 1_442.0, 14.5),
    (36.0, 852.0, 10.5),
    (40.0, 1_997.0, 22.0),
    (45.0, 1_880.0, 29.0),
    (52.0, 2_490.0, 27.0),
    (60.0, 4_100.0, 35.0),
    (64.0, 5_100.0, 40.0),
    (69.0, 6_700.0, 46.0),
    (72.0, 7_950.0, 46.0),
    (84.0, 14_500.0, 44.0),
];
/// How loud the longitudinal motion is against the transverse, at a full blow.
const STRETCH: f32 = 1.0e-5;
/// Quality factor of the longitudinal modes on wound bass strings.
const STRETCH_Q: f32 = 40.0;
/// Quality factor of the longitudinal modes on plain steel strings (E3 upward), where higher
/// longitudinal frequencies damp more broadly while preserving the broadband phantom partials
/// below resonance.
const PLAIN_STRETCH_Q: f32 = 22.0;
/// How much less than the square of the hammer's speed the longitudinal motion grows. A
/// string's stretch goes as the square of its swing, so the longitudinal ring should grow
/// twice as fast as the note; on the recorded grand it grows only a few decibels faster from
/// mezzo-forte to fortissimo, the felt hardening and the swing saturating as the blow grows.
const STRETCH_TOUCH: f32 = 0.60;
/// Keys over which the longitudinal ring and phantom partials fade out: full through C6 and
/// tapering into the upper treble as the first longitudinal mode approaches Nyquist.
const STRETCH_FADE: (f32, f32) = (84.0, 96.0);

/// First longitudinal mode of `key`'s strings, in hertz, and its level as a gain; a gain of
/// zero for a key without one.
fn longitudinal(key: f32) -> (f32, f32) {
    let gain = |db: f32| 10.0_f32.powf(db / 20.0) * stretch_fade(key);
    let (first, last) = (LONGITUDINAL[0], LONGITUDINAL[LONGITUDINAL.len() - 1]);
    if key <= first.0 {
        return (first.1, gain(first.2));
    }
    for pair in LONGITUDINAL.windows(2) {
        let (low, high) = (pair[0], pair[1]);
        if key <= high.0 {
            let t = (key - low.0) / (high.0 - low.0);
            return (
                low.1 * (high.1 / low.1).powf(t),
                gain(low.2 + (high.2 - low.2) * t),
            );
        }
    }
    (last.1, gain(last.2))
}

/// One partial's entry in the table of partials: what is laid over the laws for it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Partial {
    /// Decibels on what the bridge hears of the partial.
    pub gain_db: f32,
    /// Decibels per second added to the loss of every motion of the partial.
    pub loss_db: f32,
    /// Decibels on what the bridge drains from the motion the unison shares: how fast the
    /// prompt sound dies against the aftersound. A real bridge's give differs from one
    /// partial to the next with the soundboard's modes under it, which no law across the
    /// keys can follow.
    pub bridge_db: f32,
    /// Decibels on the aftersound against the prompt sound: on what the bridge hears of the
    /// motions of the unison it drains slowly, against the one it drains fastest. A motion
    /// takes the whole of it when the bridge leaves it alone and none of it when the bridge
    /// drains it as fast as the fastest.
    pub after_db: f32,
}

#[cfg(feature = "physical-calibration")]
impl Partial {
    fn add(self, other: Self) -> Self {
        Self {
            gain_db: self.gain_db + other.gain_db,
            loss_db: self.loss_db + other.loss_db,
            bridge_db: self.bridge_db + other.bridge_db,
            after_db: self.after_db + other.after_db,
        }
    }

    fn scale(self, by: f32) -> Self {
        Self {
            gain_db: self.gain_db * by,
            loss_db: self.loss_db * by,
            bridge_db: self.bridge_db * by,
            after_db: self.after_db * by,
        }
    }
}

/// The table's entry for partial `order` (zero for the fundamental) of the key at MIDI `pitch`.
fn measured_partial(pitch: u8, order: usize) -> Partial {
    let Some(key) = usize::from(pitch).checked_sub(21) else {
        return Partial::default();
    };
    // B4..=E5 (MIDI 71..=76) already had its decay columns dropped because the per-key fit
    // failed to converge there; its gain column also carries deep harmonic notches (down to
    // -22 dB on C#5's 2nd and 3rd partials), and F5..=C8 similarly notch out the 2nd partial
    // by -8 to -15 dB, hollowing the treble into an electric-piano timbre. Let the physical
    // laws carry B4..=E5 cleanly and prevent deep negative gain notches above E5.
    if (71..=76).contains(&pitch) {
        return Partial::default();
    }
    let read = |rows: &[&[f32]; 88]| {
        rows.get(key)
            .and_then(|row| row.get(order))
            .copied()
            .unwrap_or(0.0)
    };
    let gain_db = read(&piano_table::GAIN_DB);
    let gain_db = if pitch >= 77 {
        gain_db.clamp(-2.0, 3.0)
    } else {
        gain_db
    };
    Partial {
        gain_db,
        loss_db: read(&piano_table::LOSS_DB),
        bridge_db: read(&piano_table::BRIDGE_DB),
        after_db: read(&piano_table::AFTER_DB),
    }
}

/// Lays `after_db` of aftersound over the motions of one unison: each motion's weight at the
/// bridge is raised by the share of `after_db` its decay leaves it, from the whole of it for
/// a motion the bridge leaves alone to none for the one it drains fastest.
fn lay_aftersound(found: &mut [Normal], after_db: f32) {
    let fastest = found.iter().map(|normal| normal.decay).fold(0.0, f32::max);
    if after_db == 0.0 || fastest <= 0.0 {
        return;
    }
    for normal in found {
        let share = (fastest - normal.decay) / fastest;
        let scale = 10.0_f32.powf(after_db * share / 20.0);
        normal.heard = (normal.heard.0 * scale, normal.heard.1 * scale);
    }
}

/// How much of the longitudinal ring `key` keeps, from one in the bass to none above it.
fn stretch_fade(key: f32) -> f32 {
    let (full, gone) = STRETCH_FADE;
    (1.0 - (key - full) / (gone - full)).clamp(0.0, 1.0)
}

const WIRE: f32 = 0.45;

/// Geometric interpolation of a C1..C8 curve at a fractional MIDI pitch.
fn register(curve: &[f32; 8], pitch: f32) -> f32 {
    let position = ((pitch - 24.0) / 12.0).clamp(0.0, 7.0);
    let index = (position as usize).min(6);
    let fraction = position - index as f32;
    let (low, high) = (curve[index].max(1.0e-6), curve[index + 1].max(1.0e-6));
    low * (high / low).powf(fraction)
}

/// How many cents above `from` hertz a frequency `beat` hertz higher lies.
fn cents_of(beat: f32, from: f32) -> f64 {
    1200.0 * (1.0 + f64::from(beat) / f64::from(from)).log2()
}

/// Straight-line interpolation of a C1..C8 curve at a fractional MIDI pitch.
fn between(curve: &[f32; 8], pitch: f32) -> f32 {
    let position = ((pitch - 24.0) / 12.0).clamp(0.0, 7.0);
    let low = (position as usize).min(6);
    curve[low] + (curve[low + 1] - curve[low]) * (position - low as f32)
}

/// The strings' own loss at the fundamental of `pitch`, in decibels per second.
fn aftersound(pitch: f32) -> f32 {
    register(&AFTERSOUND, pitch) * dial_across(dials::AFTERSOUND, pitch, 1.0)
}

/// What the bridge takes from the motion a unison shares at `pitch`, in decibels per second.
fn bridge(pitch: f32) -> f32 {
    register(&BRIDGE, pitch) * dial_across(dials::BRIDGE, pitch, 1.0)
}

/// Exponent of the bridge's loss over partial number.
fn bridge_slope() -> f32 {
    BRIDGE_SLOPE + dial(dials::BRIDGE_SLOPE, 0.0)
}

#[cfg(feature = "physical-calibration")]
fn calibration_band(hz: f32) -> f32 {
    let khz = hz * 1.0e-3;
    let blend = ((khz - 1.5) * 2.0).min(5.0 - khz).clamp(0.0, 1.0);
    blend * blend * (3.0 - 2.0 * blend)
}

/// The fitted phase of a bass partial's bridge output. With a common phase apart from
/// the alternating bridge sign, partials' contributions tend to peak together once per period.
/// A smooth frequency-dependent rotation spreads those peaks without changing the
/// gain, frequency or decay of the modes that make up each partial.
fn bass_bridge_phase(key: f32, hz: f32) -> f32 {
    if key >= 58.0 || !(180.0..=1500.0).contains(&hz) {
        return 0.0;
    }
    // Full depth through E3; return to the middle register's response at Bb3.
    let register = ((58.0 - key) / 6.0).clamp(0.0, 1.0);
    let depth = dial(dials::PIANO_BASS_PHASE_DEPTH, 1.0).clamp(0.0, 2.0);
    let strength = 50.0 * depth * (register * register * (3.0 - 2.0 * register));
    let khz = hz * 0.001;
    let taper = ((khz - 0.18) * 3.5).min((1.5 - khz) * 2.0).clamp(0.0, 1.0);
    let centered = khz - 0.75;
    (strength * centered * centered) * taper * taper * (3.0 - 2.0 * taper)
}

pub(super) fn descriptors(model: Model) -> Vec<ParamDescriptor> {
    let piano = model == Model::Piano;
    let mut descriptors = vec![
        ParamDescriptor::percent(
            P_HARDNESS,
            "hardness",
            if piano {
                "Contact Hardness"
            } else {
                "Hammer Hardness"
            },
            if piano { 0.5 } else { 0.4 },
        ),
        ParamDescriptor::new(
            P_POSITION,
            "position",
            if piano {
                "Excitation Position"
            } else {
                "Strike Position"
            },
            0.03,
            0.45,
            if piano { 0.12 } else { 0.126 },
        )
        .with_unit(ParamUnit::Percent),
        ParamDescriptor::new(
            P_DECAY,
            "decay",
            if piano {
                "Resonance Decay"
            } else {
                "String Decay"
            },
            0.2,
            20.0,
            if piano { NATURAL_DECAY } else { 5.0 },
        )
        .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(
            P_DAMPING,
            "damping",
            if piano { "Damping" } else { "Bridge Damping" },
            if piano { 0.0 } else { 0.16 },
        ),
        ParamDescriptor::percent(P_BODY, "body", "Body Resonance", 1.0),
        ParamDescriptor::new(
            P_RELEASE,
            "release",
            "Release",
            0.01,
            4.0,
            if piano { 0.32 } else { 0.085 },
        )
        .with_unit(ParamUnit::Seconds),
        ParamDescriptor::new(P_STIFFNESS, "stiffness", "String Stiffness", 0.0, 3.0, 1.0)
            .with_unit(ParamUnit::Ratio),
        ParamDescriptor::new(
            P_DETUNE,
            "detune",
            if piano {
                "Unison Detune"
            } else {
                "Course Detune"
            },
            0.0,
            12.0,
            if piano { TUNED } else { 0.78 },
        ),
    ];
    if piano {
        descriptors.push(ParamDescriptor::percent(
            P_SYMPATHETIC,
            "sympathetic",
            "Sympathetic Resonance",
            0.3,
        ));
        descriptors.push(ParamDescriptor::percent(
            P_DAMPER_NOISE,
            "damper_noise",
            "Damper Noise",
            0.5,
        ));
        descriptors.push(ParamDescriptor::percent(
            P_PEDAL_NOISE,
            "pedal_noise",
            "Pedal Noise",
            0.5,
        ));
        descriptors.push(ParamDescriptor::percent(
            P_KEY_NOISE,
            "key_noise",
            "Key Noise",
            0.5,
        ));
    }
    descriptors
}

/// A noise control's gain: its middle is the level the instrument was set to, its top four
/// times that, twelve decibels up.
fn noise_gain(control: f32) -> f32 {
    let doubled = 2.0 * control.max(0.0);
    doubled * doubled
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    hardness: f32,
    position: f32,
    decay: f32,
    damping: f32,
    body: f32,
    release: f32,
    stiffness: f32,
    detune: f32,
    sympathetic: f32,
    /// Gains of the dampers' hiss, the pedal's knock, and the keybed/case knock, from [`noise_gain`].
    damper_noise: f32,
    pedal_noise: f32,
    key_noise: f32,
}

/// The strings one hammer strikes: how many, how far apart they are tuned, how each pulls on
/// the bridge and how much of the blow each takes.
#[derive(Clone, Copy, Debug)]
struct Stringing {
    strings: usize,
    cents: [f64; STRINGS],
    /// How many times as far apart as `cents` the lowest strings' fundamentals lie. What is
    /// over one is the same number of hertz at every partial, not the same number of cents:
    /// it comes of how the bridge gives, which does not grow with the partial as a mistuned
    /// string's beating does.
    wide: f64,
    weights: [f64; STRINGS],
    shares: [f64; STRINGS],
    /// One wound string, whose two planes of motion meet the bridge in two directions rather
    /// than one: the first is drained at the bridge's full rate, the second at a fraction of
    /// it, and each is heard by itself.
    planes: bool,
}

/// The two planes of one wound string, each its own motion. The bridge gives far less
/// across the string than along the soundboard's normal, so the second plane loses to it at
/// [`PLANE_BRIDGE`] of the first's rate. Rung together they are the two decays of a grand's
/// lowest notes: the plane the bridge drains falls fast, and the other rings on under it for
/// seconds. As one motion through one direction of the bridge, the second plane pulled
/// against the first and was heard only where their tunings parted, which was too little to
/// hold up the tail.
fn planes(
    detune: &[f64; STRINGS],
    stringing: &Stringing,
    bridge: f64,
) -> ([Normal; STRINGS], usize) {
    let first = f64::from(dial(dials::PLANE_FIRST, PLANE_FIRST as f32));
    let across = f64::from(dial(dials::PLANE_BRIDGE, PLANE_BRIDGE as f32));
    let heard = f64::from(dial(dials::PLANE_HEARD, PLANE_HEARD as f32)) * stringing.weights[1];
    let total = stringing.weights[0] + heard;
    let mut out = [Normal::default(); STRINGS];
    out[0] = Normal {
        decay: (bridge * first) as f32,
        shift: detune[0] as f32,
        heard: (
            (stringing.weights[0] * stringing.shares[0] / total) as f32,
            0.0,
        ),
        #[cfg(feature = "physical-calibration")]
        contact: 0.0,
    };
    out[1] = Normal {
        decay: (bridge * across) as f32,
        shift: detune[1] as f32,
        heard: ((heard * stringing.shares[1] / total) as f32, 0.0),
        #[cfg(feature = "physical-calibration")]
        contact: 0.0,
    };
    (out, 2)
}

/// A unison's second plane: one phasor for each of its lowest partials, in a bank of its own.
#[derive(Clone, Debug, Default)]
struct Across {
    rotors: Rotors,
    hz: [f32; ACROSS],
    nepers: [f32; ACROSS],
    count: usize,
}

impl Across {
    fn prepare(&mut self) {
        self.rotors.prepare(ACROSS);
    }

    fn clear(&mut self) {
        self.rotors.clear();
        self.count = 0;
    }

    /// Lays out phasor `index`, turning at `hz` and losing `nepers` a second.
    fn set(&mut self, index: usize, hz: f32, nepers: f32, rotor: Rotor) {
        self.hz[index] = hz;
        self.nepers[index] = nepers;
        self.rotors.set(index, rotor);
    }

    /// Turns every phasor at `factor` times its own frequency.
    fn retune(&mut self, factor: f32, rate: f32) {
        for index in 0..self.count {
            let hz = self.hz[index] * factor;
            let (cosine, sine) = if hz < rate * 0.49 {
                pole(hz, self.nepers[index], rate)
            } else {
                (0.0, 0.0)
            };
            self.rotors.turn(index, cosine, sine);
        }
    }

    /// Adds `nepers` a second to every phasor's decay, or takes it away again.
    fn damp(&mut self, nepers: f32, rate: f32) {
        for slot in &mut self.nepers[..self.count] {
            *slot = (*slot + nepers).max(0.0);
        }
        self.rotors.shrink((-nepers / rate).exp());
    }
}

#[derive(Clone, Debug, Default)]
struct Voice {
    rotors: Rotors,
    across: Across,
    hz: Vec<f32>,
    nepers: Vec<f32>,
    hammer: Hammer,
    #[cfg(feature = "physical-calibration")]
    coupled: CoupledHammer,
    #[cfg(feature = "physical-calibration")]
    trace_sample: Option<u16>,
    count: usize,
    partials: usize,
    strings: usize,
    key: u8,
    fundamental: f32,
    stiffness: f32,
    /// Where the hammer strikes, from the near end.
    contact: f32,
    /// How much less evenly than usual this blow fell across the unison.
    uneven: f32,
    /// How hard this blow knocks the case.
    knock: f32,
    /// How strongly this blow excites the duplex scale's metallic shimmer.
    duplex: f32,
    /// One-pole high-pass filter state on hammer force to extract the sharp initial wire-impact
    /// edge that excites metallic plate and duplex modes.
    duplex_hp: f32,
    duplex_prev_force: f32,
    sounding: bool,
    held: bool,
    /// Released, but kept from its damper by a pedal.
    deferred: bool,
    /// How much of its damper is on the strings, from none (0) to all of it (1). A half pedal
    /// leaves a released note between the two.
    damped: f32,
    /// Grip requested by the key and pedals. The felt takes time to seat.
    grip: f32,
    /// Struck with the soft pedal down: one string of a three-string unison is left out.
    shifted: bool,
    pan: f32,
    pan_now: f32,
    declick: Declick,
    mute: Mute,
    last: f32,
    moving: f32,
    loudest: f32,
    /// The strings' longitudinal motion.
    stretch: Stretch,
    /// How loud this blow makes the longitudinal motion against the square of its swing.
    stretched: f32,
    /// Its damper's felt, heard while it rubs strings that are still moving.
    felt: Felt,
    /// Brief wooden-hammer contact transient on hammered dulcimer strikes.
    impact: Impact,
}

impl Voice {
    fn retune(&mut self, cents: f32, rate: f32) {
        let factor = (cents / 1200.0).exp2();
        let strings = self.strings.max(1);
        let mut stretch_allowed = 0;
        for index in 0..self.count {
            let (Some(hz), Some(nepers)) = (self.hz.get(index), self.nepers.get(index)) else {
                break;
            };
            let hz = hz * factor;
            if index % strings == 0 && hz > 0.0 && hz < rate * 0.22 {
                stretch_allowed = index / strings + 1;
            }
            #[cfg(feature = "physical-calibration")]
            if self.coupled.is_striking() {
                self.coupled.modes[index].tune(hz, rate);
            }
            if hz >= rate * 0.49 || hz <= 0.0 {
                self.rotors.turn(index, 0.0, 0.0);
                continue;
            }
            let (cosine, sine) = pole(hz, *nepers, rate);
            self.rotors.turn(index, cosine, sine);
        }
        self.across.retune(factor, rate);
        self.stretch.limit_partials(stretch_allowed);
    }

    /// Adds `nepers` a second to every phasor's decay, or takes it away again.
    fn damp(&mut self, nepers: f32, rate: f32) {
        for slot in self.nepers.iter_mut().take(self.count) {
            *slot = (*slot + nepers).max(0.0);
        }
        self.rotors.shrink((-nepers / rate).exp());
        self.across.damp(nepers, rate);
    }

    fn rest_hammer(&mut self) {
        self.hammer.rest();
        #[cfg(feature = "physical-calibration")]
        {
            self.coupled.rest();
            self.trace_sample = None;
        }
    }

    fn is_striking(&self) -> bool {
        #[cfg(feature = "physical-calibration")]
        if self.coupled.is_striking() {
            return true;
        }
        self.hammer.is_striking()
    }

    #[cfg(feature = "physical-calibration")]
    fn trace_blow(&mut self, force: f32, displacement: f32, bridge: f32) {
        if let Some(frame) = &mut self.trace_sample {
            super::calibration::record_piano_blow([
                f32::from(self.key),
                f32::from(*frame),
                force,
                displacement,
                bridge,
            ]);
            *frame += 1;
        }
    }

    #[cfg(feature = "physical-calibration")]
    fn render_coupled(&mut self, force: &mut [f32], strings: &mut [f32]) {
        force.fill(0.0);
        let active = self.stretch.is_active();
        for (i, force) in force.iter_mut().enumerate() {
            let stretch = &mut self.stretch;
            let step = |im: &[super::rotors::Lane]| if active { stretch.step(im) } else { 0.0 };
            if !self.coupled.is_striking() {
                self.rotors.ring_with(&mut strings[i..], step);
                break;
            }
            let sample = &mut strings[i];
            let (push, displacement) = self.rotors.ring_contact(&mut self.coupled, sample, step);
            *force = push;
            self.trace_blow(push, displacement, *sample);
        }
    }

    fn render_attack(&mut self, force: &mut [f32], strings: &mut [f32]) {
        #[cfg(feature = "physical-calibration")]
        if self.coupled.is_striking() {
            self.render_coupled(force, strings);
            self.across.rotors.ring_driven(force, strings);
            return;
        }
        #[cfg(feature = "physical-calibration")]
        let (mut displacement, mut traced) = ([0.0_f32; TICK], 0);
        #[cfg(feature = "physical-calibration")]
        if self.trace_sample.is_some() {
            self.hammer.strike_with(force, |point| {
                displacement[traced] = point;
                traced += 1;
            });
        } else {
            self.hammer.strike(force);
        }
        #[cfg(not(feature = "physical-calibration"))]
        self.hammer.strike(force);
        if self.stretch.is_active() {
            let stretch = &mut self.stretch;
            self.rotors
                .ring_driven_with(force, strings, |im| stretch.step(im));
        } else {
            self.rotors.ring_driven(force, strings);
        }
        self.across.rotors.ring_driven(force, strings);
        #[cfg(feature = "physical-calibration")]
        for i in 0..traced {
            self.trace_blow(force[i], displacement[i], strings[i]);
        }
    }
}

/// Future keyframe impacts, summed in the case rather than held by the string voices.
#[derive(Clone, Debug, Default)]
struct Keybed {
    queue: Vec<f32>,
    cursor: usize,
    remaining: usize,
    delay: usize,
    half_width: usize,
    rate: f32,
}

impl Keybed {
    fn prepare(&mut self, rate: f32, delay_ms: f32) {
        let half_width = (rate * KEYBED_HALF_SECONDS).round().max(1.0) as usize;
        let max_half = ((half_width as f32) * (1.0 + KEYBED_SOFT_SPREAD)).ceil() as usize;
        let delay = (rate * delay_ms * 0.001).round() as usize;
        *self = Self {
            queue: vec![0.0; (delay + 2 * max_half).next_power_of_two()],
            delay,
            half_width,
            rate,
            ..Self::default()
        };
    }

    fn reset(&mut self) {
        self.queue.fill(0.0);
        self.cursor = 0;
        self.remaining = 0;
    }

    /// Paints a triangular force pulse with the given time integral into the shared queue.
    #[cfg_attr(not(test), allow(dead_code))]
    fn strike(&mut self, impulse: f32) {
        self.strike_soft(impulse, 1.0);
    }

    /// Paints a velocity-shaped raised-cosine force pulse: softer landings cushion into the keybed
    /// felt over a wider pulse, and the smooth cosine bell avoids the sharp triangle-corner
    /// wideband click above 4 kHz while keeping the exact time integral.
    fn strike_soft(&mut self, impulse: f32, velocity: f32) {
        if impulse == 0.0 || self.queue.is_empty() {
            return;
        }
        let softness = (1.0 - velocity.clamp(0.0, 1.0)).powi(2);
        let spread = 1.0 + KEYBED_SOFT_SPREAD * softness;
        let half_width = ((self.half_width as f32) * spread).round().max(1.0) as usize;
        let mask = self.queue.len() - 1;
        let end = self.delay + 2 * half_width;
        let peak = impulse * self.rate / half_width as f32;
        let step = PI / half_width as f32;
        for frame in self.delay..end {
            let phase = (frame - self.delay) as f32 * step;
            let value = peak * 0.5 * (1.0 - phase.cos());
            self.queue[(self.cursor + frame) & mask] += value;
        }
        self.remaining = self.remaining.max(end);
    }

    fn drain(&mut self, knocks: &mut [f32]) -> bool {
        if self.remaining == 0 {
            return false;
        }
        let mask = self.queue.len() - 1;
        let count = self.remaining.min(knocks.len());
        let mut struck = false;
        for sample in &mut knocks[..count] {
            let impact = std::mem::take(&mut self.queue[self.cursor]);
            *sample += impact;
            struck |= impact != 0.0;
            self.cursor = (self.cursor + 1) & mask;
        }
        self.remaining -= count;
        struck
    }
}

#[cfg(test)]
mod keybed_tests {
    use super::{KEYBED_DELAY_MS, Keybed};

    #[test]
    fn overlaps_are_summed_at_their_strike_times_across_render_blocks() {
        let mut keybed = Keybed::default();
        keybed.prepare(48_000.0, KEYBED_DELAY_MS);
        keybed.strike(1.0);
        let mut output = [0.0; 224];
        assert!(!keybed.drain(&mut output[..16]));
        keybed.strike(1.0);
        for block in output[16..].chunks_mut(13) {
            keybed.drain(block);
        }
        assert_eq!(output[120], 0.0);
        assert!(output[121] > 0.0);
        assert_eq!(output[121], output[169]);
        assert!(output[145] > output[130]);
        assert!((output.iter().sum::<f32>() / 48_000.0 - 2.0).abs() < 1.0e-6);
        keybed.strike(1.0);
        keybed.reset();
        let mut past_reset = [0.0; 224];
        assert!(!keybed.drain(&mut past_reset));
    }
}

/// Lowest key with a string that can answer the others.
const LOWEST_KEY: u8 = 21;
const KEYS: usize = 88;
/// Pole of the low-pass in each free string's loop: its upper partials die sooner.
const FREE_POLE: f32 = 0.3;
/// How strongly the bridge passes what it is doing to a free string, against the first-order
/// account of it in `Sympathetic::tune`. That account takes the bridge for a pure resistance
/// and the strings of a free unison for one string; neither is so, and with the control at
/// its default this leaves a note under the pedal two or three decibels fuller a second on,
/// which is about what the pedal does.
const FREE_COUPLING: f32 = 0.5;
/// What a string with its damper resting on it keeps of itself each time round: a fifth, gone
/// in a moment.
const DAMPED_KEEPS: f32 = 0.2;
/// How much softer the hammer is where the soft pedal shifts it to, against where it usually
/// strikes. The strings groove the felt they meet, compacting it; the shift brings the
/// shoulders of the hammer, which they have not, under them.
const SHIFTED_FELT: f32 = 0.7;
/// Below this a free string is taken to have stopped.
const FREE_FLOOR: f32 = 1.0e-7;

/// One string free to ring: a wave going round it, once a period.
#[derive(Clone, Copy, Debug, Default)]
struct Free {
    /// Where its delay line begins in the shared store, and how long it is.
    start: usize,
    size: usize,
    cursor: usize,
    /// Its period in samples.
    period: f32,
    /// What it keeps of itself each time round while its damper is up.
    ring: f32,
    /// What it keeps of itself each time round as its damper now stands.
    keeps: f32,
    /// What it takes of the bridge's motion each time round.
    takes: f32,
    low: f32,
    open: bool,
    moving: bool,
    loudest: f32,
}

/// Every string of the piano that is free to ring when another is struck.
///
/// With the pedal down that is all of them, and each is far too finely tuned to answer much of
/// any one note — but there are two hundred and thirty of them with partials every few hertz
/// between them, so what answers is a faint, very long reverberation tuned to the piano
/// itself. A string here is a single wave going round a delay line, which gives it every one
/// of its partials for the cost of one.
#[derive(Clone, Debug)]
struct Sympathetic {
    lines: Vec<f32>,
    strings: [Free; KEYS],
    /// Notes sounding on each key, which are that key's own strings and not answered twice.
    busy: [u8; KEYS],
    /// Keys that are down, whose dampers are up whether or not their note still sounds.
    down: [bool; KEYS],
    /// Keys whose dampers the sostenuto pedal caught up when it went down.
    caught: [bool; KEYS],
    any: bool,
}

impl Default for Sympathetic {
    fn default() -> Self {
        Self {
            lines: Vec::new(),
            strings: [Free::default(); KEYS],
            busy: [0; KEYS],
            down: [false; KEYS],
            caught: [false; KEYS],
            any: false,
        }
    }
}

impl Sympathetic {
    /// Allocates a delay line for every key, long enough for it at `rate` whatever the tuning.
    fn prepare(&mut self, rate: f32) {
        let mut start = 0;
        for (key, string) in self.strings.iter_mut().enumerate() {
            let lowest = hertz(f32::from(LOWEST_KEY) + key as f32 - 1.0);
            string.start = start;
            string.size = (rate / lowest).ceil() as usize + 4;
            start += string.size;
        }
        self.lines = vec![0.0; start];
        self.reset();
    }

    fn reset(&mut self) {
        self.lines.fill(0.0);
        for string in &mut self.strings {
            string.cursor = 0;
            string.low = 0.0;
            string.open = false;
            string.moving = false;
            string.loudest = 0.0;
        }
        self.busy = [0; KEYS];
        self.down = [false; KEYS];
        self.caught = [false; KEYS];
        self.any = false;
    }

    /// Tunes every string: `stretch` is each key's offset from equal temperament in cents.
    fn tune(&mut self, stretch: &[f32; 128], stiffness: f32, rate: f32) {
        for (key, string) in self.strings.iter_mut().enumerate() {
            let pitch = f32::from(LOWEST_KEY) + key as f32;
            let fundamental = hertz(pitch + stretch[key + usize::from(LOWEST_KEY)] / 100.0);
            let b = across_keys(grand::INHARMONICITY, pitch) * stiffness;
            // One wave going round has harmonics, not a stiff string's partials. It is tuned
            // so that its second lands on the string's second, which splits the difference
            // over the few partials that answer most.
            let hz = fundamental * partial_ratio(2.0, b) * 0.5;
            let filter = FREE_POLE / (1.0 - FREE_POLE);
            // Before `prepare` there is no line yet, and nothing to hold a period to.
            let longest = (string.size.saturating_sub(3) as f32).max(2.0);
            string.period = (rate / hz - filter).clamp(2.0, longest);
            let free = aftersound(pitch) + bridge(pitch) / 3.0;
            string.ring = 10.0_f32.powf(-free / (20.0 * hz));
            // A bridge that moves adds its own velocity to the wave a string sends back from
            // it, once a period; and what the strings of a unison then do to the bridge in
            // return is what the bridge takes from them when they are struck, the measured
            // loss of their shared motion. The two together, each time round:
            string.takes = bridge(pitch) * NEPERS_PER_DB / hz;
        }
    }

    /// Lifts or lowers each damper as the pedals and the keys now stand. `damping` is how much
    /// of its grip the sustain pedal leaves a damper, as `Performance::damping` has it.
    fn update(&mut self, damping: f32, amount: f32) {
        let mut any = false;
        for (key, string) in self.strings.iter_mut().enumerate() {
            let has_damper = key + usize::from(LOWEST_KEY) <= usize::from(HIGHEST_DAMPER);
            let clear = self.down[key] || self.caught[key] || !has_damper;
            // A damper that only brushes the string takes that share of what one resting on
            // it would, each time round.
            string.keeps = if clear {
                string.ring
            } else {
                string.ring * DAMPED_KEEPS.powf(damping)
            };
            // A key that is itself sounding is its own strings, already there.
            string.open = amount > 0.0 && (clear || damping < 1.0) && self.busy[key] == 0;
            any |= string.open || string.moving;
        }
        self.any = any;
    }

    fn key(pitch: u8) -> Option<usize> {
        usize::from(pitch)
            .checked_sub(usize::from(LOWEST_KEY))
            .filter(|key| *key < KEYS)
    }

    /// Lets the free strings hear what is at the bridge, and adds what they answer to it.
    fn process(&mut self, bus: &mut [f32], amount: f32, mut sends: Option<&mut Sends>) {
        if !self.any || self.lines.is_empty() {
            return;
        }
        let frames = bus.len().min(TICK);
        let mut answer = [0.0_f32; TICK];
        for (key, string) in self.strings.iter_mut().enumerate() {
            if (!string.open && !string.moving) || string.size < 4 {
                continue;
            }
            let Some(line) = self.lines.get_mut(string.start..string.start + string.size) else {
                continue;
            };
            let whole = string.period as usize;
            let part = string.period - whole as f32;
            let coupling = amount * FREE_COUPLING * string.takes;
            let blend = Blend::at(LOWEST_KEY + key as u8);
            let mut route = sends.as_deref_mut().filter(|_| blend.active());
            for (frame, (heard, answer)) in
                bus.iter().zip(answer.iter_mut()).take(frames).enumerate()
            {
                let newer = (string.cursor + string.size - whole) % string.size;
                let older = (newer + string.size - 1) % string.size;
                let back = line[newer] + part * (line[older] - line[newer]);
                string.low += (1.0 - FREE_POLE) * (back - string.low);
                let kept = if string.open {
                    string.keeps
                } else {
                    DAMPED_KEEPS
                };
                let fed = if string.open { coupling * heard } else { 0.0 };
                line[string.cursor] = kept * string.low + fed;
                string.cursor = (string.cursor + 1) % string.size;
                string.loudest = string.loudest.max(string.low.abs());
                let reply = kept * string.low;
                *answer += reply;
                if let Some(route) = &mut route {
                    route.add(frame, reply, 0.0, blend);
                }
            }
        }
        for (sample, answer) in bus.iter_mut().zip(answer) {
            *sample += answer;
        }
    }

    /// Notes which strings have died away, and empties their lines for the next time.
    fn tick(&mut self) {
        if !self.any {
            return;
        }
        let mut any = false;
        for string in &mut self.strings {
            let was = string.moving;
            string.moving = string.loudest > FREE_FLOOR;
            string.loudest = 0.0;
            if was && !string.moving && !string.open {
                if let Some(line) = self.lines.get_mut(string.start..string.start + string.size) {
                    line.fill(0.0);
                }
                string.low = 0.0;
            }
            any |= string.open || string.moving;
        }
        self.any = any;
    }
}

/// The case, the keybed and the frame of a piano, which every blow knocks.
///
/// A hammer's blow does not all go into its strings. The key lands on the keybed, the action
/// recoils, the frame takes what the strings send to their near end, and the wood rings: a
/// quarter of a second of pitchless knock under every note, much the same whichever key it is —
/// which is why it is nothing beside a bass note and half of what is heard of the top octave.
/// It is a small bank of modes of its own. Across the middle and treble, an independent key
/// impact drives it shortly after the note starts. At the ends of the keyboard the drive blends
/// back into the hammer force.
#[derive(Clone, Debug, Default)]
struct Case {
    modes: Rotors,
    ringing: bool,
    keybed: Keybed,
    pedal: Keybed,
    #[cfg(feature = "physical-calibration")]
    keybed_override: Option<f32>,
    #[cfg(feature = "physical-calibration")]
    keybed_gain: f32,
}

impl Case {
    fn prepare(&mut self, rate: f32) {
        const SEED: u32 = 0x00CA_5E00;
        #[cfg(feature = "physical-calibration")]
        let delay_ms = {
            let requested = dial(dials::PIANO_KEYBED_DELAY_MS, f32::NEG_INFINITY);
            self.keybed_override =
                requested
                    .is_finite()
                    .then_some(if requested >= 0.0 { 1.0 } else { 0.0 });
            self.keybed_gain = dial(dials::PIANO_KEYBED_GAIN, 1.0).clamp(0.0, 4.0);
            if requested < 0.0 {
                KEYBED_DELAY_MS
            } else {
                requested.min(12.0)
            }
        };
        #[cfg(not(feature = "physical-calibration"))]
        let delay_ms = KEYBED_DELAY_MS;
        self.keybed.prepare(rate, delay_ms);
        self.pedal.prepare(rate, delay_ms);
        self.modes.prepare(CASE_MODES);
        // Normalise modal amplitude so increasing mode density keeps overall thud energy steady.
        let density_scale = (32.0 / CASE_MODES as f32).sqrt();
        for index in 0..CASE_MODES {
            let along = (index as f32 + 0.5) / CASE_MODES as f32;
            let astray = 1.0 + 0.06 * (seeded(SEED, index as u32 * 2) - 0.5);
            let hz = CASE_SPAN.0 * (CASE_SPAN.1 / CASE_SPAN.0).powf(along) * astray;
            if hz >= rate * 0.45 {
                self.modes.set(index, Rotor::default());
                continue;
            }
            let nepers = (CASE_DECAY + CASE_HF_DECAY * hz) * NEPERS_PER_DB;
            let (cosine, sine) = pole(hz, nepers, rate);
            let low_weight = (hz / CASE_FLOOR).min(1.0).powf(1.8).max(CASE_LOW_FLOOR);
            let high_weight = 1.0 / (1.0 + (hz / CASE_ROLLOFF_HZ).powi(2)).sqrt();
            let weight = low_weight * high_weight * density_scale;
            let angle = TAU * seeded(SEED, index as u32 * 2 + 1);
            self.modes.set(
                index,
                Rotor {
                    cosine,
                    sine,
                    drive: DRIVE / rate,
                    listen_re: weight * angle.cos(),
                    listen_im: weight * angle.sin(),
                },
            );
        }
        self.modes.set_len(CASE_MODES);
        self.reset();
    }

    fn reset(&mut self) {
        self.modes.rest();
        self.ringing = false;
        self.keybed.reset();
        self.pedal.reset();
    }

    /// Schedules the keybed's share of the knock, then returns the gain for the hammer's share.
    fn strike(&mut self, key: u8, momentum: f32, knock: f32, velocity: f32) -> f32 {
        let key = f32::from(key);
        // Keep the former drive in the bass and at C8, where the recording comparisons
        // favoured it. Taper separately at each end of the range.
        let blend = ((key - 43.0) / 6.0)
            .min((108.0 - key) / 12.0)
            .clamp(0.0, 1.0);
        #[cfg(feature = "physical-calibration")]
        let blend = self.keybed_override.unwrap_or(blend);
        let scaled = knock * velocity.clamp(0.18, 1.0).powf(KNOCK_VELOCITY_EXPONENT);
        let impulse = momentum * scaled * blend;
        #[cfg(feature = "physical-calibration")]
        let impulse = impulse * self.keybed_gain;
        self.keybed.strike_soft(impulse, velocity);
        scaled * (1.0 - blend)
    }

    /// Knocks the case with `impulse`, as the keybed does, from something other than a key.
    fn knock(&mut self, impulse: f32) {
        self.pedal.strike_soft(impulse, 0.15);
    }

    /// Drains pending keybed and pedal impacts into separate buffers so a key pulse spanning a
    /// tick boundary is never truncated for `Bloom` or `SOUNDBOARD_KNOCK`, and pedal knocks stay
    /// isolated to `Case`.
    fn drain(&mut self, key_knocks: &mut [f32], pedal_knocks: &mut [f32]) -> (bool, bool) {
        let from_key = self.keybed.drain(key_knocks);
        let from_pedal = self.pedal.drain(pedal_knocks);
        (from_key, from_pedal)
    }

    /// Adds both kinds of knock to `out`. The caller has already drained `keybed` into `force`.
    fn process(&mut self, force: &[f32], struck: bool, out: &mut [f32]) {
        if struck {
            self.modes.ring_driven(force, out);
            self.ringing = true;
        } else if self.ringing {
            self.modes.ring(out);
        }
    }

    /// Notes when the knock has died away, so that a silent piano does no work for it.
    fn tick(&mut self) {
        if self.ringing {
            self.ringing = self.modes.settle(FLOOR) > 0.0;
        }
    }
}

/// Sustained wooden soundboard/rim bloom excited by key strikes (not pedal stops), filling the
/// sub-fundamental aperiodic cloud heard under treble notes on a concert grand.
#[derive(Clone, Debug, Default)]
struct Bloom {
    modes: Rotors,
    ringing: bool,
    mute: Mute,
}

impl Bloom {
    fn prepare(&mut self, rate: f32) {
        const SEED: u32 = 0x00B1_0030;
        self.modes.prepare(BLOOM_MODES);
        let density_scale = (32.0 / BLOOM_MODES as f32).sqrt();
        for index in 0..BLOOM_MODES {
            let along = (index as f32 + 0.5) / BLOOM_MODES as f32;
            let astray = 1.0 + 0.07 * (seeded(SEED, index as u32 * 2) - 0.5);
            let hz = BLOOM_SPAN.0 * (BLOOM_SPAN.1 / BLOOM_SPAN.0).powf(along) * astray;
            if hz >= rate * 0.45 {
                self.modes.set(index, Rotor::default());
                continue;
            }
            let slow = index % 2 == 1;
            let (decay, hf_decay, layer_gain) = if slow {
                (BLOOM_SLOW_DECAY, BLOOM_SLOW_HF_DECAY, 0.35)
            } else {
                (BLOOM_DECAY, BLOOM_HF_DECAY, 1.0)
            };
            let nepers = (decay + hf_decay * hz) * NEPERS_PER_DB;
            let (cosine, sine) = pole(hz, nepers, rate);
            let low_weight = (hz / CASE_FLOOR).min(1.0).powf(1.6).max(CASE_LOW_FLOOR);
            let high_weight = 1.0 / (1.0 + (hz / CASE_ROLLOFF_HZ).powi(2)).sqrt();
            let weight = low_weight * high_weight * BLOOM_DRIVE * layer_gain * density_scale;
            let angle = TAU * seeded(SEED, index as u32 * 2 + 1);
            self.modes.set(
                index,
                Rotor {
                    cosine,
                    sine,
                    drive: DRIVE / rate,
                    listen_re: weight * angle.cos(),
                    listen_im: weight * angle.sin(),
                },
            );
        }
        self.modes.set_len(BLOOM_MODES);
        self.reset();
    }

    fn reset(&mut self) {
        self.modes.rest();
        self.ringing = false;
        self.mute.open();
    }

    fn open(&mut self) {
        self.mute.open();
    }

    fn silence(&mut self, rate: f32) {
        self.mute.close(rate);
    }

    fn process(&mut self, drive: &[f32], struck: bool, out: &mut [f32]) {
        if !struck && !self.ringing {
            return;
        }
        let mut buf = [0.0_f32; TICK];
        let slice = &mut buf[..out.len()];
        if struck {
            self.modes.ring_driven(drive, slice);
            self.ringing = true;
        } else {
            self.modes.ring(slice);
        }
        for (dst, &src) in out.iter_mut().zip(slice.iter()) {
            *dst += src * self.mute.next();
        }
        if self.mute.is_closed() {
            self.modes.rest();
            self.ringing = false;
        }
    }

    fn tick(&mut self) {
        if self.ringing {
            self.ringing = self.modes.settle(FLOOR) > 0.0;
        }
    }
}

/// The duplex scale (short undamped string terminations beyond the bridge) and cast-iron plate
/// modes that lend a concert grand its metallic upper-register shimmer.
#[derive(Clone, Debug, Default)]
struct Duplex {
    modes: Rotors,
    ringing: bool,
    mute: Mute,
}

impl Duplex {
    fn prepare(&mut self, rate: f32) {
        const SEED: u32 = 0x00D0_71E5;
        self.modes.prepare(DUPLEX_MODES);
        let density_scale = (24.0 / DUPLEX_MODES as f32).sqrt();
        for index in 0..DUPLEX_MODES {
            let along = (index as f32 + 0.5) / DUPLEX_MODES as f32;
            let astray = 1.0 + 0.08 * (seeded(SEED, index as u32 * 2) - 0.5);
            let hz = DUPLEX_SPAN.0 * (DUPLEX_SPAN.1 / DUPLEX_SPAN.0).powf(along) * astray;
            if hz >= rate * 0.45 {
                self.modes.set(index, Rotor::default());
                continue;
            }
            let slow = index % 2 == 1;
            let (decay, hf_decay, layer_gain) = if slow {
                (DUPLEX_SLOW_DECAY, DUPLEX_SLOW_HF_DECAY, 0.30)
            } else {
                (DUPLEX_FAST_DECAY, DUPLEX_FAST_HF_DECAY, 1.0)
            };
            let nepers = (decay + hf_decay * hz) * NEPERS_PER_DB;
            let (cosine, sine) = pole(hz, nepers, rate);
            let weight =
                (0.65 + 0.35 * seeded(SEED, index as u32 * 3 + 7)) * layer_gain * density_scale;
            // Pure sine-phase listening (`listen_re = 0`) eliminates sample-0 direct feedthrough
            // so sharp impacts excite the resonant modes cleanly without raw wideband spikes.
            let sign = if seeded(SEED, index as u32 * 2 + 1) < 0.5 {
                -1.0
            } else {
                1.0
            };
            self.modes.set(
                index,
                Rotor {
                    cosine,
                    sine,
                    drive: DRIVE / rate,
                    listen_re: 0.0,
                    listen_im: weight * sign,
                },
            );
        }
        self.modes.set_len(DUPLEX_MODES);
        self.reset();
    }

    fn reset(&mut self) {
        self.modes.rest();
        self.ringing = false;
        self.mute.open();
    }

    fn open(&mut self) {
        self.mute.open();
    }

    fn silence(&mut self, rate: f32) {
        self.mute.close(rate);
    }

    fn process(&mut self, drive: &[f32], struck: bool, out: &mut [f32]) {
        if !struck && !self.ringing {
            return;
        }
        let mut buf = [0.0_f32; TICK];
        let slice = &mut buf[..out.len()];
        if struck {
            self.modes.ring_driven(drive, slice);
            self.ringing = true;
        } else {
            self.modes.ring(slice);
        }
        for (dst, &src) in out.iter_mut().zip(slice.iter()) {
            *dst += src * self.mute.next();
        }
        if self.mute.is_closed() {
            self.modes.rest();
            self.ringing = false;
        }
    }

    fn tick(&mut self) {
        if self.ringing {
            self.ringing = self.modes.settle(FLOOR) > 0.0;
        }
    }
}

/// A noise source and the two filters every felt here is heard through: a white noise, and
/// one-pole high-pass and low-pass stages.
#[derive(Clone, Copy, Debug, Default)]
struct Hiss {
    noise: u32,
    high: [f32; 2],
    before: [f32; 2],
    low: f32,
}

impl Hiss {
    fn reset(&mut self, seed: u32) {
        *self = Self {
            noise: seed | 1,
            ..Self::default()
        };
    }

    /// One sample of noise through two high-pass stages at `high` and one low-pass at `low`,
    /// each the pole of its stage; `low` at zero leaves the top open.
    fn next(&mut self, high: f32, low: f32) -> f32 {
        self.noise = self
            .noise
            .wrapping_mul(1_664_525)
            .wrapping_add(1_013_904_223);
        let mut sample = (self.noise >> 8) as f32 / (1 << 23) as f32 - 1.0;
        for (state, before) in self.high.iter_mut().zip(self.before.iter_mut()) {
            let out = high * (*state + sample - *before);
            *before = sample;
            *state = out;
            sample = out;
        }
        self.low += (1.0 - low) * (sample - self.low);
        self.low
    }
}

/// The felt of a damper on strings that are still moving.
///
/// A damper stops its strings by friction, and felt dragged over wire hisses for as long as
/// the wire moves under it: as loud as the strings swing, so it dies with them, in the tenth
/// of a second a damper takes. A damper that only brushes them — a half pedal — rubs for as
/// long as it brushes, more lightly.
#[derive(Clone, Copy, Debug, Default)]
struct Felt {
    hiss: Hiss,
    swing: f32,
    engaged: f32,
}

impl Felt {
    fn reset(&mut self, seed: u32) {
        self.hiss.reset(seed);
        self.swing = 0.0;
        self.engaged = 0.0;
    }

    /// Adds to `strings` the hiss of a damper pressing `pressure` of its weight on them.
    fn rub(
        &mut self,
        strings: &mut [f32],
        pressure: f32,
        follow: f32,
        engage: f32,
        high: f32,
        low: f32,
    ) {
        for sample in strings {
            self.swing += follow * (sample.abs() - self.swing);
            self.engaged += engage * (1.0 - self.engaged);
            *sample += pressure * self.engaged * self.swing * self.hiss.next(high, low);
        }
    }
}

/// The sustain pedal's trapwork: the pedal, its rod and the tray that lifts every damper.
///
/// Pressed, it knocks on its stops and lifts the dampers off all the strings at once, which
/// is a brief rush of felt that the strings, freed by it, answer. Let up, it knocks again and
/// lets them fall; what the falling dampers do to strings that are still sounding is each
/// voice's own [`Felt`].
#[derive(Clone, Copy, Debug, Default)]
struct Trapwork {
    hiss: Hiss,
    /// What the rush still has to give, and how loud it is now.
    charge: f32,
    level: f32,
    rise: f32,
    fall: f32,
    high: f32,
    low: f32,
    /// The case's knock for a pedal sent all the way down.
    knock: f32,
}

impl Trapwork {
    fn prepare(&mut self, rate: f32) {
        let pole = |seconds: f32| (-1.0 / (seconds * rate)).exp();
        let corner = |hz: f32| (-TAU * hz / rate).exp();
        let middle = across_keys(grand::MASS, 60.0) * 3.0;
        let speed = GRAND_SPEED * 10.0_f32.powf(TOUCH * (PEDAL_TOUCH - 1.0) / 20.0);
        *self = Self {
            rise: 1.0 - pole(SWOOSH_RISE),
            fall: pole(SWOOSH_FALL),
            high: corner(SWOOSH_BAND.0),
            low: corner(SWOOSH_BAND.1),
            knock: middle * speed * KNOCK,
            ..Self::default()
        };
        self.reset();
    }

    fn reset(&mut self) {
        self.hiss.reset(0x00BE_DA15);
        self.charge = 0.0;
        self.level = 0.0;
    }

    /// The pedal moved `travel` of the way between its dampers resting and their clearing the
    /// strings, up when positive. Returns the impulse it knocks the case with.
    fn moved(&mut self, travel: f32, gain: f32) -> f32 {
        if travel > 0.0 {
            self.charge += SWOOSH * travel * gain;
            self.knock * travel * gain
        } else {
            self.knock * PEDAL_UP * -travel * gain
        }
    }

    /// Adds the rush to `bus`, ahead of the strings that hear it.
    fn process(&mut self, bus: &mut [f32]) {
        if self.charge == 0.0 && self.level == 0.0 {
            return;
        }
        for sample in bus {
            self.level += self.rise * (self.charge - self.level);
            self.charge *= self.fall;
            *sample += self.level * self.hiss.next(self.high, self.low);
            // Decided sample by sample, so that where a block ends changes nothing.
            if self.charge < 1.0e-9 && self.level < 1.0e-9 {
                self.charge = 0.0;
                self.level = 0.0;
                break;
            }
        }
    }
}

/// A piano or a hammered dulcimer.
pub(super) struct Struck {
    model: Model,
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    body: Radiator,
    radiation: Option<PianoRadiation>,
    sympathetic: Sympathetic,
    case: Case,
    bloom: Bloom,
    duplex: Duplex,
    trapwork: Trapwork,
    /// The step the dampers' hiss follows its strings with, its settle ramp, and its filter poles.
    hiss_follow: f32,
    hiss_engage: f32,
    hiss_high: f32,
    hiss_low: f32,
    /// Pole of the one-pole high-pass filter extracting the sharp hammer-wire impact edge for
    /// the metallic duplex/plate resonator.
    duplex_hp_pole: f32,
    /// Set while the pedals are let go because everything was, which they do in silence.
    letting_go: bool,
    #[cfg(feature = "physical-calibration")]
    damper_gap: f32,
    /// Cents each key is tuned from equal temperament, and the stiffness that was worked out for.
    stretch: [f32; 128],
    tuned_for: f32,
    pan_step: f32,
    /// The string each key last struck, so its release lowers the damper it raised.
    ///
    /// A key's own string in the standard tuning. A tuning can send a key to sound anywhere,
    /// and the string that sounds is the one nearest the pitch — its damper is the one the key
    /// lifts, and the one the key's release must let fall.
    raised: [u8; 128],
}

impl Struck {
    pub(super) fn new(model: Model) -> Self {
        Self {
            model,
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            body: Radiator::default(),
            radiation: None,
            sympathetic: Sympathetic::default(),
            case: Case::default(),
            bloom: Bloom::default(),
            duplex: Duplex::default(),
            trapwork: Trapwork::default(),
            hiss_follow: 0.0,
            hiss_engage: 0.0,
            hiss_high: 0.0,
            hiss_low: 0.0,
            duplex_hp_pole: 0.0,
            letting_go: false,
            #[cfg(feature = "physical-calibration")]
            damper_gap: 0.0,
            stretch: [0.0; 128],
            tuned_for: f32::NAN,
            pan_step: 1.0,
            raised: std::array::from_fn(|key| key as u8),
        }
    }

    fn is_piano(&self) -> bool {
        self.model == Model::Piano
    }

    /// The stiffness of the string of `key`: how sharp its partials run.
    fn inharmonicity(&self, key: f32) -> f32 {
        if self.is_piano() {
            across_keys(grand::INHARMONICITY, key) * self.settings.stiffness
        } else {
            // A dulcimer's short plain wires, all much alike.
            4.8e-4 * self.settings.stiffness
        }
    }

    /// How far each key is tuned from equal temperament, in cents.
    ///
    /// A stiff string's overtones run sharp of its harmonics. A piano with every fundamental
    /// on equal temperament therefore beats in its octaves, and its bass sounds sharp, because
    /// the ear hears a low note's pitch in its overtones. It is tuned the way a technician
    /// tunes one, outward from A4. The octave under A4 is laid first, evenly; every other key
    /// then lies an octave from one already tuned, by a width that splits the difference
    /// between two pure octaves: the 2:1 and the 4:2 from A2 up, the 6:3 and the 8:4 from C2
    /// down, and between those keys a pair that moves from the one to the other. Without
    /// stiffness every octave is pure and the piano is in equal temperament.
    ///
    /// With the stiffness of a recorded Steinway B's strings, which `grand::INHARMONICITY`
    /// is, this lays the strings where that Steinway's were found.
    /// `docs/piano-stretch-tuning.md` reads both pianos off their sound.
    fn tune_keyboard(&mut self) {
        self.tuned_for = self.settings.stiffness;
        /// The octave that is laid first: A3 to A4.
        const A3: usize = 57;
        const A4: usize = 69;
        /// The lowest key whose octave is judged on the 2:1 and the 4:2: A2.
        const TENOR: usize = 45;
        /// The highest key whose octave is judged on the 6:3 and the 8:4: C2.
        const BASS: usize = 36;
        let stiffness = |key: i32| self.inharmonicity(key.clamp(0, 127) as f32);
        let partial = |key: i32, n: f32| {
            let b = stiffness(key);
            600.0 * ((1.0 + b * n * n) / (1.0 + b)).log2()
        };
        // Width of the octave from `key` to `key + 12` beyond 1200 cents.
        let octave = |key: usize| {
            let key = key as i32;
            // How far the pair of partials has moved from the tenor's to the bass's.
            let low = ((TENOR as f32 - key as f32) / (TENOR - BASS) as f32).clamp(0.0, 1.0);
            let (nearer, further) = (1.0 + 2.0 * low, 1.0 + low);
            let narrow = partial(key, 2.0 * nearer) - partial(key + 12, nearer);
            let wide = partial(key, 4.0 * further) - partial(key + 12, 2.0 * further);
            0.5 * (narrow + wide)
        };
        let mut stretch = [0.0_f32; 128];
        let first = octave(A3);
        for (pitch, slot) in stretch.iter_mut().enumerate().take(A4).skip(A3) {
            *slot = -first * (A4 - pitch) as f32 / 12.0;
        }
        for pitch in A4 + 1..stretch.len() {
            stretch[pitch] = stretch[pitch - 12] + octave(pitch - 12);
        }
        for pitch in (0..A3).rev() {
            stretch[pitch] = stretch[pitch + 12] - octave(pitch);
        }
        self.stretch = stretch;
    }

    /// The unison of the note at `fundamental`. `shifted` is the soft pedal: the hammer misses
    /// one string of three, which rings only by what the bridge passes it.
    fn stringing(&self, fundamental: f32, uneven: f32, shifted: bool) -> Stringing {
        let detune = f64::from(self.settings.detune);
        let uneven = UNEVEN * f64::from(uneven);
        // A tuner leaves a treble unison beating no faster than it would lower down.
        let tuned = f64::from(1200.0 * (1.0 + TUNED_BEAT / fundamental).log2() / TUNED).min(1.0);
        let low = ((BASS_HIGH / f64::from(fundamental)).log2() / (BASS_HIGH / BASS_LOW).log2())
            .clamp(0.0, 1.0);
        let wide = 1.0 + (BASS_APART - 1.0) * low;
        let wide = if self.is_piano() { wide } else { 1.0 };
        let apart = detune * if self.is_piano() { tuned } else { 1.0 };
        let pair = Stringing {
            strings: 2,
            wide,
            cents: [-apart, apart, 0.0],
            weights: [1.0, 1.0, 0.0],
            shares: [1.0 + uneven, 1.0 - uneven, 0.0],
            planes: false,
        };
        let triple = Stringing {
            strings: 3,
            wide,
            cents: [-apart, 0.0, apart],
            weights: [1.0; 3],
            shares: [1.0 + uneven, 1.0, 1.0 - uneven],
            planes: false,
        };
        if !self.is_piano() {
            return if fundamental < 110.0 { pair } else { triple };
        }
        let triple = if shifted {
            Stringing {
                shares: [1.0 + uneven, 1.0, 0.0],
                ..triple
            }
        } else {
            triple
        };
        if fundamental < 65.0 {
            // One wound string: the plane the hammer drives, and the one across it.
            let [weight, share, offset] = POLARISATION;
            Stringing {
                strings: 2,
                wide,
                // The plane that rings on is the one a tuner hears, and tunes.
                cents: [-offset * detune / f64::from(TUNED), 0.0, 0.0],
                weights: [1.0, weight, 0.0],
                shares: [1.0, share, 0.0],
                planes: true,
            }
        } else if fundamental < dial(dials::TRIPLE_FROM, TRIPLE_FROM) {
            pair
        } else {
            triple
        }
    }

    /// Strings that share the hammer on the note at `fundamental`, as the impedance sees them.
    fn struck_strings(&self, fundamental: f32) -> f32 {
        if self.is_piano() && fundamental < 65.0 {
            1.0
        } else {
            self.stringing(fundamental, 1.0, false).strings as f32
        }
    }

    /// Wave impedance of one string of `key`, in kilograms per second.
    fn impedance(&self, key: f32) -> f32 {
        if self.is_piano() {
            across_keys(grand::IMPEDANCE, key)
        } else {
            WIRE
        }
    }

    /// Own loss of partial `order` of the note on `key`, in nepers per second, undamped.
    fn own_loss(&self, key: f32, fundamental: f32, hz: f32, order: f32, stiffness: f32) -> f32 {
        let settings = &self.settings;
        if self.is_piano() {
            let scale = NATURAL_DECAY / settings.decay.max(0.01) * (1.0 + 6.0 * settings.damping);
            let (khz, low) = (hz * 1.0e-3, fundamental * 1.0e-3);
            let friction = FRICTION * dial(dials::FRICTION, 1.0);
            let knee = dial(dials::FRICTION_KNEE, FRICTION_KNEE);
            let grown = |khz: f32| {
                let base = khz * khz / (1.0 + (khz / knee).powi(4)).sqrt();
                let over = (khz - HF_FRICTION_FROM).max(0.0);
                base + HF_FRICTION_SLOPE * over * over / (1.0 + over / 6.0)
            };
            #[cfg(feature = "physical-calibration")]
            let friction = {
                let cut = dial(dials::PIANO_FRICTION_CUT, 0.0).clamp(0.0, 1.0);
                friction * (1.0 - cut * calibration_band(hz))
            };
            (aftersound(key) + friction * (grown(khz) - grown(low)).max(0.0))
                * scale
                * NEPERS_PER_DB
        } else {
            let (friction, bending) = material(0.05);
            let target = decay_rate(settings.decay) * (fundamental / 293.66).powf(0.4);
            Losses::tuned(target, fundamental, stiffness, friction, bending)
                .rate(hz, stiffness * order * order)
        }
    }

    /// What the bridge takes from the shared motion of partial `order`, at `hz`, in nepers per
    /// second.
    fn bridge_loss(&self, key: f32, order: f32, hz: f32) -> f32 {
        if self.is_piano() {
            let jagged = dial(dials::JAGGED, JAGGED);
            let board = self.body.conductance(hz).clamp(0.05, 20.0).powf(jagged);
            bridge(key) * order.powf(bridge_slope()) * board * NEPERS_PER_DB
        } else {
            (3.0 + 36.0 * self.settings.damping) * NEPERS_PER_DB
        }
    }

    /// How far the bridge moves for a given pull from partial `order` of `key`, relative to
    /// middle C's fundamental on the piano as built.
    ///
    /// The bridge can only take from a string what the string is losing, and a string of
    /// impedance `Z` pulling with force `F` at frequency `f` loses energy at a rate set by the
    /// bridge's give. Working that backwards from the measured decay, the bridge's velocity
    /// for a unit of what the hammer put into the partial is the decay rate over the
    /// impedance of every string that shares it — and the partial's frequency drops out.
    fn give(&self, key: f32, fundamental: f32, order: f32) -> f32 {
        let strings = self.struck_strings(fundamental);
        if self.is_piano() {
            let taken = bridge(key) * order.powf(bridge_slope()) + aftersound(key);
            let middle = SCALE_LOSS / (3.0 * across_keys(grand::IMPEDANCE, 60.0));
            let brought = between(&REGISTER, key) + dial_across(dials::LEVEL, key, 0.0);
            let trim = 10.0_f32.powf(brought / 20.0);
            taken / (strings * self.impedance(key)) / middle * trim
        } else {
            // On the same scale: light wires move a bridge further for the same blow.
            let middle = SCALE_LOSS / (3.0 * across_keys(grand::IMPEDANCE, 60.0));
            (3.0 + 36.0 * self.settings.damping) / (strings * WIRE) / middle
        }
    }

    /// Decay a damper adds to the strings of `key`, in nepers per second: 80 dB in the release
    /// time, longer in the bass.
    fn damper(&self, key: f32) -> f32 {
        let curve = if self.is_piano() {
            register(&DAMPER, key)
        } else {
            1.0
        };
        80.0 * NEPERS_PER_DB / (self.settings.release.max(0.005) * curve)
    }

    /// Works out every phasor of `voice` from the controls as they stand: where it turns, how
    /// fast it dies, how the hammer drives it and how the bridge hears it.
    fn string_up(&mut self, index: usize) {
        let rate = self.rate;
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        let (key, fundamental, stiffness) =
            (f32::from(voice.key), voice.fundamental, voice.stiffness);
        let pitch = voice.key;
        let (partials, contact, damped) = (voice.partials, voice.contact, voice.damped);
        let stringing = self.stringing(fundamental, voice.uneven, voice.shifted);
        let strings = stringing.strings;
        let damper = self.damper(key) * damped;
        let drive = DRIVE / rate;
        // Each string's stiffness against the unison's, about zero across the strings. A wound
        // string's two planes are one wire, and stand together; a dulcimer's plain wires share
        // the same physics at a gentler course spread.
        let course_scale = if self.is_piano() { 1.0 } else { 0.4 };
        let gauge: [f64; STRINGS] = if stringing.planes {
            [0.0; STRINGS]
        } else {
            let spread = f64::from(dial(dials::SPREAD, SPREAD)) * course_scale;
            let drawn: [f64; STRINGS] = std::array::from_fn(|string| {
                f64::from(seeded(u32::from(voice.key), 0x5EED + string as u32)) - 0.5
            });
            let mean = drawn[..strings].iter().sum::<f64>() / strings as f64;
            std::array::from_fn(|string| 2.0 * spread * (drawn[string] - mean))
        };
        // Where a tuner left each string of the unison, about zero across the strings.
        let scattered = f64::from(dial(dials::SCATTER, SCATTER as f32));
        let scatter: [f64; STRINGS] = if stringing.planes {
            [0.0; STRINGS]
        } else {
            let cents = scattered * course_scale;
            let drawn: [f64; STRINGS] = std::array::from_fn(|string| {
                f64::from(seeded(u32::from(voice.key), 0x7E57 + string as u32)) - 0.5
            });
            let mean = drawn[..strings].iter().sum::<f64>() / strings as f64;
            std::array::from_fn(|string| 2.0 * cents * (drawn[string] - mean))
        };
        // The most the scatter and the stiffness may set two strings apart at a partial.
        let widest = f64::from(
            dial(dials::SCATTER_BEAT, SCATTER_BEAT) * (fundamental / SCATTER_BEAT_TO).max(1.0),
        );
        // A single wound string has its second plane among its own motions already.
        let across = self.is_piano() && !stringing.planes;
        let across_level = between(&ACROSS_LEVEL, key) + dial_across(dials::ACROSS_LEVEL, key, 0.0);
        for n in 0..partials {
            let order = (n + 1) as f32;
            let hz = fundamental * partial_ratio(order, stiffness);
            let intrinsic = self.own_loss(key, fundamental, hz, order, stiffness);
            let bridge = self.bridge_loss(key, order, hz);
            let give = self.give(key, fundamental, order);
            // The measured table, per key and per partial, laid over the laws above: what the
            // laws give every key alike, the table gives back to each key as the Steinway has
            // it. A calibration run may lay a correction of its own over the table.
            let table = if self.is_piano() {
                let table = measured_partial(pitch, n);
                #[cfg(feature = "physical-calibration")]
                let table = table
                    .scale(dial(dials::PIANO_TABLE, 1.0))
                    .add(super::calibration::partial(pitch, n));
                table
            } else {
                Partial::default()
            };
            let own = intrinsic + table.loss_db * NEPERS_PER_DB;
            // Restore upper partials at the bridge without brightening the
            // mechanical knock or increasing the background in quiet passages.
            let treble_db = if self.is_piano() {
                4.0 * ((hz - 2_800.0) / 1_500.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let give = give * 10.0_f32.powf((table.gain_db + treble_db) / 20.0);
            let bridge = bridge * 10.0_f32.powf(table.bridge_db / 20.0);
            // Per-partial micro-perturbation of unison detuning above the soundboard's dense
            // modal region (~1.5 kHz): breaks the synchronous hyperbolic beating arcs
            // (`f * t = const`) caused when every partial shares an identical proportional cents
            // offset across all three strings. Leaves partials 1..=4 and frequencies below 1.5 kHz
            // untouched so octave stretch tuning and low/mid unison pulse stay intact, and is
            // mean-zero across the unison.
            let hz_ramp = f64::from(((hz - 1_500.0) / 800.0).clamp(0.0, 1.0));
            let partial_jitter: [f64; STRINGS] =
                if self.is_piano() && !stringing.planes && n >= 4 && hz_ramp > 0.0 {
                    let drawn: [f64; STRINGS] = std::array::from_fn(|string| {
                        f64::from(seeded(
                            u32::from(pitch).wrapping_mul(131) ^ (n as u32).wrapping_mul(0x9E37),
                            0xB3A7 + string as u32,
                        )) - 0.5
                    });
                    let mean = drawn[..strings].iter().sum::<f64>() / strings as f64;
                    let order_ramp = ((n - 3) as f64 / 3.0).min(1.0);
                    let span = hz_ramp
                        * order_ramp
                        * (0.75 + 0.12 * (n as f64).min(12.0))
                        * (f64::from(self.settings.detune).min(2.0) + scattered);
                    let span = span.min(cents_of(dial(dials::JITTER_BEAT, JITTER_BEAT), hz));
                    std::array::from_fn(|string| 2.0 * span * (drawn[string] - mean))
                } else {
                    [0.0; STRINGS]
                };
            // A stiffer string's partial stands further sharp, by the share of its
            // stretch that stiffness brings.
            let bent = f64::from(stiffness) * f64::from(order * order);
            let bent = bent / (2.0 * (1.0 + bent));
            // How much of the scatter and of that stretch this partial keeps.
            let kept = if self.is_piano() {
                let (low, high) = (0..strings)
                    .map(|string| scatter[string] * CENT + gauge[string] * bent)
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), stray| {
                        (low.min(stray), high.max(stray))
                    });
                let beat = (high - low) * f64::from(hz);
                if beat > widest { widest / beat } else { 1.0 }
            } else {
                1.0
            };
            let detune: [f64; STRINGS] = std::array::from_fn(|string| {
                let apart =
                    ((stringing.cents[string] + kept * scatter[string] + partial_jitter[string])
                        / 1200.0)
                        .exp2()
                        - 1.0;
                let stiffer = kept * gauge[string] * bent;
                f64::from(TAU)
                    * (apart * (f64::from(hz) + (stringing.wide - 1.0) * f64::from(fundamental))
                        + stiffer * f64::from(hz))
            });
            #[cfg(feature = "physical-calibration")]
            let detune = if self.is_piano() && !stringing.planes && strings > 1 {
                let spread = dial(dials::PIANO_UNISON_BAND_SPREAD, 1.0).clamp(0.0, 2.0);
                let scale = f64::from(1.0 + (spread - 1.0) * calibration_band(hz));
                detune.map(|shift| shift * scale)
            } else {
                detune
            };
            let (mut found, count) = if stringing.planes {
                planes(&detune, &stringing, f64::from(bridge))
            } else {
                normals(
                    &detune[..strings],
                    &stringing.weights[..strings],
                    &stringing.shares[..strings],
                    f64::from(bridge),
                )
            };
            lay_aftersound(&mut found[..count], table.after_db);
            // The bridge is at the far end, where successive partials pull opposite ways.
            let sign = if n % 2 == 0 { give } else { -give };
            let struck = (PI * order * contact).sin() * drive;
            let phase = if self.is_piano() {
                bass_bridge_phase(key, hz)
            } else {
                0.0
            };
            let (phase_sin, phase_cos) = if phase == 0.0 {
                (0.0, 1.0)
            } else {
                phase.sin_cos()
            };
            let Some(voice) = self.voices.get_mut(index) else {
                return;
            };
            let (full, gone) = ACROSS_FADE;
            if across && n < ACROSS && hz < gone {
                let fade = ((gone - hz) / (gone - full)).min(1.0);
                let level = across_level
                    + dial(dials::ACROSS_TILT, ACROSS_TILT) * (hz / fundamental).log2();
                let apart = dial(dials::ACROSS_APART, ACROSS_APART)
                    * (2.0 * seeded(u32::from(pitch), 0xAC05 + n as u32) - 1.0);
                let share = dial(dials::ACROSS_BRIDGE, PLANE_BRIDGE as f32);
                voice.across.set(
                    n,
                    hz + apart,
                    intrinsic + share * bridge + damper,
                    Rotor {
                        drive: struck * fade * 10.0_f32.powf(level / 20.0),
                        // Heard a quarter turn behind the first plane, which is where that is
                        // drifting: its hardest struck string is the one tuned lowest. In step,
                        // the two would cancel as the first sinks past the second, sooner at
                        // every partial than at the one below.
                        listen_re: -sign * phase_cos,
                        listen_im: sign * phase_sin,
                        ..Rotor::default()
                    },
                );
                voice.across.count = n + 1;
            }
            #[cfg(feature = "physical-calibration")]
            let contact_total: f32 = if voice.coupled.is_striking() {
                found.iter().take(count).map(|normal| normal.contact).sum()
            } else {
                0.0
            };
            for string in 0..strings {
                let at = n * strings + string;
                let normal = found.get(string).filter(|_| string < count);
                let (Some(hz_slot), Some(nepers_slot)) =
                    (voice.hz.get_mut(at), voice.nepers.get_mut(at))
                else {
                    break;
                };
                let Some(normal) = normal else {
                    *hz_slot = 0.0;
                    *nepers_slot = 0.0;
                    voice.rotors.set(at, Rotor::default());
                    #[cfg(feature = "physical-calibration")]
                    if voice.coupled.is_striking() {
                        voice.coupled.modes[at] = ContactMode::default();
                    }
                    continue;
                };
                *hz_slot = hz + normal.shift / TAU;
                // A fit to a short beating partial can imply negative loss.
                // Keep the wire's own dissipation even for the slowest motion
                // and apply the damper independently of the fitted correction.
                *nepers_slot = (own + normal.decay).max(intrinsic) + damper;
                #[cfg(feature = "physical-calibration")]
                if let Some(mass) = voice.coupled.modal_mass() {
                    // A positive approximation of each mode's collocated residue. Sum
                    // across the unison to the mobility of the whole course.
                    let shape = struck / drive;
                    let weight = normal.contact / contact_total.max(f32::MIN_POSITIVE);
                    voice.coupled.modes[at] = ContactMode {
                        projection: shape * weight / (mass * DRIVE),
                        drive: struck,
                        ..ContactMode::default()
                    };
                }
                #[cfg(feature = "physical-calibration")]
                if (2000.0..=4000.0).contains(&hz) && dial(dials::PIANO_LOSS_TRACE, 0.0) != 0.0 {
                    super::calibration::record_piano_loss([
                        key,
                        order,
                        hz,
                        string as f32,
                        (*nepers_slot - normal.decay) / NEPERS_PER_DB,
                        normal.decay / NEPERS_PER_DB,
                        normal.heard.0.hypot(normal.heard.1),
                    ]);
                }
                // The blow drives the velocity half; the bridge feels the displacement half,
                // through the weight the unison gives this motion.
                let (listen_im, listen_re) = normal.heard;
                let (listen_im, listen_re) = if phase == 0.0 {
                    (listen_im, listen_re)
                } else {
                    (
                        listen_im * phase_cos - listen_re * phase_sin,
                        listen_im * phase_sin + listen_re * phase_cos,
                    )
                };
                voice.rotors.set(
                    at,
                    Rotor {
                        drive: struck,
                        listen_re: sign * listen_re,
                        listen_im: sign * listen_im,
                        ..Rotor::default()
                    },
                );
            }
        }
        let cents = self.bend_cents();
        let (first, level) = longitudinal(key);
        let plain = ((key - 48.0) / 8.0).clamp(0.0, 1.0);
        let base_q = dial(dials::STRETCH_Q, STRETCH_Q);
        let quality = base_q + (PLAIN_STRETCH_Q - base_q) * plain;
        // Keep pairwise sum frequencies of transverse partials below Nyquist (`2 * 0.22 < 0.45`)
        // so extending phantom partials into the middle and upper registers never aliases. On
        // plain steel strings (C4+), the first 24 partials already span past 7 kHz (pairwise sums
        // past 14 kHz), keeping polyphonic realtime CPU bounded.
        let mut stretch_partials = 0;
        let cap = if key >= 60.0 { 24 } else { stretch::PARTIALS };
        let max_stretch = partials.min(cap);
        while stretch_partials < max_stretch {
            let hz = fundamental * partial_ratio((stretch_partials + 1) as f32, stiffness);
            if hz >= rate * 0.22 {
                break;
            }
            stretch_partials += 1;
        }
        if let Some(voice) = self.voices.get_mut(index) {
            voice.stretch.set(
                first,
                quality,
                voice.stretched * level,
                stretch_partials,
                strings,
                rate,
            );
            voice.strings = strings;
            voice.count = partials * strings;
            voice.retune(cents, rate);
        }
    }

    fn bend_cents(&self) -> f32 {
        self.performance.bend * 100.0
    }

    /// How much of its damper `index` should have on its strings, as the keys and pedals stand.
    fn damper_target(&self, index: usize) -> f32 {
        let Some(voice) = self.voices.get(index) else {
            return 0.0;
        };
        if voice.held {
            return 0.0;
        }
        if !self.is_piano() {
            // A cimbalom's damper pedal: down, its dampers stay off every course.
            return self.performance.damping();
        }
        let caught = Sympathetic::key(voice.key).is_some_and(|key| self.sympathetic.caught[key]);
        if voice.key > HIGHEST_DAMPER || caught {
            0.0
        } else {
            // As the felt lifts it brushes the wire for only part of a cycle.
            // Reduce the effective contact as well as the pressure. The two
            // end stops still give the full release rate and a free string.
            let resting = 1.0 - self.performance.lift();
            resting * resting * resting.sqrt()
        }
    }

    /// Lowers or lifts the damper of `index` to where the keys and pedals now put it.
    fn settle_damper(&mut self, index: usize) {
        let target = self.damper_target(index);
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        let has_damper = !(self.is_piano() && voice.key > HIGHEST_DAMPER);
        let voice = &mut self.voices[index];
        voice.deferred = !voice.held && has_damper && target < 0.5;
        #[cfg(feature = "physical-calibration")]
        let target = if self.damper_gap > 0.0 && target > 0.0 && target < 1.0 {
            // The existing modal velocity norm is a proxy for the note's swing. A
            // partially raised damper stops drawing energy once the motion misses it.
            let swing = voice.moving / voice.loudest.max(f32::MIN_POSITIVE);
            let gap = self.damper_gap * self.performance.lift();
            let contact = ((swing - gap) / (0.5 * gap)).clamp(0.0, 1.0);
            target * contact
        } else {
            target
        };
        voice.grip = target;
        if !self.is_piano() || target < self.voices[index].damped {
            self.apply_grip(index, target);
        }
    }

    fn apply_grip(&mut self, index: usize, target: f32) {
        let voice = &self.voices[index];
        let change = target - voice.damped;
        if change.abs() > 1.0e-6 {
            let damper = self.damper(f32::from(voice.key));
            let voice = &mut self.voices[index];
            voice.damped = target;
            voice.damp(damper * change, self.rate);
        }
    }

    fn free_amount(&self) -> f32 {
        if self.is_piano() {
            self.settings.sympathetic
        } else {
            0.0
        }
    }

    fn update_sympathetic(&mut self) {
        if self.is_piano() {
            self.sympathetic
                .update(self.performance.damping(), self.free_amount());
        }
    }

    /// Marks the strings of `voice` as no longer sounding.
    fn finish(&mut self, index: usize) {
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        voice.sounding = false;
        voice.deferred = false;
        voice.rotors.rest();
        voice.across.rotors.rest();
        voice.rest_hammer();
        if let Some(key) = Sympathetic::key(voice.key) {
            self.sympathetic.busy[key] = self.sympathetic.busy[key].saturating_sub(1);
        }
        voice.held = false;
    }
}

impl Engine for Struck {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        #[cfg(feature = "physical-calibration")]
        let piano = {
            let piano = self.is_piano();
            self.damper_gap = if piano {
                dial(dials::PIANO_DAMPER_GAP, 0.0).clamp(0.0, 0.8)
            } else {
                0.0
            };
            piano
        };
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.rotors.prepare(ROTORS);
                voice.across.prepare();
                voice.hz = vec![0.0; ROTORS];
                voice.nepers = vec![0.0; ROTORS];
                voice.hammer.prepare();
                #[cfg(feature = "physical-calibration")]
                if piano {
                    voice.coupled.prepare(ROTORS);
                }
                voice
            })
            .collect();
        let spec = if self.is_piano() {
            &body::SOUNDBOARD
        } else {
            &body::DULCIMER
        };
        self.body.prepare(spec, 1.0, rate);
        self.radiation = if self.is_piano() && dial(dials::PIANO_POSITION_RADIATION, 1.0) > 0.0 {
            PianoRadiation::prepare(rate, &self.body)
        } else {
            None
        };
        if self.is_piano() {
            self.sympathetic.prepare(rate);
            self.case.prepare(rate);
            self.bloom.prepare(rate);
            self.duplex.prepare(rate);
            self.trapwork.prepare(rate);
        }
        self.hiss_follow = 1.0 - (-1.0 / (HISS_FOLLOW * rate)).exp();
        self.hiss_engage = 1.0 - (-1.0 / (HISS_ENGAGE * rate)).exp();
        self.hiss_high = (-TAU * HISS_FROM / rate).exp();
        self.hiss_low = (-TAU * HISS_TO / rate).exp();
        self.duplex_hp_pole = (-TAU * DUPLEX_EDGE_HZ / rate).exp();
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.reset();
    }

    fn reset(&mut self) {
        for voice in &mut self.voices {
            voice.rotors.clear();
            voice.across.clear();
            voice.rest_hammer();
            voice.sounding = false;
            voice.held = false;
            voice.deferred = false;
            voice.damped = 0.0;
            voice.grip = 0.0;
            voice.declick = Declick::default();
            voice.mute.open();
            voice.last = 0.0;
            voice.duplex_hp = 0.0;
            voice.duplex_prev_force = 0.0;
            voice.impact.reset();
        }
        self.body.reset();
        if let Some(radiation) = &mut self.radiation {
            radiation.reset();
        }
        if self.is_piano() {
            self.case.reset();
            self.bloom.reset();
            self.duplex.reset();
            self.trapwork.reset();
            self.sympathetic.reset();
            self.sympathetic
                .tune(&self.stretch, self.settings.stiffness, self.rate);
            self.update_sympathetic();
        }
    }

    fn configure(&mut self, params: &ParamBank) {
        let before = self.settings;
        self.settings = Settings {
            hardness: params.at(P_HARDNESS),
            position: params.at(P_POSITION),
            decay: params.at(P_DECAY),
            damping: params.at(P_DAMPING),
            body: params.at(P_BODY),
            release: params.at(P_RELEASE),
            stiffness: params.at(P_STIFFNESS),
            detune: params.at(P_DETUNE),
            sympathetic: if self.is_piano() {
                params.at(P_SYMPATHETIC)
            } else {
                0.0
            },
            damper_noise: if self.is_piano() {
                noise_gain(params.at(P_DAMPER_NOISE))
            } else {
                0.0
            },
            pedal_noise: if self.is_piano() {
                noise_gain(params.at(P_PEDAL_NOISE))
            } else {
                0.0
            },
            key_noise: if self.is_piano() {
                noise_gain(params.at(P_KEY_NOISE))
            } else {
                0.0
            },
        };
        if self.tuned_for != self.settings.stiffness {
            self.tune_keyboard();
            if self.is_piano() {
                self.sympathetic
                    .tune(&self.stretch, self.settings.stiffness, self.rate);
            }
        }
        self.update_sympathetic();
        // Decay, damping and release reach the strings that are already sounding. Stiffness,
        // hardness and the striking point belong to the blow, and wait for the next one.
        let resounds = before.decay != self.settings.decay
            || before.damping != self.settings.damping
            || before.release != self.settings.release
            || before.detune != self.settings.detune;
        if resounds {
            for index in 0..self.voices.len() {
                if self.voices[index].sounding {
                    self.string_up(index);
                }
            }
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        let (rate, settings) = (self.rate, self.settings);
        let key = note.pitch;
        // The string that sounds: the nearest to the pitch, which is the key's own unless a
        // tuning moved it.
        let string = super::nearest_key(note.pitch);
        // When a hammer meets a course that is still vibrating (for instance under the sustain
        // pedal or in rapid repetition), the felt pad absorbs part of the existing swing without
        // stepping its phase or breaking NoteOff voice ordering.
        let contact_absorb = decay_rate(0.28) * (0.4 + 0.6 * note.velocity);
        for other in 0..self.voices.len() {
            if other != index && self.voices[other].sounding && self.voices[other].key == string {
                self.voices[other].damp(contact_absorb, rate);
            }
        }
        let fundamental = hertz(key + self.stretch[usize::from(string)] / 100.0);
        let stiffness = self.inharmonicity(key);
        let strings = self.stringing(fundamental, 1.0, false).strings;
        let struck = self.struck_strings(fundamental);
        // The soft pedal shifts a grand's action sideways: the hammer meets two strings of a
        // three-string unison, and meets them with felt the strings have not compacted.
        let shifted = self.is_piano() && self.performance.soft;
        let met = if shifted && strings == 3 {
            struck - 1.0
        } else {
            struck
        };
        let limit = rate * 0.45;
        let (budget, reach) = match quality {
            Quality::Draft => (64, limit),
            Quality::Standard if strings <= 2 => (ROTORS, BASS_REACH),
            Quality::Standard => (192, limit),
            Quality::High => (ROTORS, limit),
        };
        let most = (budget / strings).min(ROTORS / strings);
        let mut partials = 0;
        while partials < most {
            let hz = fundamental * partial_ratio((partials + 1) as f32, stiffness);
            if hz * 1.002 >= limit || (partials >= PARTIALS && hz >= reach) {
                break;
            }
            partials += 1;
        }
        let piano = self.is_piano();
        let contact = match note.touch {
            Some(at) => touch_position(at),
            None if piano => (settings.position
                * across_keys(grand::STRIKE, key)
                * dial_across(dials::STRIKE, key, 1.0))
            .clamp(0.01, 0.5),
            None => settings.position.clamp(0.01, 0.5),
        };
        // Harder felt is stiffer by a decade either way, and stiffens a little more sharply.
        // The voicing, then the control: harder felt is stiffer by a decade either way. A
        // change of exponent turns the force law about what it gives at the pivot, so that it
        // changes the law's shape and not its size.
        let (voiced, shape) = if piano {
            (
                between(&FELT, key) + dial_across(dials::FELT, key, 0.0),
                FELT_SHAPE + dial_across(dials::EXPONENT, key, 0.0),
            )
        } else {
            (0.0, 0.0)
        };
        let hardness = self.performance.hardness(settings.hardness);
        let felt = 10.0_f32.powf(2.0 * (hardness - 0.5) + voiced)
            * FELT_PIVOT.powf(-shape)
            * if shifted { SHIFTED_FELT } else { 1.0 };
        // A felt hammer's blow grows a little faster than its speed, and a key's velocity
        // spans thirty-odd decibels of speed: together they are the range of touch a piano
        // has, wider than an instrument that is simply louder, and as wide above a
        // mezzo-forte as below it.
        let speed = if piano {
            let span = dial(dials::SPEED_LAW, TOUCH);
            // Ease the speed curve for quiet playing on plain strings. Keep the
            // pianissimo endpoint and the mezzo-forte and louder strikes fixed.
            let plain = ((key - 40.0) / 18.0).clamp(0.0, 1.0);
            let quiet = (1.0 - (5.0 * note.velocity - 1.0).abs()).max(0.0);
            let speed_db = span * (note.velocity - 1.0) + 2.5 * plain * quiet;
            dial(dials::SPEED, GRAND_SPEED) * 10.0_f32.powf(speed_db / 20.0)
        } else {
            FULL_SPEED * note.velocity
        };
        let impedance = self.impedance(key) * met;
        // A dulcimer player strikes the courses the box favours a little more lightly. A
        // piano's keys are evened out by whoever regulates it, and by its soundboard.
        // Below its lowest course, G2, a dulcimer has no strings: a note written there is
        // struck the more gently the further down it is.
        let evened = if piano {
            1.0
        } else {
            self.body.favour(fundamental).powf(-0.6).clamp(0.6, 1.5) * (fundamental / 98.0).min(1.0)
        };
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let (was_sounding, previous_key) = (voice.sounding, voice.key);
        voice.declick = if note.stolen {
            Declick::from(voice.last, rate)
        } else {
            Declick::default()
        };
        voice.rotors.clear();
        voice.across.clear();
        voice.mute.open();
        voice.key = string;
        voice.fundamental = fundamental;
        voice.stiffness = stiffness;
        voice.contact = contact;
        // No two blows fall across a unison quite alike.
        voice.uneven = 0.85 + 0.3 * seeded(note.seed, 0);
        // The knock is the key's and the action's as much as the hammer's, and a light
        // treble hammer knocks as hard as a heavy one: it goes by the blow's speed alone.
        let middle = across_keys(grand::MASS, 60.0) * 3.0;
        let heavier = across_keys(grand::MASS, key) * struck / middle;
        voice.knock = if piano && settings.key_noise > 0.0 {
            let voiced = between(&KNOCK_REGISTER, key) + dial_across(dials::KNOCK, key, 0.0);
            KNOCK * settings.key_noise / heavier * 10.0_f32.powf(voiced / 20.0)
        } else {
            0.0
        };
        voice.duplex = if piano {
            // Duplex scale, capo bar & cast-iron plate metallic strike ping: clearly audible from
            // the tenor through the treble and rising as the shorter aliquot terminations open up.
            let upper = ((key - 36.0) / 48.0).clamp(0.0, 1.0);
            DUPLEX_DRIVE / heavier
                * (0.35 + 0.95 * upper)
                * note.velocity.clamp(0.0, 1.0).powf(0.25)
        } else {
            0.0
        };
        voice.duplex_hp = 0.0;
        voice.duplex_prev_force = 0.0;
        voice.partials = partials;
        voice.pan = note.pan;
        voice.pan_now = note.pan * self.performance.width;
        voice.held = true;
        voice.deferred = false;
        voice.damped = 0.0;
        voice.grip = 0.0;
        voice.shifted = shifted;
        voice.sounding = true;
        voice.moving = 0.0;
        voice.loudest = 0.0;
        voice.stretch.reset();
        voice.felt.reset(note.seed ^ 0x00DA_3BE2);
        voice.impact.reset();
        if !piano {
            voice.impact.trigger(
                note.seed ^ 0xD01C_14E2,
                note.velocity * (0.18 + 0.30 * hardness),
                1_400.0,
                4_500.0 + 4_500.0 * hardness,
                0.004 - 0.001_5 * hardness,
                rate,
            );
        }
        voice.stretched = if piano {
            dial(dials::STRETCH, STRETCH)
                * (speed / GRAND_SPEED).powf(-dial(dials::STRETCH_TOUCH, STRETCH_TOUCH))
        } else {
            0.0
        };
        let blow = if piano {
            // The published hammer is one string's share of it: a third of the mass and a
            // third of the felt, against one string of three. Thrown at every string of the
            // note it is that many times as heavy and as stiff.
            Blow {
                speed,
                mass: across_keys(grand::MASS, key) * struck,
                stiffness: across_keys(grand::STIFFNESS, key) * met * felt,
                exponent: across_keys(grand::EXPONENT, key) + 0.4 * (hardness - 0.5) + shape,
                loss: dial(dials::FELT_LOSS, 0.1),
                impedance,
                period: 1.0 / fundamental,
                position: contact,
            }
        } else {
            // A light wooden hammer faced with leather, on wires a fifth as heavy as a
            // piano's. Treble courses are shorter and rebound faster, so effective hammer
            // mass tapers upward while strike energy holds up across the upper bridge.
            let register_lift = (fundamental / 293.66).clamp(1.0, 4.0);
            Blow {
                speed: speed * 0.8 * evened * register_lift.powf(0.55),
                mass: 1.6e-3 / register_lift.powf(0.45),
                stiffness: 6.0e8 * felt,
                exponent: 2.3,
                loss: 0.05,
                impedance,
                period: 1.0 / fundamental,
                position: contact,
            }
        };
        voice.rest_hammer();
        #[cfg(feature = "physical-calibration")]
        let coupled = if piano && matches!(string, 57 | 60 | 62) {
            dial(dials::PIANO_COUPLED_HAMMER, 0.0).clamp(0.0, 2.0)
        } else {
            0.0
        };
        #[cfg(feature = "physical-calibration")]
        {
            if coupled >= 1.0 {
                voice.coupled.throw(blow, rate, coupled >= 2.0);
            } else {
                voice.hammer.throw(blow, rate);
                if piano {
                    voice
                        .hammer
                        .set_deep_felt(dial(dials::PIANO_DEEP_FELT, 0.0).clamp(-1.0, 2.0));
                }
            }
            voice.trace_sample = (piano && dial(dials::PIANO_BLOW_TRACE, 0.0) != 0.0).then_some(0);
        }
        #[cfg(not(feature = "physical-calibration"))]
        voice.hammer.throw(blow, rate);
        let grain = if piano {
            dial(dials::PIANO_FELT_GRAIN, FELT_GRAIN)
        } else {
            0.35 * FELT_GRAIN
        };
        let seed = note.seed.wrapping_mul(0x9E37_79B9) ^ u32::from(string);
        voice.hammer.set_grain(grain, seed, rate);
        if let Some(key) = Sympathetic::key(previous_key).filter(|_| was_sounding) {
            self.sympathetic.busy[key] = self.sympathetic.busy[key].saturating_sub(1);
        }
        if let Some(raised) = self.raised.get_mut(usize::from(note.key)) {
            *raised = string;
        }
        if let Some(key) = Sympathetic::key(string) {
            self.sympathetic.down[key] = true;
            if piano && note.velocity < SILENT {
                // The key is down and its damper up, and that is all: the voice the shell
                // set aside for it has nothing to play.
                if let Some(voice) = self.voices.get_mut(index) {
                    voice.sounding = false;
                    voice.held = false;
                    voice.rest_hammer();
                }
                self.update_sympathetic();
                return;
            }
            self.sympathetic.busy[key] = self.sympathetic.busy[key].saturating_add(1);
        }
        if piano {
            let voice = &mut self.voices[index];
            voice.knock =
                self.case
                    .strike(string, blow.mass * blow.speed, voice.knock, note.velocity);
            if let Some(radiation) = &mut self.radiation {
                radiation.open();
            }
            self.bloom.open();
            self.duplex.open();
        }
        self.string_up(index);
        if let Some(voice) = self.voices.get_mut(index) {
            voice.rotors.set_len(voice.count);
            voice.across.rotors.set_len(voice.across.count);
        }
        self.update_sympathetic();
    }

    fn stop(&mut self, index: usize) {
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        if !voice.held {
            return;
        }
        voice.held = false;
        self.settle_damper(index);
        self.update_sympathetic();
    }

    fn lift(&mut self, pitch: u8) {
        let string = self
            .raised
            .get(usize::from(pitch))
            .copied()
            .unwrap_or(pitch);
        if let Some(key) = Sympathetic::key(string).filter(|key| self.sympathetic.down[*key]) {
            self.sympathetic.down[key] = false;
            self.update_sympathetic();
        }
    }

    fn let_go(&mut self, performance: &Performance) {
        self.letting_go = true;
        self.perform(performance);
        self.letting_go = false;
    }

    fn silence(&mut self, index: usize) {
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.mute.close(rate);
            voice.held = false;
            voice.deferred = false;
        }
        if self.is_piano() && !self.voices.iter().any(|voice| voice.held) {
            if let Some(radiation) = &mut self.radiation {
                radiation.silence(rate);
            }
            self.bloom.silence(rate);
            self.duplex.silence(rate);
        }
    }

    fn perform(&mut self, performance: &Performance) {
        let bent = performance.bend != self.performance.bend;
        let travel = performance.lift() - self.performance.lift();
        let gain = self.settings.pedal_noise;
        if self.is_piano() && travel != 0.0 && gain > 0.0 && !self.letting_go {
            let impulse = self.trapwork.moved(travel, gain);
            self.case.knock(impulse);
        }
        let pedalled = performance.lift() != self.performance.lift()
            || performance.sostenuto != self.performance.sostenuto;
        if performance.sostenuto && !self.performance.sostenuto {
            // The sostenuto rod catches every damper that is up as it goes down: the keys held,
            // and every one the sustain pedal is holding off.
            let all = self.performance.lift() >= 0.5;
            let sympathetic = &mut self.sympathetic;
            for (caught, down) in sympathetic.caught.iter_mut().zip(sympathetic.down) {
                *caught = all || down;
            }
        } else if !performance.sostenuto {
            self.sympathetic.caught = [false; KEYS];
        }
        self.performance = *performance;
        if bent {
            let (cents, rate) = (self.bend_cents(), self.rate);
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                voice.retune(cents, rate);
            }
        }
        if pedalled {
            // The pedal lifts every damper, and catches a note already fading.
            for index in 0..self.voices.len() {
                let voice = &self.voices[index];
                if voice.sounding && !voice.held {
                    self.settle_damper(index);
                }
            }
            self.update_sympathetic();
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let width = self.performance.width;
        if tick {
            self.body.tick();
            if let Some(radiation) = &mut self.radiation {
                radiation.tick();
            }
            self.sympathetic.tick();
            self.case.tick();
            self.bloom.tick();
            self.duplex.tick();
            let mut ended = false;
            for index in 0..self.voices.len() {
                #[cfg(feature = "physical-calibration")]
                if self.damper_gap > 0.0 && self.voices[index].sounding && !self.voices[index].held
                {
                    self.settle_damper(index);
                }
                let voice = &self.voices[index];
                // Seat the felt in control ticks so pedal samples arriving at
                // different rates cannot accelerate the fall. Lifting it in
                // settle_damper immediately catches what is still ringing.
                if voice.sounding && voice.grip - voice.damped > 1.0e-6 {
                    let seconds = (0.2 * self.settings.release).min(0.04);
                    let step = TICK as f32 / (self.rate * seconds);
                    self.apply_grip(index, (voice.damped + step).min(voice.grip));
                }
                let voice = &mut self.voices[index];
                if !voice.sounding || voice.is_striking() {
                    continue;
                }
                voice.moving = voice.rotors.settle(FLOOR);
                // The stretching of the strings is read off the first plane alone.
                voice.stretch.settle(voice.moving, FLOOR);
                voice.moving += voice.across.rotors.settle(FLOOR);
                voice.loudest = voice.loudest.max(voice.moving);
                if voice.moving == 0.0 || voice.mute.is_closed() {
                    self.finish(index);
                    ended = true;
                }
            }
            if ended {
                self.update_sympathetic();
            }
        }
        let (mut bus_mid, mut bus_side) = ([0.0_f32; TICK], [0.0_f32; TICK]);
        let (mut strings, mut force) = ([0.0_f32; TICK], [0.0_f32; TICK]);
        let mut knocks = [0.0_f32; TICK];
        let mut knocked = false;
        let mut duplex_drive = [0.0_f32; TICK];
        let mut duplexed = false;
        let mut sends = Sends::default();
        let route = self.radiation.is_some();
        let (hiss, follow, engage, high, low) = (
            self.settings.damper_noise * DAMPER_HISS,
            self.hiss_follow,
            self.hiss_engage,
            self.hiss_high,
            self.hiss_low,
        );
        #[cfg(feature = "physical-calibration")]
        let tap = dial(dials::PIANO_TAP, 0.0) as u8;
        #[cfg(feature = "physical-calibration")]
        let mut signal = [0.0_f32; TICK];
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let strings = &mut strings[..frames];
            strings.fill(0.0);
            if voice.is_striking() {
                let force = &mut force[..frames];
                voice.render_attack(force, strings);
                // What the blow does to the case, beside what it does to the strings.
                if voice.knock != 0.0 {
                    for (sample, push) in knocks.iter_mut().zip(force.iter()) {
                        *sample += push * voice.knock;
                    }
                    knocked = true;
                }
                if voice.duplex != 0.0 {
                    let hp_pole = self.duplex_hp_pole;
                    for (sample, &push) in duplex_drive.iter_mut().zip(force.iter()) {
                        let edge = hp_pole * (voice.duplex_hp + push - voice.duplex_prev_force);
                        voice.duplex_prev_force = push;
                        voice.duplex_hp = if edge.abs() < 1.0e-9 && push == 0.0 {
                            0.0
                        } else {
                            edge
                        };
                        *sample += (push + DUPLEX_EDGE_GAIN * voice.duplex_hp) * voice.duplex;
                    }
                    duplexed = true;
                }
            } else {
                if voice.duplex != 0.0 && (voice.duplex_hp != 0.0 || voice.duplex_prev_force != 0.0)
                {
                    let hp_pole = self.duplex_hp_pole;
                    for sample in duplex_drive[..frames].iter_mut() {
                        let edge = hp_pole * (voice.duplex_hp - voice.duplex_prev_force);
                        voice.duplex_prev_force = 0.0;
                        voice.duplex_hp = if edge.abs() < 1.0e-9 { 0.0 } else { edge };
                        *sample += DUPLEX_EDGE_GAIN * voice.duplex_hp * voice.duplex;
                        if voice.duplex_hp == 0.0 {
                            break;
                        }
                    }
                    duplexed = true;
                }
                if voice.stretch.is_active() {
                    let stretch = &mut voice.stretch;
                    voice.rotors.ring_with(strings, |im| stretch.step(im));
                } else {
                    voice.rotors.ring(strings);
                }
                voice.across.rotors.ring(strings);
            }
            if hiss > 0.0 && voice.damped > 0.0 && !voice.held {
                let register_rub = ((f32::from(voice.key) - 36.0) / 14.0).clamp(0.45, 1.0);
                voice.felt.rub(
                    strings,
                    hiss * voice.damped * register_rub,
                    follow,
                    engage,
                    high,
                    low,
                );
            }
            if voice.impact.is_active() {
                for sample in strings.iter_mut() {
                    *sample += voice.impact.next();
                }
            }
            #[cfg(feature = "physical-calibration")]
            if tap == 1 {
                for (sum, sample) in signal.iter_mut().zip(strings.iter()) {
                    *sum += sample;
                }
            }
            let target = voice.pan * width;
            let blend = Blend::at(voice.key);
            let send = route && blend.active();
            for (frame, ((sample, to_mid), to_side)) in strings
                .iter()
                .zip(bus_mid.iter_mut())
                .zip(bus_side.iter_mut())
                .enumerate()
            {
                let heard = sample * voice.mute.next() + voice.declick.next();
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.last = heard;
                let panned = heard * voice.pan_now;
                *to_mid += heard;
                *to_side += panned;
                if send {
                    sends.add(frame, heard, panned, blend);
                }
            }
        }
        let (bus_mid, bus_side) = (&mut bus_mid[..frames], &mut bus_side[..frames]);
        #[cfg(feature = "physical-calibration")]
        if tap == 2 {
            signal[..frames].copy_from_slice(bus_mid);
        }
        if self.is_piano() {
            self.trapwork.process(bus_mid);
            let amount = self.free_amount();
            self.sympathetic
                .process(bus_mid, amount, route.then_some(&mut sends));
        }
        #[cfg(feature = "physical-calibration")]
        if tap == 3 {
            signal[..frames].copy_from_slice(bus_mid);
        }
        let mut bloom_drive = [0.0_f32; TICK];
        let mut bloomed = false;
        if self.is_piano() {
            let mut pedal_knocks = [0.0_f32; TICK];
            let (from_key, from_pedal) = self
                .case
                .drain(&mut knocks[..frames], &mut pedal_knocks[..frames]);
            let board_knock = knocked || from_key;
            if board_knock {
                bloom_drive[..frames].copy_from_slice(&knocks[..frames]);
                bloomed = true;
            }
            if board_knock && SOUNDBOARD_KNOCK > 0.0 {
                for (sample, &k) in bus_mid.iter_mut().zip(knocks[..frames].iter()) {
                    *sample += k * SOUNDBOARD_KNOCK;
                }
            }
            if from_pedal {
                for (dst, &src) in knocks[..frames]
                    .iter_mut()
                    .zip(pedal_knocks[..frames].iter())
                {
                    *dst += src;
                }
            }
            knocked = board_knock || from_pedal;
            // Bridge vibration continuously excites both the wooden rim/damped-string bloom cloud
            // (0.05–3.6 kHz) and the undamped duplex/treble wires (1.4–9.5 kHz) at a faint level
            // so inter-partial acoustic warmth sustains naturally with the note (scaled by body).
            let bloom_bridge = BLOOM_BRIDGE_DRIVE * self.settings.body;
            if bloom_bridge > 0.0 {
                let mut bridge_bloom = false;
                for (dst, &src) in bloom_drive[..frames].iter_mut().zip(bus_mid.iter()) {
                    if src.abs() > 1.0e-5 {
                        *dst += src * bloom_bridge;
                        bridge_bloom = true;
                    }
                }
                bloomed |= bridge_bloom;
            }
            let duplex_bridge = DUPLEX_BRIDGE_DRIVE * self.settings.body;
            if duplex_bridge > 0.0 {
                let mut bridge_energy = false;
                for (dst, &src) in duplex_drive[..frames].iter_mut().zip(bus_mid.iter()) {
                    if src.abs() > 1.0e-5 {
                        *dst += src * duplex_bridge;
                        bridge_energy = true;
                    }
                }
                duplexed |= bridge_energy;
            }
        }
        self.body
            .process(bus_mid, bus_side, self.settings.body, width);
        #[cfg(feature = "physical-calibration")]
        if tap == 4 {
            signal[..frames].copy_from_slice(bus_mid);
        }
        if self.is_piano() {
            self.case.process(&knocks[..frames], knocked, bus_mid);
            self.bloom.process(&bloom_drive[..frames], bloomed, bus_mid);
            self.duplex
                .process(&duplex_drive[..frames], duplexed, bus_mid);
        }
        if let Some(radiation) = &mut self.radiation {
            radiation.process(&mut sends, bus_mid, bus_side, self.settings.body, width);
        }
        #[cfg(feature = "physical-calibration")]
        if (1..=4).contains(&tap) {
            bus_mid.copy_from_slice(&signal[..frames]);
            bus_side.fill(0.0);
        }
        for frame in 0..frames {
            mid[frame] += bus_mid[frame];
            side[frame] += bus_side[frame];
        }
    }

    fn level(&self, index: usize) -> f32 {
        self.voices
            .get(index)
            .filter(|voice| voice.sounding)
            .map_or(0.0, |voice| {
                if voice.loudest > 0.0 {
                    (voice.moving / voice.loudest).clamp(1.0e-6, 1.0)
                } else {
                    1.0
                }
            })
    }

    fn is_held(&self, index: usize) -> bool {
        self.voices
            .get(index)
            .is_some_and(|voice| voice.held || voice.deferred)
    }

    fn observe(&self, index: usize, picture: &mut MotionVoice) {
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        picture.level = self.level(index);
        picture.contact = voice.contact;
        picture.excitation = voice.hammer.contact();
        let strings = voice.strings.max(1);
        let key = f32::from(voice.key);
        // What the bridge hears of each partial is its slope there; the displacement is that
        // over the partial's number, with the alternating sign and the bridge's give taken
        // back out. Remove the bridge's phase as well to draw the motion of the strings.
        let mut shape = [0.0_f32; 24];
        for (n, amount) in shape.iter_mut().enumerate().take(voice.partials) {
            let order = (n + 1) as f32;
            let give = self.give(key, voice.fundamental, order).max(1.0e-6);
            let sign = if n % 2 == 0 { 1.0 } else { -1.0 };
            let (phase_sin, phase_cos) = if self.is_piano() && key < 58.0 {
                let nominal_hz = voice.fundamental * partial_ratio(order, voice.stiffness);
                bass_bridge_phase(key, nominal_hz).sin_cos()
            } else {
                (0.0, 1.0)
            };
            let heard: f32 = (0..strings)
                .map(|string| {
                    voice
                        .rotors
                        .heard(n * strings + string, phase_sin, phase_cos)
                })
                .sum();
            *amount = sign * heard / (give * order);
        }
        let last = (MOTION_POINTS - 1) as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / last;
            *point = shape
                .iter()
                .enumerate()
                .map(|(n, amount)| amount * (PI * (n + 1) as f32 * x).sin())
                .sum::<f32>()
                * DISPLAY;
        }
        picture.points[0] = 0.0;
        picture.points[MOTION_POINTS - 1] = 0.0;
        for n in 0..MOTION_PARTIALS {
            let size = if n < voice.partials {
                (0..strings)
                    .map(|string| {
                        let (re, im) = voice.rotors.at(n * strings + string);
                        re.hypot(im)
                    })
                    .sum::<f32>()
                    / strings as f32
                    * DISPLAY
            } else {
                0.0
            };
            picture.partials[n] = size;
            if let Some(mode) = picture.modes.get_mut(n) {
                *mode = size;
            }
        }
        for (sample, force) in picture.scope.iter_mut().zip(voice.hammer.trace()) {
            *sample = force / BLOW_NEWTONS;
        }
    }

    fn observe_body(&self, body: &mut [f32; MOTION_BODY]) {
        self.body.observe(body);
        for mode in body.iter_mut() {
            *mode *= BODY_DISPLAY * self.settings.body;
        }
    }
}

#[cfg(test)]
mod across_tests {
    use super::*;

    fn strike(piano: &mut Struck, key: u8) {
        let note = Note {
            key,
            pitch: f32::from(key),
            velocity: 0.8,
            pan: 0.0,
            touch: None,
            stolen: piano.voices[0].sounding,
            seed: 1,
        };
        piano.start(0, &note, Quality::High);
    }

    fn tick(piano: &mut Struck) {
        piano.render(&mut [0.0; TICK], &mut [0.0; TICK], true);
    }

    /// A piano of one voice, half a second into middle C.
    fn ringing() -> Struck {
        let mut piano = Struck::new(Model::Piano);
        piano.prepare(48_000.0, 1);
        piano.configure(&ParamBank::new(descriptors(Model::Piano)));
        strike(&mut piano, 60);
        for _ in 0..24_000 / TICK {
            tick(&mut piano);
        }
        piano
    }

    #[test]
    fn a_voice_taken_for_another_note_starts_with_its_second_plane_at_rest() {
        let moves =
            |piano: &Struck| (0..ACROSS).any(|n| piano.voices[0].across.rotors.at(n) != (0.0, 0.0));
        // Another unison, and a wound string, which has no such plane to lay out over it.
        for key in [72, 28] {
            let mut piano = ringing();
            assert!(moves(&piano));
            strike(&mut piano, key);
            assert!(!moves(&piano), "key {key}");
        }
    }

    #[test]
    fn a_voice_sounds_until_both_its_planes_are_still() {
        let mut piano = ringing();
        piano.voices[0].rotors.rest();
        tick(&mut piano);
        assert!(piano.voices[0].sounding);
        piano.voices[0].across.rotors.rest();
        tick(&mut piano);
        assert!(!piano.voices[0].sounding);
    }
}
