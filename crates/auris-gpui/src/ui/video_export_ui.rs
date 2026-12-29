//! The frame preview shared by the desktop and Android video export dialogs.

use std::sync::Arc;

#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::{Key, Language};
use auris_session::prelude::Color;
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

/// Presets a palette or single-colour swatch's picker offers: bright enough to read on a dark
/// background, and different enough from their neighbours to tell parts apart.
pub(super) const VIVID: [Color; 16] = [
    Color(0x3d7bff),
    Color(0x35d0e0),
    Color(0x7cf08a),
    Color(0xd8f04a),
    Color(0xffb13d),
    Color(0xff5f7a),
    Color(0xb58cff),
    Color(0x6fe3c1),
    Color(0xff7ad9),
    Color(0x9ad1ff),
    Color(0xf4f1ea),
    Color(0xffd84d),
    Color(0x4dffb8),
    Color(0xff8f4d),
    Color(0x8f9bff),
    Color(0x6fc3ff),
];

/// Background fills on offer: mostly dark, because coloured bars read best on dark, and one
/// paper white for the people who want the opposite.
pub(super) const BACKGROUNDS: [Color; 6] = [
    Color(0x000000),
    // Dark, but each far enough from black and from the others to be told apart as a swatch:
    // the first set were all within a few steps of black and read as five black squares.
    Color(0x101c3a),
    Color(0x262c36),
    Color(0x2a1640),
    Color(0x10301f),
    Color(0xf4f1ea),
];

/// Colours the chord caption's picker offers: the whites and black that read over most
/// backgrounds, then a few of the note presets.
pub(super) const CAPTIONS: [Color; 8] = [
    Color(0xffffff),
    Color(0xf4f1ea),
    Color(0x000000),
    Color(0xffd84d),
    Color(0x9ad1ff),
    Color(0x7cf08a),
    Color(0xff8f4d),
    Color(0xff7ad9),
];

/// One of the colours the video's look holds, as the picker addresses it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(super) enum VideoColourSlot {
    /// An entry of the palette the tracks take in order.
    Palette(usize),
    /// The one colour every note takes.
    Single,
    /// The fill behind the notes.
    Background,
    /// The chord caption in the corner.
    Chords,
    /// The tempo and the beat counter in the other corner.
    Meter,
    /// The lyric subtitles along the bottom.
    Lyrics,
    /// The spectrum and stereogram visualisers in the bottom corners.
    Visualizer,
}

impl VideoColourSlot {
    /// The colour in this slot, or `None` for a palette entry past the end.
    pub(super) fn get(self, style: &NoteRollStyle) -> Option<Color> {
        match self {
            VideoColourSlot::Palette(index) => style.palette.get(index).copied(),
            VideoColourSlot::Single => Some(style.single_color),
            VideoColourSlot::Background => Some(style.background),
            VideoColourSlot::Chords => Some(style.chord_color),
            VideoColourSlot::Meter => Some(style.meter_color),
            VideoColourSlot::Lyrics => Some(style.lyric_color),
            VideoColourSlot::Visualizer => Some(style.visualizer_color),
        }
    }

    /// Puts `color` in this slot; a palette entry past the end is left alone.
    pub(super) fn set(self, style: &mut NoteRollStyle, color: Color) {
        match self {
            VideoColourSlot::Palette(index) => {
                if let Some(entry) = style.palette.get_mut(index) {
                    *entry = color;
                }
            }
            VideoColourSlot::Single => style.single_color = color,
            VideoColourSlot::Background => style.background = color,
            VideoColourSlot::Chords => style.chord_color = color,
            VideoColourSlot::Meter => style.meter_color = color,
            VideoColourSlot::Lyrics => style.lyric_color = color,
            VideoColourSlot::Visualizer => style.visualizer_color = color,
        }
    }

    /// Whether the window shows this slot for `style`: a palette entry only while the notes are
    /// coloured by palette, the single colour only while they take one, the caption's only while
    /// it is drawn.
    pub(super) fn shown(self, style: &NoteRollStyle) -> bool {
        match self {
            VideoColourSlot::Palette(index) => {
                style.coloring == NoteColoring::Palette && index < style.palette.len()
            }
            VideoColourSlot::Single => style.coloring == NoteColoring::Single,
            VideoColourSlot::Background => true,
            VideoColourSlot::Chords => style.chords,
            VideoColourSlot::Meter => style.tempo || style.beat_counter,
            VideoColourSlot::Lyrics => style.lyrics,
            VideoColourSlot::Visualizer => style.spectrum || style.stereogram,
        }
    }

