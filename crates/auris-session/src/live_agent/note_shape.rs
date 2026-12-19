//! Score-relative selection and expressive edits. No playback-time state.
use crate::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

/// A position within simultaneous attacks.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Voice {
    /// Highest note in an actual chord.
    Top,
    /// Lowest note in an actual chord.
    Bottom,
    /// All pitches strictly inside the outer voices.
    Inner,
    /// A single note at this attack.
    Solo,
}

/// All supplied filters must match before any edits are made.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Selection {
    /// Original zero-based storage indices.
    pub indices: Option<Vec<usize>>,
    /// Inclusive one-based song bars.
    pub bars: Option<[u32; 2]>,
    /// Exact section label at the attack.
    pub section: Option<String>,
    /// One-based beat containing the attack.
    pub beat: Option<u32>,
    /// Inclusive MIDI pitch range.
    pub pitch: Option<[u8; 2]>,
    /// Inclusive normalized velocity range.
    pub velocity: Option<[f32; 2]>,
    /// Inclusive duration range in ticks.
    pub length_ticks: Option<[i64; 2]>,
    /// Chord role at the original start tick.
    pub voice: Option<Voice>,
    /// Writer identity of a drum part.
    pub drum_voice: Option<String>,
    /// Select every nth matching attack starting with the first.
    pub every: Option<usize>,
    /// Select only phrase endings if true or non-endings if false.
    pub phrase_end: Option<bool>,
    /// Chance per matching attack in 0..1. Requires seed.
    pub probability: Option<f32>,
}

/// Built-in combinations of velocity, duration and onset patterns.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Feel {
    /// Four alternating guitar strokes.
    Funk,
    /// Alternating strong and weak short drum strokes.
    Hats,
    /// Light emphasis at the middle of each phrase.
    Arch,
}

/// Repeated values, one per matching attack. Each list cycles separately.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Pattern {
    /// Absolute normalized velocity values.
    pub velocity: Vec<f32>,
    /// Positive length multipliers, at most 8.
    pub gate: Vec<f64>,
    /// Signed onset shifts in ticks.
    pub offset: Vec<i64>,
}

/// A compact edit applied after selecting notes in timeline order.
#[derive(Debug, Clone, Default, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Shape {
    /// Omit to select all notes.
    pub select: Selection,
    /// Start with a built-in pattern.
    pub preset: Option<Feel>,
    /// A reusable inline pattern.
    pub pattern: Option<Pattern>,
    /// Copy a monophonic clip's velocity, gate and grid offsets, repeating as needed.
    pub groove_from: Option<u64>,
    /// Grid size in ticks for extracting a groove (960 per quarter).
    pub grid_ticks: Option<i64>,
    /// Absolute velocity endpoints interpolated over matching attack times.
    pub ramp: Option<[f32; 2]>,
    /// Scale velocity before adding the offset.
    pub multiply: Option<f32>,
    /// Signed normalized velocity change.
    pub add: Option<f32>,
    /// Compress velocity toward 0.5, strength 0..1.
    pub compress: Option<f32>,
    /// Seeded symmetric velocity variation, maximum magnitude 0..1.
    pub variation: Option<f32>,
    /// Push or delay all selected attacks by up to 250 ms.
    pub delay_ms: Option<f64>,
    /// Seeded timing variation up to 100 ms.
    pub jitter_ms: Option<f64>,
    /// End at the next distinct attack plus this overlap in ticks.
    pub legato_ticks: Option<i64>,
    /// Silence in ticks starting a new phrase. Defaults to 480 ticks.
    pub gap_ticks: Option<i64>,
    /// Deterministic seed for probability or variation.
    pub seed: Option<u64>,
    /// Preview the changes and extracted pattern without writing notes.
    pub preview: bool,
}

fn valid_velocity(v: f32) -> bool {
    (0.0..=1.0).contains(&v)
}
fn draw(state: &mut u64) -> f64 {
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (*state >> 32) as f64 / 4294967296.
}
fn cycle<T: Copy>(items: &[T], index: usize) -> Option<T> {
    items.get(index % items.len().max(1)).copied()
}

