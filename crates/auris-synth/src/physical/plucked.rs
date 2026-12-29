//! Plucked strings: an acoustic guitar, an electric guitar, a bass and a concert harp.
//!
//! A pluck is the simplest excitation there is — the string is held aside at one point and let
//! go — and everything that follows is the string's own. Held aside it is a triangle, whose
//! `n`th harmonic is `sin(n π position) / n²`; the finger or pick lets go over a finite time,
//! which leaves out the partials faster than that; and from then on each partial turns at its
//! own slightly sharp frequency and dies at its own rate, which is where steel and nylon part
//! company. Nothing circulates and nothing is interpolated, so a string is in tune at every
//! pitch and sample rate and decays as its material says it should.
//!
//! An acoustic string moves in two planes. The one across the soundboard drives the bridge, is
//! heard at once and is drained by the body; the one along it barely moves the bridge, and
//! rings on underneath, a cent or so away. That is the guitar's two-stage decay and its slow
//! shimmer, and it costs a second set of partials for the low end of the string.
//!
//! What is listened to differs by instrument. An acoustic's bridge force goes to its body. An
//! electric's string is watched by a magnet part-way along it, which hears the string's
//! velocity there and so a comb of the partials that have a node elsewhere, through the
//! resonant low-pass its coil and cable make.
//!
//! Held aside, a string also pushes on its bridge, and letting it go takes the push away. The
//! partials start out as that push and no more, so a body hears nothing new at the moment of
//! the pluck but the push leaving it: a step, which rings a box at its air and its top plate
//! under a note far above either. That is the thump at the front of a plucked note, and it is
//! in `preload`. A magnet hears none of it, since a string that is held is not moving.
//!
//! Any of the three can play a harmonic: a finger of the other hand lies lightly on the middle
//! of the string while it is plucked, and comes off. Every partial that moves there is
//! stopped by it within a few hundredths of a second, and those are the odd ones, so what
//! rings on is the string's octave — played on a string twice as long as the note's own,
//! which is why a harmonic is purer and longer than the same note fretted.
//!
//! A harp has a string for every note, so nothing is ever fretted: each is plucked open, by
//! the soft pad of a fingertip near its middle — which leaves its even harmonics weak and its
//! tone round — over a long soundboard, and left to ring.
//!
//! A bass can be slapped as well as plucked, and then the string meets its frets: that is not
//! a way of setting the partials going but something done to them while they ring, and it is
//! in `slap`. With **Fret Buzz** turned up, the action of any of the three is lowered and a
//! hard pluck meets its frets as well: the buzz of a string played harder than its action allows.
//!
//! The guitars and the bass hear the fretting hand as well as the plucking one. A note played softly and let
//! go at once is a guitarist's dead note: the finger that stopped the string relaxes without
//! leaving it. A short, muted ring follows the initial stop. A finger that leaves a wound
//! string by sliding along it knocks on its
//! windings, which is the squeak of a hand changing position; it is in `squeak`. So does a finger
//! that slides a held note up or down the neck, which a pitch bend that keeps going one way is.

use std::f32::consts::PI;

use auris_core::motion::{MOTION_BODY, MOTION_PARTIALS, MOTION_POINTS, MotionVoice};
use auris_core::{ParamDescriptor, ParamUnit};
use auris_dsp::{Biquad, BiquadCoefficients};

use super::body::{self, Radiator, seeded};
use super::calibration::dial;
use super::dials;
use super::keywork::{HARP_HAND, HARP_PEDALS, Keywork};
use super::pedals::{Pedals, right_foot};
use super::preload::Preload;
use super::rotors::{Rotor, Rotors, decay_rate, pole};
use super::slap::{self, BASS_NECK, Blow, GUITAR_NECK, Slap, Stroke, Technique};
use super::squeak::{Drag, Squeak};
use super::strings::{
    BASS_STRINGS, GUITAR_STRINGS, HARP_STIFFNESS, HARP_STRINGS, Losses, fretted, material,
    partial_ratio, pluck_share, release_rolloff,
};
use super::{
    Declick, Engine, Model, Mute, Note, Performance, Quality, TICK, hertz, touch_position,
};
use crate::ParamBank;

const P_HARDNESS: u32 = 0;
const P_POSITION: u32 = 1;
const P_DECAY: u32 = 2;
const P_DAMPING: u32 = 3;
/// Body resonance on the acoustic models; the pickup's place on the electric guitar.
const P_BODY: u32 = 4;
const P_PICKUP_POSITION: u32 = 4;
const P_RELEASE: u32 = 5;
/// The guitar's under-saddle pickup blend; the pickup resonance of the electric models.
const P_PICKUP: u32 = 6;
const P_TONE: u32 = 6;
const P_PICKUP_Q: u32 = 7;
const P_COIL_SPACING: u32 = 17;
const P_PALM: u32 = 18;
const P_PALM_VELOCITY: u32 = 19;
const P_STRING_DRIFT: u32 = 20;

pub(super) fn electric_controls(params: &mut Vec<ParamDescriptor>) {
    debug_assert_eq!(params.len(), P_COIL_SPACING as usize);
    params.push(
        ParamDescriptor::new(
            P_COIL_SPACING,
            "coil_spacing",
            "Coil Spacing (mm)",
            0.0,
            24.0,
            0.0,
        )
        .with_description(
            "Distance between the two coils of a humbucker. Zero selects a single coil.",
        ),
    );
    params.push(
        ParamDescriptor::percent(P_PALM, "palm_mute", "Palm Mute", 0.0).with_description(
            "Minimum palm pressure at the bridge. Performance controls can press harder.",
        ),
    );
    params.push(ParamDescriptor::percent(P_PALM_VELOCITY, "palm_velocity", "Palm Velocity", 1.0)
        .with_description("Pick harder than this threshold to play an open accent. The first pick sets the whole strum."));
    params.push(
        ParamDescriptor::new(
            P_STRING_DRIFT,
            "string_spread",
            "String Spread (cents)",
            0.0,
            3.0,
            0.0,
        )
        .with_description("Small tuning offsets fixed per string, with the high E kept in tune."),
    );
}
/// How the instrument is played, after its other controls: plucked, a harmonic, and on the
/// bass slapped.
const fn technique_param(model: Model) -> u32 {
    match model {
        Model::ElectricGuitar => 9,
        _ => 7,
    }
}

/// The fretting-hand controls, after the technique: how much the hand squeaks, and the
/// velocity and the length under which a note is a dead note.
const fn finger_noise_param(model: Model) -> u32 {
    technique_param(model) + 1
}
const fn mute_velocity_param(model: Model) -> u32 {
    technique_param(model) + 2
}
const fn mute_length_param(model: Model) -> u32 {
    technique_param(model) + 3
}
/// How low the action is, and so how readily a hard pluck buzzes on its frets.
const fn fret_buzz_param(model: Model) -> u32 {
    technique_param(model) + 4
}

/// The guitars' techniques, in parameter-value order.
const TECHNIQUES: &[std::borrow::Cow<'static, str>] = &[
    std::borrow::Cow::Borrowed("Pluck"),
    std::borrow::Cow::Borrowed("Harmonics"),
];

/// How long the touching finger stays on the string, in seconds.
const TOUCH: f32 = 0.06;
/// How fast a partial with all of its motion under the touching finger dies, as the time it
/// takes to lose sixty decibels, in seconds.
const TOUCH_GRIP: f32 = 0.025;
/// Width of the touching finger as a share of the string it is laid on. A finger is not a
/// point, so the high partials whose loops are no longer than it is are stopped as well.
const TOUCH_WIDTH: f32 = 0.02;

/// Mean squared mode shape under a patch of skin. Even a contact centred
/// on a node absorbs energy from the shorter waves on either side.
fn touched(order: f32, centre: f32, width: f32) -> f32 {
    let across = PI * order * width;
    let spread = if across < 1.0e-3 {
        1.0
    } else {
        across.sin() / across
    };
    0.5 * (1.0 - (2.0 * PI * order * centre).cos() * spread)
}
const P_DECAY_RATIO: u32 = 8;

#[test]
fn a_palm_absorbs_short_waves_even_at_a_node() {
    let width = PALM_AT * 0.8;
    assert!(touched(25.0, PALM_AT, width) > 0.35);
    assert!(touched(1.0, PALM_AT, width) < 0.02);
    assert!(touched(2.0, 0.5, TOUCH_WIDTH) < 0.002);
    assert!(touched(1.0, 0.5, TOUCH_WIDTH) > 0.99);
}

/// Most partials of one polarisation.
const PARTIALS: usize = 128;
/// Partials that get a second polarisation: the ones that ring long enough to beat.
const PAIRED: usize = 40;
const ROTORS: usize = PARTIALS + PAIRED;
/// How much of the plane along the soundboard reaches the bridge.
const ALONG: f32 = 0.3;
/// Below this a voice's phasors are taken to have stopped: about -110 dB under a full pluck.
const FLOOR: f32 = 3.0e-6;
/// Scale of the picture a frontend draws, chosen so a full pluck fills its lane.
const DISPLAY: f32 = 0.05;

/// Where a palm mute lies, as a fraction of the open string from the saddle: two or three
/// centimetres of a guitar's 650 mm, about the same distance on a bass's longer string.
const PALM_AT: f32 = 0.04;
const BASS_PALM_AT: f32 = 0.03;
/// How hard a palm pressed all the way down grips a string, as the decay it adds to a partial
/// with all of its motion at the palm, in nepers a second per hertz of the fundamental.
///
/// Each point under the palm takes energy from a partial in
/// proportion to how far that partial moves there: `sin²(n π x)`, which near the saddle is
/// tiny for the fundamental and grows with the square of the order. A palm-muted note is
/// therefore its pluck's click and its lowest partials, gone in a fraction of a second. The
/// grip is chosen, not measured: it takes a guitar's open low E down 80 dB in about a third of
/// a second, and a bass's open E, whose fundamental moves still less at the palm, in about
/// twice that.
const PALM_GRIP: f32 = 30.0;

/// A resting palm yields to the string. The resistance rises steeply as
/// the hand presses down. Keep full pressure available for abrupt stops.
fn palm_pressure(model: Model, depth: f32) -> f32 {
    match model {
        Model::Bass => depth.powi(2),
        Model::Guitar | Model::ElectricGuitar => depth.powi(4),
        _ => depth,
    }
}

/// How far a player goes toward evening out a note the box favours or refuses, as the power
/// of how much it does.
const EVENING: f32 = 0.6;

/// The velocity at which `Build::snap` is its first number: a middling pluck.
const SNAP_AT: f32 = 0.65;

