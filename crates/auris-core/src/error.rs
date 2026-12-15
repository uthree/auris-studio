//! Error type shared by the core data structures.

use thiserror::Error;

/// Errors produced while manipulating core data structures.
#[derive(Debug, Error)]
pub enum CoreError {
    /// A planar buffer was constructed from channels of differing lengths.
    #[error("channel {channel} has {found} frames but the buffer has {expected}")]
    RaggedChannels {
        /// Index of the offending channel.
        channel: usize,
        /// Length that channel actually had.
        found: usize,
        /// Length every channel was expected to have.
        expected: usize,
    },

    /// An operation required at least one channel.
    #[error("audio buffer must have at least one channel")]
    NoChannels,

    /// Two buffers that had to line up did not.
    #[error("buffer layout mismatch: {0}")]
    LayoutMismatch(String),

    /// A plugin id was not present in the registry.
    #[error("unknown plugin id `{0}`")]
    UnknownPlugin(String),

    /// A track/clip id referenced an object that no longer exists.
    #[error("unknown {kind} id {id}")]
    UnknownId {
        /// What kind of object was being looked up ("track", "clip", ...).
        kind: &'static str,
        /// The numeric id that failed to resolve.
        id: u64,
    },

    /// A tempo map was built without any tempo points, or with an invalid one.
    #[error("invalid tempo map: {0}")]
    InvalidTempoMap(String),

    /// An excerpt of one project could not be cut, or placed into another.
    #[error("{0}")]
    InvalidExcerpt(String),

    /// Text that was meant to be a time signature was not one.
    #[error("`{0}` is not a time signature like 4/4")]
    InvalidTimeSignature(String),

    /// An automation lane was built with no points, or with one that is not a real value at a
    /// real position.
    #[error("invalid automation lane: {0}")]
    InvalidAutomationLane(String),

    /// A clip asks for more loop passes than readers may expand safely.
    #[error(
        "clip {clip} requests {passes} loop passes, above the {limit}-pass limit; shorten its \
         loop or increase its content length"
    )]
    LoopPassLimit {
        /// Clip carrying the excessive loop.
        clip: u64,
        /// Passes required to reach its loop end.
        passes: u64,
        /// Greatest supported pass count.
        limit: usize,
    },

    /// Repeating and performing a MIDI clip would create an unsafe number of notes.
    #[error(
        "clip {clip} may expand {notes_per_pass} notes over {passes} passes into \
         {instances} performed note instances, above the {limit}-instance limit; reduce its \
         notes or repeats"
    )]
    LoopNoteLimit {
        /// Clip carrying the excessive expansion.
        clip: u64,
        /// Conservative performed-note bound for one pass.
        notes_per_pass: u128,
        /// Passes requested by the loop.
        passes: usize,
        /// Conservative note-instance bound across all passes.
        instances: u128,
        /// Greatest supported note-instance count.
        limit: usize,
    },

    /// A document carries a sample rate no audio graph is built for.
    #[error("the project's sample rate {rate} Hz is outside the supported {min}–{max} Hz range")]
    UnsupportedSampleRate {
        /// The rate the document asked for.
        rate: f64,
        /// Lowest supported rate.
        min: f64,
        /// Highest supported rate.
        max: f64,
    },
}

/// Result alias used throughout the core crate.
pub type Result<T, E = CoreError> = std::result::Result<T, E>;
