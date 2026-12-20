//! Audio visualiser overlays: a frequency spectrum in the bottom left corner and a stereo
//! goniometer (stereogram) in the bottom right corner.
//!
//! Both read directly from the rendered stereo [`MixAudio`] at any timestamp `seconds`, so frames
//! remain independent and seekable without carrying simulation state across frames.

use std::f32::consts::FRAC_1_SQRT_2;
use std::path::Path;
use std::sync::Mutex;

use auris_dsp::{SILENCE_DB, SpectrumAnalyzer, bands_from_bins_interpolated};
use tiny_skia::{
    BlendMode, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform,
};

use crate::chords::unit_byte;
use crate::{NoteRollStyle, VideoError};

/// Space from the frame's bottom and side edges, as a fraction of its shorter side.
const MARGIN: f64 = 0.045;
/// Spectrum panel height as a fraction of the frame's shorter side.
const SPECTRUM_HEIGHT: f64 = 0.14;
/// Spectrum panel maximum width as a fraction of the frame's shorter side.
const SPECTRUM_MAX_WIDTH: f64 = 0.44;
/// Spectrum panel width cap as a fraction of the frame's width (keeps portrait frames tidy).
const SPECTRUM_WIDTH_FRAC: f64 = 0.30;
/// Stereogram circle diameter as a fraction of the frame's shorter side.
const STEREOGRAM_DIAMETER: f64 = 0.17;

/// FFT window size for the spectrum analyser.
const SPECTRUM_FFT_SIZE: usize = 2048;
/// Number of logarithmic frequency bars across the spectrum.
const SPECTRUM_BANDS: usize = 48;
/// Lowest frequency shown in the spectrum, in Hz.
const SPECTRUM_LOW_HZ: f64 = 24.0;
/// Highest frequency shown in the spectrum, in Hz.
const SPECTRUM_HIGH_HZ: f64 = 18_000.0;
/// Floor of the spectrum display, in dBFS.
const SPECTRUM_FLOOR_DB: f32 = -66.0;
/// Short lookback offsets (seconds) and decay weights for smooth, flicker-free spectrum bars.
const SPECTRUM_TRAIL: [(f64, f32); 3] = [(0.0, 1.0), (0.022, 0.78), (0.045, 0.56)];

/// Number of recent stereo samples traced in the stereogram per frame.
const STEREO_WINDOW: usize = 1024;
/// Number of fade bands from oldest to newest along the stereogram trace.
const STEREO_SEGMENTS: usize = 6;

/// Stereo mix audio used to drive the spectrum and stereogram visualisers.
#[derive(Clone, Debug)]
pub struct MixAudio {
    /// Sample rate in Hz.
    pub sample_rate: f64,
    /// Left channel samples.
    pub left: Vec<f32>,
    /// Right channel samples.
    pub right: Vec<f32>,
}

impl MixAudio {
    /// Creates a [`MixAudio`] from stereo channel buffers.
    pub fn new(sample_rate: f64, left: Vec<f32>, right: Vec<f32>) -> Self {
        let len = left.len().min(right.len());
        Self {
            sample_rate: sample_rate.max(1.0),
            left: left[..len].to_vec(),
            right: right[..len].to_vec(),
        }
    }

    /// Reads a WAV file (32-bit float or integer PCM, mono or stereo) into memory.
    pub fn from_wav(path: &Path) -> Result<Self, VideoError> {
        let mut reader = hound::WavReader::open(path)
            .map_err(|error| VideoError::Io(std::io::Error::other(error.to_string())))?;
        let spec = reader.spec();
        let channels = usize::from(spec.channels.max(1));
        let frames = reader.duration() as usize;
        let mut left = Vec::with_capacity(frames);
        let mut right = Vec::with_capacity(frames);

        match spec.sample_format {
            hound::SampleFormat::Float => {
                let mut iter = reader.samples::<f32>();
                while let Some(first) = iter.next() {
                    let l =
                        first.map_err(|e| VideoError::Io(std::io::Error::other(e.to_string())))?;
                    let mut r = l;
                    for ch in 1..channels {
                        let sample = iter
                            .next()
                            .transpose()
                            .map_err(|e| VideoError::Io(std::io::Error::other(e.to_string())))?
                            .unwrap_or(0.0);
                        if ch == 1 {
                            r = sample;
                        }
                    }
                    left.push(l);
                    right.push(r);
                }
            }
            hound::SampleFormat::Int => {
                let scale =
                    ((1u64 << spec.bits_per_sample.saturating_sub(1).clamp(1, 31)) as f32).recip();
                let mut iter = reader.samples::<i32>();
                while let Some(first) = iter.next() {
                    let l = first
                        .map_err(|e| VideoError::Io(std::io::Error::other(e.to_string())))?
                        as f32
                        * scale;
                    let mut r = l;
                    for ch in 1..channels {
                        let sample = iter
                            .next()
                            .transpose()
                            .map_err(|e| VideoError::Io(std::io::Error::other(e.to_string())))?
                            .unwrap_or(0) as f32
                            * scale;
                        if ch == 1 {
                            r = sample;
                        }
                    }
                    left.push(l);
                    right.push(r);
                }
            }
        }

        Ok(Self {
            sample_rate: f64::from(spec.sample_rate.max(1)),
            left,
            right,
        })
    }