/// How many times over a guitar's body is handed the push that leaves its bridge.
///
/// The body's two lowest modes are levelled on what they do to a note that is ringing, and
/// they make less of a step than the box they were read off does. That box's A3 to B3, which
/// sit on its top plate's resonance, are a dozen decibels louder over their first 80 ms than
/// its D3 and D♯3; this body's are as loud as each other. Handed the push as it is, the band
/// from 70 Hz to 0.72 of the fundamental holds 23 dB less than the note over the first 80 ms
/// of a first-string note, E4 to B4, where the recording's holds 10 dB less, and 29 dB
/// against 25 on the fourth string, D3 to B3. This is the fit to both at a middling pluck:
/// the first string is left 4 dB under the recording and the fourth 3 dB over it.
const GUITAR_THUMP: f32 = 2.5;

/// The harp's decay control by default, in seconds at C3, and how much faster each octave up
/// dies, as the power of frequency. Set on the 23 single notes of the VSCO-2 harp, E1 to F7,
/// whose fundamentals lose 4.8 dB a second at C3 and nearly twice as much (an exponent of
/// 0.93) each octave up: 1.4 dB a second at E1 and 95 at F7. A long bass string rings for half
/// a minute and the top ones for well under a second.
const HARP_DECAY: f32 = 28.0;
const HARP_TRACKING: f32 = 0.93;

/// Default share of the notes let go off a fretted wound string that squeak.
const FINGER_NOISE: f32 = 0.35;
/// Default velocity under which a note let go soon enough is a dead note: about 38 of 127.
const MUTE_VELOCITY: f32 = 0.3;
/// Default length, in seconds, under which a soft note is a dead note: a sixteenth at 100
/// beats a minute, with room to spare for one played a little short.
const MUTE_LENGTH: f32 = 0.15;
/// Time to lose 60 dB after the initial contact, fitted to IDMT dead notes.
const GUITAR_MUTE_GRIP: f32 = 0.40;
const BASS_MUTE_GRIP: f32 = 0.58;
/// The strings of a guitar that are wound, from the lowest: the E, the A and the D.
const GUITAR_WOUND: usize = 3;
/// The ridge spacing of a guitar's wound strings, wire of about four tenths of a millimetre, and
/// of a bass's roundwounds, wrapped with heavier wire.
const GUITAR_WINDING: f32 = 4.0e-4;
const BASS_WINDING: f32 = 5.5e-4;
/// Loudness of a squeak at the hand's fastest, against a pluck's string force at full velocity.
const SQUEAK_LEVEL: f32 = 0.05;
/// The slowest and the fastest a hand leaves a note at, in metres a second, and the shortest and
/// longest it takes. A shift off a note is usually slower than a deliberate slide.
const SQUEAK_SPEED: (f32, f32) = (0.42, 1.15);
const BASS_SQUEAK_SPEED: (f32, f32) = (0.55, 1.6);
const SQUEAK_TIME: (f32, f32) = (0.08, 0.2);
/// How far, in cents, a bend must keep going one way before it is a slide rather than a bend
/// or a vibrato: a full whole-tone string bend (200 cents) stays across its fret rather than
/// dragging along the windings, while a slide spans more than two and a half semitones.
const SLIDE_FROM: f32 = 250.0;
/// Scale lengths, nut to saddle, in metres: twenty-five and a half inches, and thirty-four.
const GUITAR_SCALE: f32 = 0.648;
const BASS_SCALE: f32 = 0.864;
/// How long a slide's hand keeps moving after the last bend that moved it, as a share of the
/// time between that bend and the one before it, and the least and most that can be.
const SLIDE_HOLD: f32 = 1.5;
const SLIDE_HOLD_SPAN: (f32, f32) = (0.03, 0.12);
/// How much of a full pluck's motion is toward the board, as the velocity's share: a soft
/// stroke moves the string along the board and a hard one digs it in.
const BUZZ_TOWARD: f32 = 0.5;
/// How far down Fret Buzz takes the action at its top, as a share of the neck's own.
const BUZZ_LOWER: f32 = 0.75;

/// The harp's pedal noise, after its technique.
const P_PEDAL_NOISE: u32 = 8;
/// How hard a moved pedal knocks the base at the control's middle. Not measured: no recording
/// to hand has a pedal change in it. It puts the knock's peak about 28 dB under a
/// mezzo-forte F sharp 4's.
const PEDAL_KNOCK: f32 = 0.016;
/// How far either side of the middle the pedals of each foot are heard.
const PEDAL_PAN: f32 = 0.2;
/// The harp's hand noise, after its pedal noise.
const P_HAND_NOISE: u32 = 9;
/// How hard a hand laid on a string at full swing slaps it, at the control's middle: the
/// string meets the palm and buzzes against it for a moment. Not measured. It puts the slap of
/// a G3 stopped a fifth of a second after a forte pluck about 26 dB under the note's peak; a
/// string that has nearly died away is barely heard being stopped.
const HAND_KNOCK: f32 = 0.066;

/// Whether a note let go after `seconds` at `velocity` is a dead note: soft, and over almost as
/// soon as it began. A player who means the chk of a muted strum plays it lightly and lifts at
/// once; a soft note held for any time is a soft note.
fn is_dead_note(velocity: f32, seconds: f32, under_velocity: f32, under_length: f32) -> bool {
    velocity < under_velocity && seconds <= under_length
}

pub(super) fn descriptors(model: Model) -> Vec<ParamDescriptor> {
    let (hardness, position, decay, damping, release) = match model {
        // EGFxSet's clean attacks are bright but lose their top quickly.
        Model::ElectricGuitar => (0.42, 0.13, 9.0, 0.14, 0.1),
        Model::Bass => (0.35, 0.16, 35.0, 0.12, 0.1),
        Model::Harp => (0.12, 0.42, HARP_DECAY, 0.35, super::LET_RING),
        _ => (0.2, 0.26, 12.5, 0.5, 0.12),
    };
    let mut descriptors = vec![
        ParamDescriptor::percent(P_HARDNESS, "hardness", "Contact Hardness", hardness),
        ParamDescriptor::new(
            P_POSITION,
            "position",
            "Excitation Position",
            0.05,
            0.45,
            position,
        )
        .with_unit(ParamUnit::Percent),
        ParamDescriptor::new(
            P_DECAY,
            "decay",
            "Resonance Decay",
            0.1,
            match model {
                Model::ElectricGuitar | Model::Bass | Model::Harp => 40.0,
                _ => 20.0,
            },
            decay,
        )
        .with_unit(ParamUnit::Seconds),
        ParamDescriptor::percent(P_DAMPING, "damping", "Damping", damping),
    ];
    descriptors.push(match model {
        Model::ElectricGuitar => ParamDescriptor::new(
            P_PICKUP_POSITION,
            "pickup_position",
            "Pickup Position",
            0.02,
            0.3,
            0.16,
        )
        .with_unit(ParamUnit::Percent),
        Model::Bass => ParamDescriptor::percent(P_BODY, "body", "Body Resonance", 0.0),
        _ => ParamDescriptor::percent(P_BODY, "body", "Body Resonance", 1.0),
    });
    // A harp's notes are left to ring; a hand laid back on the strings stops them slowly, and
    // at the top of its travel the control leaves them alone.
    let longest_release = if model == Model::Harp {
        super::LET_RING
    } else {
        3.0
    };
    descriptors.push(
        ParamDescriptor::new(
            P_RELEASE,
            "release",
            "Release",
            0.01,
            longest_release,
            release,
        )
        .with_unit(ParamUnit::Seconds),
    );
    match model {
        Model::ElectricGuitar => {
            descriptors.push(
                ParamDescriptor::new(P_TONE, "tone", "Pickup Resonance", 800.0, 12_000.0, 3_200.0)
                    .with_unit(ParamUnit::Hertz),
            );
            descriptors.push(ParamDescriptor::new(
                P_PICKUP_Q, "pickup_q", "Pickup Q", 0.5, 2.5, 1.6,
            ));
            descriptors.push(
                ParamDescriptor::new(
                    P_DECAY_RATIO,
                    "decay_ratio",
                    "Decay per Octave",
                    0.2,
                    1.5,
                    0.6,
                )
                .with_unit(ParamUnit::Ratio),
            );
        }
        Model::Bass => {
            descriptors.push(
                ParamDescriptor::new(P_TONE, "tone", "Pickup Resonance", 400.0, 8_000.0, 2_400.0)
                    .with_unit(ParamUnit::Hertz),
            );
            descriptors.push(
                ParamDescriptor::new(
                    technique_param(model),
                    "technique",
                    "Technique",
                    0.0,
                    4.0,
                    0.0,
                )
                .with_choices(Technique::CHOICES)
                .with_description(
                    "Playing technique: Pluck, Slap (thumb low, pop high), Thumb, Pop, or Harmonics.",
                ),
            );
        }
        _ => descriptors.push(ParamDescriptor::percent(
            P_PICKUP,
            "pickup",
            "Pickup blend",
            0.0,
        )),
    }
    if model != Model::Bass {
        descriptors.push(
            ParamDescriptor::new(
                technique_param(model),
                "technique",
                "Technique",
                0.0,
                1.0,
                0.0,
            )
            .with_choices(TECHNIQUES)
            .with_description("Playing technique such as normal pluck or harmonics."),
        );
    }
    if model == Model::Harp {
        descriptors.push(ParamDescriptor::percent(
            P_PEDAL_NOISE,
            "pedal_noise",
            "Pedal Noise",
            0.5,
        ));
        descriptors.push(ParamDescriptor::percent(
            P_HAND_NOISE,
            "hand_noise",
            "Hand Noise",
            0.5,
        ));
    }
    if has_fretting_hand(model) {
        descriptors.push(
            ParamDescriptor::percent(
                finger_noise_param(model),
                "finger_noise",
                "Finger Noise",
                FINGER_NOISE,
            )
            .with_description("Fretboard slide and string squeak level. Lower to 0 under high-gain guitar amps so squeaks do not overpower the tone."),
        );
        descriptors.push(
            ParamDescriptor::percent(
                mute_velocity_param(model),
                "mute_velocity",
                "Mute Velocity",
                MUTE_VELOCITY,
            )
            .with_description("Velocity threshold below which short notes sound as muted dead notes (cutting scratches)."),
        );
        descriptors.push(
            ParamDescriptor::new(
                mute_length_param(model),
                "mute_length",
                "Mute Length",
                0.0,
                0.5,
                MUTE_LENGTH,
            )
            .with_unit(ParamUnit::Seconds)
            .with_description(
                "Maximum duration in seconds for a soft note to trigger a muted dead-note sound.",
            ),
        );
        descriptors.push(ParamDescriptor::percent(
            fret_buzz_param(model),
            "fret_buzz",
            "Fret Buzz",
            0.0,
        ));
    }
    descriptors
}

