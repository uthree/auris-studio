//! Shared button states for desktop and mobile track headers.

/// How far a latched button is latched.
///
/// Two states are enough for mute, solo and loop — a thing is on or it is not. The arm button
/// needs a third, because where a take would land is not the same question as which track somebody
/// armed: an audio track that is merely selected is where Record would go, and it has to look
/// different both from the track that was chosen by hand and from a track that is neither.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Latch {
    /// Not latched; the button's ordinary appearance for its style.
    Off,
    /// Outlined rather than filled: this is what would happen, but nobody said so.
    Ready,
    /// Filled with the latch colour: this was chosen.
    On,
}

impl From<bool> for Latch {
    fn from(active: bool) -> Self {
        match active {
            true => Latch::On,
            false => Latch::Off,
        }
    }
}

/// Three answers rather than two, because the button has two jobs: it says this track was armed
/// by hand, and it says a take would land here anyway. Those parted company when the selection
/// became a target of its own — an audio track that is merely selected has to look like somewhere
/// Record would go, without claiming to have been chosen.
///
/// Several tracks can be `On` at once, and only one can ever be `Ready`: arming is a list and a
/// selection standing in for one is not.
///
/// A free function because it is a rule, and a rule inside a view is a rule with no test.
pub(crate) fn arm_latch(armed: bool, target: bool) -> Latch {
    match (armed, target) {
        (true, _) => Latch::On,
        (false, true) => Latch::Ready,
        (false, false) => Latch::Off,
    }
}
