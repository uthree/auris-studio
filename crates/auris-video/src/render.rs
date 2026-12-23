//! Drawing frames, and the export that strings them together.

use std::path::Path;

use auris_core::Color;
use rayon::prelude::*;
use tiny_skia::{BlendMode, FillRule, Paint, Path as SkPath, PathBuilder, Pixmap, Rect, Transform};

use crate::chords::ChordOverlay;
use crate::lyrics::LyricOverlay;
use crate::meter::MeterOverlay;
use crate::style::{NoteColoring, NoteRollStyle};
use crate::visualizer::{MixAudio, VisualizerOverlay};
use crate::{Ffmpeg, NoteScore, ScoreAudioClip, ScoreNote, VideoError, VideoWriter};

/// How long the flash on a struck note takes to fade, in seconds.
const FLASH_SECONDS: f64 = 0.3;
/// How far a struck note is lifted towards white at the instant it is struck.
const FLASH_STRENGTH: f32 = 0.55;
/// Semitones of air above the highest note and below the lowest.
const PITCH_MARGIN: f64 = 2.0;
/// The fewest semitones the frame is divided into, so a melody of three notes does not fill the
/// screen with bars a fifth of its height each.
const MIN_PITCH_SPAN: f64 = 24.0;
/// How long the longest-lived spark of a struck note lasts, in seconds.
const SPARK_SECONDS: f64 = 0.75;
/// Sparks a note struck at full strength throws, at a particle amount of 1.
const SPARKS_PER_NOTE: f64 = 20.0;
/// How quickly a spark slows down: the time constant of its drag, in seconds.
const SPARK_DRAG: f64 = 0.22;
/// How much of the scroll a spark is carried along with, so the burst trails off with its note
/// instead of hanging at the playhead.
const SPARK_DRIFT: f64 = 0.5;
/// How far a struck note sinks at a sink amount of 1, as a fraction of one semitone's lane.
const SINK_DEPTH: f64 = 0.3;
/// Time constant of the press, in seconds: quick, like a key going down.
const SINK_PRESS: f64 = 0.025;
/// Time constant of the bounce that the press overshoots by and settles from.
const SINK_SETTLE: f64 = 0.12;
/// How far past its resting depth the press overshoots at first.
const SINK_OVERSHOOT: f64 = 0.6;
/// Time constant of the rise back to rest once the note is released.
const SINK_RELEASE: f64 = 0.07;
/// How much a fully pressed note is squashed, as a fraction of its height.
const SINK_SQUASH: f64 = 0.15;
/// How much faster the nearest track scrolls than the music, and the farthest slower, at a
/// parallax amount of 1: 0.15 is fifteen per cent either way.
const PARALLAX_SPEED: f64 = 0.15;
/// How far the farthest track is faded at a parallax amount of 1 or more, as a fraction of its
/// opacity: distance reads as haze.
const PARALLAX_FADE: f32 = 0.4;
/// How much thinner the farthest track's notes are drawn at a parallax amount of 1 or more.
const PARALLAX_SHRINK: f64 = 0.25;
/// Keep small previews on the calling thread to avoid worker scheduling overhead.
const PARALLEL_BACKDROP_PIXELS: u64 = 512 * 512;

/// A background picture, decoded once and scaled to the frame when a renderer is made.
#[derive(Clone, Debug)]
pub struct BackgroundImage(image::RgbaImage);

impl BackgroundImage {
    /// Reads a PNG, JPEG or WebP.
    pub fn load(path: &Path) -> Result<Self, VideoError> {
        image::open(path)
            .map(|decoded| Self(decoded.into_rgba8()))
            .map_err(|error| VideoError::Image {
                path: path.to_path_buf(),
                detail: error.to_string(),
            })
    }

    /// The picture's size in pixels.
    pub fn dimensions(&self) -> (u32, u32) {
        self.0.dimensions()
    }
}

/// Draws frames of one score in one style.
///
/// Everything that does not move — the background, the pitch layout, each track's colour — is
/// worked out once here, so a frame is a copy of the backdrop and a pass over the notes in view.
pub struct FrameRenderer {
    style: NoteRollStyle,
    score: NoteScore,
    backdrop: Pixmap,
    /// The chord names, outlined, when the style shows them and there are any.
    chords: Option<ChordOverlay>,
    /// The lyric lines, outlined, when the style shows them and there are any.
    lyrics: Option<LyricOverlay>,
    /// The tempo and the beat counter, when the style shows either.
    meter: Option<MeterOverlay>,
    /// The spectrum and stereogram visualisers, when the style shows either.
    visualizer: Option<VisualizerOverlay>,
    /// Rendered mix audio driving the visualisers, attached once the offline mix finishes.
    audio: Option<MixAudio>,
    /// How each track sits in depth, by track index.
    layers: Vec<Layer>,
    /// The order the notes are drawn in: one pass per track from the farthest to the nearest,
    /// or a single pass over every track (`None`) when the roll is flat.
    passes: Vec<Option<usize>>,
    /// The slowest any track scrolls, as a multiple of the music, which bounds how far back in
    /// time a frame has to look.
    slowest: f64,
    /// Top and bottom of the drawn pitch range, with the margins.
    high: f64,
    lane: f64,
    longest: f64,
    longest_audio: f64,
    low_pitch: f64,
    pitch_span: f64,
}

impl FrameRenderer {
    /// A renderer for `score` in `style`, reading the style's background picture if it has one.
    pub fn new(score: &NoteScore, style: &NoteRollStyle) -> Result<Self, VideoError> {
        let background = style
            .background_image
            .as_deref()
            .map(BackgroundImage::load)
            .transpose()?;
        Ok(Self::with_background(score, style, background.as_ref()))
    }

    /// A renderer with an already decoded background, which is how a preview redraws on every
    /// change of colour without reading the picture from disk again.
    pub fn with_background(
        score: &NoteScore,
        style: &NoteRollStyle,
        background: Option<&BackgroundImage>,
    ) -> Self {
        let style = style.sanitised();
        let score = if style.include_drums {
            score.clone()
        } else {
            score.without_drums()
        };
        let (low, high) = score.pitch_range().map_or((48.0, 72.0), |(low, high)| {
            (f64::from(low), f64::from(high))
        });
        let (mut low, mut high) = (low - PITCH_MARGIN, high + PITCH_MARGIN);
        let span = high - low + 1.0;
        if span < MIN_PITCH_SPAN {
            let grow = (MIN_PITCH_SPAN - span) / 2.0;
            low -= grow;
            high += grow;
        }
        let lane = f64::from(style.size.height) / (high - low + 1.0);
        let backdrop = backdrop(&style, background);
        let chords = if style.chords {
            ChordOverlay::new(&score)
        } else {
            None
        };
        let lyrics = if style.lyrics {
            LyricOverlay::new(&score)
        } else {
            None
        };
        let meter = MeterOverlay::new(&score, &style);
        let visualizer = VisualizerOverlay::new(&style);
        let (layers, passes) = layers(&score, style.parallax);
        let slowest = layers.iter().map(|layer| layer.speed).fold(1.0, f64::min);
        Self {
            chords,
            lyrics,
            meter,
            visualizer,
            audio: None,
            layers,
            passes,
            slowest,
            longest: score.longest(),
            longest_audio: score.longest_audio(),
            low_pitch: low + PITCH_MARGIN,
            pitch_span: (high - low - 2.0 * PITCH_MARGIN).max(1.0),
            style,
            score,
            backdrop,
            high,
            lane,
        }
    }