/// Whether the fretting hand is heard: on the guitars and the bass. A harp has no frets to stop
/// a string on.
const fn has_fretting_hand(model: Model) -> bool {
    matches!(model, Model::Guitar | Model::ElectricGuitar | Model::Bass)
}

#[derive(Clone, Copy, Debug, Default)]
struct Settings {
    hardness: f32,
    position: f32,
    decay: f32,
    damping: f32,
    /// Share of the sound that comes off a body rather than a magnet.
    body: f32,
    release: f32,
    /// The acoustic guitar's saddle pickup, heard instead of its body.
    saddle: f32,
    pickup_position: f32,
    coil_spacing: f32,
    palm: f32,
    palm_velocity: f32,
    string_spread: f32,
    tone: f32,
    pickup_q: f32,
    decay_ratio: f32,
    /// How the instrument is played. A guitar's choice is between the first and the last.
    technique: Technique,
    /// Share of the notes let go off a fretted wound string that squeak.
    finger_noise: f32,
    /// The velocity and the length in seconds under which a note is a dead note.
    mute_velocity: f32,
    mute_length: f32,
    /// How far down the action is: zero leaves a plucked string clear of its frets.
    fret_buzz: f32,
    /// How hard the harp's pedals knock as they move, and a hand stopping a string slaps it,
    /// against a pluck's force.
    pedal_knock: f32,
    hand_knock: f32,
}

/// What differs between the three instruments and is not a control.
struct Build {
    strings: &'static [u8],
    /// Inharmonicity of each open string.
    stiffness: &'static [f32],
    /// Pitch at which the decay control is the fundamental's decay time.
    reference: f32,
    /// Exponent by which higher notes decay faster: the terminations see more of them.
    ///
    /// None on the bass. Open or stopped at the third fret, a recorded bass's fundamental
    /// loses about 2 dB a second on every string from the E to the G: a heavier string
    /// meets its bridge less often and gives it more each time.
    tracking: f32,
    /// Exponent by which a stopped string decays faster than the same string open, as a
    /// power of how much shorter it sounds: the fingertip that stops it takes what a nut
    /// does not, and the wave meets it more often.
    ///
    /// The recorded basses' fundamentals lose 2.3 dB a second open, 3.2 at the fifth fret
    /// and 4.1 at the twelfth, where the string sounds at half its length.
    stopped: f32,
    /// Cents a full pluck pulls the string sharp before it settles.
    ///
    /// A recorded bass's note is 0.7 cents sharper over its first half second than two
    /// seconds on, and no more than 1.4 on its lowest string. A string that rings for as
    /// long as a bass's does carries whatever it is given for as long.
    glide: f32,
    /// Factors on the material's two loss factors, for internal friction and for bending. A
    /// wound string is deader than a plain one in its friction, where its windings rub, and
    /// livelier in its bending, which only its thin core does.
    ///
    /// The bass's are read off three recorded electric basses played finger-style, sixty
    /// notes left to ring: over the four strings their partials fall at about 4 dB a second
    /// under 250 Hz, at 11 to 33 between 500 Hz and 1 kHz and at 19 to 40 between 1 and
    /// 2 kHz. One factor for both losses could not do that: with the bending a low string's
    /// high partials do, the E string lost 74 dB a second between 1 and 2 kHz where the
    /// recorded ones lose 30.
    wound: (f32, f32),
    /// Loudness of one pluck before the instrument's own normalisation.
    drive: f32,
    /// How much sooner a fast string leaves the finger than a slow one: the power of how many
    /// times faster the wave runs on a string than on the lowest by which its pluck's corner
    /// is higher, at a pluck of middling force, and what a whole unit of velocity adds to
    /// that power.
    ///
    /// A finger lets a string go over a time, and a light, taut string is away from under it
    /// sooner than a heavy one; a hard pluck snaps it off a nail where a soft one rolls it off
    /// the flesh beside it. The guitar's two numbers are measured on a recorded classical
    /// guitar. Its sixth string holds what one corner for every string gives it, at every
    /// dynamic; its first, whose wave runs four times as fast, held 15 dB more than that
    /// above its eighth partial played softly, 22 dB at a middling pluck and 34 dB played
    /// hard, and is within 10 dB of what these two numbers give it at all three.
    ///
    /// The electric guitar's power is fitted with its other controls on a recorded
    /// Stratocaster's clean notes, 48 of them, and read on 46 more at other pitches: with the
    /// power free the fit lands on 1.3 and a soft pick, without it on the hardest pick there
    /// is, and the error on the held-out notes is 5% lower with it. Those notes were played
    /// at one dynamic, so nothing is said of what a harder stroke adds. The bass keeps one
    /// corner for every string: its recordings could not tell a law from the combs its
    /// pickups hear.
    snap: (f32, f32),
    /// How fast a dead note's fretting finger stops the string: the time every partial takes
    /// to lose sixty decibels once it lies on it. A finger is not a damper and stops the low
    /// partials a little less quickly than the high ones.
    mute_grip: f32,
    /// How many of the strings, from the lowest, are wound, and the spacing of the ridges their
    /// winding makes: the diameter of the wire wrapped round the core, in metres.
    wound_strings: usize,
    winding: f32,
    /// The length from the nut to the saddle, in metres, along which a sliding hand moves.
    scale: f32,
}

impl Build {
    fn of(model: Model) -> Self {
        match model {
            Model::ElectricGuitar => Self {
                strings: &GUITAR_STRINGS,
                // A plain third string is the stiffest on the instrument.
                stiffness: &[5.0e-5, 3.5e-5, 2.5e-5, 1.1e-4, 6.0e-5, 3.0e-5],
                reference: 64.0,
                tracking: 0.0,
                stopped: 0.0,
                glide: 9.0,
                wound: (1.0, 1.0),
                drive: 1.0,
                snap: (1.4, 0.0),
                mute_grip: GUITAR_MUTE_GRIP,
                wound_strings: GUITAR_WOUND,
                winding: GUITAR_WINDING,
                scale: GUITAR_SCALE,
            },
            // Gut and nylon over a long soundboard: no frets, a string for every note, and the
            // higher ones dying faster, as a shorter string meets its ends more often.
            Model::Harp => Self {
                strings: &HARP_STRINGS,
                stiffness: &HARP_STIFFNESS,
                reference: 48.0,
                tracking: HARP_TRACKING,
                stopped: 0.0,
                glide: 3.0,
                wound: (1.0, 1.0),
                drive: 1.0,
                snap: (0.9, 1.5),
                mute_grip: GUITAR_MUTE_GRIP,
                wound_strings: 0,
                winding: GUITAR_WINDING,
                scale: GUITAR_SCALE,
            },
            Model::Bass => Self {
                strings: &BASS_STRINGS,
                stiffness: &[9.0e-5, 7.0e-5, 5.0e-5, 4.0e-5],
                reference: 40.0,
                tracking: 0.0,
                stopped: 1.0,
                glide: 2.0,
                wound: (5.5, 0.66),
                drive: 1.0,
                snap: (0.0, 0.0),
                mute_grip: BASS_MUTE_GRIP,
                wound_strings: BASS_STRINGS.len(),
                winding: BASS_WINDING,
                scale: BASS_SCALE,
            },
            _ => Self {
                strings: &GUITAR_STRINGS,
                stiffness: &[4.5e-5, 3.5e-5, 3.0e-5, 2.5e-5, 5.0e-5, 3.0e-5],
                reference: 55.0,
                tracking: 0.45,
                stopped: 0.0,
                glide: 5.0,
                wound: (1.0, 1.0),
                drive: 1.0,
                snap: (1.175, 2.25),
                mute_grip: GUITAR_MUTE_GRIP,
                wound_strings: GUITAR_WOUND,
                winding: GUITAR_WINDING,
                scale: GUITAR_SCALE,
            },
        }
    }
}

/// Short band-limited contact burst of a pick or fingertip brushing the string on release,
/// plus the soft mute touch when a fretting finger chokes a dead note.
#[derive(Clone, Copy, Debug, Default)]
struct PickTransient {
    level: f32,
    decay: f32,
    hp_pole: f32,
    lp_pole: f32,
    hp_state: f32,
    hp_prev: f32,
    lp_state: f32,
    noise: u32,
}

impl PickTransient {
    fn trigger(
        &mut self,
        level: f32,
        seconds: f32,
        low_hz: f32,
        high_hz: f32,
        seed: u32,
        rate: f32,
    ) {
        if level <= 0.0 || rate <= 0.0 {
            *self = Self::default();
            return;
        }
        let tau = std::f32::consts::TAU;
        *self = Self {
            level,
            decay: (-6.9 / (seconds.max(0.000_5) * rate)).exp(),
            hp_pole: (-tau * low_hz.min(rate * 0.4) / rate).exp(),
            lp_pole: (-tau * high_hz.min(rate * 0.45) / rate).exp(),
            hp_state: 0.0,
            hp_prev: 0.0,
            lp_state: 0.0,
            noise: seed.wrapping_mul(0x9E37_79B9) | 1,
        };
    }

    fn reset(&mut self) {
        *self = Self::default();
    }

    #[inline]
    fn next(&mut self) -> f32 {
        if self.level < 1.0e-7 {
            self.level = 0.0;
            return 0.0;
        }
        self.noise ^= self.noise << 13;
        self.noise ^= self.noise >> 17;
        self.noise ^= self.noise << 5;
        let white = self.noise as f32 / u32::MAX as f32 * 2.0 - 1.0;
        let hp = self.hp_pole * (self.hp_state + white - self.hp_prev);
        self.hp_prev = white;
        self.hp_state = hp;
        self.lp_state += (1.0 - self.lp_pole) * (hp - self.lp_state);
        let out = self.lp_state * self.level;
        self.level *= self.decay;
        out
    }
}

