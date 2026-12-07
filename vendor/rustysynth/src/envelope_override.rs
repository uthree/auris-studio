// Added by the Auris fork: a volume envelope a channel imposes in place of its fonts' own.

/// The volume envelope a channel gives every note it starts, in place of the one its font declares.
///
/// Added by the Auris fork. The values are the shape itself, not changes to the font's: an earlier
/// version of the fork added seconds to the font's times and scaled its sustain, and on the sounds
/// people reach for first it did nothing audible — a piano's regions decay over ten seconds or more
/// towards a sustain of silence, so a tenth of a second more decay, or any fraction of no sustain, is
/// the same piano. A channel either keeps its font's envelope or takes this one entirely; the price
/// is that a font's tracking of the keyboard (low notes ringing longer than high ones) is set aside
/// for as long as the override is on.
///
/// The delay and hold stages the font may declare are set to nothing, so the shape is exactly the
/// four values here. Read once per note, when the note starts, like every other value a voice takes
/// from its region: a change reaches the next note, never one already sounding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvelopeOverride {
    /// Seconds from silence to full level.
    pub attack: f32,
    /// Seconds from full level down towards the sustain level.
    pub decay: f32,
    /// The level a held note settles at, from 0 to 1, as a linear gain.
    pub sustain: f32,
    /// Seconds from the moment a note is released to silence.
    pub release: f32,
}

impl EnvelopeOverride {
    /// The same envelope with every value made usable: times at least zero, the sustain between
    /// silence and full level, and anything that is not a number as the nearest harmless value.
    pub(crate) fn sanitised(self) -> Self {
        let time = |value: f32| {
            if value.is_finite() {
                value.max(0.0)
            } else {
                0.0
            }
        };
        Self {
            attack: time(self.attack),
            decay: time(self.decay),
            sustain: if self.sustain.is_finite() {
                self.sustain.clamp(0.0, 1.0)
            } else {
                1.0
            },
            release: time(self.release),
        }
    }
}
