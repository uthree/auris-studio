//! Shared chord lane audition behavior.

/// What a press or a sweep at one position should do to whatever is already sounding.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Audition {
    /// Nothing is written here; release what is sounding.
    Silence,
    /// The same chord is already sounding; leave it alone.
    Hold,
    /// A different chord; strike it.
    Strike,
}

/// Which of the three a set of pitches calls for, given what is sounding now.
///
/// Extracted from the handler because [`Audition::Hold`] is the case that is easy to lose and
/// impossible to miss once it is gone: a sweep along the lane asks this on every pointer move, and
/// without it a chord four bars wide is struck again every few pixels.
pub fn audition_for(sounding: Option<&[u8]>, pitches: &[u8]) -> Audition {
    if pitches.is_empty() {
        Audition::Silence
    } else if sounding == Some(pitches) {
        Audition::Hold
    } else {
        Audition::Strike
    }
}

/// How hard each note of an auditioned chord is struck.
///
/// Softer than one note, because four or five voices sum. A piano would not need this — striking
/// a chord is striking each key — but four synth voices at the same velocity as one are four
/// times the signal, and the point is to identify the chord rather than to be startled by it.
pub(crate) const CHORD_VELOCITY: f32 = 0.55;