    /// A stable name for element ids and test selectors.
    pub(super) fn id(self) -> String {
        match self {
            VideoColourSlot::Palette(index) => format!("palette-{index}"),
            VideoColourSlot::Single => "single".to_owned(),
            VideoColourSlot::Background => "background".to_owned(),
            VideoColourSlot::Chords => "chords".to_owned(),
            VideoColourSlot::Meter => "meter".to_owned(),
            VideoColourSlot::Lyrics => "lyrics".to_owned(),
            VideoColourSlot::Visualizer => "visualizer".to_owned(),
        }
    }
}

/// One group of overlays that share a colour in the exported frame.
pub(super) struct Overlay {
    pub(super) title: Key,
    pub(super) switches: &'static [(&'static str, VideoToggle)],
    pub(super) slot: VideoColourSlot,
    pub(super) colour: Key,
    pub(super) hint: Key,
}

/// Both dialogs present the same controls in the same order, even when a
/// disabled overlay hides its colour picker. Keep its explanation visible.
pub(super) const OVERLAYS: [Overlay; 4] = [
    Overlay {
        title: Key::VideoChordSection,
        switches: &[("video-chords", CHORDS)],
        slot: VideoColourSlot::Chords,
        colour: Key::VideoChordColour,
        hint: Key::VideoChordsHint,
    },
    Overlay {
        title: Key::VideoLyricSection,
        switches: &[("video-lyrics", LYRICS)],
        slot: VideoColourSlot::Lyrics,
        colour: Key::VideoLyricColour,
        hint: Key::VideoLyricsHint,
    },
    Overlay {
        title: Key::VideoMeterSection,
        switches: &[("video-tempo", TEMPO), ("video-beat-counter", BEAT_COUNTER)],
        slot: VideoColourSlot::Meter,
        colour: Key::VideoChordColour,
        hint: Key::VideoMeterHint,
    },
    Overlay {
        title: Key::VideoVisualizerSection,
        switches: &[
            ("video-spectrum", SPECTRUM),
            ("video-stereogram", STEREOGRAM),
        ],
        slot: VideoColourSlot::Visualizer,
        colour: Key::VideoVisualizerColour,
        hint: Key::VideoVisualizerHint,
    },
];

#[test]
fn each_overlay_switch_independently_reveals_its_colour() {
    let mut ids = std::collections::HashSet::new();
    for overlay in OVERLAYS {
        let mut style = NoteRollStyle::default();
        for &(id, switch) in overlay.switches {
            assert!(ids.insert(id));
            if (switch.on)(&style) {
                (switch.toggle)(&mut style);
            }
        }
        assert!(!overlay.slot.shown(&style));
        for &(id, switch) in overlay.switches {
            (switch.toggle)(&mut style);
            assert!(overlay.slot.shown(&style), "{id}");
            assert!(overlay.slot.get(&style).is_some());
            (switch.toggle)(&mut style);
            assert!(!overlay.slot.shown(&style));
        }
    }
    assert_eq!(ids.len(), 6);
}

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
video_toggle!(AUDIO_WAVEFORMS, VideoAudioWaveforms, audio_waveforms);
video_toggle!(VELOCITY, VideoVelocity, velocity);
video_toggle!(PITCH_BEND, VideoPitchBend, pitch_bend);
video_toggle!(SPECTRUM, VideoSpectrum, spectrum);
video_toggle!(STEREOGRAM, VideoStereogram, stereogram);
video_toggle!(CHORDS, VideoChords, chords);
video_toggle!(LYRICS, VideoLyrics, lyrics);
video_toggle!(TEMPO, VideoTempo, tempo);
video_toggle!(BEAT_COUNTER, VideoBeatCounter, beat_counter);
video_toggle!(FLASH, VideoFlash, flash);

/// A numeric setting with the same units and increments on both frontends.
#[derive(Clone, Copy)]
pub(super) struct VideoStep {
    pub(super) id: &'static str,
    pub(super) label: Key,
    read: fn(&NoteRollStyle) -> f32,
    write: fn(&mut NoteRollStyle) -> &mut f32,
    by: f32,
    min: f32,
    max: f32,
    display: StepDisplay,
}

