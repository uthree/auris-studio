//! Reusable note-relative gestures, expanded off the audio thread.
use super::CurveOperation;
use crate::settings::{config_dir, read_config_text, write_config_bytes};
use auris_core::project::{ClipCurve, MidiClip};
use auris_core::time::Ticks;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A reusable primary curve with optional accompanying MIDI controller shapes.
#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pattern {
    /// Short library label.
    pub description: String,
    /// Ordered [time fraction, native value] pairs from 0 through 1.
    pub points: Vec<[f32; 2]>,
    /// Extra lanes keyed by decimal CC number, with normalized values.
    #[serde(default)]
    pub controllers: BTreeMap<String, Vec<[f32; 2]>>,
}

type Shape<'a> = (ClipCurve, &'a [[f32; 2]]);
type Book = BTreeMap<String, Pattern>;
type LaneEdit = (ClipCurve, Vec<i64>, BTreeMap<i64, f32>);

fn builtins() -> Book {
    [
        (
            "bend_hold",
            "Rise one semitone, hold and release",
            vec![[0., 0.], [0.3, 1.], [0.85, 1.], [1., 0.]],
        ),
        (
            "dip",
            "Dip one semitone and recover",
            vec![[0., 0.], [0.4, -1.], [1., 0.]],
        ),
        (
            "swell",
            "Expression swell",
            vec![[0., 0.3], [0.7, 1.], [1., 0.6]],
        ),
    ]
    .into_iter()
    .map(|(name, description, points)| {
        (
            name.into(),
            Pattern {
                description: description.into(),
                points,
                controllers: BTreeMap::new(),
            },
        )
    })
    .collect()
}

fn read(path: &std::path::Path) -> Result<Book, String> {
    match read_config_text(path) {
        Ok(text) => serde_json::from_str(&text).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Book::new()),
        Err(e) => Err(e.to_string()),
    }
}
fn path() -> std::path::PathBuf {
    config_dir().join("curve-patterns.json")
}

pub(super) fn list(revision: String) -> Result<String, String> {
    let mut book = read(&path())?;
    book.extend(builtins());
    let patterns:Vec<_>=book.into_iter().map(|(name,p)|serde_json::json!({"name":name,"description":p.description,"controllers":p.controllers.keys().collect::<Vec<_>>()})).collect();
    Ok(serde_json::json!({"revision":revision,"patterns":patterns}).to_string())
}

pub(super) fn load(name: &str) -> Result<Pattern, String> {
    if let Some(p) = builtins().remove(name) {
        return Ok(p);
    }
    read(&path())?
        .remove(name)
        .ok_or_else(|| "Unknown curve pattern".into())
}

pub(super) fn save(name: String, pattern: Pattern) -> Result<String, String> {
    keep(&path(), name, pattern)
}
fn keep(path: &std::path::Path, name: String, pattern: Pattern) -> Result<String, String> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().map_err(|e| e.to_string())?;
    let mut book = read(path)?;
    if name.trim().is_empty()
        || name.trim() != name
        || name.chars().count() > 64
        || book.len() >= 256
        || builtins().contains_key(&name)
        || book.contains_key(&name)
    {
        return Err("Use a new name (1..64 characters), up to 256 saved patterns".into());
    }
    book.insert(name.clone(), pattern);
    std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
    write_config_bytes(path, &serde_json::to_vec(&book).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    Ok(serde_json::json!({"saved":name}).to_string())
}

