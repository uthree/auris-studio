//! The singer's actual pitch and editable ornament handles in both piano rolls.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::prelude::*;
use gpui::{Bounds, Hsla, Pixels, Point, Window, fill, point, px, size};

pub(super) type PitchContour = Vec<Vec<(Ticks, f32)>>;

/// Which of a sung note's pitch ornaments a handle drag is shaping.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OrnamentHandle {
    /// The rise into the note — its handle is the corner of the scoop.
    Scoop,
    /// The drop off the note's end — its handle is the corner of the fall.
    Fall,
    /// The sway across the note — its handle is the crest of the first full cycle.
    Vibrato,
}

/// The pitch contour a singer track's frames describe, as drawable runs.
///
/// One run per voiced span — silence is a gap in the line, not a dive to nowhere — each
/// point a timeline tick and a *fractional* MIDI pitch, so a drawn bend reads as the slide
/// it is and a consonant rides its vowel's pitch the way the model will sing it. Pure
/// arithmetic on the frames, which is what lets a test hear it without a window.
pub(super) fn f0_contour(frames: &SingerFrames, tempo: &TempoMap) -> PitchContour {
    pitch_contour(
        frames.f0_hz.iter().map(|hz| f64::from(*hz)),
        frames.hop_seconds,
        tempo,
    )
}

pub(super) fn pitch_contour(
    hz: impl Iterator<Item = f64>,
    hop_seconds: f64,
    tempo: &TempoMap,
) -> PitchContour {
    let mut runs: PitchContour = Vec::new();
    let mut run: Vec<(Ticks, f32)> = Vec::new();
    for (index, hz) in hz.enumerate() {
        if hz.is_finite() && hz > 0.0 {
            let seconds = index as f64 * hop_seconds;
            let tick = tempo.seconds_to_ticks(Seconds(seconds));
            let pitch = 69.0 + 12.0 * (hz / 440.0).log2();
            run.push((tick, pitch as f32));
        } else if !run.is_empty() {
            runs.push(std::mem::take(&mut run));
        }
    }
    if !run.is_empty() {
        runs.push(run);
    }
    runs
}

/// Where a note's ornament handles sit: `(handle, seconds into the note, semitones off it)`.
///
/// The scoop's and the fall's handles sit at the *corner* of each gesture — as far into the
/// note as it reaches, the full depth under it — because the corner is the one point whose x
/// is the span and whose y is the depth, so a single drag shapes both. The vibrato's sits at
/// the crest of its first sway: where the sway begins, the depth above. Spans wear the same
/// half-note cap the sung shape wears, so a handle always sits on the audible gesture.
pub(super) fn ornament_handles(note: &Note, length: f64) -> Vec<(OrnamentHandle, f64, f32)> {
    let mut handles = Vec::new();
    if let Some(scoop) = &note.scoop {
        handles.push((
            OrnamentHandle::Scoop,
            ornament_reach(scoop.seconds, length),
            -scoop.depth,
        ));
    }
    if let Some(fall) = &note.fall {
        handles.push((
            OrnamentHandle::Fall,
            length - ornament_reach(fall.seconds, length),
            -fall.depth,
        ));
    }
    if let Some(vibrato) = &note.vibrato {
        handles.push((
            OrnamentHandle::Vibrato,
            vibrato.delay.clamp(0.0, length),
            vibrato.depth,
        ));
    }
    handles
}

/// The selected clip's occupied time ranges, merging overlapping and adjacent notes.
pub(super) fn note_pitch_spans(
    notes: &[Note],
    clip_start: Ticks,
    clip_end: Ticks,
) -> Vec<(Ticks, Ticks)> {
    let mut spans: Vec<_> = notes
        .iter()
        .filter_map(|note| {
            let start = (clip_start + note.start).max(clip_start);
            let end = (clip_start + note.end()).min(clip_end);
            (start < end).then_some((start, end))
        })
        .collect();
    spans.sort_unstable();
    let mut merged: Vec<(Ticks, Ticks)> = Vec::new();
    for (start, end) in spans {
        if let Some(last) = merged.last_mut()
            && start <= last.1
        {
            last.1 = last.1.max(end);
        } else {
            merged.push((start, end));
        }
    }
    merged
}

