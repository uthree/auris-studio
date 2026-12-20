//! Note shapes and pointer calculations used by the desktop piano roll and mobile sketch.
//! Each frontend compiles this source against its own GPUI backend.

#[cfg(target_os = "android")]
use crate::gpui;
use gpui::{Bounds, Corners, Hsla, Pixels, Window, fill, point, px, size};

use auris_i18n::Key;
use auris_session::prelude::Quantize;

/// Drum hits have a position but no editable duration.
pub(super) fn quantize_commands(drums: bool) -> impl Iterator<Item = (Key, Quantize)> {
    [
        (Key::MenuQuantizeStarts, Quantize::Starts),
        (Key::MenuQuantizeLengths, Quantize::Lengths),
        (Key::MenuQuantizeBoth, Quantize::Both),
    ]
    .into_iter()
    .take(if drums { 1 } else { 3 })
}

/// The dynamic markings the note menu offers, and the MIDI velocity each one means.
///
/// The usual mapping — six steps of about 20, centred so mf is a little above the middle. Not
/// translated: pp and ff are the notation, and a Japanese score prints them the same way.
pub(super) const DYNAMICS: [(&str, u8); 6] = [
    ("pp", 24),
    ("p", 48),
    ("mp", 64),
    ("mf", 80),
    ("f", 100),
    ("ff", 120),
];

/// The note menu shifts melody pitches or walks the visible drum lanes.
pub(super) fn pitch_commands(drums: bool) -> impl Iterator<Item = (Key, i32)> {
    [
        (!drums).then_some((Key::MenuOctaveUp, 12)),
        (!drums).then_some((Key::MenuOctaveDown, -12)),
        Some((
            if drums {
                Key::MenuDrumVoiceUp
            } else {
                Key::MenuSemitoneUp
            },
            1,
        )),
        Some((
            if drums {
                Key::MenuDrumVoiceDown
            } else {
                Key::MenuSemitoneDown
            },
            -1,
        )),
    ]
    .into_iter()
    .flatten()
}

/// Default attack strength when auditioning a key or a piano-roll note.
pub(crate) const AUDITION_VELOCITY: f32 = 0.8;

/// Paints the body shared by editable notes in both piano rolls.
pub(super) fn paint_note_body(window: &mut Window, bounds: Bounds<Pixels>, color: Hsla) {
    let radius = px(2.5).min(bounds.size.width.min(bounds.size.height) / 2.0);
    window.paint_quad(fill(bounds, color).corner_radii(Corners::all(radius)));
}

/// Width of the grab zone on a note's right edge, in pixels.
pub(super) const RESIZE_HANDLE: f32 = 5.0;

/// How far the pointer travels for one step of MIDI velocity.
///
/// The whole range is then about 190 pixels — a comfortable drag, short enough to reach either
/// end without letting go, and long enough that a single step is still deliberate.
pub(super) const PIXELS_PER_VELOCITY_STEP: f32 = 1.5;

/// The softest a note may be struck.
///
/// MIDI spends velocity 0 on "this note has stopped", so nothing is written at it. A note dragged
/// down to nothing would otherwise still be drawn, still be selected and still be movable, and
/// never once be heard.
pub(super) const MIN_VELOCITY: u8 = 1;

/// A stored velocity as the number a musician and the MIDI cable both use.
pub(super) fn midi_velocity(velocity: f32) -> u8 {
    (velocity.clamp(0.0, 1.0) * 127.0).round() as u8
}

/// Where a note struck at `origin` ends up after the pointer has travelled `dy` from where the
/// drag began.
///
/// Up is louder. Screen y grows downward, which is the negation — but every fader in the
/// application, every fader in every mixing desk, and Logic's own velocity tool all move that
/// way, and a velocity drag that went the other way would be wrong however consistent the
/// arithmetic was.
///
/// Measured from `origin` rather than from wherever the note is now, so the whole gesture is one
/// idempotent rewrite: a drag past either end and back leaves the selection exactly as it was
/// rather than collapsed against the limit it was pushed into.
pub(super) fn dragged_velocity(origin: u8, dy: Pixels) -> u8 {
    let steps = -f32::from(dy) / PIXELS_PER_VELOCITY_STEP;
    (i32::from(origin) + steps.round() as i32).clamp(i32::from(MIN_VELOCITY), 127) as u8
}

