//! The singer's actual pitch and editable ornament handles in both piano rolls.
#[cfg(target_os = "android")]
use crate::gpui;
use auris_session::prelude::*;
use gpui::{Bounds, Hsla, Pixels, Point, Window, fill, point, px, size};

pub(super) type PitchContour = Vec<Vec<(Ticks, f32)>>;

/// Show the number of notes available for a phrase before entering the text.
pub(super) fn lyric_phrase_title(
    key: auris_i18n::Key,
    language: auris_i18n::Language,
    count: usize,
) -> String {
    format!(
        "{} · {}",
        key.get(language),
        auris_i18n::messages::note_count(language, count)
    )
}

/// Both piano rolls edit phonemes only on voices that expose editable timing.
pub(super) fn clip_accepts_phonemes(session: &Session, clip: ClipId) -> bool {
    session
        .project()
        .track_of_clip(clip)
        .and_then(|track| session.singer_capabilities(track).ok())
        .is_some_and(|c| c.manual_phonemes && c.phoneme_timing)
}

/// A timing reset is meaningful only on a note with a manual duration.
pub(super) fn has_timing_pin(session: &Session, clip: ClipId, index: usize) -> bool {
    session
        .midi_clip(clip)
        .and_then(|target| target.notes.get(index))
        .is_some_and(|note| !note.phoneme_seconds.is_empty())
}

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

/// A menu action records the intended state, independent of its translated label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum OrnamentAction {
    Scoop(bool),
    Fall(bool),
    Vibrato(bool),
    Reset,
}

impl OrnamentAction {
    pub(super) fn label(self) -> auris_i18n::Key {
        use auris_i18n::Key;
        match self {
            Self::Scoop(true) => Key::MenuAddScoop,
            Self::Scoop(false) => Key::MenuRemoveScoop,
            Self::Fall(true) => Key::MenuAddFall,
            Self::Fall(false) => Key::MenuRemoveFall,
            Self::Vibrato(true) => Key::MenuAddVibrato,
            Self::Vibrato(false) => Key::MenuRemoveVibrato,
            Self::Reset => Key::MenuResetOrnaments,
        }
    }
}

/// A single ornament already has its own remove action.
pub(super) fn ornament_actions(note: &Note) -> impl Iterator<Item = OrnamentAction> {
    use OrnamentAction::*;
    let present = [
        note.scoop.is_some(),
        note.fall.is_some(),
        note.vibrato.is_some(),
    ];
    [Scoop(!present[0]), Fall(!present[1]), Vibrato(!present[2])]
        .into_iter()
        .chain((present.into_iter().filter(|on| *on).count() >= 2).then_some(Reset))
}