/// Clips track-wide pitch runs to the edited clip's occupied note spans.
///
/// Interpolating at note boundaries keeps short notes visible and breaks even a rest that falls
/// between two sampled points.
pub(super) fn note_pitch_contour(contour: &PitchContour, spans: &[(Ticks, Ticks)]) -> PitchContour {
    let mut clipped = Vec::new();
    for run in contour.iter().filter(|run| run.len() > 1) {
        for &(from, to) in spans {
            let from = from.max(run[0].0);
            let to = to.min(run[run.len() - 1].0);
            if from >= to {
                continue;
            }
            let boundary = |tick: Ticks| {
                let next = run.partition_point(|(at, _)| *at <= tick);
                let (before, pitch) = run[next - 1];
                if before == tick {
                    return (tick, pitch);
                }
                let (after, next_pitch) = run[next];
                let fraction = (tick - before).raw() as f32 / (after - before).raw() as f32;
                (tick, pitch + (next_pitch - pitch) * fraction)
            };
            let first = run.partition_point(|(tick, _)| *tick <= from);
            let end = run.partition_point(|(tick, _)| *tick < to);
            let mut segment = Vec::with_capacity(end - first + 2);
            segment.push(boundary(from));
            segment.extend_from_slice(&run[first..end]);
            segment.push(boundary(to));
            clipped.push(segment);
        }
    }
    clipped
}

/// A predicting backend's guide is not the pitch it sings. Until synthesis, leave its curve blank.
pub(super) fn sung_contour(
    session: &Session,
    track: TrackId,
    frames: &SingerFrames,
) -> PitchContour {
    let tempo = &session.project().tempo_map;
    if session
        .singer_capabilities(track)
        .is_ok_and(|c| c.curves.pitch == auris_session::CurveSource::Backend)
    {
        session
            .singer_backend_pitch(track)
            .map(|pitch| pitch_contour(pitch.hz.iter().copied(), pitch.hop_seconds, tempo))
            .unwrap_or_default()
    } else {
        f0_contour(frames, tempo)
    }
}

/// Draw only voiced portions of the edited notes, with gaps even for sub-frame rests.
pub(super) fn paint_curve(
    window: &mut Window,
    contour: &PitchContour,
    spans: &[(Ticks, Ticks)],
    project: impl Fn(Ticks, f32) -> Point<Pixels>,
    color: Hsla,
) {
    for run in note_pitch_contour(contour, spans) {
        let mut path = gpui::PathBuilder::stroke(px(1.5));
        let mut points = run.into_iter().map(|(t, p)| project(t, p));
        let Some(first) = points.next() else { continue };
        path.move_to(first);
        for spot in points {
            path.line_to(spot);
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
}

/// Handle positions are calculated in seconds even across a tempo change.
pub(super) fn handle_positions(
    note: &Note,
    clip_start: Ticks,
    tempo: &TempoMap,
) -> impl Iterator<Item = (OrnamentHandle, Ticks, f32)> {
    let start = tempo.ticks_to_seconds(clip_start + note.start).0;
    let end = tempo.ticks_to_seconds(clip_start + note.end()).0;
    ornament_handles(note, end - start)
        .into_iter()
        .map(move |(handle, t, semis)| {
            (
                handle,
                tempo.seconds_to_ticks(Seconds(start + t)),
                note.pitch as f32 + semis,
            )
        })
}

pub(super) fn paint_handles(
    window: &mut Window,
    notes: &[Note],
    clip_start: Ticks,
    tempo: &TempoMap,
    project: impl Fn(Ticks, f32) -> Point<Pixels>,
    accent: Hsla,
    side: Pixels,
) {
    for note in notes {
        for (_, tick, pitch) in handle_positions(note, clip_start, tempo) {
            window.paint_quad(fill(
                Bounds {
                    origin: project(tick, pitch) - point(side / 2., side / 2.),
                    size: size(side, side),
                },
                accent,
            ));
        }
    }
}

/// Convert the dragged handle's timeline position and fractional pitch into a note ornament.
#[allow(clippy::too_many_arguments)]
pub(super) fn shape_ornament(
    session: &mut Session,
    clip: ClipId,
    index: usize,
    note: &Note,
    clip_start: Ticks,
    handle: OrnamentHandle,
    tick: Ticks,
    pitch: f32,
) -> Result<(), auris_session::SessionError> {
    let tempo = &session.project().tempo_map;
    let start = tempo.ticks_to_seconds(clip_start + note.start).0;
    let end = tempo.ticks_to_seconds(clip_start + note.end()).0;
    let at = tempo.ticks_to_seconds(tick).0;
    let below = note.pitch as f32 - pitch;
    match handle {
        OrnamentHandle::Scoop => session.set_note_scoop(
            clip,
            index,
            Some(Scoop {
                depth: below,
                seconds: at - start,
            }),
        ),
        OrnamentHandle::Fall => session.set_note_fall(
            clip,
            index,
            Some(Fall {
                depth: below,
                seconds: end - at,
            }),
        ),
        OrnamentHandle::Vibrato => session.set_note_vibrato(
            clip,
            index,
            Some(Vibrato {
                depth: -below,
                delay: at - start,
                ..note.vibrato.unwrap_or_default()
            }),
        ),
    }
}