#[derive(Clone, Debug, Default)]
struct Voice {
    rotors: Rotors,
    /// Frequency and decay rate of every phasor, from which a bend or a finger works out its
    /// pole.
    hz: Vec<f32>,
    nepers: Vec<f32>,
    count: usize,
    /// Partials of the plane across the soundboard.
    partials: usize,
    /// Partials that also move along it.
    paired: usize,
    pitch: f32,
    velocity: f32,
    palm_enabled: bool,
    strum_leader: bool,
    tuning_offset: f32,
    fundamental: f32,
    stiffness: f32,
    /// Sounding length as a fraction of the open string's.
    fret: f32,
    contact: f32,
    sounding: bool,
    held: bool,
    pan: f32,
    pan_now: f32,
    /// Phase of the finger letting go, from zero to one.
    attack: f32,
    attack_step: f32,
    /// The steady push the string had on the bridge while it was held aside, and how much of
    /// it the finger had let go of by the last sample, from none to all.
    preload: f32,
    released: f32,
    declick: Declick,
    mute: Mute,
    last: f32,
    /// How much is moving now and how much was at the pluck.
    moving: f32,
    plucked: f32,
    /// Energy of the lowest partials at the pluck, against which the pitch glide is measured.
    energy: f32,
    glide: f32,
    /// Cents the phasors are currently tuned away from the note.
    tuned: f32,
    /// The string the note is fretted on, while the finger holds it there.
    string: Option<usize>,
    /// The thumb and the frets of a slapped note.
    slap: Slap,
    /// Control ticks a harmonic's touching finger has still to stay on the string, and
    /// whether it has just come off.
    touching: u32,
    lift: bool,
    /// The string the note is played on, counted from the lowest, and the note's seed.
    course: usize,
    seed: u32,
    /// Whether the note was played as a harmonic, with a finger only touching the string.
    harmonic: bool,
    /// Samples since the note was plucked, counted on the control clock.
    age: u32,
    /// Whether the fretting finger has relaxed onto the string and is stopping it.
    choked: bool,
    /// Fraction still moving freely as the fingertip settles onto the string.
    free: f32,
    contact_pole: f32,
    /// Brief pick/fingertip contact transient at the pluck or dead-note mute.
    pick: PickTransient,
}

impl Voice {
    /// Index of partial `n` (from zero) in the plane across the soundboard.
    fn across(&self, n: usize) -> usize {
        if n < self.paired {
            2 * n
        } else {
            self.paired + n
        }
    }

    /// Energy of the lowest few partials, which is what stretches the string.
    fn low_energy(&self) -> f32 {
        (0..self.partials.min(6))
            .map(|n| {
                let (re, im) = self.rotors.at(self.across(n));
                re * re + im * im
            })
            .sum()
    }

    /// Recomputes every pole for a pitch `cents` away from the note.
    fn retune(&mut self, cents: f32, rate: f32) {
        let factor = ((cents + self.tuning_offset) / 1200.0).exp2();
        for index in 0..self.count {
            let (Some(hz), Some(nepers)) = (self.hz.get(index), self.nepers.get(index)) else {
                break;
            };
            let hz = hz * factor;
            if hz >= rate * 0.49 {
                // Bent out of the band: stopped rather than folded back into it.
                self.rotors.turn(index, 0.0, 0.0);
                continue;
            }
            let (cosine, sine) = pole(hz, *nepers, rate);
            self.rotors.turn(index, cosine, sine);
        }
        self.tuned = cents;
    }
}

/// The three plucked instruments.
pub(super) struct Plucked {
    model: Model,
    build: Build,
    rate: f32,
    settings: Settings,
    performance: Performance,
    voices: Vec<Voice>,
    body: Radiator,
    /// The push the strings let go of have taken off the bridge.
    preload: Preload,
    /// The acoustic guitar's strings that are not being played.
    open: OpenStrings,
    /// The pickup's coil and cable: a resonant low-pass, on the mid and the side signal.
    electronics: [Biquad; 2],
    pan_step: f32,
    /// The fretting hand sliding off a wound string. There is one hand, so one slide at a time.
    squeak: Squeak,
    /// The same hand sliding a held note along one, and the bends that say how it moves.
    drag: Drag,
    slide: Slide,
    /// The harp's pedals, and the knocks of the ones that move.
    pedals: Pedals,
    keys: Keywork,
    /// The harp's hands laid on strings to stop them.
    hands: Keywork,
}

/// The bends heard so far, read as a hand that may be sliding along the neck.
#[derive(Clone, Copy, Debug, Default)]
struct Slide {
    /// The bend last heard, in cents, and where the run of bends going one way began.
    last: f32,
    from: f32,
    rising: bool,
    /// How many bends that run is, and control ticks since the last of them.
    steps: u32,
    idle: u32,
    /// Seconds the hand goes on moving after the last bend.
    hold: f32,
}

impl Plucked {
    pub(super) fn new(model: Model) -> Self {
        Self {
            model,
            build: Build::of(model),
            rate: 48_000.0,
            settings: Settings::default(),
            performance: Performance::default(),
            voices: Vec::new(),
            body: Radiator::default(),
            preload: Preload::default(),
            open: OpenStrings::default(),
            electronics: Default::default(),
            pan_step: 1.0,
            squeak: Squeak::default(),
            drag: Drag::default(),
            slide: Slide::default(),
            pedals: Pedals::default(),
            keys: Keywork::default(),
            hands: Keywork::default(),
        }
    }

    /// A harp noise control read as a level: `full` at its middle, four times that at its top,
    /// in proportion to its square so that the bottom of the travel is fine. Nothing on the
    /// other models.
    fn harp_noise(&self, params: &ParamBank, param: u32, full: f32) -> f32 {
        if self.model != Model::Harp {
            return 0.0;
        }
        let control = 2.0 * params.at(param);
        full * control * control
    }

    fn is_electric(&self) -> bool {
        self.model == Model::ElectricGuitar
    }

    /// Share of the sound taken from the bridge and given to a body.
    fn acoustic(&self) -> f32 {
        if self.is_electric() {
            0.0
        } else {
            self.settings.body
        }
    }

    /// Whether a magnet is heard at all.
    fn magnetic(&self) -> f32 {
        match self.model {
            Model::ElectricGuitar => 1.0,
            Model::Bass => 1.0 - self.settings.body,
            _ => 0.0,
        }
    }

    /// The fundamental's decay rate for a note at `pitch`, in nepers per second.
    fn fundamental_rate(&self, pitch: f32) -> f32 {
        let settings = &self.settings;
        let seconds = if self.is_electric() {
            (f64::from(settings.decay)
                * f64::from(settings.decay_ratio).powf((f64::from(pitch) - 64.0) / 12.0))
            .clamp(0.1, 40.0) as f32
        } else {
            settings.decay
        };
        let register = hertz(pitch) / hertz(self.build.reference);
        let stopped = fretted(pitch, self.build.strings).1;
        decay_rate(seconds)
            * (1.0 + 3.0 * settings.damping)
            * register.powf(self.build.tracking)
            * stopped.powf(dial(dials::PLUCK_STOPPED, self.build.stopped))
    }

    /// Works out the decay rate of every phasor of `voice` from the controls as they stand.
    fn losses(&self, index: usize) -> Losses {
        let voice = &self.voices[index];
        let (friction, bending) = material(self.settings.damping);
        Losses::tuned(
            self.fundamental_rate(voice.pitch),
            voice.fundamental,
            voice.stiffness,
            friction * self.build.wound.0,
            bending * self.build.wound.1,
        )
    }

    fn set_rates(&mut self, index: usize) {
        let losses = self.losses(index);
        let (acoustic, magnetic) = (self.acoustic(), self.magnetic());
        let spec = self.body_spec();
        let scale = self.body_scale();
        let release = self.settings.release;
        let lets_ring = self.model == Model::Harp && release >= super::LET_RING;
        let palm_at = self.palm_at();
        let mute_grip = decay_rate(self.build.mute_grip);
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        let floor = if voice.palm_enabled {
            self.settings.palm
        } else {
            0.0
        };
        let palm = self.performance.palm().max(floor);
        // The palm stays at the saddle while the fretting hand shortens the string, so it lies
        // further along the sounding one. Above the middle strings, cap the frequency scaling so
        // upper notes keep a tight muted thump instead of collapsing into a pure sine.
        let fretted = has_fretting_hand(self.model);
        let pressure = if fretted { palm } else { 1.0 };
        let palm_at = (palm_at * (1.0 + pressure * (voice.fret.sqrt() - 1.0))).min(0.38);
        let palm_hz = if voice.fundamental > 180.0 {
            180.0 + (voice.fundamental - 180.0) * 0.35
        } else {
            voice.fundamental
        };
        // With light pressure the palm yields more readily at higher
        // frequencies. At full pressure it acts as a fixed stop.
        let effective_hz = if fretted && palm > 0.0 && palm < 1.0 {
            let open_hz = if self.model == Model::Bass {
                hertz(28.0)
            } else {
                hertz(40.0)
            };
            open_hz + palm * palm * (palm_hz - open_hz)
        } else {
            palm_hz
        };
        let gripped = palm_pressure(self.model, palm) * PALM_GRIP * effective_hz;
        let palm_width = palm_at * (0.35 + 0.45 * palm);
        // A light touch misses the exact node by a millimetre or two.
        let node = if fretted {
            0.5 + 0.006 * (seeded(voice.seed, 150) - 0.5)
        } else {
            0.5
        };
        for n in 0..voice.partials {
            let order = (n + 1) as f32;
            let across = voice.across(n);
            let Some(hz) = voice.hz.get(across).copied() else {
                break;
            };
            let base_nepers = losses.rate(hz, voice.stiffness * order * order);
            let mut hand_nepers = 0.0;
            if !voice.held && !lets_ring && !voice.choked {
                // A finger laid on the string takes the top first.
                hand_nepers += decay_rate(release) * (1.0 + n as f32 / 6.0);
            }
            if gripped > 0.0 {
                hand_nepers += gripped
                    * if fretted {
                        touched(order, palm_at, palm_width)
                    } else {
                        (PI * order * palm_at).sin().powi(2)
                    };
            }
            if voice.touching > 0 {
                // The fingertip takes a few cycles to arrest the lower
                // octave. Some energy also leaves the ringing modes while
                // skin is in contact, before the hand lifts.
                let motion = touched(order, node, TOUCH_WIDTH);
                let grip = match (self.model, n) {
                    (Model::Bass, 0) => 98.0,
                    (Model::Guitar | Model::ElectricGuitar, 0) => 150.0,
                    _ => decay_rate(TOUCH_GRIP),
                };
                hand_nepers += grip * motion + if fretted { 4.0 } else { 0.0 };
            }
            if voice.choked {
                hand_nepers += mute_grip
                    * (0.65
                        + 0.7 * touched(order, 0.32 + 0.12 * seeded(voice.seed, 151), 0.1)
                        + 0.12 * n as f32);
            }
            let solid_split = if n < voice.paired {
                magnetic * (1.0 - acoustic)
            } else {
                0.0
            };
            if n < voice.paired
                && let Some(slot) = voice.nepers.get_mut(across + 1)
            {
                *slot = base_nepers * (1.0 - 0.22 * solid_split) + hand_nepers;
            }
            // The plane that drives the bridge (or aligns closer to nut/saddle drain on a solid
            // body) decays faster, leaving the orthogonal plane to sustain the two-stage tail
            // while still obeying palm-mute, release, and dead-note hand damping identically.
            let drained = base_nepers * (1.0 + 0.22 * solid_split)
                + hand_nepers
                + acoustic * 0.006 * voice.fundamental * spec.conductance(hz, scale);
            if let Some(slot) = voice.nepers.get_mut(across) {
                *slot = drained;
            }
        }
    }

