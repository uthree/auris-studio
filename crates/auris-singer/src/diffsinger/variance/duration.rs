//! Align DiffSinger duration predictions to vowel onsets on the score clock.
use std::collections::BTreeMap;
use std::ops::Range;

use auris_vocal::{SingerFrames, SingerScore, is_syllabic};
use ort::value::Tensor;

use super::{DiffScore, Predictor, inference, matching_speaker};
use crate::diffsinger::{inventory_tokens, token_at};
use crate::{ExpressionSpan, SingError};

struct Phone {
    source: Range<usize>,
    note_start: usize,
    midi: i64,
}

struct Group {
    frames: Range<usize>,
    phones: Range<usize>,
    rest: bool,
    pinned: bool,
    after_closure: bool,
}

// Keep note boundaries even when two adjacent syllables have identical tokens.
fn layout(frames: &SingerFrames, notes: &SingerScore) -> (Vec<Phone>, Vec<Group>) {
    let mut phones = Vec::new();
    let mut groups: Vec<Group> = Vec::new();
    let mut start = 0;
    let mut after_closure = false;
    for note in &notes.notes {
        let end = start + note.frame_length as usize;
        let mut first = phones.len();
        let mut at = start;
        for run in frames.phonemes[start..end].chunk_by(|a, b| a == b) {
            phones.push(Phone {
                source: at..at + run.len(),
                note_start: start,
                midi: i64::from(note.key.unwrap_or(0)),
            });
            at += run.len();
        }
        // A pickup consonant belongs to the incoming syllable but uses time
        // before the vowel. Do not borrow from an edited or truncated note.
        // A written sokuon occupies its own beat. A following stop must
        // not replace the closure, even if both have the same model ID.
        let closure =
            phones.len() == first + 1 && frames.inventory[frames.phonemes[start] as usize] == "ʔ";
        if !note.timing_pinned
            && note.key.is_some()
            && let Some(previous) = groups.last_mut()
            && !previous.pinned
            && let Some(onset) = phones[first..].iter().position(|p| {
                let id = frames.phonemes[p.source.start];
                is_syllabic(&frames.inventory[id as usize])
            })
            && previous.phones.len() + onset <= previous.frames.len()
        {
            first += onset;
            previous.phones.end = first;
        }
        groups.push(Group {
            frames: start..end,
            phones: first..phones.len(),
            rest: note.key.is_none(),
            pinned: note.timing_pinned || closure,
            after_closure,
        });
        after_closure = closure || (note.key.is_none() && note.timing_pinned);
        start = end;
    }
    (phones, groups)
}

impl Predictor {
    pub(in crate::diffsinger) fn retime(
        &mut self,
        frames: &mut SingerFrames,
        notes: &SingerScore,
        speaker: Option<&str>,
        config: &crate::diffsinger::DsConfig,
    ) -> Result<Vec<ExpressionSpan>, SingError> {
        let (phones, groups) = layout(frames, notes);
        if groups
            .iter()
            .all(|g| g.pinned || g.phones.len() == 1 && phones[g.phones.start].source == g.frames)
        {
            return Ok(vec![]);
        }
        let n = phones.len();
        let ids = inventory_tokens(frames, &self.symbols);
        let score = DiffScore {
            tokens: phones
                .iter()
                .map(|p| token_at(frames, &ids, p.source.start))
                .collect::<Result<_, _>>()?,
            durations: phones.iter().map(|p| p.source.len() as i64).collect(),
            f0: vec![0.0; n],
        };
        let div = groups.iter().map(|g| g.phones.len() as i64).collect();
        let dur = groups.iter().map(|g| g.frames.len() as i64).collect();
        let (encoder, mask) = self.encode(&score, Some((div, dur)))?;
        let mask = mask.ok_or_else(|| {
            SingError::Inference("DiffSinger duration encoder has no x_masks".into())
        })?;
        let midi: Vec<_> = phones.iter().map(|p| p.midi).collect();
        let mut inputs = ort::inputs![
            "encoder_out"=>encoder,
            "x_masks"=>mask,
            "ph_midi"=>Tensor::from_array(([1,n],midi)).map_err(inference)?,
        ];
        if !self.resources.speakers.is_empty() {
            let id = matching_speaker(&self.resources.speakers, speaker)?;
            self.resources.add_inputs(&mut inputs, &score, id as u32)?;
        }
        let result = self.predictor.run(inputs).map_err(inference)?;
        let predicted = result
            .get("ph_dur_pred")
            .ok_or_else(|| SingError::Inference("Missing DiffSinger ph_dur_pred".into()))?;
        let (shape, weights) = predicted.try_extract_tensor::<f32>().map_err(inference)?;
        if **shape != [1, n as i64] || weights.len() != n || weights.iter().any(|v| !v.is_finite())
        {
            return Err(SingError::Inference(
                "DiffSinger duration output must contain one finite value per phoneme".into(),
            ));
        }
        Ok(apply(
            frames,
            &phones,
            &groups,
            weights,
            config.duration_strength,
            config.onsets(speaker),
        ))
    }
}