/// How wide the grab zone on a note's right edge is, for a note drawn `width` across.
///
/// Never more than a third of the note. At a 1/32 grid a note is about eight pixels wide, and a
/// fixed five-pixel handle either side of its end swallowed the whole thing: the note could be
/// stretched and never moved, which reads as the roll refusing to let go of it.
pub(super) fn resize_grab(width: Pixels) -> f32 {
    RESIZE_HANDLE.min(f32::from(width) / 3.0)
}

/// Distance from a note's ends to the velocity bar inside it.
const VELOCITY_BAR_INSET: f32 = 2.0;

/// Narrowest a note may be and still carry a velocity bar.
///
/// Below this the bar is a smudge that says nothing about the value and everything about the
/// zoom, and the note's own colour is left to do the talking.
const VELOCITY_BAR_MIN_WIDTH: f32 = 12.0;

/// Shortest a row may be and still carry a velocity bar.
const VELOCITY_BAR_MIN_ROW: f32 = 7.0;

/// Whether a note drawn this size has room for a legible velocity bar.
///
/// Zoomed out far enough, every note is a few pixels of colour and a bar inside one is a smudge
/// that says more about the zoom than about the value. The colour is left to do the talking
/// there, which it can, because it does not depend on how much room there is.
pub(super) fn bar_fits(note_bounds: Bounds<Pixels>) -> bool {
    f32::from(note_bounds.size.width) - VELOCITY_BAR_INSET * 2.0 >= VELOCITY_BAR_MIN_WIDTH
        && f32::from(note_bounds.size.height) >= VELOCITY_BAR_MIN_ROW
}

/// Draws the bar inside a note that says how hard it is struck.
///
/// Logic's marking, and the reason it is worth having on top of the colour: a hue ramp says
/// roughly where in the range a note sits, and cannot show the difference between 96 and 100,
/// which is exactly the difference a velocity drag is being made to find.
pub(super) fn paint_velocity_bar(
    window: &mut Window,
    note_bounds: Bounds<Pixels>,
    velocity: f32,
    ink: Hsla,
) {
    if !bar_fits(note_bounds) {
        return;
    }
    let span = f32::from(note_bounds.size.width) - VELOCITY_BAR_INSET * 2.0;
    let thickness = (note_bounds.size.height / 5.0).clamp(px(1.0), px(2.0));
    let filled = (span * velocity.clamp(0.0, 1.0)).max(1.0);
    window.paint_quad(fill(
        Bounds {
            origin: point(
                note_bounds.origin.x + px(VELOCITY_BAR_INSET),
                note_bounds.origin.y + (note_bounds.size.height - thickness) / 2.0,
            ),
            size: size(px(filled), thickness),
        },
        // Against the note's own fill, which runs from blue to red: a fixed colour would vanish
        // into one end of the ramp or the other.
        ink,
    ));
}

/// Shortest a row may be for a note to carry its lyric, in pixels.
///
/// Below this the word is a smear over the grid; the roll still shows the melody, and zooming
/// in is how the words come back.
const LYRIC_MIN_ROW: f32 = 11.0;

/// Shortest a row may be for the phonemes to be written above the note.
///
/// Taller than [`LYRIC_MIN_ROW`], because the phonemes borrow the row above: at a zoom where
/// rows are thin, a symbol between two notes reads as a note.
pub(super) const LYRIC_PHONEME_MIN_ROW: f32 = 15.0;

/// Draws what a note sings: the lyric on the note, the phonemes in the row above it.
///
/// The lyric gets the contrast the velocity bar would have had — the two want the same spot,
/// and on a singer track the word is the thing being edited. The phonemes are the model's
/// truth, dimmer and smaller, so a hand-corrected reading is visible without being shouted.
pub(super) fn paint_lyric(
    window: &mut Window,
    cx: &mut gpui::App,
    note_bounds: Bounds<Pixels>,
    lyric: &str,
    phonemes: &[String],
    timed: bool,
    colors: (Hsla, Hsla),
) -> bool {
    let row = f32::from(note_bounds.size.height);
    let labelled = row >= LYRIC_MIN_ROW && !lyric.is_empty();
    if labelled {
        let size = px((row - 4.0).clamp(8.0, 11.0));
        super::canvas_text::label(
            window,
            cx,
            point(
                note_bounds.origin.x + px(3.0),
                note_bounds.origin.y
                    + (note_bounds.size.height - size * super::canvas_text::LINE_HEIGHT) / 2.0,
            ),
            lyric.to_owned(),
            size,
            colors.0,
        );
    }
    // The untimed list yields to the timed segmentation — the same symbols drawn where
    // their frames actually fall — so it is only written when no frames are around to say.
    if !timed && row + 2.0 >= LYRIC_PHONEME_MIN_ROW && !phonemes.is_empty() {
        super::canvas_text::label(
            window,
            cx,
            point(
                note_bounds.origin.x + px(3.0),
                note_bounds.origin.y - px(11.0),
            ),
            phonemes.join(" "),
            px(8.5),
            colors.1,
        );
    }
    labelled
}