    /// Where a palm mute lies on an open string of this instrument.
    fn palm_at(&self) -> f32 {
        if self.model == Model::Bass {
            BASS_PALM_AT
        } else {
            PALM_AT
        }
    }

    fn body_spec(&self) -> &'static body::BodySpec {
        if self.model == Model::Bass {
            &body::CONTRABASS
        } else {
            &body::GUITAR
        }
    }

    /// Whether the unplayed strings ring: an acoustic guitar's six open strings, or a concert
    /// harp's lower two diatonic octaves sharing the long soundboard.
    fn has_open_strings(&self) -> bool {
        matches!(self.model, Model::Guitar | Model::Harp)
    }

    /// Open-string slot matching a sounding `pitch` when played directly on that course.
    fn open_slot(&self, pitch: f32, fretted_course: usize) -> Option<usize> {
        match self.model {
            Model::Guitar => Some(fretted_course),
            Model::Harp => {
                let key = pitch.round() as i32;
                (0..14).find(|&slot| {
                    let octave_c = 36 + ((slot / 7) as u8) * 12;
                    i32::from(self.pedals.tuned_pitch(octave_c, slot % 7)) == key
                })
            }
            _ => None,
        }
    }

    /// Tunes the open strings to the controls: they lose what a sounding string of their
    /// pitch loses, and take from the bridge what the bridge takes from them.
    fn tune_open_strings(&mut self) {
        if !self.has_open_strings() {
            return;
        }
        let acoustic = self.acoustic() * (1.0 - self.settings.saddle);
        let spec = self.body_spec();
        let scale = self.body_scale();
        // A palm across the strings mutes the ones not played as well.
        let moves = (PI * self.palm_at()).sin();
        let gripped =
            palm_pressure(self.model, self.performance.palm()) * PALM_GRIP * moves * moves;
        let coupling = if self.model == Model::Harp {
            OPEN_COUPLING * 0.16
        } else {
            OPEN_COUPLING
        };
        if self.model == Model::Harp {
            for slot in 0..14 {
                let octave_c = 36 + ((slot / 7) as u8) * 12;
                let pitch = f32::from(self.pedals.tuned_pitch(octave_c, slot % 7));
                let hz = hertz(pitch);
                let drained = 0.006 * hz * spec.conductance(hz, scale);
                let nepers =
                    self.fundamental_rate(pitch) + self.acoustic() * drained + gripped * hz;
                let takes = coupling * acoustic * (0.25 + spec.conductance(hz, scale));
                self.open.tune(slot, hz, nepers, takes, self.rate);
            }
            return;
        }
        for (index, pitch) in self.build.strings.iter().enumerate() {
            let pitch = f32::from(*pitch);
            let hz = hertz(pitch);
            let drained = 0.006 * hz * spec.conductance(hz, scale);
            let nepers = self.fundamental_rate(pitch) + self.acoustic() * drained + gripped * hz;
            let takes = coupling * acoustic * (0.25 + spec.conductance(hz, scale));
            self.open.tune(index, hz, nepers, takes, self.rate);
        }
    }

    /// Lifts the finger of voice `index` off its string, which is then free to ring.
    fn leave_string(&mut self, index: usize) {
        if let Some(string) = self
            .voices
            .get_mut(index)
            .and_then(|voice| voice.string.take())
            && let Some(open) = self.open.strings.get_mut(string)
        {
            open.busy = open.busy.saturating_sub(1);
        }
    }

    fn body_scale(&self) -> f32 {
        match self.model {
            // A harp's soundboard is as long as its longest strings, and rings lower.
            Model::Harp => 0.6,
            _ => 1.0,
        }
    }

    fn bend_cents(&self) -> f32 {
        self.performance.bend * 100.0
    }

    /// A fretting-hand control's value, or nothing on an instrument without one.
    fn fretting(&self, params: &ParamBank, param: u32) -> f32 {
        if has_fretting_hand(self.model) {
            params.at(param)
        } else {
            0.0
        }
    }

    /// The finger that held voice `index` leaves its string. Off a fretted wound string, and
    /// not as a dead note's finger that stays on it, it may slide off and squeak: as often as
    /// the Finger Noise control says, and only if the hand is not already sliding.
    fn slide_off(&mut self, index: usize) {
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        let fretted = voice.fret > 1.03;
        let wound = voice.course < self.build.wound_strings;
        if voice.choked || voice.harmonic || !fretted || !wound || self.squeak.is_sounding() {
            return;
        }
        let seed = voice.seed;
        if seeded(seed, 40) >= self.settings.finger_noise {
            return;
        }
        let between = |(low, high): (f32, f32), draw: f32| low + (high - low) * draw;
        let range = if self.model == Model::Bass {
            BASS_SQUEAK_SPEED
        } else {
            SQUEAK_SPEED
        };
        let speed = between(range, seeded(seed, 41));
        let seconds = between(SQUEAK_TIME, seeded(seed, 42));
        let level = SQUEAK_LEVEL * (0.5 + 0.5 * seeded(seed, 43));
        let winding = self.build.winding;
        self.squeak
            .begin(speed, winding, seconds, level, voice.pan, seed, self.rate);
    }

    /// Hears a new bend as the hand it may be. A run of bends that keeps going one way for more
    /// than [`SLIDE_FROM`] is a held note slid along its string, and a fretted wound string under
    /// it is dragged: at the speed the bend moves the finger along the neck, which is slower
    /// the further up it is. One bend alone is a jump, not a slide, however far it goes.
    fn follow_slide(&mut self) {
        let cents = self.bend_cents();
        let slide = &mut self.slide;
        let moved = cents - slide.last;
        let seconds = (slide.idle.max(1) as usize * TICK) as f32 / self.rate;
        let rising = moved > 0.0;
        if rising != slide.rising || slide.steps == 0 {
            slide.from = slide.last;
            slide.rising = rising;
            slide.steps = 0;
        }
        slide.steps += 1;
        slide.last = cents;
        slide.idle = 0;
        slide.hold = (SLIDE_HOLD * seconds).clamp(SLIDE_HOLD_SPAN.0, SLIDE_HOLD_SPAN.1);
        let sliding = slide.steps >= 2 && (cents - slide.from).abs() >= SLIDE_FROM;
        let wound = self.build.wound_strings;
        let hand = self.voices.iter().find(|voice| {
            voice.held
                && voice.sounding
                && !voice.harmonic
                && !voice.choked
                && voice.fret > 1.03
                && voice.course < wound
        });
        let (Some(voice), true) = (hand, sliding && self.settings.finger_noise > 0.0) else {
            self.drag.ease();
            return;
        };
        // The finger is a fraction 2^(-s/12) of the scale from the saddle, s semitones over the
        // open string; how fast that changes is how fast the hand moves.
        let semitones = 12.0 * voice.fret.log2() + cents / 100.0;
        let speed = self.build.scale * std::f32::consts::LN_2 / 1200.0
            * (-semitones / 12.0).exp2()
            * moved.abs()
            / seconds;
        let level = SQUEAK_LEVEL * (speed / 1.6).min(1.0);
        let (pan, seed, rate) = (voice.pan, voice.seed, self.rate);
        self.drag
            .steer(speed, self.build.winding, level, pan, seed, rate);
    }
}

impl Engine for Plucked {
    fn prepare(&mut self, rate: f32, voices: usize) {
        self.rate = rate;
        self.voices = (0..voices)
            .map(|_| {
                let mut voice = Voice::default();
                voice.rotors.prepare(ROTORS);
                voice.hz = vec![0.0; ROTORS];
                voice.nepers = vec![0.0; ROTORS];
                if has_fretting_hand(self.model) {
                    voice.slap.prepare(ROTORS);
                }
                voice
            })
            .collect();
        if !self.is_electric() {
            self.body.prepare(self.body_spec(), self.body_scale(), rate);
        }
        // Only the guitar's body has a recording to say what it makes of a step.
        let thump = if self.model == Model::Guitar {
            GUITAR_THUMP
        } else {
            1.0
        };
        self.preload.prepare(rate, thump);
        if self.has_open_strings() {
            const HARP_SYMPATHETIC_LOWEST: [u8; 14] =
                [35, 37, 39, 40, 42, 44, 46, 47, 49, 51, 52, 54, 56, 58];
            let open_pitches: &[u8] = if self.model == Model::Harp {
                &HARP_SYMPATHETIC_LOWEST
            } else {
                self.build.strings
            };
            self.open.prepare(open_pitches, rate);
            self.tune_open_strings();
        }
        self.pan_step = 1.0 - (-1.0 / (0.010 * rate)).exp();
        self.keys.prepare(rate);
        self.hands.prepare(rate);
        self.reset();
    }

    fn reset(&mut self) {
        self.pedals.reset();
        self.keys.reset();
        self.hands.reset();
        for voice in &mut self.voices {
            voice.rotors.clear();
            voice.sounding = false;
            voice.held = false;
            voice.declick = Declick::default();
            voice.mute.open();
            voice.last = 0.0;
            voice.string = None;
            voice.slap.rest();
            voice.touching = 0;
            voice.lift = false;
            voice.age = 0;
            voice.choked = false;
            voice.pick.reset();
        }
        self.squeak.rest();
        self.drag.rest();
        self.slide = Slide {
            last: self.bend_cents(),
            ..Slide::default()
        };
        self.body.reset();
        self.preload.reset();
        self.open.reset();
        for filter in &mut self.electronics {
            filter.reset();
        }
    }