    /// Attaches the rendered stereo mix so the spectrum and stereogram visualisers react to it.
    pub fn set_audio(&mut self, audio: MixAudio) {
        self.audio = Some(audio);
    }

    /// The style actually drawn, after [`NoteRollStyle::sanitised`].
    pub fn style(&self) -> &NoteRollStyle {
        &self.style
    }

    /// A frame-sized canvas to draw into.
    pub fn canvas(&self) -> Pixmap {
        self.backdrop.clone()
    }

    /// Draws the moment `seconds` into `frame`, which must come from [`Self::canvas`].
    pub fn draw(&self, seconds: f64, frame: &mut Pixmap) {
        frame.data_mut().copy_from_slice(self.backdrop.data());
        let width = f64::from(self.style.size.width);
        let height = f64::from(self.style.size.height);
        let per_second = width / f64::from(self.style.seconds_visible);
        let playhead_x = f64::from(self.style.playhead) * width;

        if self.style.audio_waveforms && !self.score.audio_clips.is_empty() {
            self.draw_audio_waveforms(seconds, playhead_x, per_second, width, height, frame);
        }

        // The slowest track has the widest window of time in view; each pass narrows it to its
        // own track's.
        let earliest = seconds - playhead_x / (per_second * self.slowest);

        let first = self
            .score
            .notes
            .partition_point(|note| note.start < earliest - self.longest);
        let full_thickness = (self.lane * f64::from(self.style.note_thickness)).max(1.0);
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        for pass in &self.passes {
            let layer = pass.map_or(Layer::FLAT, |track| self.layers[track]);
            // A track's notes still meet the playhead at the moment they sound: only the speed
            // at which they approach it and leave it changes.
            let per_second = per_second * layer.speed;
            let left = seconds - playhead_x / per_second;
            let right = seconds + (width - playhead_x) / per_second;
            let thickness = full_thickness * layer.scale;
            let radius = thickness * f64::from(self.style.note_roundness);
            for note in &self.score.notes[first..] {
                if note.start > right {
                    break;
                }
                if note.end < left || pass.is_some_and(|track| note.track != track) {
                    continue;
                }
                self.draw_note(
                    note,
                    seconds,
                    playhead_x,
                    per_second,
                    (thickness, radius, layer.fade),
                    &mut paint,
                    frame,
                );
            }
        }

        if self.style.playhead_line {
            let (r, g, b) = self.style.playhead_color.rgb();
            paint.set_color_rgba8(r, g, b, 150);
            if let Some(line) = Rect::from_xywh(playhead_x as f32 - 1.0, 0.0, 2.0, height as f32) {
                frame.fill_rect(line, &paint, Transform::identity(), None);
            }
        }

        if self.style.particles > 0.0 {
            let struck = self
                .score
                .notes
                .partition_point(|note| note.start < seconds - SPARK_SECONDS);
            for note in &self.score.notes[struck..] {
                if note.start > seconds {
                    break;
                }
                let speed = self.layers.get(note.track).map_or(1.0, |layer| layer.speed);
                self.sparks(
                    note,
                    seconds - note.start,
                    playhead_x,
                    per_second * speed,
                    frame,
                );
            }
        }

        if let Some(chords) = &self.chords {
            chords.draw(&self.score, &self.style, seconds, frame);
        }
        if let Some(lyrics) = &self.lyrics {
            lyrics.draw(&self.score, &self.style, seconds, frame);
        }
        if let Some(meter) = &self.meter {
            meter.draw(&self.score, &self.style, seconds, frame);
        }
        if let Some(visualizer) = &self.visualizer {
            visualizer.draw(&self.style, self.audio.as_ref(), seconds, frame);
        }
    }

    /// Draws scrolling audio-track waveforms behind the MIDI notes.
    fn draw_audio_waveforms(
        &self,
        seconds: f64,
        playhead_x: f64,
        per_second: f64,
        width: f64,
        height: f64,
        frame: &mut Pixmap,
    ) {
        let left = seconds - playhead_x / per_second;
        let right = seconds + (width - playhead_x) / per_second;
        let first = self
            .score
            .audio_clips
            .partition_point(|clip| clip.start < left - self.longest_audio);

        let track_count = self.score.audio_tracks.len().max(1);
        let top_pad = height * 0.12;
        let usable_h = (height - 2.0 * top_pad).max(1.0);
        let lane_h = usable_h / track_count as f64;
        let max_half = (lane_h * 0.42).min(height * 0.22).max(4.0);

        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };

        for clip in &self.score.audio_clips[first..] {
            if clip.start > right {
                break;
            }
            if clip.end < left || clip.peaks.is_empty() {
                continue;
            }
            let lane_cy = top_pad + (clip.track as f64 + 0.5) * lane_h;
            let (r, g, b) = self.audio_color_of(clip.track);

            let clip_x0 = (playhead_x + (clip.start - seconds) * per_second).max(0.0);
            let clip_x1 = (playhead_x + (clip.end - seconds) * per_second).min(width);
            if clip_x1 <= clip_x0 {
                continue;
            }

            // Subtle centre baseline across the clip's visible span.
            let line_alpha = if clip.start <= seconds && seconds < clip.end {
                0.35
            } else {
                0.18
            };
            paint.set_color_rgba8(
                unit_byte(r),
                unit_byte(g),
                unit_byte(b),
                unit_byte(line_alpha),
            );
            if let Some(base) = Rect::from_xywh(
                clip_x0 as f32,
                (lane_cy - 0.5) as f32,
                (clip_x1 - clip_x0).max(1.0) as f32,
                1.0,
            ) {
                frame.fill_rect(base, &paint, Transform::identity(), None);
            }

            // Split at the playhead so played audio dims and upcoming audio stays clear.
            let played_end = clip_x1.min(playhead_x);
            if played_end > clip_x0 {
                let alpha = (0.48 * self.style.played_opacity).clamp(0.0, 1.0);
                if alpha > 0.0 {
                    paint.set_color_rgba8(
                        unit_byte(r),
                        unit_byte(g),
                        unit_byte(b),
                        unit_byte(alpha),
                    );
                    fill_waveform_span(
                        clip, seconds, playhead_x, per_second, clip_x0, played_end, lane_cy,
                        max_half, &paint, frame,
                    );
                }
            }

            let upcoming_start = clip_x0.max(playhead_x);
            if clip_x1 > upcoming_start {
                let alpha = (0.55 * self.style.upcoming_opacity).clamp(0.0, 1.0);
                if alpha > 0.0 {
                    paint.set_color_rgba8(
                        unit_byte(r),
                        unit_byte(g),
                        unit_byte(b),
                        unit_byte(alpha),
                    );
                    fill_waveform_span(
                        clip,
                        seconds,
                        playhead_x,
                        per_second,
                        upcoming_start,
                        clip_x1,
                        lane_cy,
                        max_half,
                        &paint,
                        frame,
                    );
                }
            }

            // Bright slice right at the playhead while the clip is sounding.
            if clip.start <= seconds && seconds < clip.end {
                let hi_x0 = (playhead_x - 3.0).max(clip_x0);
                let hi_x1 = (playhead_x + 3.0).min(clip_x1);
                if hi_x1 > hi_x0 {
                    let lift = |c: f32| c + (1.0 - c) * 0.45;
                    paint.set_color_rgba8(
                        unit_byte(lift(r)),
                        unit_byte(lift(g)),
                        unit_byte(lift(b)),
                        unit_byte(0.85),
                    );
                    fill_waveform_span(
                        clip, seconds, playhead_x, per_second, hi_x0, hi_x1, lane_cy, max_half,
                        &paint, frame,
                    );
                }
            }
        }
    }

    /// Colour of an audio track's waveform, following the style's colouring mode.
    fn audio_color_of(&self, track: usize) -> (f32, f32, f32) {
        let color = match self.style.coloring {
            NoteColoring::Track | NoteColoring::Pitch => self
                .score
                .audio_tracks
                .get(track)
                .map_or(self.style.single_color, |t| t.color),
            NoteColoring::Palette => {
                let offset = self.score.tracks.len() + track;
                self.style.palette[offset % self.style.palette.len()]
            }
            NoteColoring::Single => self.style.single_color,
        };
        unit_rgb(color)
    }

    /// Draws one note's bar at `seconds`, on a track scrolling `per_second` pixels a second.
    /// The tuple is the bar's height and corner radius at rest, and the opacity its depth leaves.
    #[allow(clippy::too_many_arguments)]
    fn draw_note(
        &self,
        note: &ScoreNote,
        seconds: f64,
        playhead_x: f64,
        per_second: f64,
        (thickness, radius, fade): (f64, f64, f32),
        paint: &mut Paint,
        frame: &mut Pixmap,
    ) {
        let x0 = playhead_x + (note.start - seconds) * per_second;
        let x1 = (playhead_x + (note.end - seconds) * per_second).max(x0 + 2.0);
        let press = self.press(note, seconds);
        let centre = self.centre(note, seconds, press);
        let thickness = thickness * (1.0 - SINK_SQUASH * press.min(1.0));
        let y0 = centre - thickness / 2.0;

        let (mut r, mut g, mut b) = self.color_of(note.track, note.pitch);
        let alpha = if note.end <= seconds {
            self.style.played_opacity
        } else if note.start > seconds {
            self.style.upcoming_opacity
        } else {
            if self.style.flash {
                let age = seconds - note.start;
                let lift = FLASH_STRENGTH * (-(age / FLASH_SECONDS)).exp() as f32;
                r += (1.0 - r) * lift;
                g += (1.0 - g) * lift;
                b += (1.0 - b) * lift;
            }
            1.0
        } * fade;
        if alpha <= 0.0 {
            return;
        }
        paint.set_color_rgba8(unit_byte(r), unit_byte(g), unit_byte(b), unit_byte(alpha));
        if let Some(path) = rounded_rect(x0, y0, x1 - x0, thickness, radius) {
            frame.fill_path(&path, paint, FillRule::Winding, Transform::identity(), None);
        }
        if self.style.velocity {
            draw_velocity_bar(
                x0,
                y0,
                x1 - x0,
                thickness,
                note.velocity,
                (r, g, b),
                alpha,
                paint,
                frame,
            );
        }
    }

    /// Pitch bend in semitones applied to `note` at `seconds`: active while sounding, and
    /// easing smoothly back to rest after release so notes do not snap back abruptly.
    fn bend(&self, note: &ScoreNote, seconds: f64) -> f64 {
        if !self.style.pitch_bend || seconds < note.start {
            return 0.0;
        }
        if seconds < note.end {
            self.score.bend_at(note.track, seconds)
        } else {
            self.score.bend_at(note.track, note.end) * (-(seconds - note.end) / SINK_RELEASE).exp()
        }
    }

    /// How far down a note is pressed at `seconds`: 0 at rest, 1 held, briefly more just after
    /// the strike as the press overshoots and settles, and falling back to 0 on release.
    fn press(&self, note: &ScoreNote, seconds: f64) -> f64 {
        if self.style.sink <= 0.0 || seconds < note.start {
            return 0.0;
        }
        let held = |age: f64| {
            (1.0 - (-age / SINK_PRESS).exp()) * (1.0 + SINK_OVERSHOOT * (-age / SINK_SETTLE).exp())
        };
        if seconds < note.end {
            held(seconds - note.start)
        } else {
            held(note.end - note.start) * (-(seconds - note.end) / SINK_RELEASE).exp()
        }
    }

    /// Where a note's bar is centred, shifted by active pitch bend and lowered by `press`.
    fn centre(&self, note: &ScoreNote, seconds: f64, press: f64) -> f64 {
        let bend = self.bend(note, seconds);
        let rest = (self.high - (f64::from(note.pitch) + bend) + 0.5) * self.lane;
        rest + press * SINK_DEPTH * f64::from(self.style.sink) * self.lane
    }

    /// The burst of a note struck `age` seconds ago: a flare where it met the playhead and a
    /// spray of sparks that slow, shrink and fade as they are carried off with the music.
    ///
    /// Every spark is a function of the note and the time alone, seeded by the note, so any
    /// frame can be drawn on its own — the preview jumps about, and the export never has to
    /// simulate the frames before the one it is drawing.
    fn sparks(
        &self,
        note: &ScoreNote,
        age: f64,
        playhead_x: f64,
        per_second: f64,
        frame: &mut Pixmap,
    ) {
        let (r, g, b) = self.color_of(note.track, note.pitch);
        let lift = |channel: f32| channel + (1.0 - channel) * 0.4;
        let (r, g, b) = (unit_byte(lift(r)), unit_byte(lift(g)), unit_byte(lift(b)));
        let mut paint = Paint {
            anti_alias: true,
            blend_mode: BlendMode::Plus,
            ..Paint::default()
        };
        let height = f64::from(self.style.size.height);
        let at = note.start + age;
        let centre = self.centre(note, at, self.press(note, at));
        let strength = 0.35 + 0.65 * f64::from(note.velocity);
        let drift = per_second * SPARK_DRIFT * age;

        // The flare: a disc that swells and fades in the first third of the burst.
        let flare = age / (SPARK_SECONDS / 3.0);
        if flare < 1.0 {
            let radius = self.lane * f64::from(self.style.note_thickness) * (0.8 + 2.4 * flare);
            let alpha = 0.7 * strength * (1.0 - flare).powi(2);
            paint.set_color_rgba8(r, g, b, unit_byte(alpha as f32));
            if let Some(disc) = PathBuilder::from_circle(
                (playhead_x - drift) as f32,
                centre as f32,
                radius.max(1.0) as f32,
            ) {
                frame.fill_path(
                    &disc,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }

        let count = (SPARKS_PER_NOTE * f64::from(self.style.particles) * strength).round() as u32;
        let mut seed =
            note.start.to_bits() ^ (u64::from(note.pitch) << 56) ^ ((note.track as u64) << 48);
        let size = (self.lane * 0.3).min(height * 0.008).max(1.5);
        for _ in 0..count {
            let mut next = || (splitmix(&mut seed) >> 11) as f64 / (1u64 << 53) as f64;
            let life = SPARK_SECONDS * (0.45 + 0.55 * next());
            let along = age / life;
            let angle = next() * std::f64::consts::TAU;
            let speed = height * (0.25 + 0.75 * next()) * strength;
            let grain = 0.5 + next();
            if along >= 1.0 {
                continue;
            }
            let travel = speed * SPARK_DRAG * (1.0 - (-age / SPARK_DRAG).exp());
            let x = playhead_x - drift + angle.cos() * travel;
            let y = centre + angle.sin() * travel;
            let radius = (size * grain * (1.0 - along)).max(0.6);
            let alpha = (1.0 - along).powf(1.5);
            // A soft halo under a bright core, which is what reads as light rather than as dots.
            for (scale, strength) in [(2.6, 0.22), (1.0, 1.0)] {
                paint.set_color_rgba8(r, g, b, unit_byte((alpha * strength) as f32));
                if let Some(dot) =
                    PathBuilder::from_circle(x as f32, y as f32, (radius * scale) as f32)
                {
                    frame.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        }
    }

    /// The colour of a note on `track` at `pitch`, each channel from 0 to 1.
    fn color_of(&self, track: usize, pitch: u8) -> (f32, f32, f32) {
        let color = match self.style.coloring {
            NoteColoring::Track => self
                .score
                .tracks
                .get(track)
                .map_or(self.style.single_color, |track| track.color),
            NoteColoring::Palette => self.style.palette[track % self.style.palette.len()],
            NoteColoring::Single => self.style.single_color,
            NoteColoring::Pitch => {
                let along =
                    ((f64::from(pitch) - self.low_pitch) / self.pitch_span).clamp(0.0, 1.0) as f32;
                let hue = self.style.low_hue + (self.style.high_hue - self.style.low_hue) * along;
                return hsv(hue, 0.78, 1.0);
            }
        };
        unit_rgb(color)
    }
}

/// Where one track sits in depth.
#[derive(Copy, Clone, Debug, PartialEq)]
struct Layer {
    /// How fast its notes scroll, as a multiple of the music's own speed: above 1 for the near
    /// tracks, below for the far ones.
    speed: f64,
    /// What its notes' opacity is multiplied by.
    fade: f32,
    /// What its notes' height is multiplied by.
    scale: f64,
}

impl Layer {
    /// A track in the plane of the playhead, as every track is when the roll is flat.
    const FLAT: Self = Self {
        speed: 1.0,
        fade: 1.0,
        scale: 1.0,
    };
}

/// The depth of every track of `score` at a parallax `amount`, and the order to draw them in.
///
/// The tracks that have notes are spread evenly from near to far in arrangement order — the
/// first track nearest — and a track in the middle stays in the plane of the playhead. A
/// score of one track, or an amount of 0, is flat.
fn layers(score: &NoteScore, amount: f32) -> (Vec<Layer>, Vec<Option<usize>>) {
    let mut layers = vec![Layer::FLAT; score.tracks.len()];
    let mut heard = vec![false; score.tracks.len()];
    for note in &score.notes {
        if let Some(heard) = heard.get_mut(note.track) {
            *heard = true;
        }
    }
    let sounding: Vec<usize> = (0..heard.len()).filter(|&track| heard[track]).collect();
    if amount <= 0.0 || sounding.len() < 2 {
        return (layers, vec![None]);
    }
    let amount = f64::from(amount);
    let haze = amount.min(1.0);
    let last = (sounding.len() - 1) as f64;
    for (rank, &track) in sounding.iter().enumerate() {
        // +1 nearest, -1 farthest.
        let near = 1.0 - 2.0 * rank as f64 / last;
        let far = (1.0 - near) / 2.0;
        layers[track] = Layer {
            speed: 1.0 + PARALLAX_SPEED * amount * near,
            fade: 1.0 - PARALLAX_FADE * (haze * far) as f32,
            scale: 1.0 - PARALLAX_SHRINK * haze * far,
        };
    }
    // Far to near, so the near tracks pass in front.
    let passes = sounding.iter().rev().map(|&track| Some(track)).collect();
    (layers, passes)
}

/// The next number of a SplitMix64 sequence: cheap, and the same on every platform.
fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

/// The background colour, with the picture scaled to cover the frame and faded towards it.
fn backdrop(style: &NoteRollStyle, background: Option<&BackgroundImage>) -> Pixmap {
    let (width, height) = (style.size.width, style.size.height);
    let mut pixmap = Pixmap::new(width, height).expect("a sanitised size is never zero");
    let (br, bg, bb) = style.background.rgb();
    pixmap.fill(tiny_skia::Color::from_rgba8(br, bg, bb, 255));
    let Some(BackgroundImage(picture)) = background else {
        return pixmap;
    };
    let (iw, ih) = picture.dimensions();
    if iw == 0 || ih == 0 {
        return pixmap;
    }
    // Cover: scale until both sides are filled, then crop the middle.
    let scale = (f64::from(width) / f64::from(iw)).max(f64::from(height) / f64::from(ih));
    let sw = ((f64::from(iw) * scale).ceil() as u32).max(width);
    let sh = ((f64::from(ih) * scale).ceil() as u32).max(height);
    let scaled = image::imageops::resize(picture, sw, sh, image::imageops::FilterType::Triangle);
    let (ox, oy) = ((sw - width) / 2, (sh - height) / 2);
    let dim = style.background_dim;
    let back = [f32::from(br), f32::from(bg), f32::from(bb)];
    let pixels = u64::from(width) * u64::from(height);
    let data = pixmap.data_mut();
    let write_row = |(y, row): (usize, &mut [u8])| {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let source = scaled.get_pixel(x as u32 + ox, y as u32 + oy).0;
            // Over the background colour, then faded towards it: the frame stays opaque, so
            // premultiplied and straight alpha are the same bytes.
            let alpha = f32::from(source[3]) / 255.0;
            for channel in 0..3 {
                let over = f32::from(source[channel]) * alpha + back[channel] * (1.0 - alpha);
                let faded = over * (1.0 - dim) + back[channel] * dim;
                pixel[channel] = faded.round().clamp(0.0, 255.0) as u8;
            }
            pixel[3] = 255;
        }
    };
    let row_bytes = width as usize * 4;
    if pixels >= PARALLEL_BACKDROP_PIXELS {
        data.par_chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(write_row);
    } else {
        data.chunks_exact_mut(row_bytes)
            .enumerate()
            .for_each(write_row);
    }
    pixmap
}

/// tiny-skia 0.11's antialiased rectangle fast path asserts when two partial
/// columns surround zero whole columns. Keep fractional coverage via a path.
pub(crate) fn fill_bar(frame: &mut Pixmap, bar: Rect, paint: &Paint) {
    if bar.width() < 2.0 {
        let path = PathBuilder::from_rect(bar);
        frame.fill_path(&path, paint, FillRule::Winding, Transform::identity(), None);
    } else {
        frame.fill_rect(bar, paint, Transform::identity(), None);
    }
}

/// Draws the piano-roll style velocity bar horizontally across the middle of a note.
#[allow(clippy::too_many_arguments)]
fn draw_velocity_bar(
    x0: f64,
    y0: f64,
    width: f64,
    height: f64,
    velocity: f32,
    (r, g, b): (f32, f32, f32),
    alpha: f32,
    paint: &mut Paint,
    frame: &mut Pixmap,
) {
    let inset = (height * 0.16).clamp(1.5, 4.0);
    let span = width - inset * 2.0;
    if span < 6.0 || height < 5.0 {
        return;
    }
    let bar_h = (height / 5.0).clamp(1.0, (height * 0.3).max(1.0));
    let filled = (span * f64::from(velocity.clamp(0.0, 1.0))).max(1.0);
    // Match the piano roll's contrast choice: dark ink on bright notes, light ink on dark ones.
    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let ink = if luma > 0.55 { 0u8 } else { 255u8 };
    paint.set_color_rgba8(ink, ink, ink, unit_byte(alpha * 0.8));
    if let Some(bar) = Rect::from_xywh(
        (x0 + inset) as f32,
        (y0 + (height - bar_h) * 0.5) as f32,
        filled as f32,
        bar_h as f32,
    ) {
        fill_bar(frame, bar, paint);
    }
}

/// Fills a closed waveform envelope polygon for `clip` across screen columns `[x0, x1]`.
#[allow(clippy::too_many_arguments)]
fn fill_waveform_span(
    clip: &ScoreAudioClip,
    seconds: f64,
    playhead_x: f64,
    per_second: f64,
    x0: f64,
    x1: f64,
    lane_cy: f64,
    max_half: f64,
    paint: &Paint,
    frame: &mut Pixmap,
) {
    let duration = clip.end - clip.start;
    if duration <= 0.0 || clip.peaks.is_empty() || x1 <= x0 {
        return;
    }
    let buckets = clip.peaks.len();
    let step = if x1 - x0 > 400.0 { 2.0 } else { 1.0 };
    let count = (((x1 - x0) / step).ceil() as usize).max(1) + 1;
    let mut cols: Vec<(f32, f32, f32)> = Vec::with_capacity(count);

    for i in 0..count {
        let x = (x0 + i as f64 * step).min(x1);
        let t_left = seconds + (x - playhead_x) / per_second;
        let t_right = seconds + ((x + step).min(x1) - playhead_x) / per_second;
        let b0 = (((t_left - clip.start) / duration) * buckets as f64)
            .floor()
            .clamp(0.0, (buckets - 1) as f64) as usize;
        let b1 = (((t_right - clip.start) / duration) * buckets as f64)
            .ceil()
            .clamp(1.0, buckets as f64) as usize;
        let (mut lo, mut hi) = clip.peaks[b0];
        for &(p_lo, p_hi) in &clip.peaks[b0..b1.max(b0 + 1).min(buckets)] {
            if p_lo < lo {
                lo = p_lo;
            }
            if p_hi > hi {
                hi = p_hi;
            }
        }
        let y_top = (lane_cy - f64::from(hi.clamp(-1.0, 1.0)) * max_half) as f32;
        let y_bot = (lane_cy - f64::from(lo.clamp(-1.0, 1.0)) * max_half) as f32;
        cols.push((x as f32, y_top.min(y_bot), y_top.max(y_bot)));
    }
    if cols.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(cols[0].0, cols[0].1);
    for &(x, y_top, _) in &cols[1..] {
        pb.line_to(x, y_top);
    }
    for &(x, _, y_bot) in cols.iter().rev() {
        pb.line_to(x, y_bot);
    }
    pb.close();
    if let Some(path) = pb.finish() {
        frame.fill_path(&path, paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn rounded_rect(x: f64, y: f64, width: f64, height: f64, radius: f64) -> Option<SkPath> {
    let (x, y, w, h) = (x as f32, y as f32, width as f32, height as f32);
    let r = (radius as f32).min(w / 2.0).min(h / 2.0).max(0.0);
    if r < 0.5 {
        return Some(PathBuilder::from_rect(Rect::from_xywh(x, y, w, h)?));
    }
    let mut path = PathBuilder::new();
    path.move_to(x + r, y);
    path.line_to(x + w - r, y);
    path.quad_to(x + w, y, x + w, y + r);
    path.line_to(x + w, y + h - r);
    path.quad_to(x + w, y + h, x + w - r, y + h);
    path.line_to(x + r, y + h);
    path.quad_to(x, y + h, x, y + h - r);
    path.line_to(x, y + r);
    path.quad_to(x, y, x + r, y);
    path.close();
    path.finish()
}

fn unit_rgb(color: Color) -> (f32, f32, f32) {
    let (r, g, b) = color.rgb();
    (
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    )
}

fn unit_byte(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Hue in degrees, saturation and value from 0 to 1, to RGB from 0 to 1.
fn hsv(hue: f32, saturation: f32, value: f32) -> (f32, f32, f32) {
    let hue = hue.rem_euclid(360.0) / 60.0;
    let chroma = value * saturation;
    let x = chroma * (1.0 - (hue % 2.0 - 1.0).abs());
    let (r, g, b) = match hue as u32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let m = value - chroma;
    (r + m, g + m, b + m)
}

/// Draws `seconds` of `score` and encodes it with the audio in `audio` into an `.mp4` at
/// `output`.
///
/// The video is longer than the music by the style's [`NoteRollStyle::lead_in`] before it and
/// [`NoteRollStyle::tail`] after it. During the lead-in the frames are the moments before the
/// song starts, so the first notes are already in view and coming in, and the audio is
/// silent until they reach the playhead.
///
/// The file is written beside `output` under a temporary name and moved into place only once
/// ffmpeg has finished it, so a cancelled or failed export leaves whatever was there before.
/// `progress` hears the fraction done before every frame and answers whether to go on; `false`
/// stops the export with [`VideoError::Cancelled`].
pub fn render_video(
    renderer: &FrameRenderer,
    ffmpeg: &Ffmpeg,
    audio: Option<&Path>,
    seconds: f64,
    output: &Path,
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<u64, VideoError> {
    encode_frames(renderer, seconds, output, progress, |staging| {
        let style = renderer.style();
        VideoWriter::start(
            ffmpeg,
            style.size,
            style.fps,
            audio,
            f64::from(style.lead_in),
            staging.path(),
        )
    })
}

/// Renders the same score and soundtrack to MP4 using Android's system encoders.
///
/// The optional WAV is a stereo, 32-bit float mix. The style's lead-in and tail are silent.
#[cfg(target_os = "android")]
pub fn render_android_video(
    renderer: &FrameRenderer,
    audio: Option<&Path>,
    seconds: f64,
    output: &Path,
    progress: &mut dyn FnMut(f32) -> bool,
) -> Result<u64, VideoError> {
    encode_frames(renderer, seconds, output, progress, |staging| {
        crate::android::Writer::start(renderer.style(), audio, staging.as_file())
    })
}

pub(crate) trait FrameEncoder {
    fn frame(&mut self, index: u64, rgba: &[u8]) -> Result<(), VideoError>;
    fn complete(self, frames: u64) -> Result<(), VideoError>;
}

impl FrameEncoder for VideoWriter {
    fn frame(&mut self, _: u64, rgba: &[u8]) -> Result<(), VideoError> {
        self.write_frame(rgba)
    }

    fn complete(self, _: u64) -> Result<(), VideoError> {
        self.finish()
    }
}

fn encode_frames<Encoder: FrameEncoder>(
    renderer: &FrameRenderer,
    seconds: f64,
    output: &Path,
    progress: &mut dyn FnMut(f32) -> bool,
    start: impl FnOnce(&tempfile::NamedTempFile) -> Result<Encoder, VideoError>,
) -> Result<u64, VideoError> {
    let style = renderer.style();
    let fps = style.fps;
    let lead_in = f64::from(style.lead_in);
    let total = lead_in + seconds.max(0.0) + f64::from(style.tail);
    let frames = ((total * f64::from(fps)).ceil() as u64).max(1);
    let folder = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let staging = tempfile::Builder::new()
        .prefix(".auris-video-")
        .suffix(".mp4")
        .tempfile_in(folder)?;
    let mut writer = start(&staging)?;
    let mut frame = renderer.canvas();
    for index in 0..frames {
        if !progress(index as f32 / frames as f32) {
            return Err(VideoError::Cancelled);
        }
        renderer.draw(index as f64 / f64::from(fps) - lead_in, &mut frame);
        writer.frame(index, frame.data())?;
    }
    writer.complete(frames)?;
    // Asked once more after the encoder has finished: the last moment the old file can still be
    // kept.
    if !progress(1.0) {
        return Err(VideoError::Cancelled);
    }
    staging
        .persist(output)
        .map_err(|error| VideoError::Io(error.error))?;
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    mod backdrop_tests;
    use crate::{ScoreTrack, VideoSize};

    fn score() -> NoteScore {
        NoteScore {
            tracks: vec![ScoreTrack {
                name: "Lead".into(),
                color: Color(0xff0000),
                drum: false,
                bends: Vec::new(),
            }],
            notes: vec![
                ScoreNote {
                    start: 1.0,
                    end: 2.0,
                    pitch: 60,
                    velocity: 1.0,
                    track: 0,
                },
                ScoreNote {
                    start: 3.0,
                    end: 4.0,
                    pitch: 72,
                    velocity: 1.0,
                    track: 0,
                },
            ],
            audio_tracks: Vec::new(),
            audio_clips: Vec::new(),
            chords: Vec::new(),
            lyrics: Vec::new(),
            tempos: Vec::new(),
            beats: Vec::new(),
        }
    }

    fn style() -> NoteRollStyle {
        NoteRollStyle {
            size: VideoSize::new(200, 100),
            seconds_visible: 4.0,
            playhead: 0.5,
            playhead_line: false,
            flash: false,
            particles: 0.0,
            sink: 0.0,
            upcoming_opacity: 1.0,
            played_opacity: 1.0,
            background: Color(0x000000),
            coloring: NoteColoring::Track,
            audio_waveforms: false,
            velocity: false,
            pitch_bend: false,
            spectrum: false,
            stereogram: false,
            chords: false,
            lyrics: false,
            tempo: false,
            beat_counter: false,
            ..NoteRollStyle::default()
        }
    }

    fn pixel(frame: &Pixmap, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * frame.width() + x) * 4) as usize;
        frame.data()[at..at + 4].try_into().unwrap()
    }

    /// The row a pitch's bar is centred on.
    fn row_of(renderer: &FrameRenderer, pitch: u8) -> u32 {
        ((renderer.high - f64::from(pitch) + 0.5) * renderer.lane) as u32
    }

    #[test]
    fn a_note_crosses_the_playhead_when_it_sounds() {
        let renderer = FrameRenderer::with_background(&score(), &style(), None);
        let mut frame = renderer.canvas();
        // 4 s across 200 px is 50 px a second; the playhead is at x = 100.
        renderer.draw(1.5, &mut frame);
        let row = row_of(&renderer, 60);
        assert_eq!(
            pixel(&frame, 100, row),
            [255, 0, 0, 255],
            "sounding at the playhead"
        );
        assert_eq!(pixel(&frame, 70, row), [0, 0, 0, 255], "began at x = 75");
        assert_eq!(pixel(&frame, 130, row), [0, 0, 0, 255], "ends at x = 125");
        // The second note starts 1.5 s later: 75 px to the right.
        let high = row_of(&renderer, 72);
        assert!(high < row, "higher pitches are drawn higher up");
        assert_eq!(pixel(&frame, 180, high), [255, 0, 0, 255]);
        assert_eq!(pixel(&frame, 170, high), [0, 0, 0, 255]);
    }

    /// Two tracks, one note each, both starting at 2 s on different pitches.
    fn two_tracks() -> NoteScore {
        let mut score = score();
        score.tracks.push(ScoreTrack {
            name: "Bass".into(),
            color: Color(0x00ff00),
            drum: false,
            bends: Vec::new(),
        });
        score.notes = vec![
            ScoreNote {
                start: 2.0,
                end: 2.5,
                pitch: 72,
                velocity: 1.0,
                track: 0,
            },
            ScoreNote {
                start: 2.0,
                end: 2.5,
                pitch: 60,
                velocity: 1.0,
                track: 1,
            },
        ];
        score
    }

    /// The first column from the left in `row` that is not background.
    fn leading_edge(frame: &Pixmap, row: u32) -> Option<u32> {
        (0..frame.width()).find(|&x| pixel(frame, x, row)[..3] != [0, 0, 0])
    }

    #[test]
    fn parallax_spreads_tracks_in_depth_but_every_note_meets_the_playhead_on_time() {
        let style = NoteRollStyle {
            parallax: 1.0,
            ..style()
        };
        let renderer = FrameRenderer::with_background(&two_tracks(), &style, None);
        assert_eq!(renderer.layers[0].speed, 1.0 + PARALLAX_SPEED);
        assert_eq!(renderer.layers[1].speed, 1.0 - PARALLAX_SPEED);
        assert_eq!(renderer.passes, vec![Some(1), Some(0)], "far first");
        let (near, far) = (row_of(&renderer, 72), row_of(&renderer, 60));
        let mut frame = renderer.canvas();

        // A second early, 50 px a second: the near track is 15 % further out (57.5 px), the
        // far one 15 % nearer in (42.5 px). The half-covered column is anti-aliased.
        renderer.draw(1.0, &mut frame);
        assert_eq!(leading_edge(&frame, near), Some(157));
        assert_eq!(leading_edge(&frame, far), Some(142));

        // At the moment they sound, both are at the playhead.
        renderer.draw(2.0, &mut frame);
        assert_eq!(leading_edge(&frame, near), Some(100));
        assert_eq!(leading_edge(&frame, far), Some(100));

        // The near track is drawn at full strength, the far one through haze.
        let near_colour = pixel(&frame, 105, near);
        let far_colour = pixel(&frame, 105, far);
        assert_eq!(near_colour, [255, 0, 0, 255]);
        assert_eq!(
            far_colour,
            [0, unit_byte(1.0 - PARALLAX_FADE), 0, 255],
            "faded by its distance"
        );
    }

    #[test]
    fn a_flat_roll_and_a_single_track_have_no_depth() {
        let flat = FrameRenderer::with_background(&two_tracks(), &style(), None);
        assert_eq!(flat.passes, vec![None]);
        assert!(flat.layers.iter().all(|layer| *layer == Layer::FLAT));
        let single = FrameRenderer::with_background(
            &score(),
            &NoteRollStyle {
                parallax: 2.0,
                ..style()
            },
            None,
        );
        assert_eq!(single.passes, vec![None]);
        assert_eq!(single.layers, vec![Layer::FLAT]);
    }

    #[test]
    fn played_notes_fade_and_struck_notes_flash() {
        let style = NoteRollStyle {
            played_opacity: 0.5,
            flash: true,
            ..style()
        };
        let renderer = FrameRenderer::with_background(&score(), &style, None);
        let mut frame = renderer.canvas();
        renderer.draw(2.5, &mut frame);
        let row = row_of(&renderer, 60);
        // Finished half a second ago, so it sits 25 px left of the playhead at half strength.
        assert_eq!(pixel(&frame, 70, row), [128, 0, 0, 255]);
        renderer.draw(3.0, &mut frame);
        let high = row_of(&renderer, 72);
        let struck = pixel(&frame, 102, high);
        assert_eq!(struck[0], 255);
        assert!(
            struck[1] > 100,
            "lifted towards white at the strike: {struck:?}"
        );
    }

    #[test]
    fn a_struck_note_throws_sparks_that_die_away() {
        let style = NoteRollStyle {
            particles: 1.0,
            ..style()
        };
        let lit_away_from_the_note = |style: &NoteRollStyle, seconds: f64| {
            let renderer = FrameRenderer::with_background(&score(), style, None);
            let row = i64::from(row_of(&renderer, 60));
            let band = (renderer.lane * 0.5).ceil() as i64;
            let mut frame = renderer.canvas();
            renderer.draw(seconds, &mut frame);
            let lit = (0..frame.height())
                .filter(|&y| (i64::from(y) - row).abs() > band)
                // Left of where the next note, a twelfth higher, comes into view.
                .flat_map(|y| (0..150).map(move |x| (x, y)))
                .filter(|&(x, y)| pixel(&frame, x, y)[..3] != [0, 0, 0])
                .count();
            (lit, frame)
        };
        assert_eq!(
            lit_away_from_the_note(&style, 0.99).0,
            0,
            "nothing before the strike"
        );
        let (burst, first) = lit_away_from_the_note(&style, 1.1);
        assert!(burst > 10, "a burst just after the strike: {burst} pixels");
        assert_eq!(
            first.data(),
            lit_away_from_the_note(&style, 1.1).1.data(),
            "a frame is the same however often it is drawn"
        );
        assert_eq!(
            lit_away_from_the_note(&style, 1.0 + SPARK_SECONDS + 0.01).0,
            0,
            "gone once spent"
        );
        let off = NoteRollStyle {
            particles: 0.0,
            ..style
        };
        assert_eq!(
            lit_away_from_the_note(&off, 1.1).0,
            0,
            "and none when turned off"
        );
    }

    #[test]
    fn a_sounding_note_sinks_and_rises_again_when_released() {
        let style = NoteRollStyle {
            size: VideoSize::new(200, 400),
            sink: 1.0,
            ..style()
        };
        let renderer = FrameRenderer::with_background(&score(), &style, None);
        // The lowest lit row in the note's column, which moves down as it is pressed.
        let bottom = |seconds: f64| {
            let mut frame = renderer.canvas();
            renderer.draw(seconds, &mut frame);
            let x = (100.0 + (1.5 - seconds) * 50.0) as u32;
            (0..frame.height())
                .rev()
                .find(|&y| pixel(&frame, x, y)[0] > 0 && (y as f64) < renderer.lane * 20.0)
                .unwrap()
        };
        let rest = bottom(0.9);
        let held = bottom(1.5);
        let lane = renderer.lane;
        assert!(
            f64::from(held - rest) > lane * 0.15,
            "pressed down while it sounds: {rest} -> {held}, lane {lane}"
        );
        let bounce = bottom(1.04);
        assert!(
            bounce > held,
            "overshoots just after the strike: {bounce} vs {held}"
        );
        assert_eq!(bottom(2.6), rest, "back at rest once released");
        let still =
            FrameRenderer::with_background(&score(), &NoteRollStyle { sink: 0.0, ..style }, None);
        assert_eq!(
            still.press(&score().notes[0], 1.5),
            0.0,
            "and still when turned off"
        );
    }

    #[test]
    fn pitch_colouring_runs_from_the_low_hue_to_the_high_hue() {
        let style = NoteRollStyle {
            coloring: NoteColoring::Pitch,
            low_hue: 120.0,
            high_hue: 240.0,
            ..style()
        };
        let renderer = FrameRenderer::with_background(&score(), &style, None);
        let (r, g, b) = renderer.color_of(0, 60);
        assert!(g > r && g > b, "lowest pitch is green: {r} {g} {b}");
        let (r, g, b) = renderer.color_of(0, 72);
        assert!(b > r && b > g, "highest pitch is blue: {r} {g} {b}");
    }

    #[test]
    fn a_background_picture_covers_the_frame_and_is_dimmed() {
        let picture = BackgroundImage(image::RgbaImage::from_pixel(
            10,
            40,
            image::Rgba([200, 100, 0, 255]),
        ));
        let style = NoteRollStyle {
            background_dim: 0.5,
            background: Color(0x000000),
            ..style()
        };
        let renderer =
            FrameRenderer::with_background(&NoteScore::default(), &style, Some(&picture));
        let mut frame = renderer.canvas();
        renderer.draw(0.0, &mut frame);
        for (x, y) in [(0, 0), (199, 99), (100, 50)] {
            assert_eq!(pixel(&frame, x, y), [100, 50, 0, 255]);
        }
    }

    #[test]
    fn a_video_is_encoded_when_ffmpeg_is_installed() {
        let Ok(ffmpeg) = Ffmpeg::detect() else {
            eprintln!("ffmpeg is not installed; skipping the encode");
            return;
        };
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("roll.mp4");
        let style = NoteRollStyle {
            fps: 10,
            chords: true,
            lead_in: 0.0,
            tail: 0.0,
            ..style()
        };
        let mut score = score();
        score.chords.push(crate::ScoreChord {
            start: 0.0,
            end: 2.0,
            name: "C".into(),
        });
        let renderer = FrameRenderer::with_background(&score, &style, None);
        let mut last = 0.0;
        let frames = render_video(&renderer, &ffmpeg, None, 2.0, &output, &mut |fraction| {
            last = fraction;
            true
        })
        .unwrap();
        assert_eq!(frames, 20);
        assert_eq!(last, 1.0);
        let bytes = std::fs::read(&output).unwrap();
        assert_eq!(&bytes[4..8], b"ftyp", "an ISO media file");
        let leftovers = std::fs::read_dir(folder.path()).unwrap().count();
        assert_eq!(leftovers, 1, "the staging file was moved, not copied");
    }

    #[test]
    fn a_cancelled_export_leaves_nothing_behind() {
        let Ok(ffmpeg) = Ffmpeg::detect() else {
            return;
        };
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().join("roll.mp4");
        let renderer = FrameRenderer::with_background(&score(), &style(), None);
        let result = render_video(&renderer, &ffmpeg, None, 2.0, &output, &mut |_| false);
        assert!(matches!(result, Err(VideoError::Cancelled)));
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_padded_video_is_longer_by_its_lead_in_and_tail_and_its_audio_starts_late() {
        let Ok(ffmpeg) = Ffmpeg::detect() else {
            return;
        };
        let Some(probe) = ffprobe(&ffmpeg) else {
            eprintln!("ffprobe is not installed; skipping the measurement");
            return;
        };
        let folder = tempfile::tempdir().unwrap();
        // One second of a tone, so where the sound starts can be read back.
        let wav = folder.path().join("tone.wav");
        let made = std::process::Command::new(ffmpeg.path())
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
            ])
            .args(["-ar", "8000", "-y"])
            .arg(&wav)
            .status()
            .unwrap();
        assert!(made.success());

        let output = folder.path().join("padded.mp4");
        let style = NoteRollStyle {
            fps: 10,
            lead_in: 1.5,
            tail: 0.5,
            ..style()
        };
        let renderer = FrameRenderer::with_background(&score(), &style, None);
        let frames =
            render_video(&renderer, &ffmpeg, Some(&wav), 1.0, &output, &mut |_| true).unwrap();
        assert_eq!(frames, 30, "1.5 s + 1 s + 0.5 s at 10 fps");

        let duration = |stream: &str| -> f64 {
            let out = std::process::Command::new(&probe)
                .args(["-v", "error", "-select_streams", stream])
                .args(["-show_entries", "stream=duration", "-of", "csv=p=0"])
                .arg(&output)
                .output()
                .unwrap();
            String::from_utf8_lossy(&out.stdout).trim().parse().unwrap()
        };
        let video = duration("v:0");
        let audio = duration("a:0");
        assert!((video - 3.0).abs() < 0.05, "video {video}");
        assert!(
            (audio - 3.0).abs() < 0.15,
            "audio padded to the end: {audio}"
        );

        // Decode the soundtrack and find the first loud sample.
        let pcm = std::process::Command::new(ffmpeg.path())
            .args(["-v", "error", "-i"])
            .arg(&output)
            .args([
                "-map", "0:a:0", "-ac", "1", "-ar", "8000", "-f", "s16le", "-",
            ])
            .output()
            .unwrap()
            .stdout;
        let first = pcm
            .as_chunks::<2>()
            .0
            .iter()
            .position(|pair| i16::from_le_bytes(*pair).abs() > 1_000)
            .expect("the tone is in the soundtrack");
        let onset = first as f64 / 8000.0;
        assert!(
            (onset - 1.5).abs() < 0.08,
            "the sound starts after the lead-in: {onset}"
        );
    }

    #[test]
    fn minimum_velocity_bar_straddles_two_pixel_columns() {
        let mut frame = Pixmap::new(16, 16).unwrap();
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        // The 1.6 px inset puts the one-pixel bar at x = 1.6..2.6.
        draw_velocity_bar(
            0.0,
            0.0,
            12.0,
            10.0,
            0.01,
            (0.0, 0.0, 0.0),
            1.0,
            &mut paint,
            &mut frame,
        );
        for x in [1, 2] {
            assert!((1..204).contains(&frame.pixel(x, 4).unwrap().alpha()));
        }
        assert_eq!(frame.pixel(3, 4).unwrap().alpha(), 0);
    }

    #[test]
    fn velocity_bar_length_scales_with_note_velocity() {
        let mut s = score();
        s.notes = vec![
            ScoreNote {
                start: 1.0,
                end: 2.0,
                pitch: 60,
                velocity: 0.25,
                track: 0,
            },
            ScoreNote {
                start: 1.0,
                end: 2.0,
                pitch: 72,
                velocity: 1.0,
                track: 0,
            },
        ];
        let style = NoteRollStyle {
            size: VideoSize::new(400, 240),
            note_thickness: 0.85,
            velocity: true,
            ..style()
        };
        let renderer = FrameRenderer::with_background(&s, &style, None);
        let mut frame = renderer.canvas();
        renderer.draw(1.5, &mut frame);

        // Note spans x = 150..250 (width 100). At x = 230 (80% across), the 1.0 velocity bar
        // reaches it while the 0.25 bar stopped well before it.
        let low_vel_row = row_of(&renderer, 60);
        let high_vel_row = row_of(&renderer, 72);
        let low_right = pixel(&frame, 230, low_vel_row);
        let high_right = pixel(&frame, 230, high_vel_row);
        // Dark red note [255, 0, 0] has luma ~0.21 -> white velocity bar lifts green/blue.
        assert!(
            high_right[1] > 120,
            "full-velocity bar reaches the right side: {high_right:?}"
        );
        assert!(
            low_right[1] < 20,
            "quarter-velocity bar stops before the right side: {low_right:?}"
        );
    }

    #[test]
    fn pitch_bend_shifts_sounding_note_vertically() {
        use crate::{ScoreBendPoint, ScoreBendSpan};
        let mut s = score();
        s.tracks[0].bends.push(ScoreBendSpan {
            start: 1.0,
            end: 2.0,
            points: vec![
                ScoreBendPoint {
                    at: 1.0,
                    semitones: 0.0,
                },
                ScoreBendPoint {
                    at: 1.5,
                    semitones: 4.0,
                },
                ScoreBendPoint {
                    at: 2.0,
                    semitones: 0.0,
                },
            ],
        });
        let style = NoteRollStyle {
            size: VideoSize::new(200, 240),
            pitch_bend: true,
            ..style()
        };
        let renderer = FrameRenderer::with_background(&s, &style, None);
        let mut frame = renderer.canvas();

        // Before the note starts (t = 0.5), it is still at its rest pitch (60).
        renderer.draw(0.5, &mut frame);
        let rest_row = row_of(&renderer, 60);
        let bent_row = row_of(&renderer, 64);
        assert_eq!(pixel(&frame, 130, rest_row), [255, 0, 0, 255]);
        assert_eq!(pixel(&frame, 130, bent_row), [0, 0, 0, 255]);

        // Mid-note (t = 1.5), bend is +4 semitones so the sounding note sits at pitch 64.
        renderer.draw(1.5, &mut frame);
        assert_eq!(pixel(&frame, 100, bent_row), [255, 0, 0, 255]);
        assert_eq!(pixel(&frame, 100, rest_row), [0, 0, 0, 255]);
    }

    #[test]
    fn audio_track_waveform_scrolls_with_the_playhead() {
        use crate::{ScoreAudioClip, ScoreAudioTrack};
        let mut s = NoteScore::default();
        s.audio_tracks.push(ScoreAudioTrack {
            name: "Guitar".into(),
            color: Color(0x00ff00),
        });
        s.audio_clips.push(ScoreAudioClip {
            start: 1.0,
            end: 2.0,
            track: 0,
            peaks: vec![(-0.9, 0.9); 120],
        });
        let style = NoteRollStyle {
            size: VideoSize::new(200, 120),
            audio_waveforms: true,
            ..style()
        };
        let renderer = FrameRenderer::with_background(&s, &style, None);
        let mut frame = renderer.canvas();
        // At t = 1.5, clip spans x = 75..125, centred vertically around y = 60.
        renderer.draw(1.5, &mut frame);
        assert!(
            pixel(&frame, 100, 55)[1] > 80,
            "waveform drawn at playhead: {:?}",
            pixel(&frame, 100, 55)
        );
        assert_eq!(
            pixel(&frame, 20, 55),
            [0, 0, 0, 255],
            "outside clip span remains background"
        );
    }

    #[test]
    fn spectrum_and_stereogram_react_to_mix_audio() {
        let sample_rate = 48_000.0;
        let frames = 48_000;
        let mut left = Vec::with_capacity(frames);
        let mut right = Vec::with_capacity(frames);
        for i in 0..frames {
            let t = i as f64 / sample_rate;
            left.push((std::f64::consts::TAU * 440.0 * t).sin() as f32 * 0.8);
            right.push((std::f64::consts::TAU * 880.0 * t).cos() as f32 * 0.8);
        }
        let style = NoteRollStyle {
            size: VideoSize::new(640, 360),
            spectrum: true,
            stereogram: true,
            visualizer_color: Color(0x00ff88),
            ..style()
        };
        let mut renderer = FrameRenderer::with_background(&NoteScore::default(), &style, None);
        let mut silent_frame = renderer.canvas();
        renderer.draw(0.5, &mut silent_frame);

        renderer.set_audio(MixAudio::new(sample_rate, left, right));
        let mut active_frame = renderer.canvas();
        renderer.draw(0.5, &mut active_frame);

        let sum_green = |frame: &Pixmap, x0: u32, x1: u32, y0: u32, y1: u32| -> u64 {
            let mut total = 0u64;
            for y in y0..y1 {
                for x in x0..x1 {
                    total += u64::from(pixel(frame, x, y)[1]);
                }
            }
            total
        };
        // Bottom-left spectrum region and bottom-right stereogram region both light up.
        let spec_silent = sum_green(&silent_frame, 0, 220, 260, 360);
        let spec_active = sum_green(&active_frame, 0, 220, 260, 360);
        assert!(
            spec_active > spec_silent + 5_000,
            "spectrum lit up: active={spec_active}, silent={spec_silent}"
        );

        let stereo_silent = sum_green(&silent_frame, 520, 640, 260, 360);
        let stereo_active = sum_green(&active_frame, 520, 640, 260, 360);
        assert!(
            stereo_active > stereo_silent + 2_000,
            "stereogram lit up: active={stereo_active}, silent={stereo_silent}"
        );
    }

    /// The `ffprobe` installed beside `ffmpeg`, if there is one.
    fn ffprobe(ffmpeg: &Ffmpeg) -> Option<std::path::PathBuf> {
        let name = if cfg!(windows) {
            "ffprobe.exe"
        } else {
            "ffprobe"
        };
        let path = ffmpeg.path().with_file_name(name);
        path.exists().then_some(path)
    }
}
