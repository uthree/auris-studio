// Added by the Auris fork: a channel's adjustment to the volume envelope its fonts declare.

/// How a channel stretches the volume envelope of every note it starts.
///
/// Added by the Auris fork. The times are *added* to what each region of the font declares and
/// the sustain *scales* the font's own level, so the default is the font exactly as it was written:
/// a sound whose regions track the keyboard — a piano whose low notes ring for longer than its high
/// ones — keeps that shape, and only grows by the same amount everywhere. Replacing the font's
/// times outright would flatten it.
///
/// Read once per note, when the note starts, like every other value a voice takes from its region:
/// a change reaches the next note, never one already sounding.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EnvelopeAdjustment {
    /// Seconds added to the attack.
    pub attack: f32,
    /// Seconds added to the decay.
    pub decay: f32,
    /// Factor on the sustain level, where 1 is the font's own.
    pub sustain: f32,
    /// Seconds added to the release.
    pub release: f32,
}

impl EnvelopeAdjustment {
    /// The font's own envelope, unchanged.
    pub const NONE: Self = Self {
        attack: 0.0,
        decay: 0.0,
        sustain: 1.0,
        release: 0.0,
    };

    /// The same adjustment with every value made usable: times at least zero, the sustain
    /// between nothing and the font's own, and anything that is not a number back to the font's.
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

impl Default for EnvelopeAdjustment {
    fn default() -> Self {
        Self::NONE
    }
}