    fn configure(&mut self, params: &ParamBank) {
        let electric = self.is_electric();
        self.settings = Settings {
            hardness: params.at(P_HARDNESS),
            position: params.at(P_POSITION),
            decay: params.at(P_DECAY),
            damping: params.at(P_DAMPING),
            body: if electric { 0.0 } else { params.at(P_BODY) },
            release: params.at(P_RELEASE),
            saddle: if matches!(self.model, Model::Guitar | Model::Harp) {
                params.at(P_PICKUP)
            } else {
                0.0
            },
            pickup_position: match self.model {
                Model::ElectricGuitar => params.at(P_PICKUP_POSITION),
                // A bass's single pickup, a sixth of the way up the string.
                _ => 0.17,
            },
            tone: if self.model == Model::Guitar {
                0.0
            } else {
                params.at(P_TONE)
            },
            pickup_q: if electric { params.at(P_PICKUP_Q) } else { 1.2 },
            coil_spacing: if electric {
                params.at(P_COIL_SPACING)
            } else {
                0.0
            },
            palm: if electric { params.at(P_PALM) } else { 0.0 },
            palm_velocity: if electric {
                params.at(P_PALM_VELOCITY)
            } else {
                1.0
            },
            string_spread: if electric {
                params.at(P_STRING_DRIFT)
            } else {
                0.0
            },
            decay_ratio: if electric {
                params.at(P_DECAY_RATIO)
            } else {
                1.0
            },
            technique: match (self.model, params.at(technique_param(self.model))) {
                (Model::Bass, value) => Technique::from_value(value),
                (_, value) if value >= 0.5 => Technique::Harmonics,
                _ => Technique::Pluck,
            },
            finger_noise: self.fretting(params, finger_noise_param(self.model)),
            mute_velocity: self.fretting(params, mute_velocity_param(self.model)),
            mute_length: self.fretting(params, mute_length_param(self.model)),
            fret_buzz: self.fretting(params, fret_buzz_param(self.model)),
            pedal_knock: self.harp_noise(params, P_PEDAL_NOISE, PEDAL_KNOCK),
            hand_knock: self.harp_noise(params, P_HAND_NOISE, HAND_KNOCK),
        };
        if self.settings.tone > 0.0 {
            let coefficients = BiquadCoefficients::lowpass(
                f64::from(self.rate),
                self.settings.tone.min(self.rate * 0.4),
                self.settings.pickup_q,
            );
            for filter in &mut self.electronics {
                filter.set_coefficients(coefficients);
            }
        }
        self.tune_open_strings();
        // A sounding string answers its decay and damping at once; where it was plucked and
        // how hard is already in it.
        let cents = self.bend_cents();
        for index in 0..self.voices.len() {
            if !self.voices[index].sounding {
                continue;
            }
            self.set_rates(index);
            let rate = self.rate;
            let voice = &mut self.voices[index];
            let glide = voice.glide * (voice.low_energy() / voice.energy).min(1.0);
            voice.retune(cents + glide, rate);
        }
    }

    fn start(&mut self, index: usize, note: &Note, quality: Quality) {
        if self.model == Model::Harp {
            // A note whose letter's pedal is set otherwise needs a foot to move it first.
            if let Some(letter) = self.pedals.play(note.pitch) {
                let pan = if right_foot(letter) {
                    PEDAL_PAN
                } else {
                    -PEDAL_PAN
                };
                let knock = self.settings.pedal_knock;
                self.keys.strike(HARP_PEDALS, knock, pan, note.seed, 0.0);
                self.tune_open_strings();
            } else if self.pedals.is_fresh() {
                self.tune_open_strings();
            }
        }
        let (rate, settings) = (self.rate, self.settings);
        let stroke = settings.technique.stroke(note.pitch);
        // A harmonic is the octave of a string twice as long: the string an octave under
        // the note, with the finger at its middle.
        let pitch = if stroke == Stroke::Harmonic {
            note.pitch - 12.0
        } else {
            note.pitch
        };
        let fundamental = hertz(pitch);
        let (mut string, mut fret) = fretted(pitch, self.build.strings);
        let mut palm_enabled = note.velocity <= settings.palm_velocity;
        let mut strum_leader = true;
        let mut tuning_offset = 0.0;
        if self.is_electric() {
            self.squeak.damp(rate);
            if let Some(first) = self
                .voices
                .iter()
                .enumerate()
                .filter(|(i, v)| {
                    *i != index
                        && v.sounding
                        && v.held
                        && v.strum_leader
                        && v.age as f32 <= 0.03 * rate
                })
                .max_by_key(|(_, v)| v.age)
            {
                palm_enabled = first.1.palm_enabled;
                strum_leader = false;
            }
            // Keep a chord on separate playable strings when possible. A
            // delayed pick on an occupied low string ends the previous note.
            let mut occupied = [false; GUITAR_STRINGS.len()];
            for (i, v) in self.voices.iter().enumerate() {
                if i != index && v.sounding && v.held {
                    occupied[v.course] = true;
                }
            }
            if occupied[string]
                && let Some(free) = (0..string)
                    .rev()
                    .find(|&s| !occupied[s] && pitch - f32::from(GUITAR_STRINGS[s]) <= 24.0)
            {
                (string, fret) = fretted(pitch, &GUITAR_STRINGS[..=free]);
            }
            tuning_offset = settings.string_spread * [-1.0, 0.55, -0.3, 0.85, -0.65, 0.0][string];
            for i in 0..self.voices.len() {
                let v = &self.voices[i];
                if i != index
                    && v.sounding
                    && v.course == string
                    && (!v.held || v.age as f32 > 0.03 * rate)
                {
                    self.silence(i);
                }
            }
        }
        let stiffness =
            (self.build.stiffness.get(string).copied().unwrap_or(4.0e-5) * fret * fret).min(5.0e-3);
        // The plucking hand stays mostly over the soundhole/pickups while the fretting hand
        // shortens the string, shifting slightly toward the bridge on high frets so notes above
        // the twelfth fret do not clamp onto the string's midpoint (0.5), which nulls every even
        // partial.
        let wobble = 1.0 + 0.08 * (seeded(note.seed, 0) - 0.5);
        let contact = match note.touch {
            Some(at) => touch_position(at),
            None => (settings.position * fret.sqrt() * wobble).clamp(0.02, 0.43),
        };
        let pickup = (settings.pickup_position * fret).clamp(0.02, 0.9);
        // Two coils sample the string on either side of the pickup centre.
        // Average their signed velocities using sin(a ± b), with a 648 mm scale.
        let half_gap = (settings.coil_spacing * fret / (2.0 * 648.0)).min(1.0 - pickup);
        // The pad rolls off a lightly plucked bass string. IDMT's thumb
        // strikes and pops do not benefit from the same softer release.
        let softness = if self.model == Model::Bass
            && matches!(stroke, Stroke::Pluck | Stroke::Harmonic)
            && settings.body <= 0.25
        {
            0.95
        } else {
            0.45
        };
        let hardness =
            self.performance.hardness(settings.hardness) * (1.0 - softness * (1.0 - note.velocity));
        // A string that snaps off a hooked finger leaves it faster than one a fingertip
        // rolls off: a pop is let go as the harder half of the plucks are.
        let corner = match stroke {
            Stroke::Pop => 500.0 * 24.0_f32.powf(0.5 + 0.5 * hardness),
            _ => 500.0 * 24.0_f32.powf(hardness),
        };
        // A fast string is gone from under the finger sooner than a slow one, and the more
        // so the harder it is plucked.
        let (snap, harder) = self.build.snap;
        let open = self.build.strings.get(string).copied();
        let lowest = self.build.strings.first().copied();
        // Small changes in the release angle vary the edge of repeated attacks.
        let corner = if has_fretting_hand(self.model) && stroke == Stroke::Pluck {
            // Iowa's low E has a sharper release than the register law
            // predicts. Applying that correction to the D string overshoots.
            let edge = if self.model == Model::Guitar && string == 0 {
                1.28
            } else {
                1.0
            };
            edge * corner * (1.0 + 0.18 * (seeded(note.seed, 152) - 0.5))
        } else {
            corner
        };
        let corner = match (open, lowest) {
            (Some(open), Some(lowest)) => {
                let faster = hertz(f32::from(open)) / hertz(f32::from(lowest));
                let power = dial(dials::PLUCK_SNAP, snap)
                    + dial(dials::PLUCK_HARDER, harder) * (note.velocity - SNAP_AT);
                corner * faster.powf(power.max(0.0))
            }
            _ => corner,
        };
        let budget = match quality {
            Quality::Draft => 40,
            Quality::Standard => 96,
            Quality::High => PARTIALS,
        };
        let limit = (rate * 0.45).min(18_000.0);
        let (acoustic, magnetic) = (self.acoustic(), self.magnetic());
        let glide = self.build.glide * note.velocity * note.velocity;
        // A note the box favours is plucked a little more gently, and one it refuses a
        // little harder: what a player's hand learns of an instrument. It is the note heard
        // that the hand learns, and a harmonic is heard an octave over its string.
        let evened = if acoustic > 0.0 {
            self.body
                .favour(hertz(note.pitch))
                .powf(-EVENING * acoustic)
                .clamp(0.6, 1.5)
        } else {
            1.0
        };
        // A thumb leaves the string where it lay and gives it its speed; a popping finger
        // pulls about as hard as a plucking one, away from the board.
        let amplitude = note.velocity
            * self.build.drive
            * evened
            * match stroke {
                Stroke::Pluck | Stroke::Harmonic => 1.0,
                Stroke::Thumb => 0.0,
                Stroke::Pop => slap::pull(),
            };
        // The string leaves the finger or pick at an angle that excites both polarisations; a
        // slapped one is driven straight at the board.
        let dual_plane = (acoustic > 0.0 || magnetic > 0.0) && stroke == Stroke::Pluck;
        let angle = if acoustic > 0.0 && stroke == Stroke::Pluck {
            0.35 + 0.5 * seeded(note.seed, 1)
        } else if dual_plane {
            0.18 + 0.12 * seeded(note.seed, 1)
        } else {
            0.0
        };
        let split = 4.0e-4 * (1.0 + seeded(note.seed, 2));
        self.leave_string(index);
        let open_slot = self.open_slot(pitch, string);
        if let Some(slot) = open_slot
            && let Some(open) = self.open.strings.get_mut(slot)
        {
            open.busy = open.busy.saturating_add(1);
        }
        let Some(voice) = self.voices.get_mut(index) else {
            return;
        };
        voice.string = open_slot;
        voice.declick = if note.stolen {
            Declick::from(voice.last, rate)
        } else {
            Declick::default()
        };
        voice.rotors.clear();
        voice.mute.open();
        voice.pitch = pitch;
        voice.velocity = note.velocity;
        voice.palm_enabled = palm_enabled;
        voice.strum_leader = strum_leader;
        voice.tuning_offset = tuning_offset;
        voice.fundamental = fundamental;
        voice.stiffness = stiffness;
        voice.fret = fret;
        voice.contact = contact;
        voice.pan = note.pan;
        voice.pan_now = note.pan * self.performance.width;
        voice.held = true;
        voice.sounding = true;
        voice.glide = glide;
        // Nothing is let go under a thumb: the string starts from rest and is heard at once.
        voice.attack = if stroke == Stroke::Thumb { 1.0 } else { 0.0 };
        voice.released = voice.attack;
        voice.attack_step = 1.0 / ((0.000_2 + 0.002_5 * (1.0 - hardness).powi(2)) * rate).max(1.0);
        voice.touching = if stroke == Stroke::Harmonic {
            let duration = if has_fretting_hand(self.model) {
                TOUCH * (0.8 + 0.4 * seeded(note.seed, 153))
            } else {
                TOUCH
            };
            (duration * rate / TICK as f32).ceil() as u32
        } else {
            0
        };
        voice.course = string;
        voice.seed = note.seed;
        voice.harmonic = stroke == Stroke::Harmonic;
        voice.age = 0;
        voice.choked = false;
        if has_fretting_hand(self.model) && stroke == Stroke::Pluck {
            let upright = self.model == Model::Bass && settings.body > 0.25;
            let pick_gain = if upright {
                amplitude * (0.08 + 0.14 * hardness)
            } else {
                amplitude * (0.045 + 0.14 * hardness)
            };
            let seconds = if upright {
                0.010 - 0.004 * hardness
            } else {
                0.005_5 - 0.003_0 * hardness
            };
            let low_hz = if upright {
                120.0
            } else if self.model == Model::Bass {
                450.0
            } else {
                1_200.0
            };
            let high_hz = if upright {
                850.0 + 1_200.0 * hardness
            } else if self.model == Model::Bass {
                2_400.0 + 2_200.0 * hardness
            } else {
                2_800.0 + 4_500.0 * hardness
            };
            voice.pick.trigger(
                pick_gain,
                seconds,
                low_hz,
                high_hz,
                note.seed.wrapping_add(0x51C4),
                rate,
            );
        } else {
            voice.pick.reset();
        }
        voice.slap.begin(&Blow {
            stroke,
            fundamental,
            fret,
            contact,
            velocity: note.velocity,
            hardness,
            frets: slap::frets(quality == Quality::Draft),
            rate,
            neck: if self.model == Model::Bass {
                BASS_NECK
            } else {
                GUITAR_NECK
            },
            toward: match stroke {
                Stroke::Thumb | Stroke::Pop => 1.0,
                _ if settings.fret_buzz > 0.0 => BUZZ_TOWARD * note.velocity,
                _ => 0.0,
            },
            // A slap is calibrated on the bass as it is set up; the control is for plucks.
            action: match stroke {
                Stroke::Thumb | Stroke::Pop => 1.0,
                _ => 1.0 - BUZZ_LOWER * settings.fret_buzz,
            },
        });
        let mut partials = 0;
        while partials < budget
            && fundamental * partial_ratio((partials + 1) as f32, stiffness) < limit
        {
            partials += 1;
        }
        voice.partials = partials;
        voice.paired = if dual_plane || acoustic > 0.0 {
            partials.min(PAIRED)
        } else {
            0
        };
        voice.count = partials + voice.paired;
        for n in 0..partials {
            let order = (n + 1) as f32;
            let hz = fundamental * partial_ratio(order, stiffness);
            let share = amplitude * pluck_share(order, contact) * release_rolloff(hz, corner);
            let across = voice.across(n);
            // The bridge feels the string's slope, which is every partial alike; a magnet
            // feels its velocity where it sits, and so a comb.
            let magnet = magnetic * (PI * order * pickup).sin();
            let magnet = if half_gap > 0.0 {
                magnet * (PI * order * half_gap).cos()
            } else {
                magnet
            };
            voice.rotors.set(
                across,
                Rotor {
                    listen_re: magnet,
                    listen_im: acoustic.max(1.0 - magnetic),
                    ..Rotor::default()
                },
            );
            if let Some(slot) = voice.hz.get_mut(across) {
                *slot = hz;
            }
            voice.slap.partial(across, order, hz);
            if n < voice.paired {
                let jitter = 1.0 + 4.0e-5 * (seeded(note.seed, 16 + n as u32) - 0.5);
                voice.rotors.set(
                    across + 1,
                    Rotor {
                        listen_re: magnet * 0.55,
                        listen_im: ALONG * acoustic,
                        ..Rotor::default()
                    },
                );
                if let Some(slot) = voice.hz.get_mut(across + 1) {
                    *slot = hz * (1.0 + split) * jitter;
                }
            }
            voice.rotors.place(across, 0.0, share * angle.cos());
            if n < voice.paired {
                voice.rotors.place(across + 1, 0.0, share * angle.sin());
            }
        }
        voice.rotors.set_len(voice.count);
        // Held aside, the string leant on the bridge with what its partials add up to as they
        // are let go: nothing where only a magnet listens, which feels no steady force.
        voice.preload = (0..voice.count)
            .map(|index| voice.rotors.heard(index, 0.0, 1.0))
            .sum();
        voice.energy = voice.low_energy().max(1.0e-12);
        voice.plucked = 0.0;
        self.set_rates(index);
        let cents = self.bend_cents();
        let voice = &mut self.voices[index];
        voice.retune(cents + glide, rate);
        voice.plucked = voice.rotors.settle(0.0).max(1.0e-9);
        voice.moving = voice.plucked;
    }

