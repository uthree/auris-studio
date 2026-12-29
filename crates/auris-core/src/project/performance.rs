//! Phrase-aware performance, built off the audio thread and shared by playback and export.

use crate::time::{SignatureMap, Ticks};

use super::{Note, NoteTransform, performed};

/// Context for one pass through a clip's performance stack.
#[derive(Clone, Copy)]
pub struct PerformanceContext<'a> {
    /// Tempo at the clip's start, for millisecond articulation lengths.
    pub bpm: f64,
    /// Loop pass, used to choose reproducible humanisation.
    pub pass: u64,
    /// Absolute timeline start of this pass, for metrical brush placement.
    pub start: Ticks,
    /// The content window; inserted notes never start outside it.
    pub length: Ticks,
    /// The project's meter, including changes within the clip.
    pub signatures: &'a SignatureMap,
    /// Clip-relative dynamic markings (`pp`..`ff`, `sfz`, `fp`, hairpins) read by `Dynamics`.
    pub dynamics: &'a [super::DynamicMark],
    /// Project harmony timeline (keys and chords) read by harmonic stages such as `Harmonize`.
    pub harmony: Option<&'a crate::harmony::Harmony>,
}

/// Applies the stack in order to a private copy of a phrase.
///
/// Each stage reads the result of the preceding stage. Additions are not fed back into their own
/// stage. Stored notes, lyrics and curves are never mutated; inserted notes carry no copied
/// lyrics or singer ornaments. This function allocates and must run while preparing a graph,
/// never in an instrument's audio callback.
pub fn performed_notes(
    notes: Vec<Note>,
    transforms: &[NoteTransform],
    context: PerformanceContext<'_>,
) -> Vec<Note> {
    performed_note_slots(notes, transforms, context)
        .into_iter()
        .flatten()
        .collect()
}

/// Like [`performed_notes`], preserving one optional slot per source note before additions.
/// `None` means a skipped string; zero velocity retains its ordinary soft-note semantics.
/// Freezing uses these slots to preserve source mapping and hidden notes.
pub fn performed_note_slots(
    mut notes: Vec<Note>,
    transforms: &[NoteTransform],
    context: PerformanceContext<'_>,
) -> Vec<Option<Note>> {
    let written_count = notes.len();
    let mut suppressed = std::collections::BTreeSet::new();
    for transform in transforms {
        let scope = match transform {
            NoteTransform::ForDrumVoice { voice, transforms } => {
                Some((voice.as_str(), transforms.as_slice()))
            }
            _ => None,
        };
        if scope.is_some() || !suppressed.is_empty() {
            let indices: Vec<_> = (0..notes.len())
                .filter(|i| {
                    !suppressed.contains(i)
                        && scope.is_none_or(|(voice, _)| notes[*i].drum_voice == voice)
                })
                .collect();
            let active = indices.iter().map(|&i| notes[i].clone()).collect();
            let stack = scope.map_or(std::slice::from_ref(transform), |(_, stack)| stack);
            let mut changed = performed_note_slots(active, stack, context).into_iter();
            for i in indices {
                match changed.next().expect("every source has a slot") {
                    Some(note) => notes[i] = note,
                    None => {
                        suppressed.insert(i);
                    }
                }
            }
            notes.extend(changed.flatten());
            continue;
        }
        match transform {
            NoteTransform::Expression { settings } => {
                super::expression::express(&mut notes, settings, context)
            }
            NoteTransform::Interpretation { settings } => settings.apply(&mut notes, context),
            NoteTransform::Dynamics { settings } => {
                super::dynamics::apply_dynamics(&mut notes, context.dynamics, settings)
            }
            NoteTransform::Strum { settings } => {
                suppressed.extend(super::strum::strum(&mut notes, settings, context))
            }
            NoteTransform::Ghost { settings } => {
                super::ghost::ghost_notes(&mut notes, settings, context)
            }
            NoteTransform::Harmonize { settings } => {
                suppressed.extend(super::harmonize::harmonize(&mut notes, settings, context))
            }
            NoteTransform::Arpeggiate { settings } => {
                suppressed.extend(super::arpeggiate::arpeggiate(&mut notes, settings, context))
            }
            NoteTransform::NoteRepeat { settings } => {
                suppressed.extend(super::repeat::note_repeat(&mut notes, settings, context))
            }
            NoteTransform::Legato { amount } => {
                super::interpretation::legato(&mut notes, *amount, context)
            }
            NoteTransform::ForDrumVoice { .. } => unreachable!(),
            local => {
                notes = notes
                    .into_iter()
                    .map(|note| {
                        performed(note, std::slice::from_ref(local), context.pass, context.bpm)
                    })
                    .collect();
            }
        }
    }
    // A later timing stage can move an ornament into its source or next attack. Give written
    // notes priority so an ornament's NoteOff cannot silence a still-held written note.
    let additions = notes.split_off(written_count);
    for (offset, mut addition) in additions.into_iter().enumerate() {
        if suppressed.contains(&(written_count + offset)) {
            continue;
        }
        let mut occupied: Vec<_> = notes
            .iter()
            .enumerate()
            .filter(|(i, note)| {
                (*i >= written_count || !suppressed.contains(i)) && note.pitch == addition.pitch
            })
            .map(|(_, note)| note)
            .collect();
        occupied.sort_by_key(|note| note.start);
        let mut start = addition.start;
        let mut end = addition.end();
        for note in occupied {
            if note.end() <= start {
                continue;
            }
            if note.start >= end {
                break;
            }
            if note.start <= start {
                start = note.end();
            } else {
                end = note.start;
                break;
            }
        }
        if start < end {
            addition.start = start;
            addition.length = end - start;
            notes.push(addition);
        }
    }
    notes
        .into_iter()
        .enumerate()
        .map(|(i, note)| (i >= written_count || !suppressed.contains(&i)).then_some(note))
        .collect()
}