// Override the host onset only for a single consonant after a closure.
// The preceding gap sets the local pulse. Leave at least half the available
// syllable to its vowel, even before a pickup for the following note.
fn onset_frames(
    symbol: &str,
    host: usize,
    gap: usize,
    available: usize,
    hop: f64,
    profile: Option<&BTreeMap<String, u16>>,
) -> usize {
    let alias = if symbol == "ɕ" { "sh" } else { symbol };
    let default = match symbol {
        "t" | "k" | "p" => ((0.040 / hop).round() as usize).max(1).min(host),
        _ => host,
    };
    let Some(ms) = profile.and_then(|p| p.get(alias)) else {
        return default;
    };
    let requested = (f64::from(*ms) / (1000.0 * hop)).round() as usize;
    requested.min(gap).min(available / 2).max(1)
}

fn apply(
    frames: &mut SingerFrames,
    phones: &[Phone],
    groups: &[Group],
    weights: &[f32],
    strength: f32,
    profile: Option<&BTreeMap<String, u16>>,
) -> Vec<ExpressionSpan> {
    let old = frames.clone();
    let mut spans = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        if group.pinned {
            continue;
        }
        let runs = &phones[group.phones.clone()];
        let weights = &weights[group.phones.clone()];
        let count = group.frames.len();
        let mut lengths: Vec<f64> = weights.iter().map(|v| f64::from(v.max(0.0))).collect();
        // The model can allocate most of a pause to the next consonant.
        // Keep its host length across silence and place its end on the beat.
        if group.rest {
            let mut remaining = count;
            for i in (1..runs.len()).rev() {
                let length = runs[i].source.len().min(remaining - i);
                lengths[i] = length as f64;
                remaining -= length;
            }
            lengths[0] = remaining as f64;
        }
        // Reserve the original onset lengths when the preceding syllable
        // can afford them. Even a very short group must keep every phone.
        let mut minimum: Vec<_> = runs
            .iter()
            .map(|p| {
                if p.note_start == group.frames.end {
                    p.source.len()
                } else {
                    1
                }
            })
            .collect();
        let mut reserved = minimum.iter().sum::<usize>();
        if reserved > count {
            minimum.fill(1);
            reserved = runs.len();
        }
        let total = lengths.iter().sum::<f64>();
        if total == 0.0 {
            lengths.fill(1.0);
        }
        let total = lengths.iter().sum::<f64>();
        // Interpolate cumulative boundaries, never individual lengths.
        // Both schedules are strictly ordered and share pinned endpoints.
        let blend = |source: usize, target: usize| {
            (source as f64 + (target as f64 - source as f64) * f64::from(strength)).round() as usize
        };
        let mut target = group.frames.start;
        let mut at = blend(runs[0].source.start, target);
        let mut sum = 0.0;
        for (i, (phone, length)) in runs.iter().zip(lengths).enumerate() {
            sum += length;
            reserved -= minimum[i];
            // Round cumulative boundaries within the remaining frame budget.
            target = (group.frames.start + (count as f64 * sum / total).round() as usize)
                .clamp(target + minimum[i], group.frames.end - reserved);
            let src = &phone.source;
            // After a closure, the onset cannot anticipate the beat. Scaling
            // its weight with a long vowel can delay the vowel by half a beat.
            // Keep a single onset within its host allocation and leave room
            // for both the vowel and any pickup belonging to the next note.
            if group.after_closure && i == 0 && runs.len() > 1 {
                let symbol = &old.inventory[old.phonemes[src.start] as usize];
                let next = &runs[1];
                let nucleus = &old.inventory[old.phonemes[next.source.start] as usize];
                if !is_syllabic(symbol)
                    && next.note_start == phone.note_start
                    && is_syllabic(nucleus)
                {
                    let length = onset_frames(
                        symbol,
                        src.len(),
                        groups[index - 1].frames.len(),
                        count - reserved + minimum[i + 1],
                        old.hop_seconds,
                        profile,
                    );
                    target = (group.frames.start + length).min(group.frames.end - reserved);
                }
            }
            let end = blend(src.end, target);
            frames.phonemes[at..end].fill(old.phonemes[src.start]);
            for t in at..end {
                frames.energy[t] = old.energy[src.start + (t - at) * src.len() / (end - at)];
            }
            if phone.note_start > at {
                let early_end = end.min(phone.note_start);
                frames.f0_hz[at..early_end].fill(old.f0_hz[phone.note_start]);
                spans.push(ExpressionSpan {
                    frames: at..early_end,
                    control_frame: phone.note_start,
                });
            }
            at = end;
        }
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_vocal::SingerNote;

    fn syllable(pinned: bool) -> (SingerFrames, SingerScore) {
        let frames = SingerFrames {
            hop_seconds: 0.01,
            inventory: vec!["sil".into(), "k".into(), "a".into()],
            phonemes: vec![0, 0, 0, 0, 0, 1, 1, 2, 2, 2],
            energy: vec![0., 0., 0., 0., 0., 0.2, 0.4, 0.7, 0.8, 0.9],
            f0_hz: vec![0., 0., 0., 0., 0., 440., 440., 440., 440., 440.],
            tension: Vec::new(),
        };
        let notes = SingerScore {
            notes: vec![
                SingerNote {
                    timing_pinned: false,
                    key: None,
                    frame_length: 5,
                    lyric: String::new(),
                },
                SingerNote {
                    timing_pinned: pinned,
                    key: Some(69),
                    frame_length: 5,
                    lyric: "ka".into(),
                },
            ],
        };
        (frames, notes)
    }

    #[test]
    fn profiles_respect_the_gap_and_the_remaining_vowel_budget() {
        let settings = BTreeMap::from([("sh".to_string(), 90), ("k".to_string(), 55)]);
        let onset = |s, gap, room| onset_frames(s, 60, gap, room, 0.001, Some(&settings));
        assert_eq!(onset("ɕ", 120, 240), 90);
        assert_eq!(onset("ɕ", 75, 240), 75);
        assert_eq!(onset("ɕ", 120, 100), 50);
        assert_eq!(onset("k", 120, 240), 55);
        assert_eq!(onset("t", 120, 240), 40);
    }

    #[test]
    fn a_written_closure_survives_the_next_stop() {
        let (mut frames, mut notes) = syllable(false);
        frames.inventory[0] = "ʔ".into();
        notes.notes[0].key = Some(67);
        let (phones, groups) = layout(&frames, &notes);
        apply(&mut frames, &phones, &groups, &[0., 100., 1.], 1.0, None);
        assert_eq!(&frames.phonemes[..6], &[0, 0, 0, 0, 0, 1]);
    }

    #[test]
    fn folded_and_written_closures_keep_onsets_short_without_moving_edits() {
        for written in [true, false] {
            for (symbol, expected) in [("t", 4), ("p", 4), ("k", 4), ("ɕ", 6)] {
                let (mut frames, mut notes) = syllable(false);
                notes.notes[0].timing_pinned = !written;
                if written {
                    notes.notes[0].key = Some(67);
                    frames.inventory[0] = "ʔ".into();
                }
                frames.inventory[1] = symbol.into();
                frames.hop_seconds = 0.01;
                frames.phonemes.resize(45, 2);
                frames.phonemes[5..11].fill(1);
                frames.energy.resize(45, 1.);
                frames.f0_hz.resize(45, 440.);
                notes.notes[1].frame_length = 40;
                let (phones, groups) = layout(&frames, &notes);
                apply(&mut frames, &phones, &groups, &[0., 100., 1.], 1., None);
                assert_eq!(
                    frames.phonemes.iter().position(|&p| p == 2),
                    Some(5 + expected)
                );
            }
        }
    }

    #[test]
    fn partial_timing_moves_the_boundary_and_only_extends_pitch_before_the_beat() {
        let (mut frames, notes) = syllable(false);
        let (phones, groups) = layout(&frames, &notes);
        let spans = apply(&mut frames, &phones, &groups, &[1., 2., 7.], 0.5, None);
        assert_eq!(frames.phonemes, [0, 0, 0, 0, 1, 1, 2, 2, 2, 2]);
        assert_eq!(spans[0].frames, 4..5);
        assert_eq!(frames.f0_hz[3], 0.);
        assert_eq!(frames.f0_hz[4], 440.);
    }

    #[test]
    fn pickup_borrows_only_from_the_end_of_a_rest() {
        let (mut frames, notes) = syllable(false);
        let (phones, groups) = layout(&frames, &notes);
        let spans = apply(&mut frames, &phones, &groups, &[1., 2., 7.], 1.0, None);
        assert_eq!(frames.phonemes, [0, 0, 0, 1, 1, 2, 2, 2, 2, 2]);
        assert_eq!(&frames.energy[3..6], &[0.2, 0.4, 0.7]);
        assert_eq!(spans[0].frames, 3..5);
        assert_eq!(spans[0].control_frame, 5);
    }

    #[test]
    fn long_pause_does_not_turn_an_onset_into_a_sustained_nasal() {
        let (mut frames, notes) = syllable(false);
        frames.inventory[1] = "m".into();
        let (phones, groups) = layout(&frames, &notes);
        apply(&mut frames, &phones, &groups, &[0.5, 29., 7.], 1.0, None);
        assert_eq!(frames.phonemes, [0, 0, 0, 1, 1, 2, 2, 2, 2, 2]);
    }

    #[test]
    fn a_short_prediction_keeps_the_onset_between_two_vowels() {
        let (mut frames, mut notes) = syllable(false);
        notes.notes[0].key = Some(67);
        frames.phonemes[..5].fill(2);
        let (phones, groups) = layout(&frames, &notes);
        apply(&mut frames, &phones, &groups, &[12., 0.1, 5.], 1.0, None);
        assert_eq!(frames.phonemes, [2, 2, 2, 1, 1, 2, 2, 2, 2, 2]);
    }

    #[test]
    fn manual_timing_never_moves_even_with_extreme_predictions() {
        let (mut frames, notes) = syllable(true);
        let before = frames.clone();
        let (phones, groups) = layout(&frames, &notes);
        assert!(apply(&mut frames, &phones, &groups, &[1., 100., 0.], 1.0, None).is_empty());
        assert_eq!(frames, before);
    }
}
