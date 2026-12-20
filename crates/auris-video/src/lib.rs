//! Note-roll videos: the notes of a project flowing past a playhead, with the mix underneath.
//!
//! Three parts, each usable on its own:
//!
//! * [`NoteScore`] is what is drawn — every sounding note of the project in seconds, with the
//!   track it belongs to. It is taken from the document once, so a render never has to look at
//!   ticks or tempo again.
//! * [`FrameRenderer`] draws one frame of a [`NoteScore`] in a [`NoteRollStyle`], in software,
//!   with the chord progression captioned in the corner, the tempo and a beat counter in the
//!   other, and the lyrics as subtitles along the bottom when the score has them.
//!   The desktop shows a frame of it as the preview, so what is previewed and what is encoded
//!   are the same pixels rather than two drawings that are meant to agree.
//! * [`Ffmpeg`] finds an `ffmpeg` that is already installed and [`VideoWriter`] pipes frames into
//!   it. Auris never ships one: a bundled ffmpeg is tens of megabytes on every platform, and an
//!   H.264 encoder inside it is either GPL (x264) or the platform's own. The installed program
//!   brings whichever encoder its owner chose, and [`Ffmpeg::probe`] picks the best of them.
//!   Android uses the platform's AVC and AAC encoders and writes an MP4 with MediaMuxer.
//!
//! [`render_video`] puts the three together.

#![warn(missing_docs)]

#[cfg(target_os = "android")]
mod android;
mod chords;
mod error;
mod ffmpeg;
mod lyrics;
mod meter;
mod render;
mod score;
mod style;
mod visualizer;

pub use error::VideoError;
pub use ffmpeg::{Ffmpeg, VideoCodec, VideoWriter, install_command, install_page};
pub use lyrics::{lyric_fit_ems, lyric_line_ems};
#[cfg(target_os = "android")]
pub use render::render_android_video;
pub use render::{BackgroundImage, FrameRenderer, render_video};
pub use score::{
    NoteScore, ScoreAudioClip, ScoreAudioTrack, ScoreBeat, ScoreBendPoint, ScoreBendSpan,
    ScoreChord, ScoreLyric, ScoreNote, ScoreTempo, ScoreTrack,
};
pub use style::{NoteColoring, NoteRollStyle, VideoSize};
pub use visualizer::MixAudio;

fn system_fonts() -> fontdb::Database {
    let mut database = fontdb::Database::new();
    if cfg!(target_os = "android") {
        database.load_fonts_dir("/system/fonts");
    } else {
        database.load_system_fonts();
    }
    database
}