impl Pattern {
    fn lanes(&self, primary: ClipCurve) -> Result<Vec<Shape<'_>>, String> {
        let mut lanes = vec![(primary, self.points.as_slice())];
        for (key, points) in &self.controllers {
            let number = key.parse::<u8>().map_err(|_| "Invalid CC")?;
            let lane = ClipCurve::Controller(number);
            if number > 127 || key != &number.to_string() || lane == primary {
                return Err("Invalid or duplicate CC".into());
            }
            lanes.push((lane, points))
        }
        Ok(lanes)
    }
    pub(super) fn validate(&self, primary: ClipCurve) -> Result<(), String> {
        if self.description.chars().count() > 200 || self.controllers.len() > 8 {
            return Err("Limit description to 200 characters and extra CCs to eight".into());
        }
        for (lane, points) in self.lanes(primary)? {
            let (lo, hi) = lane.range();
            if !(2..=128).contains(&points.len())
                || points[0][0] != 0.
                || points.last().unwrap()[0] != 1.
                || points.windows(2).any(|w| w[0][0] >= w[1][0])
                || points
                    .iter()
                    .any(|[t, v]| !t.is_finite() || !(lo..=hi).contains(v))
            {
                return Err(
                    "Expected 2..128 increasing points spanning 0..1 in the lane range".into(),
                );
            }
        }
        Ok(())
    }
    pub(super) fn expand(
        &self,
        midi: &MidiClip,
        primary: ClipCurve,
        op: &CurveOperation,
    ) -> Result<Vec<LaneEdit>, String> {
        self.validate(primary)?;
        let CurveOperation::ApplyPattern {
            notes,
            min_ticks,
            depth,
            duration,
            allow_chords,
            ..
        } = op
        else {
            unreachable!()
        };
        let duration = duration.unwrap_or(1.);
        let min = min_ticks.unwrap_or(0);
        if !(0.0..=1.).contains(&duration) || duration == 0. || min < 0 {
            return Err("Invalid duration or minimum length".into());
        }
        let indices = notes
            .clone()
            .unwrap_or_else(|| (0..midi.notes.len()).collect());
        let mut windows = Vec::new();
        for i in indices {
            let note = midi.notes.get(i).ok_or("Unknown note index")?;
            if note.length.raw() < min {
                continue;
            }
            let start = note.start.raw();
            let len = (note.length.raw() as f64 * f64::from(duration)).round() as i64;
            let end = start.checked_add(len).ok_or("Window overflow")?;
            if len < 2 || start < 0 || end > midi.length.raw() {
                return Err("Pattern does not fit note inside clip".into());
            }
            if windows.len() >= 2048 {
                return Err("Too many notes".into());
            }
            if !allow_chords
                && midi.notes.iter().enumerate().any(|(j, n)| {
                    i != j
                        && n.start.raw() < end
                        && n.start.raw().saturating_add(n.length.raw()) > start
                })
            {
                return Err("Channel-wide pattern would affect overlapping notes".into());
            }
            windows.push((start, end));
        }
        windows.sort_unstable();
        if windows.is_empty() || windows.windows(2).any(|w| w[0].1 > w[1].0) {
            return Err("Choose distinct non-overlapping windows".into());
        }
        let mut plan = Vec::new();
        let mut budget = 4096usize;
        for (lane, points) in self.lanes(primary)? {
            let mut insert = BTreeMap::new();
            let mut remove = Vec::new();
            let (lo, hi) = lane.range();
            for &(start, end) in &windows {
                let old = midi.curve(lane);
                let from = old.partition_point(|p| p.at.raw() < start);
                let to = old.partition_point(|p| p.at.raw() < end);
                budget = budget
                    .checked_sub(points.len() + to - from)
                    .ok_or("Pattern exceeds 4096 edits")?;
                remove.extend(old[from..to].iter().map(|p| p.at.raw()));
                for &[t, v] in points {
                    let at = start + ((end - start - 1) as f64 * f64::from(t)).round() as i64;
                    let value = if lane == primary {
                        v * depth.unwrap_or(1.)
                    } else {
                        v
                    };
                    if !(lo..=hi).contains(&value) || insert.insert(at, value).is_some() {
                        return Err("Out of range or points collide on short note".into());
                    }
                }
            }
            // Pin both sides so interpolation cannot leak into adjacent phrases.
            for &(start, end) in &windows {
                for at in [start - 1, end] {
                    if at >= 0 {
                        insert
                            .entry(at)
                            .or_insert_with(|| midi.curve_at(lane, Ticks(at)));
                    }
                }
            }
            plan.push((lane, remove, insert))
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CurveTarget, tests::fixture};
    use super::*;
    #[test]
    fn curve_patterns_library_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("patterns.json");
        let mut p = load("dip").unwrap();
        p.controllers.insert("11".into(), vec![[0., 1.], [1., 0.2]]);
        p.validate(ClipCurve::Bend).unwrap();
        keep(&path, "custom".into(), p).unwrap();
        assert!(keep(&path, "custom".into(), load("swell").unwrap()).is_err());
        let p = read(&path).unwrap().remove("custom").unwrap();
        let (s, _, id) = fixture();
        let op =
            serde_json::from_str(r#"{"kind":"apply_pattern","name":"custom","min_ticks":980}"#)
                .unwrap();
        let plan = p
            .expand(s.project().midi_clip(id).unwrap().1, ClipCurve::Bend, &op)
            .unwrap();
        assert_eq!(plan.len(), 2);
        assert_eq!(plan[1].2[&1009], 0.2);
        assert!(!plan[1].2.contains_key(&1920));
    }
    #[test]
    fn curve_patterns_atomic_windows_and_undo() {
        let (mut s, _, id) = fixture();
        s.set_curve_point(id, ClipCurve::Bend, Ticks(150), 0.7);
        let before = s.project().clone();
        let rev = s.agent_document_revision().unwrap();
        let op = |duration| {
            serde_json::from_value(serde_json::json!({"kind":"apply_pattern","name":"bend_hold","notes":[0,1],"depth":2,"duration":duration})).unwrap()
        };
        assert!(
            s.agent_clip_curve(id.0, CurveTarget::Bend, op(0.002), Some(rev.clone()))
                .is_err()
        );
        assert_eq!(rev, s.agent_document_revision().unwrap());
        s.agent_clip_curve(id.0, CurveTarget::Bend, op(0.5), Some(rev))
            .unwrap();
        let midi = s.project().midi_clip(id).unwrap().1;
        for at in [300, 2100] {
            assert_eq!(midi.curve_at(ClipCurve::Bend, Ticks(at)), 2.);
        }
        for at in [12, 512, 1200, 2400] {
            assert_eq!(
                midi.curve_at(ClipCurve::Bend, Ticks(at)),
                before
                    .midi_clip(id)
                    .unwrap()
                    .1
                    .curve_at(ClipCurve::Bend, Ticks(at))
            );
        }
        s.undo().unwrap();
        assert_eq!(s.project(), &before);
    }
}