    /// Number of stereo frames.
    pub fn len(&self) -> usize {
        self.left.len().min(self.right.len())
    }

    /// Whether there are no samples.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Reads `out.len()` mono-summed samples ending at `seconds`, zero-padded outside `[0, len)`.
    fn mono_window_ending_at(&self, seconds: f64, out: &mut [f32]) {
        let len = self.len() as isize;
        let end = (seconds * self.sample_rate).round() as isize;
        let start = end - out.len() as isize;
        for (i, slot) in out.iter_mut().enumerate() {
            let idx = start + i as isize;
            if idx >= 0 && idx < len {
                let u = idx as usize;
                *slot = 0.5 * (self.left[u] + self.right[u]);
            } else {
                *slot = 0.0;
            }
        }
    }

    /// Reads stereo slices ending at `seconds`, returning the valid slice range inside `left`/`right`.
    fn stereo_slice_ending_at(&self, seconds: f64, count: usize) -> (&[f32], &[f32]) {
        let len = self.len() as isize;
        let end = (seconds * self.sample_rate).round() as isize;
        if end <= 0 || len == 0 {
            return (&[], &[]);
        }
        let clamped_end = end.min(len) as usize;
        let clamped_start = (end - count as isize).max(0).min(len) as usize;
        if clamped_start >= clamped_end {
            (&[], &[])
        } else {
            (
                &self.left[clamped_start..clamped_end],
                &self.right[clamped_start..clamped_end],
            )
        }
    }
}

struct SpectrumScratch {
    analyzer: SpectrumAnalyzer,
    mono: Vec<f32>,
    bins: Vec<f32>,
    bands: Vec<f32>,
    smoothed: Vec<f32>,
}

impl SpectrumScratch {
    fn new() -> Self {
        let analyzer = SpectrumAnalyzer::new(SPECTRUM_FFT_SIZE);
        let bin_count = analyzer.bin_count();
        Self {
            analyzer,
            mono: vec![0.0; SPECTRUM_FFT_SIZE],
            bins: vec![SILENCE_DB; bin_count],
            bands: vec![SILENCE_DB; SPECTRUM_BANDS],
            smoothed: vec![0.0; SPECTRUM_BANDS],
        }
    }
}

/// Renders the spectrum and stereogram visualiser overlays.
pub(crate) struct VisualizerOverlay {
    spectrum: bool,
    stereogram: bool,
    scratch: Mutex<SpectrumScratch>,
}

impl VisualizerOverlay {
    /// Creates an overlay when at least one visualiser is enabled.
    pub(crate) fn new(style: &NoteRollStyle) -> Option<Self> {
        (style.spectrum || style.stereogram).then(|| Self {
            spectrum: style.spectrum,
            stereogram: style.stereogram,
            scratch: Mutex::new(SpectrumScratch::new()),
        })
    }

    /// Draws the enabled visualisers at `seconds` into `frame`.
    pub(crate) fn draw(
        &self,
        style: &NoteRollStyle,
        audio: Option<&MixAudio>,
        seconds: f64,
        frame: &mut Pixmap,
    ) {
        if self.spectrum {
            self.draw_spectrum(style, audio, seconds, frame);
        }
        if self.stereogram {
            self.draw_stereogram(style, audio, seconds, frame);
        }
    }

    fn draw_spectrum(
        &self,
        style: &NoteRollStyle,
        audio: Option<&MixAudio>,
        seconds: f64,
        frame: &mut Pixmap,
    ) {
        let width = f64::from(style.size.width);
        let height = f64::from(style.size.height);
        let short = width.min(height);
        let margin = short * MARGIN;
        let box_h = (short * SPECTRUM_HEIGHT).max(24.0);
        let box_w = (width * SPECTRUM_WIDTH_FRAC)
            .min(short * SPECTRUM_MAX_WIDTH)
            .max(48.0);
        let x0 = margin;
        let y0 = height - margin - box_h;

        let (r, g, b) = style.visualizer_color.rgb();
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };

        // Translucent dark plate so the bars stay legible over bright backgrounds or notes.
        let radius = (box_h * 0.12).clamp(3.0, 12.0);
        if let Some(plate) = rounded_rect(x0, y0, box_w, box_h, radius) {
            paint.set_color_rgba8(0, 0, 0, 115);
            frame.fill_path(
                &plate,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            paint.set_color_rgba8(r, g, b, 45);
            let stroke = Stroke {
                width: (short * 0.0018).clamp(1.0, 2.5) as f32,
                ..Stroke::default()
            };
            frame.stroke_path(&plate, &paint, &stroke, Transform::identity(), None);
        }

        let pad_x = (box_w * 0.04).clamp(4.0, 14.0);
        let pad_y = (box_h * 0.12).clamp(4.0, 14.0);
        let inner_x = x0 + pad_x;
        let inner_y = y0 + pad_y;
        let inner_w = (box_w - 2.0 * pad_x).max(4.0);
        let inner_h = (box_h - 2.0 * pad_y).max(4.0);

        // Subtle horizontal reference grid lines.
        paint.set_color_rgba8(r, g, b, 26);
        for step in [0.33, 0.67] {
            let gy = (inner_y + inner_h * step) as f32;
            if let Some(line) = Rect::from_xywh(inner_x as f32, gy, inner_w as f32, 1.0) {
                frame.fill_rect(line, &paint, Transform::identity(), None);
            }
        }
        // Baseline at the bottom of the inner area.
        paint.set_color_rgba8(r, g, b, 50);
        if let Some(base) = Rect::from_xywh(
            inner_x as f32,
            (inner_y + inner_h - 1.0) as f32,
            inner_w as f32,
            1.0,
        ) {
            frame.fill_rect(base, &paint, Transform::identity(), None);
        }

        let Some(audio) = audio.filter(|audio| !audio.is_empty()) else {
            return;
        };

        let Ok(mut scratch) = self.scratch.lock() else {
            return;
        };
        scratch.smoothed.fill(0.0);
        let SpectrumScratch {
            analyzer,
            mono,
            bins,
            bands,
            smoothed,
        } = &mut *scratch;
        for (offset, weight) in SPECTRUM_TRAIL {
            audio.mono_window_ending_at(seconds - offset, mono);
            analyzer.reset();
            analyzer.push(mono);
            analyzer.magnitudes(bins);
            bands_from_bins_interpolated(
                bins,
                audio.sample_rate,
                SPECTRUM_LOW_HZ,
                SPECTRUM_HIGH_HZ,
                bands,
            );
            for (slot, &db) in smoothed.iter_mut().zip(bands.iter()) {
                let norm = ((db - SPECTRUM_FLOOR_DB) / -SPECTRUM_FLOOR_DB).clamp(0.0, 1.0);
                *slot = slot.max(norm * weight);
            }
        }

        let count = smoothed.len();
        let slot_w = inner_w / count as f64;
        let gap = (slot_w * 0.24).clamp(0.5, 3.0);
        let bar_w = (slot_w - gap).max(1.0);
        let cap_h = (inner_h * 0.04).clamp(1.0, 3.0);

        for (i, &level) in smoothed.iter().enumerate() {
            if level <= 0.005 {
                continue;
            }
            let bar_h = (f64::from(level) * inner_h).max(1.0);
            let bx = inner_x + i as f64 * slot_w + gap * 0.5;
            let by = inner_y + inner_h - bar_h;
            let alpha = 120.0 + 110.0 * level;
            paint.set_color_rgba8(r, g, b, unit_byte(f64::from(alpha / 255.0)));
            if let Some(rect) = rounded_rect(bx, by, bar_w, bar_h, (bar_w * 0.35).min(2.0)) {
                frame.fill_path(
                    &rect,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            // Bright tip on each bar.
            paint.set_color_rgba8(r, g, b, 235);
            if let Some(cap) =
                Rect::from_xywh(bx as f32, by as f32, bar_w as f32, cap_h.min(bar_h) as f32)
            {
                frame.fill_rect(cap, &paint, Transform::identity(), None);
            }
        }
    }

    fn draw_stereogram(
        &self,
        style: &NoteRollStyle,
        audio: Option<&MixAudio>,
        seconds: f64,
        frame: &mut Pixmap,
    ) {
        let width = f64::from(style.size.width);
        let height = f64::from(style.size.height);
        let short = width.min(height);
        let margin = short * MARGIN;
        let diameter = (short * STEREOGRAM_DIAMETER).max(32.0);
        let radius = diameter * 0.5;
        let cx = width - margin - radius;
        let cy = height - margin - radius;
        let inner_r = radius * 0.88;

        let (r, g, b) = style.visualizer_color.rgb();
        let mut paint = Paint {
            anti_alias: true,
            ..Paint::default()
        };
        let thin = Stroke {
            width: (short * 0.0016).clamp(1.0, 2.0) as f32,
            ..Stroke::default()
        };

        // Translucent dark circular plate and outer ring.
        if let Some(circle) = PathBuilder::from_circle(cx as f32, cy as f32, radius as f32) {
            paint.set_color_rgba8(0, 0, 0, 115);
            frame.fill_path(
                &circle,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                None,
            );
            paint.set_color_rgba8(r, g, b, 55);
            frame.stroke_path(&circle, &paint, &thin, Transform::identity(), None);
        }

        // Inner 50% reference circle.
        if let Some(mid_ring) =
            PathBuilder::from_circle(cx as f32, cy as f32, (inner_r * 0.5) as f32)
        {
            paint.set_color_rgba8(r, g, b, 22);
            frame.stroke_path(&mid_ring, &paint, &thin, Transform::identity(), None);
        }

        // Mid/Side axes (vertical/horizontal) and L/R axes (±45°).
        let diag = inner_r * f64::from(FRAC_1_SQRT_2);
        let axes = [
            ((cx, cy - inner_r), (cx, cy + inner_r), 26u8),
            ((cx - inner_r, cy), (cx + inner_r, cy), 26u8),
            ((cx - diag, cy - diag), (cx + diag, cy + diag), 38u8),
            ((cx + diag, cy - diag), (cx - diag, cy + diag), 38u8),
        ];
        for ((x1, y1), (x2, y2), alpha) in axes {
            let mut pb = PathBuilder::new();
            pb.move_to(x1 as f32, y1 as f32);
            pb.line_to(x2 as f32, y2 as f32);
            if let Some(path) = pb.finish() {
                paint.set_color_rgba8(r, g, b, alpha);
                frame.stroke_path(&path, &paint, &thin, Transform::identity(), None);
            }
        }

        let Some(audio) = audio.filter(|audio| !audio.is_empty()) else {
            return;
        };
        let (left, right) = audio.stereo_slice_ending_at(seconds, STEREO_WINDOW);
        if left.len() < 2 {
            return;
        }

        // Gentle auto-gain so quiet passages stay readable while near-silence stays flat.
        let peak = left
            .iter()
            .zip(right.iter())
            .fold(0.0f32, |acc, (&l, &r)| acc.max(l.abs()).max(r.abs()));
        if peak < 1e-4 {
            return;
        }
        let gain = (0.85 / peak).clamp(1.0, 6.0);

        let mut trace_paint = Paint {
            anti_alias: true,
            blend_mode: BlendMode::Plus,
            ..Paint::default()
        };
        let trace_stroke = Stroke {
            width: (short * 0.0022).clamp(1.0, 2.5) as f32,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };

        let total = left.len();
        let seg_len = (total / STEREO_SEGMENTS).max(2);
        let mut seg_start = 0usize;
        for seg in 0..STEREO_SEGMENTS {
            let seg_end = if seg + 1 == STEREO_SEGMENTS {
                total
            } else {
                (seg_start + seg_len).min(total)
            };
            if seg_end <= seg_start + 1 {
                break;
            }
            let mut pb = PathBuilder::new();
            for i in seg_start..seg_end {
                let l = left[i] * gain;
                let rv = right[i] * gain;
                let side = ((rv - l) * FRAC_1_SQRT_2).tanh();
                let mid = ((l + rv) * FRAC_1_SQRT_2).tanh();
                let px = (cx + f64::from(side) * inner_r) as f32;
                let py = (cy - f64::from(mid) * inner_r) as f32;
                if i == seg_start {
                    pb.move_to(px, py);
                } else {
                    pb.line_to(px, py);
                }
            }
            if let Some(path) = pb.finish() {
                let freshness = (seg + 1) as f32 / STEREO_SEGMENTS as f32;
                let alpha = (35.0 + 135.0 * freshness * freshness) / 255.0;
                trace_paint.set_color_rgba8(r, g, b, unit_byte(f64::from(alpha)));
                frame.stroke_path(
                    &path,
                    &trace_paint,
                    &trace_stroke,
                    Transform::identity(),
                    None,
                );
            }
            // Overlap by one sample so consecutive segments connect seamlessly.
            seg_start = seg_end.saturating_sub(1);
        }
    }
}

fn rounded_rect(x: f64, y: f64, width: f64, height: f64, radius: f64) -> Option<tiny_skia::Path> {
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