#[test]
fn ornament_menu_tracks_all_eight_note_states() {
    use OrnamentAction::*;
    for mask in 0u8..8 {
        let mut note = Note::new(60, Ticks::ZERO, Ticks::QUARTER);
        note.scoop = (mask & 1 != 0).then(Default::default);
        note.fall = (mask & 2 != 0).then(Default::default);
        note.vibrato = (mask & 4 != 0).then(Default::default);
        let actions: Vec<_> = ornament_actions(&note).collect();
        assert_eq!(
            actions[..3],
            [
                Scoop(mask & 1 == 0),
                Fall(mask & 2 == 0),
                Vibrato(mask & 4 == 0)
            ]
        );
        assert_eq!(
            actions.get(3).copied(),
            (mask.count_ones() >= 2).then_some(Reset)
        );
    }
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

/// One phoneme's stretch of the timeline, as the model will sing it.
pub struct PhonemeSpan {
    /// First tick of the span.
    pub from: Ticks,
    /// One past the span's last tick.
    pub to: Ticks,
    /// The symbol the model is given for these frames.
    pub symbol: String,
}

/// The phoneme segmentation a singer track's frames describe: each sung span's half-open
/// tick range and the symbol the model is given for it.
///
/// Run-length over the frames, silence dropped — a rest is the absence of a phoneme, not a
/// segment called silence. Two notes singing the same vowel back to back come out as one
/// span, and the painter clips against the notes to give each its own symbol.
pub(super) fn phoneme_spans(frames: &SingerFrames, tempo: &TempoMap) -> Vec<PhonemeSpan> {
    let tick = |frame: usize| tempo.seconds_to_ticks(Seconds(frame as f64 * frames.hop_seconds));
    let mut spans = Vec::new();
    let mut start = 0usize;
    for index in 1..=frames.phonemes.len() {
        if index < frames.phonemes.len() && frames.phonemes[index] == frames.phonemes[start] {
            continue;
        }
        let symbol = frames
            .inventory
            .get(frames.phonemes[start] as usize)
            .cloned()
            .unwrap_or_default();
        if symbol != SILENCE {
            spans.push(PhonemeSpan {
                from: tick(start),
                to: tick(index),
                symbol,
            });
        }
        start = index;
    }
    spans
}

/// Shortest a phoneme segment may be drawn before its symbol is left off, in pixels.
///
/// The divider still marks the cut: a sixty-millisecond consonant far zoomed out is a
/// boundary worth seeing even where its symbol would smear into its neighbour's.
const PHONEME_LABEL_MIN: f32 = 12.0;

/// Draws the model's phoneme segmentation on the notes: a divider inside the note at each
/// cut, the symbol above it where there is room.
///
/// This is the *timed* truth — the same frames the model is fed, so a sixty-millisecond
/// consonant is sixty milliseconds wide however long its note holds — where the static list
/// `paint_lyric` used to write only said what the phonemes were. Spans are clipped to
/// each note, so two same-vowel notes in a row each carry their own symbol even though the
/// frames run them together.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_phoneme_spans(
    window: &mut Window,
    cx: &mut gpui::App,
    bounds: Bounds<Pixels>,
    spans: &[PhonemeSpan],
    notes: &[Note],
    clip_start: Ticks,
    row_height: f32,
    pitch_y: impl Fn(u8) -> Option<Pixels>,
    tick_x: impl Fn(Ticks) -> Pixels,
    ink_for: impl Fn(f32) -> Hsla,
    muted: Hsla,
) {
    // The symbols borrow the row above the note, the same bargain as the untimed list they
    // replace: below this zoom they would read as notes, so only the dividers stay.
    let labelled = row_height + 2.0 >= super::roll_note::LYRIC_PHONEME_MIN_ROW;
    for note in notes {
        let from = clip_start + note.start;
        let to = clip_start + note.end();
        let Some(y) = pitch_y(note.pitch) else {
            continue;
        };
        if y + px(row_height) < bounds.origin.y || y > bounds.origin.y + bounds.size.height {
            continue;
        }
        // The dividers stop short of the note's edges, so a cut reads as a mark on the note
        // rather than a note ending there.
        let row = Bounds {
            origin: point(bounds.origin.x, y + px(3.0)),
            size: size(bounds.size.width, px((row_height - 6.0).max(1.0))),
        };
        let ink = ink_for(note.velocity);
        let faint = gpui::Hsla {
            a: ink.a * 0.5,
            ..ink
        };
        // Frame runs are ordered and disjoint, so skip everything before this note.
        let first = spans.partition_point(|span| span.to <= from);
        for span in spans[first..].iter().take_while(|span| span.from < to) {
            let begin = span.from.max(from);
            let end = span.to.min(to);
            let x = tick_x(begin);
            if x < bounds.origin.x || x > bounds.origin.x + bounds.size.width {
                continue;
            }
            if begin > from {
                window.paint_quad(fill(
                    Bounds {
                        origin: point(x, row.origin.y),
                        size: size(px(1.), row.size.height),
                    },
                    faint,
                ));
            }
            if labelled && f32::from(tick_x(end) - x) >= PHONEME_LABEL_MIN {
                super::canvas_text::label(
                    window,
                    cx,
                    point(x + px(2.0), y - px(11.0)),
                    span.symbol.clone(),
                    px(8.5),
                    muted,
                );
            }
        }
    }
}

/// Which phoneme boundary of `note` a press `at` seconds along the timeline takes hold of.
///
/// The answer is the phoneme whose *end* sits within `slack` — the one whose width the drag
/// will pin — and where that phoneme begins, in timeline seconds. Only boundaries strictly
/// inside the note answer: its edges belong to the resize and move gestures, and a note
/// singing a single phoneme has no cut to move.
pub(super) fn grabbed_phoneme_boundary(
    note: &Note,
    start_seconds: f64,
    end_seconds: f64,
    at_seconds: f64,
    slack_seconds: f64,
    widths: Option<&ConsonantWidths>,
) -> Option<(usize, f64)> {
    if note.phonemes.len() < 2 {
        return None;
    }
    let length = (end_seconds - start_seconds).max(0.0);
    let layout = phoneme_layout(&note.phonemes, &note.phoneme_seconds, length, widths);
    layout
        .iter()
        .take(layout.len().saturating_sub(1))
        .enumerate()
        .filter(|(_, (_, to))| *to > 0.0 && *to < length)
        .filter(|(_, (_, to))| (start_seconds + to - at_seconds).abs() <= slack_seconds)
        .min_by(|(_, (_, a)), (_, (_, b))| {
            (start_seconds + a - at_seconds)
                .abs()
                .total_cmp(&(start_seconds + b - at_seconds).abs())
        })
        .map(|(index, (from, _))| (index, start_seconds + from))
}