    fn stop(&mut self, index: usize) {
        if let Some(voice) = self.voices.get_mut(index)
            && voice.held
        {
            voice.held = false;
            if has_fretting_hand(self.model) {
                let seconds = voice.age as f32 / self.rate;
                let settings = &self.settings;
                voice.choked = is_dead_note(
                    voice.velocity,
                    seconds,
                    settings.mute_velocity,
                    settings.mute_length,
                );
                if voice.choked {
                    // The first impact arrests most of the motion in a few
                    // milliseconds. What escapes the pad decays mode by mode.
                    voice.free = 1.0;
                    voice.contact_pole = (-1.0 / (0.003 * self.rate)).exp();
                    // A soft pad makes a much duller stop than a fresh pick.
                    let mute_gain = voice.velocity * self.build.drive * 0.035;
                    let low_hz = if self.model == Model::Bass {
                        300.0
                    } else {
                        800.0
                    };
                    let high_hz = if self.model == Model::Bass {
                        1_800.0
                    } else {
                        3_600.0
                    };
                    voice.pick.trigger(
                        mute_gain,
                        0.004,
                        low_hz,
                        high_hz,
                        voice.seed.wrapping_add(0xDEAD),
                        self.rate,
                    );
                }
                self.slide_off(index);
            }
            self.leave_string(index);
            self.set_rates(index);
            let rate = self.rate;
            let voice = &mut self.voices[index];
            let tuned = voice.tuned;
            voice.retune(tuned, rate);
            // A harpist who does not let a string ring stops it with a hand, and the string
            // slaps the palm as hard as it is still swinging.
            if self.model == Model::Harp && self.settings.release < super::LET_RING {
                let voice = &self.voices[index];
                let swing = (voice.moving / voice.plucked.max(1.0e-9))
                    .clamp(0.0, 1.0)
                    .sqrt();
                let level = self.settings.hand_knock * swing * (0.4 + 0.6 * voice.velocity);
                let pan = voice.pan;
                let seed = voice.seed.wrapping_add(0x5A17);
                self.hands.strike(HARP_HAND, level, pan, seed, 0.0);
            }
        }
    }

    fn silence(&mut self, index: usize) {
        self.leave_string(index);
        let rate = self.rate;
        if let Some(voice) = self.voices.get_mut(index) {
            voice.held = false;
            voice.mute.close(rate);
        }
    }