impl Pattern {
    fn check(&self) -> Result<(), String> {
        if self
            .velocity
            .len()
            .max(self.offset.len())
            .max(self.gate.len())
            > 256
            || self.velocity.iter().any(|v| !valid_velocity(*v))
            || self.gate.iter().any(|g| !(*g > 0. && *g <= 8.))
            || self.offset.iter().any(|v| v.unsigned_abs() > 3840)
        {
            return Err("Use up to 256 steps per lane, velocity 0..1, gate (0,8] and offsets within 3840 ticks".into());
        }
        Ok(())
    }
    fn extract(project: &Project, id: u64, grid: i64) -> Result<Self, String> {
        if !(1..=3840).contains(&grid) {
            return Err("Supply grid_ticks in 1..3840".into());
        }
        let (_, clip) = project
            .midi_clip(ClipId(id))
            .ok_or("Unknown groove source clip")?;
        if !(1..=256).contains(&clip.notes.len()) {
            return Err("Select a groove with 1..256 notes".into());
        }
        let mut notes: Vec<_> = clip.notes.iter().collect();
        notes.sort_by_key(|n| n.start);
        let mut pattern = Self::default();
        let mut previous = None;
        for note in notes {
            let start = note.start.raw();
            let remainder = start.rem_euclid(grid);
            let offset = if remainder * 2 >= grid {
                remainder - grid
            } else {
                remainder
            };
            let slot = start.checked_sub(offset).ok_or("Invalid groove position")?;
            if previous == Some(slot) {
                return Err("Use one groove attack per grid cell".into());
            }
            previous = Some(slot);
            pattern.velocity.push(note.velocity);
            pattern.gate.push(note.length.raw() as f64 / grid as f64);
            pattern.offset.push(offset);
        }
        Ok(pattern)
    }
}

#[derive(Default)]
struct Attack {
    pitches: Vec<u8>,
    end: i64,
    first: i64,
    last: i64,
    next: Option<i64>,
}

fn attacks(notes: &[Note], gap: i64) -> BTreeMap<i64, Attack> {
    let mut map = BTreeMap::<i64, Attack>::new();
    for n in notes {
        let a = map.entry(n.start.raw()).or_default();
        a.pitches.push(n.pitch);
        a.end = a.end.max(n.start.raw().saturating_add(n.length.raw()));
    }
    let mut first = 0;
    let mut end = None;
    for (&tick, a) in &mut map {
        if end.is_none_or(|e: i64| tick.saturating_sub(e) >= gap) {
            first = tick;
        }
        a.first = first;
        a.pitches.sort_unstable();
        end = Some(a.end.max(end.unwrap_or(0)));
    }
    let mut last = BTreeMap::new();
    let mut next = None;
    for (&tick, a) in map.iter_mut().rev() {
        a.last = *last.entry(a.first).or_insert(tick);
        a.next = next;
        next = Some(tick);
    }
    map
}
impl Shape {
    fn resolve(&self, p: &Project) -> Result<Pattern, String> {
        let f = &self.select;
        if f.every == Some(0)
            || f.beat == Some(0)
            || self.gap_ticks.is_some_and(|v| v <= 0)
            || f.pitch.is_some_and(|[a, b]| a > b || b > 127)
            || f.bars.is_some_and(|[a, b]| a == 0 || a > b)
            || f.velocity
                .is_some_and(|[a, b]| a > b || !valid_velocity(a) || !valid_velocity(b))
            || f.length_ticks.is_some_and(|[a, b]| a < 1 || a > b)
            || f.probability.is_some_and(|v| !valid_velocity(v))
        {
            return Err("Invalid selection bounds".into());
        }
        if self.seed.is_none()
            && (f.probability.is_some() || self.variation.is_some() || self.jitter_ms.is_some())
        {
            return Err("Supply seed for probability or variation".into());
        }
        if self.multiply.is_some_and(|v| !(0.0..=8.).contains(&v))
            || self.add.is_some_and(|v| !(-1.0..=1.).contains(&v))
            || self.compress.is_some_and(|v| !valid_velocity(v))
            || self.variation.is_some_and(|v| !valid_velocity(v))
            || self.delay_ms.is_some_and(|v| !(-250.0..=250.).contains(&v))
            || self.jitter_ms.is_some_and(|v| !(0.0..=100.).contains(&v))
            || self
                .ramp
                .is_some_and(|v| !v.into_iter().all(valid_velocity))
        {
            return Err("Invalid velocity or timing controls".into());
        }
        if self.groove_from.is_some() != self.grid_ticks.is_some() {
            return Err("Supply both groove_from and grid_ticks".into());
        }
        let pattern = match (&self.pattern, self.preset, self.groove_from) {
            (Some(pattern), None, None) => pattern.clone(),
            (None, Some(Feel::Funk), None) => Pattern {
                velocity: vec![0.87, 0.28, 0.67, 0.35],
                gate: vec![0.65, 0.15, 0.45, 0.2],
                offset: vec![0, 15, -6, 19],
            },
            (None, Some(Feel::Hats), None) => Pattern {
                velocity: vec![0.8, 0.43, 0.63, 0.47],
                gate: vec![0.65, 0.4],
                offset: vec![0, 9],
            },
            (None, Some(Feel::Arch) | None, None) => Pattern::default(),
            (None, None, Some(id)) => Pattern::extract(p, id, self.grid_ticks.unwrap())?,
            _ => return Err("Choose one of pattern, preset or groove_from".into()),
        };
        pattern.check()?;
        if !pattern.gate.is_empty() && self.legato_ticks.is_some() {
            return Err("Choose gate or legato".into());
        }
        if !pattern.velocity.is_empty() && self.ramp.is_some() {
            return Err("Choose pattern velocity or ramp".into());
        }
        Ok(pattern)
    }

