//! The frame preview shared by the desktop and Android video export dialogs.

use std::sync::Arc;

#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::Key;
use auris_session::{FrameRenderer, NoteColoring, NoteRollStyle, VideoSize};
use gpui::{Div, ObjectFit, RenderImage, Stateful, black, div, img, prelude::*, px};
use image::{Frame, RgbaImage};

/// Maximum length of the preview's longer side.
const PREVIEW_EDGE: u32 = 640;

/// Label and style field for each colouring mode, in display order.
pub(super) const COLOR_MODES: [(NoteColoring, Key); 4] = [
    (NoteColoring::Palette, Key::VideoColorPalette),
    (NoteColoring::Track, Key::VideoColorTrack),
    (NoteColoring::Pitch, Key::VideoColorPitch),
    (NoteColoring::Single, Key::VideoColorSingle),
];

/// A labelled switch in the note-roll style.
#[derive(Clone, Copy)]
pub(super) struct VideoToggle {
    pub(super) label: Key,
    pub(super) on: fn(&NoteRollStyle) -> bool,
    pub(super) toggle: fn(&mut NoteRollStyle),
}

macro_rules! video_toggle {
    ($name:ident, $label:ident, $field:ident) => {
        pub(super) const $name: VideoToggle = VideoToggle {
            label: Key::$label,
            on: |style| style.$field,
            toggle: |style| style.$field = !style.$field,
        };
    };
}

video_toggle!(PLAYHEAD, VideoPlayheadLine, playhead_line);
video_toggle!(DRUMS, VideoDrums, include_drums);
video_toggle!(CHORDS, VideoChords, chords);
video_toggle!(LYRICS, VideoLyrics, lyrics);
video_toggle!(TEMPO, VideoTempo, tempo);
video_toggle!(BEAT_COUNTER, VideoBeatCounter, beat_counter);
video_toggle!(FLASH, VideoFlash, flash);

/// Moves a padding value by half a second, bounded to the style's allowed range.
pub(super) fn half_second_step(value: f32, direction: f32) -> f32 {
    ((value + 0.5 * direction) * 2.0)
        .round()
        .clamp(0.0, 2.0 * NoteRollStyle::MAX_PADDING)
        / 2.0
}

/// The same aspect ratio as the video, scaled to the preview edge.
pub(super) fn preview_size(size: VideoSize) -> VideoSize {
    let size = size.encodable();
    let (width, height) = (f64::from(size.width), f64::from(size.height));
    let scale = f64::from(PREVIEW_EDGE) / width.max(height);
    VideoSize::new(
        (width * scale).round() as u32,
        (height * scale).round() as u32,
    )
    .encodable()
}

/// How a frame size is named: width by height, in pixels.
pub(super) fn size_label(size: VideoSize) -> String {
    format!("{}×{}", size.width, size.height)
}

/// Draws one frame and gives GPUI its BGRA upload buffer.
pub(super) fn preview_frame(renderer: &FrameRenderer, seconds: f64) -> Option<Arc<RenderImage>> {
    let mut canvas = renderer.canvas();
    renderer.draw(seconds, &mut canvas);
    let (width, height) = (canvas.width(), canvas.height());
    let mut bytes = canvas.take();
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let pixels = RgbaImage::from_raw(width, height, bytes)?;
    Some(Arc::new(RenderImage::new(vec![Frame::new(pixels)])))
}

/// The preview fits landscape and portrait frames into the same space.
pub(super) fn preview_panel(preview: Option<Arc<RenderImage>>, height: f32) -> Stateful<Div> {
    div()
        .id("video-preview")
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w_full()
        .h(px(height))
        .rounded_md()
        .overflow_hidden()
        .bg(black())
        .children(preview.map(|preview| img(preview).size_full().object_fit(ObjectFit::Contain)))
}