    fn perform(&mut self, performance: &Performance) {
        let bent = performance.bend != self.performance.bend;
        let palmed = performance.palm() != self.performance.palm();
        self.performance = *performance;
        if palmed {
            // The palm comes down on, or lifts off, every string at once.
            let rate = self.rate;
            for index in 0..self.voices.len() {
                if !self.voices[index].sounding {
                    continue;
                }
                self.set_rates(index);
                let voice = &mut self.voices[index];
                let tuned = voice.tuned;
                voice.retune(tuned, rate);
            }
            self.tune_open_strings();
        }
        if bent {
            if has_fretting_hand(self.model) {
                self.follow_slide();
            }
            let (cents, rate) = (self.bend_cents(), self.rate);
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                let glide = voice.glide * (voice.low_energy() / voice.energy).min(1.0);
                voice.retune(cents + glide, rate);
            }
        }
    }

    fn render(&mut self, mid: &mut [f32], side: &mut [f32], tick: bool) {
        let frames = mid.len().min(side.len()).min(TICK);
        let (cents, rate, width) = (self.bend_cents(), self.rate, self.performance.width);
        if tick {
            self.body.tick();
            self.open.tick();
            // A hand no bend has moved for a while has stopped.
            let slide = &mut self.slide;
            slide.idle = slide.idle.saturating_add(1);
            if slide.idle as f32 * TICK as f32 / rate > slide.hold {
                self.drag.ease();
                slide.steps = 0;
            }
            for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
                voice.moving = voice.rotors.settle(FLOOR);
                if voice.slap.is_striking() {
                    // A thumbed string starts from rest: what it is given is known only
                    // once the thumb has left it.
                    voice.plucked = voice.plucked.max(voice.moving);
                    voice.energy = voice.energy.max(voice.low_energy());
                } else if voice.moving == 0.0 || voice.mute.is_closed() {
                    voice.sounding = false;
                    voice.rotors.rest();
                    voice.slap.rest();
                    continue;
                }
                voice.slap.tick(TICK as f32 / rate);
                voice.age = voice.age.saturating_add(TICK as u32);
                if voice.touching > 0 {
                    voice.touching -= 1;
                    voice.lift = voice.touching == 0;
                }
                // A hard pluck stretches the string, and it comes back to pitch as it calms.
                let glide = voice.glide * (voice.low_energy() / voice.energy).min(1.0);
                if (cents + glide - voice.tuned).abs() > 0.25 {
                    voice.retune(cents + glide, rate);
                }
            }
            // A harmonic's finger comes off, and what it was holding is free to ring.
            for index in 0..self.voices.len() {
                if std::mem::take(&mut self.voices[index].lift) {
                    self.set_rates(index);
                    let voice = &mut self.voices[index];
                    let tuned = voice.tuned;
                    voice.retune(tuned, rate);
                }
            }
        }
        let (mut bus_mid, mut bus_side) = ([0.0_f32; TICK], [0.0_f32; TICK]);
        // The steady push that comes off the bridge in each sample, as strings are let go.
        let mut lifted = [[0.0_f32; TICK]; 2];
        let mut string = [0.0_f32; TICK];
        for voice in self.voices.iter_mut().filter(|voice| voice.sounding) {
            let string = &mut string[..frames];
            string.fill(0.0);
            if voice.slap.is_armed() {
                voice.slap.ring(&mut voice.rotors, string);
            } else {
                voice.rotors.ring(string);
            }
            let target = voice.pan * width;
            for (frame, ((sample, to_mid), to_side)) in string
                .iter()
                .zip(bus_mid.iter_mut())
                .zip(bus_side.iter_mut())
                .enumerate()
            {
                // The finger letting go: the force at the bridge arrives over a moment.
                voice.attack = (voice.attack + voice.attack_step).min(1.0);
                let let_go = 0.5 - 0.5 * (PI * voice.attack).cos();
                // And the push it held the string aside with leaves the bridge as it does.
                let leaving = voice.preload * (let_go - voice.released);
                voice.released = let_go;
                let click = voice.pick.next();
                let grip = if voice.choked {
                    let residual = if self.model == Model::Bass {
                        0.14
                    } else {
                        0.06
                    };
                    voice.free *= voice.contact_pole;
                    residual + (1.0 - residual) * voice.free
                } else {
                    1.0
                };
                let heard =
                    (sample * let_go * grip + click) * voice.mute.next() + voice.declick.next();
                voice.pan_now += (target - voice.pan_now) * self.pan_step;
                voice.last = heard;
                *to_mid += heard;
                *to_side += heard * voice.pan_now;
                lifted[0][frame] += leaving;
                lifted[1][frame] += leaving * voice.pan_now;
            }
        }
        if self.squeak.is_sounding() {
            let pan = self.squeak.pan() * width;
            for (to_mid, to_side) in bus_mid.iter_mut().zip(bus_side.iter_mut()).take(frames) {
                let knock = self.squeak.next();
                *to_mid += knock;
                *to_side += knock * pan;
            }
        }
        if self.drag.is_sounding() {
            let pan = self.drag.pan() * width;
            for (to_mid, to_side) in bus_mid.iter_mut().zip(bus_side.iter_mut()).take(frames) {
                let rub = self.drag.next();
                *to_mid += rub;
                *to_side += rub * pan;
            }
        }
        let (bus_mid, bus_side) = (&mut bus_mid[..frames], &mut bus_side[..frames]);
        match self.model {
            Model::ElectricGuitar => {
                for (filter, bus) in self
                    .electronics
                    .iter_mut()
                    .zip([&mut *bus_mid, &mut *bus_side])
                {
                    filter.process_block(bus);
                }
            }
            Model::Bass => {
                let acoustic = self.settings.body;
                let (mut wired_mid, mut wired_side) = ([0.0_f32; TICK], [0.0_f32; TICK]);
                wired_mid[..frames].copy_from_slice(bus_mid);
                wired_side[..frames].copy_from_slice(bus_side);
                self.electronics[0].process_block(&mut wired_mid[..frames]);
                self.electronics[1].process_block(&mut wired_side[..frames]);
                // The magnet has heard the string; only the body hears what left the bridge.
                self.preload
                    .radiate(&mut self.body, &lifted, bus_mid, bus_side, 1.0, width);
                for frame in 0..frames {
                    bus_mid[frame] =
                        acoustic * bus_mid[frame] + (1.0 - acoustic) * wired_mid[frame];
                    bus_side[frame] =
                        acoustic * bus_side[frame] + (1.0 - acoustic) * wired_side[frame];
                }
            }
            _ => {
                if self.has_open_strings() {
                    self.open.process(bus_mid);
                }
                // A saddle pickup hears the bridge itself, before the body has had its say.
                let amount = self.settings.body * (1.0 - self.settings.saddle);
                self.preload
                    .radiate(&mut self.body, &lifted, bus_mid, bus_side, amount, width);
            }
        }
        // The pedals knock the base, which is heard beside the soundboard, not through it.
        if self.keys.is_sounding() {
            self.keys.render(bus_mid, bus_side, width);
        }
        if self.hands.is_sounding() {
            self.hands.render(bus_mid, bus_side, width);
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
                (voice.moving / voice.plucked).clamp(1.0e-6, 1.0)
            })
    }

    fn is_held(&self, index: usize) -> bool {
        self.voices.get(index).is_some_and(|voice| voice.held)
    }

    fn observe(&self, index: usize, picture: &mut MotionVoice) {
        let Some(voice) = self.voices.get(index) else {
            return;
        };
        picture.level = self.level(index);
        picture.contact = voice.contact;
        picture.excitation = 0.0;
        // Displacement is the bridge force's share of each partial over its number again.
        let shown = voice.partials.min(24);
        let last = (picture.points.len() - 1) as f32;
        for (at, point) in picture.points.iter_mut().enumerate() {
            let x = at as f32 / last;
            *point = (0..shown)
                .map(|n| {
                    let order = (n + 1) as f32;
                    voice.rotors.at(voice.across(n)).1 / order * (PI * order * x).sin()
                })
                .sum::<f32>()
                * DISPLAY;
        }
        picture.points[0] = 0.0;
        picture.points[MOTION_POINTS - 1] = 0.0;
        for n in 0..MOTION_PARTIALS {
            let (re, im) = voice.rotors.at(voice.across(n));
            let size = if n < voice.partials {
                re.hypot(im) * DISPLAY
            } else {
                0.0
            };
            picture.partials[n] = size;
            if let Some(mode) = picture.modes.get_mut(n) {
                *mode = size;
            }
        }
    }

    fn observe_body(&self, body: &mut [f32; MOTION_BODY]) {
        // A magnet has no box behind it.
        let amount = match self.model {
            Model::ElectricGuitar => 0.0,
            Model::Bass => self.settings.body,
            _ => self.settings.body * (1.0 - self.settings.saddle),
        };
        if amount > 0.0 {
            self.body.observe(body);
            for mode in body.iter_mut() {
                *mode *= amount * super::BODY_DISPLAY;
            }
        }
    }
}

/// How strongly the bridge passes what it is doing to an open string, each time round.
const OPEN_COUPLING: f32 = 0.007;
/// Pole of the low-pass in each open string's loop: its upper partials die sooner.
const OPEN_POLE: f32 = 0.3;
/// Below this an open string is taken to have stopped.
const OPEN_FLOOR: f32 = 1.0e-7;

/// One open string, free to ring: a wave going round it, once a period.
#[derive(Clone, Copy, Debug, Default)]
struct Open {
    start: usize,
    size: usize,
    cursor: usize,
    period: f32,
    /// What it keeps of itself each time round.
    ring: f32,
    /// What it takes of the bridge's motion each time round.
    takes: f32,
    low: f32,
    /// Notes being played on this string, which are its own motion and do not ring it twice.
    busy: u8,
    moving: bool,
    loudest: f32,
}

/// The strings of a guitar nobody is playing, which the bridge sets ringing.
///
/// A note played on one string moves the bridge, and every other string is tied to that
/// bridge: those with a partial near one of the note's ring on after it, quietly and for a
/// long time. It is why an A on the third string leaves the open fifth humming, and much of
/// why a guitar sounds like a box of strings rather than one string at a time.
#[derive(Clone, Debug, Default)]
struct OpenStrings {
    lines: Vec<f32>,
    strings: [Open; 14],
    count: usize,
    any: bool,
}

impl OpenStrings {
    fn prepare(&mut self, open: &[u8], rate: f32) {
        self.count = open.len().min(self.strings.len());
        let mut start = 0;
        for (string, pitch) in self.strings.iter_mut().zip(open) {
            // Room for the string tuned down a semitone, whatever the sample rate.
            let lowest = hertz(f32::from(*pitch) - 1.0);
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
            string.busy = 0;
            string.moving = false;
            string.loudest = 0.0;
        }
        self.any = false;
    }

    /// Tunes string `index` to `hz`; it loses `nepers` a second of its own, and the bridge
    /// passes it `takes` of its motion each period.
    fn tune(&mut self, index: usize, hz: f32, nepers: f32, takes: f32, rate: f32) {
        let Some(string) = self.strings.get_mut(index) else {
            return;
        };
        let filter = OPEN_POLE / (1.0 - OPEN_POLE);
        let longest = (string.size.saturating_sub(3) as f32).max(2.0);
        string.period = (rate / hz - filter).clamp(2.0, longest);
        string.ring = (-nepers / hz).exp();
        string.takes = takes;
    }

    /// Lets the open strings hear the bridge, and adds what they answer to it.
    fn process(&mut self, bus: &mut [f32]) {
        if self.lines.is_empty() {
            return;
        }
        let frames = bus.len().min(TICK);
        let mut answer = [0.0_f32; TICK];
        let mut heard_any = false;
        for sample in bus.iter().take(frames) {
            heard_any |= *sample != 0.0;
        }
        if !heard_any && !self.any {
            return;
        }
        for string in self.strings.iter_mut().take(self.count) {
            let open = string.busy == 0;
            if !open && !string.moving {
                continue;
            }
            let Some(line) = self.lines.get_mut(string.start..string.start + string.size) else {
                continue;
            };
            let whole = string.period as usize;
            let part = string.period - whole as f32;
            for (heard, answer) in bus.iter().zip(answer.iter_mut()).take(frames) {
                let newer = (string.cursor + string.size - whole) % string.size;
                let older = (newer + string.size - 1) % string.size;
                let back = line[newer] + part * (line[older] - line[newer]);
                string.low += (1.0 - OPEN_POLE) * (back - string.low);
                // A string being fretted is the note's own, and its open ring is stopped.
                let kept = if open { string.ring } else { 0.2 };
                let fed = if open { string.takes * heard } else { 0.0 };
                line[string.cursor] = kept * string.low + fed;
                string.cursor = (string.cursor + 1) % string.size;
                string.loudest = string.loudest.max(string.low.abs());
                *answer += kept * string.low;
            }
        }
        for (sample, answer) in bus.iter_mut().zip(answer) {
            *sample += answer;
        }
    }

    /// Notes which strings have died away, and empties their lines for the next time.
    fn tick(&mut self) {
        let mut any = false;
        for string in self.strings.iter_mut().take(self.count) {
            let was = string.moving;
            string.moving = string.loudest > OPEN_FLOOR;
            string.loudest = 0.0;
            if was && !string.moving {
                if let Some(line) = self.lines.get_mut(string.start..string.start + string.size) {
                    line.fill(0.0);
                }
                string.low = 0.0;
            }
            any |= string.moving;
        }
        self.any = any;
    }
}