    pub(super) fn apply(
        &self,
        p: &Project,
        id: ClipId,
    ) -> Result<(Vec<Note>, serde_json::Value), String> {
        let (track, clip) = p.midi_clip(id).ok_or("Unknown MIDI clip ID")?;
        if p.track(track).is_some_and(|t| t.kind.is_singer()) {
            return Err("Shape instrument or drum notes only".into());
        }
        let pattern = self.resolve(p)?;
        let f = &self.select;
        let mut ids = HashSet::new();
        if let Some(indices) = &f.indices {
            for &i in indices {
                if i >= clip.notes.len() || !ids.insert(i) {
                    return Err("Duplicate or unknown note index".into());
                }
            }
        }
        let map = attacks(&clip.notes, self.gap_ticks.unwrap_or(480));
        let mut matching = BTreeMap::<i64, Vec<usize>>::new();
        for (i, n) in clip.notes.iter().enumerate() {
            let tick = n.start.raw();
            let at = Ticks(
                clip.start
                    .raw()
                    .checked_add(tick)
                    .ok_or("Attack tick overflow")?,
            );
            let a = &map[&tick];
            let (bar, beat, _) = p.signatures.bar_beat_at(at);
            let low = a.pitches[0];
            let high = *a.pitches.last().unwrap();
            if f.indices.is_some() && !ids.contains(&i)
                || f.bars.is_some_and(|[l, h]| !(l..=h).contains(&bar))
                || f.beat.is_some_and(|v| v != beat)
                || f.section
                    .as_deref()
                    .is_some_and(|v| p.sections.label_at(at) != Some(v))
                || f.drum_voice.as_ref().is_some_and(|v| v != &n.drum_voice)
                || f.pitch.is_some_and(|[l, h]| !(l..=h).contains(&n.pitch))
                || f.velocity
                    .is_some_and(|[l, h]| !(l..=h).contains(&n.velocity))
                || f.length_ticks
                    .is_some_and(|[l, h]| !(l..=h).contains(&n.length.raw()))
                || f.phrase_end.is_some_and(|v| v != (tick == a.last))
                || f.voice.is_some_and(|v| !match v {
                    Voice::Top => low < high && n.pitch == high,
                    Voice::Bottom => low < high && n.pitch == low,
                    Voice::Inner => low < n.pitch && n.pitch < high,
                    Voice::Solo => a.pitches.len() == 1,
                })
            {
                continue;
            }
            matching.entry(tick).or_default().push(i);
        }
        let mut seed = self.seed.unwrap_or(0);
        let mut ordinal = 0usize;
        matching.retain(|_, _| {
            let take = ordinal.is_multiple_of(f.every.unwrap_or(1));
            ordinal += 1;
            take && draw(&mut seed) < f64::from(f.probability.unwrap_or(1.))
        });
        let (&first, _) = matching.first_key_value().ok_or("No matching attacks")?;
        let last = *matching.last_key_value().unwrap().0;
        let mut out = clip.notes.clone();
        let mut changed = 0;
        let mut matched = 0usize;
        let mut limited = 0;
        let mut sample = Vec::new();
        let mut starts = BTreeMap::new();
        for (k, &tick) in matching.keys().enumerate() {
            let ms = self.delay_ms.unwrap_or(0.)
                + self.jitter_ms.unwrap_or(0.) * (2. * draw(&mut seed) - 1.);
            let shift = if ms == 0. {
                0
            } else {
                let absolute = clip.start + Ticks(tick);
                let seconds = p.tempo_map.ticks_to_seconds(absolute).0 + ms / 1000.;
                if seconds < 0. {
                    return Err("Timing moves a note before the song".into());
                }
                (p.tempo_map
                    .seconds_to_ticks(auris_core::time::Seconds(seconds))
                    - absolute)
                    .raw()
            };
            let start = tick
                .checked_add(shift)
                .and_then(|v| v.checked_add(cycle(&pattern.offset, k).unwrap_or(0)))
                .ok_or("Timing overflow")?;
            if start < 0 || start >= clip.length.raw() {
                return Err("Attack outside the clip".into());
            }
            starts.insert(tick, start);
        }
        for (k, (&tick, indices)) in matching.iter().enumerate() {
            let start = starts[&tick];
            let a = &map[&tick];
            let phase = (tick - first) as f32 / (last - first).max(1) as f32;
            let arch = if matches!(self.preset, Some(Feel::Arch)) && a.first != a.last {
                let x = (tick - a.first) as f32 / (a.last - a.first) as f32;
                0.85 + 0.3 * (std::f32::consts::PI * x).sin()
            } else {
                1.
            };
            let delta = self.variation.unwrap_or(0.) * (2. * draw(&mut seed) as f32 - 1.);
            for &i in indices {
                let n = &mut out[i];
                matched += 1;
                let v = self
                    .ramp
                    .map(|[l, r]| l + (r - l) * phase)
                    .or_else(|| cycle(&pattern.velocity, k))
                    .unwrap_or(n.velocity);
                let v = v * arch * self.multiply.unwrap_or(1.) + self.add.unwrap_or(0.) + delta;
                let v = if let Some(c) = self.compress {
                    v * (1. - c) + 0.5 * c
                } else {
                    v
                };
                if !valid_velocity(v) {
                    limited += 1
                }
                n.velocity = v.clamp(0., 1.);
                n.start = Ticks(start);
                let len = if let (Some(overlap), Some(next)) =
                    (self.legato_ticks, a.next.filter(|_| tick != a.last))
                {
                    starts
                        .get(&next)
                        .unwrap_or(&next)
                        .checked_add(overlap)
                        .and_then(|end| end.checked_sub(start))
                        .ok_or("Legato overflow")?
                } else if let Some(gate) = cycle(&pattern.gate, k) {
                    ((n.length.raw() as f64 * gate).round() as i64).max(1)
                } else {
                    n.length.raw()
                };
                if len < 1 || len > clip.length.raw() - start {
                    return Err(format!(
                        "Note {i} would have invalid duration or leave the clip"
                    ));
                }
                n.length = Ticks(len);
                if *n != clip.notes[i] {
                    changed += 1
                }
                if self.preview && sample.len() < 8 {
                    sample.push(serde_json::json!({"index":i,"velocity":n.velocity,"start_tick":start,"length_ticks":len}))
                }
            }
        }
        let mut report =
            serde_json::json!({"clip":id.0,"matched":matched,"changed":changed,"clamped":limited});
        if self.preview {
            report["sample"] = sample.into();
            if self.groove_from.is_some() {
                report["pattern"] = serde_json::json!(pattern)
            }
        }
        Ok((out, report))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Session, SessionOptions, live_agent::note_editing::NoteEdit};
    use serde_json::{Value, json};
    fn fixture() -> (Session, ClipId) {
        let mut s = Session::new(SessionOptions::headless()).unwrap();
        let track = s.add_default_instrument_track("Keys").unwrap();
        let clip = s.add_midi_clip(track, "A", Ticks(0), Ticks(3840)).unwrap();
        let notes = [(65, 960), (48, 0), (67, 0), (50, 960), (63, 2160)]
            .into_iter()
            .map(|(pitch, start)| Note::new(pitch, Ticks(start), Ticks(480)))
            .collect();
        s.replace_notes(clip, notes).unwrap();
        (s, clip)
    }
    fn edit(clip: ClipId, settings: Value) -> NoteEdit {
        serde_json::from_value(json!({"kind":"shape","clip":clip.0,"settings":settings})).unwrap()
    }
    #[test]
    fn note_shape_selects_chord_tops_in_time_order_and_undoes() {
        let (mut s, id) = fixture();
        let before = s.project().clone();
        let rev = s.agent_document_revision().unwrap();
        let args = |preview| {
            edit(
                id,
                json!({"select":{"voice":"top","bars":[1,1]},"pattern":{"gate":[0.5,0.75],"offset":[12,6]},"ramp":[0.3,0.9],"preview":preview}),
            )
        };
        let result: Value =
            serde_json::from_str(&s.agent_edit_notes(&rev, vec![args(true)]).unwrap()).unwrap();
        assert_eq!(result["shapes"][0]["matched"], 2);
        assert_eq!(result["shapes"][0]["sample"][0]["index"], 2);
        assert_eq!(s.project(), &before);
        s.agent_edit_notes(&rev, vec![args(false)]).unwrap();
        let notes = &s.project().midi_clip(id).unwrap().1.notes;
        assert_eq!(notes[2].velocity, 0.3);
        assert!((notes[0].velocity - 0.9).abs() < 1e-6);
        assert_eq!(notes[2].start, Ticks(12));
        assert_eq!(notes[0].length, Ticks(360));
        assert_eq!(notes[1], before.midi_clip(id).unwrap().1.notes[1]);
        assert!(s.agent_edit_notes(&rev, vec![args(false)]).is_err());
        s.undo().unwrap();
        assert_eq!(s.project(), &before)
    }
    #[test]
    fn note_shape_seeded_preview_and_rejections_are_atomic() {
        let (mut s, id) = fixture();
        let rev = s.agent_document_revision().unwrap();
        let preview = || {
            edit(
                id,
                json!({"preview":true,"select":{"every":2},"variation":0.1,"seed":7}),
            )
        };
        let a = s.agent_edit_notes(&rev, vec![preview()]).unwrap();
        assert_eq!(a, s.agent_edit_notes(&rev, vec![preview()]).unwrap());
        for invalid in [
            json!({"pattern":{"offset":[-1]}}),
            json!({"jitter_ms":20}),
            json!({"select":{"indices":[0,0]}}),
            json!({"select":{"pitch":[127,127]}}),
            json!({"pattern":{"gate":[0]}}),
        ] {
            assert!(s.agent_edit_notes(&rev, vec![edit(id, invalid)]).is_err());
            assert_eq!(rev, s.agent_document_revision().unwrap());
        }
    }
    #[test]
    fn note_shape_extracts_groove_and_keeps_chords_together() {
        let (mut s, id) = fixture();
        let track = s.project().midi_clip(id).unwrap().0;
        let source = s
            .add_midi_clip(track, "Groove", Ticks(4000), Ticks(1920))
            .unwrap();
        s.replace_notes(
            source,
            vec![
                Note::new(50, Ticks(12), Ticks(120)),
                Note::new(56, Ticks(236), Ticks(60)),
            ],
        )
        .unwrap();
        let rev = s.agent_document_revision().unwrap();
        let args = |preview| {
            edit(
                id,
                json!({"preview":preview,"groove_from":source.0,"grid_ticks":240}),
            )
        };
        let report: Value =
            serde_json::from_str(&s.agent_edit_notes(&rev, vec![args(true)]).unwrap()).unwrap();
        assert_eq!(report["shapes"][0]["pattern"]["offset"], json!([12, -4]));
        s.agent_edit_notes(&rev, vec![args(false)]).unwrap();
        let notes = &s.project().midi_clip(id).unwrap().1.notes;
        assert_eq!(notes[2].start, Ticks(12));
        assert_eq!(notes[1].start, notes[2].start);
        assert_eq!(notes[0].start, Ticks(956));
        assert_eq!(notes[0].length, Ticks(120));
    }
    #[test]
    fn note_shape_legato_stops_at_phrase_breaks() {
        let (mut s, id) = fixture();
        let rev = s.agent_document_revision().unwrap();
        s.agent_edit_notes(
            &rev,
            vec![edit(
                id,
                json!({"gap_ticks":600,"legato_ticks":12,"preset":"arch"}),
            )],
        )
        .unwrap();
        let notes = &s.project().midi_clip(id).unwrap().1.notes;
        assert_eq!(notes[2].length, Ticks(972));
        assert_eq!(notes[0].length, Ticks(480));
    }
}