/// Values shown after snapping, measured in the meter at the song position.
pub(super) fn edit_lines(
    language: auris_i18n::Language,
    title: String,
    signatures: &auris_session::prelude::SignatureMap,
    start: auris_session::prelude::Ticks,
    duration: auris_session::prelude::Ticks,
) -> [String; 3] {
    use auris_i18n::messages;
    let (bar, beat, tick) = signatures.bar_beat_at(start);
    let signature = signatures.signature_at(start);
    let per_bar = signature.ticks_per_bar().raw().max(1);
    let per_beat = signature.ticks_per_beat().raw().max(1);
    let length = duration.raw();
    [
        title,
        messages::note_drag_position(language, bar, beat, tick),
        messages::note_drag_length(
            language,
            length / per_bar,
            length % per_bar / per_beat,
            length % per_beat,
        ),
    ]
}

/// Fits the readout beside a note, including notes dragged beyond the visible canvas.
pub(super) fn note_tag_bounds(
    canvas: Bounds<Pixels>,
    note: Bounds<Pixels>,
    wanted: gpui::Size<Pixels>,
    gap: Pixels,
) -> Bounds<Pixels> {
    let width = wanted.width.min(canvas.size.width).max(px(0.0));
    let height = wanted.height.min(canvas.size.height).max(px(0.0));
    let x = if note.right() + gap + width <= canvas.right() {
        note.right() + gap
    } else {
        note.left() - gap - width
    };
    let y = if note.top() - gap - height >= canvas.top() {
        note.top() - gap - height
    } else {
        note.bottom() + gap
    };
    Bounds {
        origin: point(
            x.clamp(canvas.left(), canvas.right() - width),
            y.clamp(canvas.top(), canvas.bottom() - height),
        ),
        size: size(width, height),
    }
}

pub(super) struct ReadoutStyle {
    pub(super) background: Hsla,
    pub(super) border: Hsla,
    pub(super) text: Hsla,
    pub(super) radius: Pixels,
    pub(super) clearance: Pixels,
}

/// Keep the readout inside the grid without taking pointer events.
pub(super) fn paint_readout(
    window: &mut Window,
    cx: &mut gpui::App,
    canvas: Bounds<Pixels>,
    note: Bounds<Pixels>,
    lines: &[String],
    style: ReadoutStyle,
) {
    let font_size = window.rem_size() * 0.75;
    let padding = font_size / 2.0;
    let line_height = font_size * super::canvas_text::LINE_HEIGHT;
    let width = lines
        .iter()
        .map(|line| super::canvas_text::measure_label(window, line.clone(), font_size))
        .fold(px(0.0), |a, b| a.max(b))
        + padding * 2.0;
    let bounds = note_tag_bounds(
        canvas,
        note,
        size(width, line_height * lines.len() as f32 + padding * 2.0),
        padding + style.clearance,
    );
    if bounds.size.width <= px(0.) || bounds.size.height <= px(0.) {
        return;
    }
    window.paint_quad(
        fill(bounds, style.background)
            .corner_radii(Corners::all(style.radius))
            .border_widths(gpui::Edges::all(px(1.)))
            .border_color(style.border),
    );
    window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
        for (row, line) in lines.iter().enumerate() {
            super::canvas_text::label(
                window,
                cx,
                point(
                    bounds.left() + padding,
                    bounds.top() + padding + line_height * row as f32,
                ),
                line.clone(),
                font_size,
                style.text,
            );
        }
    });
}