pub(super) fn milliseconds(value: f32, bpm: f64) -> Ticks {
    Ticks(
        (f64::from(value) * Ticks::QUARTER.raw() as f64 * bpm.max(0.0) / 60_000.0)
            .round()
            .max(1.0) as i64,
    )
}

/// Index groups in time and pitch order, independent of the vector's insertion order.
pub(super) fn chords(notes: &[Note]) -> Vec<Vec<usize>> {
    let mut indices: Vec<_> = (0..notes.len()).collect();
    indices.sort_by_key(|&i| (notes[i].start, notes[i].pitch));
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for index in indices {
        if let Some(last) = groups.last_mut()
            && notes[last[0]].start == notes[index].start
        {
            last.push(index);
        } else {
            groups.push(vec![index]);
        }
    }
    groups
}

pub(super) fn ornament(source: &Note, pitch: u8, start: Ticks, length: Ticks, gain: f32) -> Note {
    Note {
        velocity: (source.velocity * gain).clamp(0.0, 1.0),
        drum_voice: source.drum_voice.clone(),
        ..Note::new(pitch, start, length)
    }
}

pub(super) fn overlaps(note: &Note, start: Ticks, end: Ticks) -> bool {
    note.start < end && note.end() > start
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        ClipId, Expression, GhostNotes, GhostPattern, MidiClip, StrokeDirection, Strum, StrumClock,
    };

    fn clip(notes: Vec<Note>, transforms: Vec<NoteTransform>) -> MidiClip {
        MidiClip {
            notes,
            transforms: crate::slots_from_transforms(transforms),
            ..MidiClip::new(ClipId(1), "Phrase", Ticks::ZERO, Ticks(3840))
        }
    }

    fn n(pitch: u8, start: i64, length: i64) -> Note {
        Note::new(pitch, Ticks(start), Ticks(length))
    }

    #[test]
    fn rolled_chords_order_by_pitch_and_keep_written_releases() {
        let original = vec![n(67, 0, 480), n(60, 0, 480), n(64, 0, 480)];
        for (direction, expected) in [
            (StrokeDirection::LowToHigh, [96, 0, 48]),
            (StrokeDirection::HighToLow, [0, 96, 48]),
        ] {
            let clip = clip(
                original.clone(),
                vec![NoteTransform::Strum {
                    settings: Strum {
                        spread_ms: 50.0,
                        direction,
                        clock: StrumClock::Attacks,
                        variation: 0.0,
                        ..Strum::default()
                    },
                }],
            );
            let heard: Vec<_> = clip.sounding_notes(120.0).collect();
            for (note, offset) in heard.iter().zip(expected) {
                assert_eq!(note.start, Ticks(offset));
                assert_eq!(note.end(), Ticks(480));
            }
            assert_eq!(clip.notes, original);
        }
    }

    #[test]
    fn ornaments_are_clipped_at_partial_loop_ends_and_round_trip_in_the_file() {
        let mut clip = clip(
            vec![n(60, 0, 100), n(64, 0, 100)],
            vec![
                NoteTransform::Ghost {
                    settings: GhostNotes {
                        density: 1.0,
                        velocity: 0.15,
                        pattern: GhostPattern::Sixteenths,
                        preserve_rests: false,
                        ..GhostNotes::default()
                    },
                },
                NoteTransform::Strum {
                    settings: Strum {
                        spread_ms: 20.0,
                        direction: StrokeDirection::Alternate,
                        clock: StrumClock::Attacks,
                        variation: 0.0,
                        ..Strum::default()
                    },
                },
                NoteTransform::Expression {
                    settings: Expression {
                        timing: 0.5,
                        velocity: 0.5,
                        seed: 42,
                        ..Expression::default()
                    },
                },
            ],
        );
        clip.loop_end = Ticks(4810);
        let heard: Vec<_> = clip.sounding_notes(120.0).collect();
        assert!(
            heard.iter().all(|n| n.start >= Ticks::ZERO
                && n.end() <= clip.loop_end
                && n.length > Ticks::ZERO)
        );
        assert!(heard.iter().any(|n| n.start > clip.length));
        let loaded: MidiClip =
            serde_json::from_str(&serde_json::to_string(&clip).unwrap()).unwrap();
        assert_eq!(loaded.sounding_notes(120.0).collect::<Vec<_>>(), heard);
        assert_eq!(clip.notes, vec![n(60, 0, 100), n(64, 0, 100)]);
    }

    #[test]
    fn humanized_ghosts_never_cut_off_written_notes_on_the_same_pitch() {
        for seed in 0..64 {
            let clip = clip(
                vec![n(60, 0, 480), n(60, 960, 480)],
                vec![
                    NoteTransform::Ghost {
                        settings: GhostNotes {
                            density: 1.0,
                            velocity: 0.3,
                            pattern: GhostPattern::Sixteenths,
                            preserve_rests: false,
                            ..GhostNotes::default()
                        },
                    },
                    NoteTransform::Expression {
                        settings: Expression {
                            timing: 1.0,
                            velocity: 1.0,
                            seed,
                            ..Expression::default()
                        },
                    },
                ],
            );
            let heard: Vec<_> = clip.sounding_notes(120.0).collect();
            for addition in &heard[2..] {
                assert!(heard[..2].iter().all(|note| !overlaps(
                    note,
                    addition.start,
                    addition.end()
                )));
            }
        }
    }
}