#[derive(Clone, Copy)]
enum StepDisplay {
    Degrees,
    Seconds,
    Padding,
    Percent(f32),
    OffPercent,
}

impl VideoStep {
    pub(super) fn value(self, style: &NoteRollStyle, language: Language) -> String {
        let value = (self.read)(style);
        match self.display {
            StepDisplay::Degrees => format!("{:.0}°", value.rem_euclid(360.0)),
            StepDisplay::Seconds => format!("{value:.0} s"),
            StepDisplay::Padding => format!("{value:.1} s"),
            StepDisplay::Percent(scale) => format!("{:.0}%", value * scale),
            StepDisplay::OffPercent if value <= 0.0 => {
                Key::VideoParticlesOff.get(language).to_owned()
            }
            StepDisplay::OffPercent => format!("{:.0}%", value * 100.0),
        }
    }

    pub(super) fn step(self, style: &mut NoteRollStyle, direction: f32) {
        let slot = (self.write)(style);
        let next = *slot + self.by * direction;
        *slot = match self.display {
            StepDisplay::Degrees => next.rem_euclid(360.0),
            StepDisplay::Padding => half_second_step(*slot, direction),
            _ => next.clamp(self.min, self.max),
        };
    }
}

macro_rules! video_step {
    ($name:ident, $id:literal, $label:ident, $field:ident, $by:expr, $min:expr, $max:expr, $display:expr) => {
        pub(super) const $name: VideoStep = VideoStep {
            id: $id,
            label: Key::$label,
            read: |style| style.$field,
            write: |style| &mut style.$field,
            by: $by,
            min: $min,
            max: $max,
            display: $display,
        };
    };
}

video_step!(
    LOW_HUE,
    "video-hue-low",
    VideoHueLow,
    low_hue,
    20.0,
    0.0,
    360.0,
    StepDisplay::Degrees
);
video_step!(
    HIGH_HUE,
    "video-hue-high",
    VideoHueHigh,
    high_hue,
    20.0,
    0.0,
    360.0,
    StepDisplay::Degrees
);
video_step!(
    LEAD_IN,
    "video-lead-in",
    VideoLeadIn,
    lead_in,
    0.5,
    0.0,
    NoteRollStyle::MAX_PADDING,
    StepDisplay::Padding
);
video_step!(
    TAIL,
    "video-tail",
    VideoTail,
    tail,
    0.5,
    0.0,
    NoteRollStyle::MAX_PADDING,
    StepDisplay::Padding
);
video_step!(
    DIM,
    "video-dim",
    VideoDim,
    background_dim,
    0.05,
    0.0,
    1.0,
    StepDisplay::Percent(100.0)
);
video_step!(
    SPEED,
    "video-speed",
    VideoSpeed,
    seconds_visible,
    1.0,
    2.0,
    30.0,
    StepDisplay::Seconds
);
video_step!(
    POSITION,
    "video-playhead",
    VideoPlayhead,
    playhead,
    0.05,
    0.0,
    1.0,
    StepDisplay::Percent(100.0)
);
video_step!(
    SINK,
    "video-sink",
    VideoSink,
    sink,
    0.25,
    0.0,
    NoteRollStyle::MAX_SINK,
    StepDisplay::OffPercent
);
video_step!(
    PARTICLES,
    "video-particles",
    VideoParticles,
    particles,
    0.25,
    0.0,
    NoteRollStyle::MAX_PARTICLES,
    StepDisplay::OffPercent
);
video_step!(
    PARALLAX,
    "video-parallax",
    VideoParallax,
    parallax,
    0.25,
    0.0,
    NoteRollStyle::MAX_PARALLAX,
    StepDisplay::OffPercent
);
video_step!(
    THICKNESS,
    "video-thickness",
    VideoThickness,
    note_thickness,
    0.1,
    0.1,
    1.0,
    StepDisplay::Percent(100.0)
);
video_step!(
    ROUNDNESS,
    "video-roundness",
    VideoRoundness,
    note_roundness,
    0.05,
    0.0,
    0.5,
    StepDisplay::Percent(200.0)
);
video_step!(
    PLAYED,
    "video-played",
    VideoPlayedOpacity,
    played_opacity,
    0.05,
    0.0,
    1.0,
    StepDisplay::Percent(100.0)
);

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
