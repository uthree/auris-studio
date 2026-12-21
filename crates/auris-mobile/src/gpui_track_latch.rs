//! Three-state latch button helper for mobile track headers.
//!
//! Mirrors `atelier::timeline::{Latch, arm_latch}` for `auris-mobile`, which builds against
//! `gpui-mobile` rather than desktop `atelier`.

/// How far a latched track-header button is latched.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Latch {
    /// Not latched; ordinary appearance.
    Off,
    /// Outlined rather than filled: implicit target.
    Ready,
    /// Filled with the latch colour: explicitly chosen.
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

/// Maps explicit `armed` state and implicit selection `target` onto a three-state [`Latch`].
pub(crate) fn arm_latch(armed: bool, target: bool) -> Latch {
    match (armed, target) {
        (true, _) => Latch::On,
        (false, true) => Latch::Ready,
        (false, false) => Latch::Off,
    }
}
