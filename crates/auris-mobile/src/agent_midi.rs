//! Touch editing state for a detached conversational score.
use crate::editor::{RollNote, roll_translation};
use auris_session::Clipboard;
use auris_session::{
    midi_reference::{MAX_REFERENCE_NOTES, MidiReference},
    prelude::{Note, Ticks},
};
use std::{collections::BTreeSet, path::PathBuf};

pub(super) const STEP: i64 = Ticks::QUARTER.0 / 4;
pub(super) const PAGE: i64 = STEP * 8;

#[derive(Clone, Copy)]
pub(super) enum Action {
    SelectAll,
    Copy,
    Cut,
    TogglePaste,
    Page(i64),
    Zoom(bool),
    Octave(i16),
    Part(isize),
    Pitch(i16),
    Move(i64),
    Length(i64),
    Delete,
    Undo,
}

enum Change {
    Removed(Vec<(usize, Note)>),
    Inserted(usize),
    Transformed(Vec<RollNote>),
    Note(usize, Option<Note>, bool),
    Take(Vec<Note>, Option<usize>, i64, u8),
}
pub(super) struct Draft {
    pub score: MidiReference,
    pub replacing: Option<PathBuf>,
    pub conversation: String,
    pub track: usize,
    pub selected: Option<usize>,
    pub group: BTreeSet<usize>,
    pub clipboard: Clipboard,
    pub pasting: bool,
    #[cfg(target_os = "android")]
    pub selecting: bool,
    pub low: u8,
    pub start: i64,
    pub span: i64,
    #[cfg(target_os = "android")]
    pub pan: Option<(f32, i64, u8)>,
    #[cfg(target_os = "android")]
    pub pinch: Option<f32>,
    pub step: i64,
    #[cfg(target_os = "android")]
    pub velocity: bool,
    #[cfg(target_os = "android")]
    pub drag: Option<crate::gpui_roll::NoteDrag>,
    undo: Vec<(usize, Change)>,
}

impl Draft {
    pub fn new(score: MidiReference, conversation: String, replacing: Option<PathBuf>) -> Self {
        let mut draft = Self {
            score,
            conversation,
            replacing,
            track: 0,
            selected: None,
            group: Default::default(),
            clipboard: Clipboard::default(),
            pasting: false,
            #[cfg(target_os = "android")]
            selecting: false,
            low: 60,
            start: 0,
            span: PAGE,
            #[cfg(target_os = "android")]
            pan: None,
            #[cfg(target_os = "android")]
            pinch: None,
            step: STEP,
            #[cfg(target_os = "android")]
            velocity: false,
            #[cfg(target_os = "android")]
            drag: None,
            undo: vec![],
        };
        draft.first();
        draft
    }
    fn first(&mut self) {
        self.group.clear();
        self.selected = self
            .notes()
            .iter()
            .enumerate()
            .min_by_key(|(_, n)| n.start)
            .map(|(i, _)| i);
        self.start = 0;
        self.low = 60;
        self.focus();
    }
    fn focus(&mut self) {
        if let Some((p, t)) = self.current().map(|n| (n.pitch, n.start.0)) {
            if !(self.low..=self.low + 11).contains(&p) {
                self.low = (p / 12 * 12).min(116);
            }
            if !(self.start..self.start + self.span).contains(&t) {
                self.viewport(t / self.span * self.span, self.span);
            }
        }
    }
    pub fn viewport(&mut self, start: i64, span: i64) {
        self.span = span.clamp(Ticks::QUARTER.0 / 2, Ticks::QUARTER.0 * 64);
        self.start = start.clamp(0, Ticks::QUARTER.0 * 1_000_000 - self.span);
    }
    pub fn notes(&self) -> &[Note] {
        &self.score.tracks[self.track].notes
    }
    pub fn current(&self) -> Option<&Note> {
        self.notes().get(self.selected?)
    }
    fn remember(&mut self, i: usize, deleted: bool) {
        self.push(Change::Note(i, self.notes().get(i).cloned(), deleted));
    }
    pub fn land_take(&mut self, notes: Vec<Note>) -> Result<(), String> {
        if notes == self.notes() {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.score.tracks[self.track].notes, notes);
        if let Err(error) = self.score.encode() {
            self.score.tracks[self.track].notes = old;
            return Err(error);
        }
        // Whole takes may approach the reference size limit. Retain only one full backup.
        if let Some(i) = self
            .undo
            .iter()
            .rposition(|(_, change)| matches!(change, Change::Take(..)))
        {
            self.undo.drain(..=i);
        }
        self.group.clear();
        self.push(Change::Take(old, self.selected, self.start, self.low));
        self.selected = self.notes().iter().position(|n| n.start.0 >= self.start);
        self.focus();
        Ok(())
    }
    fn push(&mut self, change: Change) {
        if self.undo.len() == 128 {
            self.undo.remove(0);
        }
        self.undo.push((self.track, change));
    }
    pub fn lyric(&mut self, value: &str) {
        if let Some(i) = self.selected
            && self.notes()[i].lyric != value
        {
            self.remember(i, false);
            let n = &mut self.score.tracks[self.track].notes[i];
            n.lyric = value.to_owned();
            n.phonemes.clear();
            n.phoneme_seconds.clear();
        }
    }
    /// Commit one completed gesture, retaining lyrics and performance data.
    pub fn commit_note(&mut self, edit: crate::editor::RollNote) {
        let i = edit.index;
        if i > self.notes().len()
            || edit.length.0 <= 0
            || edit.start.0 < 0
            || edit.start.0 + edit.length.0 > Ticks::QUARTER.0 * 1_000_000
        {
            return;
        }
        let mut note = if let Some(n) = self.notes().get(i) {
            n.clone()
        } else {
            if self
                .score
                .tracks
                .iter()
                .map(|t| t.notes.len())
                .sum::<usize>()
                >= MAX_REFERENCE_NOTES
            {
                return;
            }
            Note::new(edit.pitch, edit.start, edit.length)
        };
        note.start = edit.start;
        note.length = edit.length;
        note.pitch = edit.pitch;
        note.velocity = edit.velocity;
        self.group.clear();
        self.selected = Some(i);
        if self.notes().get(i) == Some(&note) {
            return;
        }
        self.remember(i, false);
        let notes = &mut self.score.tracks[self.track].notes;
        if i == notes.len() {
            notes.push(note);
        } else {
            notes[i] = note;
        }
    }
    pub fn select(&mut self, indices: impl IntoIterator<Item = usize>) {
        let count = self.notes().len();
        self.group = indices.into_iter().filter(|&i| i < count).collect();
        self.selected = self.group.first().copied();
        if self.group.len() < 2 {
            self.group.clear();
        }
    }
    pub fn indices(&self) -> Vec<usize> {
        if self.group.is_empty() {
            self.selected.into_iter().collect()
        } else {
            self.group.iter().copied().collect()
        }
    }
    pub fn paste(&mut self, at: Ticks) -> Result<(), String> {
        self.pasting = false;
        if self.clipboard.is_empty() {
            return Ok(());
        }
        let base = self.notes().len();
        self.score.tracks[self.track]
            .notes
            .extend(self.clipboard.notes_at(at));
        if let Err(e) = self.score.encode() {
            self.score.tracks[self.track].notes.truncate(base);
            return Err(e);
        }
        self.push(Change::Inserted(base));
        self.select(base..self.notes().len());
        Ok(())
    }
    pub fn group_notes(&self) -> Vec<RollNote> {
        self.group
            .iter()
            .map(|&index| {
                let n = &self.notes()[index];
                RollNote {
                    clip: auris_session::prelude::ClipId(0),
                    index,
                    start: n.start,
                    length: n.length,
                    pitch: n.pitch,
                    velocity: n.velocity,
                }
            })
            .collect()
    }
    pub fn transform(&mut self, delta: Ticks, pitch: i32, length: i64) {
        let old = self.group_notes();
        let end = Ticks::QUARTER.0 * 1_000_000;
        let (delta, pitch) = roll_translation(&old, Ticks(end), delta, pitch);
        if delta == Ticks::ZERO && pitch == 0 && length == 0 {
            return;
        }
        for n in &old {
            let note = &mut self.score.tracks[self.track].notes[n.index];
            note.start += delta;
            note.pitch = (i32::from(note.pitch) + pitch) as u8;
            note.length.0 = (note.length.0 + length).clamp(1, end - note.start.0);
        }
        self.push(Change::Transformed(old));
    }
    pub fn apply(&mut self, action: Action) {
        #[cfg(target_os = "android")]
        {
            self.drag = None;
        }
        use Action::*;
        if !matches!(
            action,
            TogglePaste | Page(_) | Octave(_) | Part(_) | Zoom(_)
        ) {
            self.pasting = false;
        }
        match action {
            SelectAll => self.select(0..self.notes().len()),
            TogglePaste => self.pasting = !self.pasting && !self.clipboard.is_empty(),
            Copy | Cut => {
                let indices = self.indices();
                if self
                    .clipboard
                    .copy_selection(&self.score.tracks[self.track].notes, &indices)
                    > 0
                    && matches!(action, Cut)
                {
                    self.apply(Delete);
                }
            }
            Delete if !self.group.is_empty() => {
                let mut removed = Vec::new();
                let mut i = 0;
                self.score.tracks[self.track].notes.retain(|n| {
                    let delete = self.group.contains(&i);
                    if delete {
                        removed.push((i, n.clone()));
                    }
                    i += 1;
                    !delete
                });
                self.push(Change::Removed(removed));
                self.select([]);
            }
            Pitch(d) if !self.group.is_empty() => self.transform(Ticks::ZERO, d.into(), 0),
            Move(d) if !self.group.is_empty() => self.transform(Ticks(d * self.step), 0, 0),
            Length(d) if !self.group.is_empty() => self.transform(Ticks::ZERO, 0, d * self.step),
            Page(d) => {
                self.viewport(self.start + d * self.span, self.span);
                self.select([]);
            }
            Zoom(closer) => {
                let anchor = self
                    .current()
                    .map(|n| n.start.0)
                    .filter(|&at| (self.start..self.start + self.span).contains(&at))
                    .unwrap_or(self.start);
                let old = self.span;
                let left = self.start;
                self.viewport(self.start, if closer { old / 2 } else { old * 2 });
                self.viewport(anchor - (anchor - left) * self.span / old, self.span);
            }
            Octave(d) => {
                self.low = (self.low as i16 + d * 12).clamp(0, 116) as u8;
                self.select([]);
            }
            Part(d) => {
                self.track = self
                    .track
                    .saturating_add_signed(d)
                    .min(self.score.tracks.len() - 1);
                self.first();
            }
            Undo => {
                if let Some((track, change)) = self.undo.pop() {
                    self.track = track;
                    self.group.clear();
                    let notes = &mut self.score.tracks[track].notes;
                    let (i, prior, deleted) = match change {
                        Change::Inserted(base) => {
                            notes.truncate(base);
                            self.selected = None;
                            return;
                        }
                        Change::Removed(removed) => {
                            let indices = removed.iter().map(|(i, _)| *i).collect::<Vec<_>>();
                            let mut restored = Vec::with_capacity(notes.len() + removed.len());
                            let mut remaining = notes.drain(..);
                            for (i, n) in removed {
                                restored.extend(remaining.by_ref().take(i - restored.len()));
                                restored.push(n);
                            }
                            restored.extend(remaining);
                            *notes = restored;
                            self.select(indices);
                            return;
                        }
                        Change::Transformed(old) => {
                            for n in &old {
                                let prior = &mut notes[n.index];
                                prior.start = n.start;
                                prior.pitch = n.pitch;
                                prior.length = n.length;
                            }
                            self.select(old.iter().map(|n| n.index));
                            return;
                        }
                        Change::Take(old, selected, start, low) => {
                            self.start = start;
                            self.low = low;
                            *notes = old;
                            self.selected = selected;
                            return;
                        }
                        Change::Note(i, n, deleted) => (i, n, deleted),
                    };
                    self.selected = prior.as_ref().map(|_| i);
                    match prior {
                        None => {
                            notes.remove(i);
                        }
                        Some(n) if deleted => notes.insert(i, n),
                        Some(n) => notes[i] = n,
                    }
                    self.focus();
                }
            }
            _ => {
                let Some(i) = self.selected else { return };
                self.remember(i, matches!(action, Delete));
                let notes = &mut self.score.tracks[self.track].notes;
                let n = &mut notes[i];
                let end = Ticks::QUARTER.0 * 1_000_000;
                match action {
                    Pitch(d) => n.pitch = (n.pitch as i16 + d).clamp(0, 127) as u8,
                    Move(d) => n.start.0 = (n.start.0 + d * self.step).clamp(0, end - n.length.0),
                    Length(d) => {
                        n.length.0 = (n.length.0 + d * self.step)
                            .clamp(self.step.min(n.length.0), end - n.start.0)
                    }
                    Delete => {
                        notes.remove(i);
                        self.selected = None;
                    }
                    _ => unreachable!(),
                }
                self.focus();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Action::*, *};
    fn draw(d: &mut Draft, pitch: u8, tick: i64) {
        d.commit_note(crate::editor::RollNote {
            clip: auris_session::prelude::ClipId(0),
            index: d.notes().len(),
            pitch,
            start: Ticks(tick),
            length: Ticks(d.step),
            velocity: 0.8,
        });
    }
    #[test]
    fn group_clipboard_keeps_lyrics_spacing_and_atomic_undo() {
        let mut score = MidiReference::new("part".into(), Default::default(), Default::default());
        score.tracks.push(score.tracks[0].clone());
        let mut d = Draft::new(score, "chat".into(), None);
        draw(&mut d, 60, 120);
        d.lyric("あ");
        draw(&mut d, 70, 360);
        draw(&mut d, 67, 600);
        let before = d.score.clone();
        d.select([2, 0, 2]);
        d.apply(Move(-1));
        d.apply(Pitch(80));
        d.apply(Length(1));
        assert_eq!((d.notes()[0].pitch, d.notes()[2].pitch), (120, 127));
        assert_eq!(d.notes()[2].start, Ticks(480));
        for _ in 0..3 {
            d.apply(Undo);
        }
        assert_eq!(d.score, before);
        d.apply(Cut);
        assert_eq!(d.notes().len(), 1);
        d.apply(Undo);
        assert_eq!(d.score, before);
        d.apply(Copy);
        d.apply(Part(1));
        d.apply(TogglePaste);
        assert!(d.pasting);
        d.paste(Ticks(960)).unwrap();
        assert_eq!(d.notes()[0].lyric, "あ");
        assert_eq!(d.notes()[1].start, Ticks(1440));
        assert_eq!(d.indices(), vec![0, 1]);
        d.apply(SelectAll);
        d.apply(Delete);
        d.apply(Undo);
        d.apply(Undo);
        assert_eq!(d.score, before);
        assert!(d.paste(Ticks(960_000_000)).is_err());
        assert_eq!(d.score, before);
    }
    #[test]
    fn viewport_anchors_selection_clamps_pages_and_never_edits_notes() {
        let mut d = Draft::new(
            MidiReference::new("part".into(), Default::default(), Default::default()),
            "chat".into(),
            None,
        );
        draw(&mut d, 60, STEP * 4);
        let before = d.score.clone();
        d.apply(Zoom(true));
        assert_eq!((d.start, d.span), (STEP * 2, STEP * 4));
        d.apply(Page(1));
        assert_eq!(d.start, STEP * 6);
        d.viewport(-1, 1);
        assert_eq!((d.start, d.span), (0, STEP * 2));
        d.viewport(i64::MAX, i64::MAX);
        assert_eq!(d.start + d.span, Ticks::QUARTER.0 * 1_000_000);
        d.apply(Zoom(false));
        assert_eq!(d.span, Ticks::QUARTER.0 * 64);
        assert_eq!(d.score, before);
        d.apply(Undo);
        assert!(d.notes().is_empty());
    }
    #[test]
    fn drag_preserves_lyrics_and_unsnapped_timing_and_undo() {
        let mut d = Draft::new(
            MidiReference::new("part".into(), Default::default(), Default::default()),
            "chat".into(),
            None,
        );
        draw(&mut d, 60, 33);
        d.lyric("あ");
        let before = d.score.clone();
        let edit = crate::editor::RollNote {
            clip: auris_session::prelude::ClipId(0),
            index: 0,
            pitch: 62,
            start: Ticks(33 + STEP),
            length: Ticks(STEP * 3),
            velocity: 0.42,
        };
        d.commit_note(edit);
        d.commit_note(edit);
        let n = d.current().unwrap();
        assert_eq!(
            (n.start.0, n.pitch, n.length.0, n.velocity, n.lyric.as_str()),
            (33 + STEP, 62, STEP * 3, 0.42, "あ")
        );
        d.apply(Undo);
        assert_eq!(d.score, before);
    }
    #[test]
    fn recording_merges_as_one_undo_and_rejects_invalid_notes() {
        let mut d = Draft::new(
            MidiReference::new("part".into(), Default::default(), Default::default()),
            "chat".into(),
            None,
        );
        draw(&mut d, 60, 0);
        let before = d.score.clone();
        let mut notes = d.notes().to_vec();
        notes.push(Note::new(64, Ticks(STEP), Ticks(STEP)));
        notes.push(Note::new(67, Ticks(STEP * 2), Ticks(STEP)));
        d.land_take(notes).unwrap();
        assert_eq!(d.notes().len(), 3);
        let mut invalid = d.notes().to_vec();
        invalid[0].length = Ticks::ZERO;
        assert!(d.land_take(invalid).is_err());
        assert_eq!(d.notes().len(), 3);
        d.apply(Undo);
        assert_eq!(d.score, before);
        d.apply(Undo);
        assert!(d.notes().is_empty());
        d.apply(Page(1));
        d.land_take(vec![Note::new(80, Ticks(PAGE * 5), Ticks(STEP))])
            .unwrap();
        assert_eq!(d.start, PAGE * 5);
        d.apply(Undo);
        assert_eq!((d.low, d.start), (60, PAGE));
    }

    #[test]
    fn editing_a_copy_leaves_the_original_file_and_reading_intact() {
        let mut score = MidiReference::new("Singer".into(), Default::default(), Default::default());
        let mut n = Note::new(60, Ticks::ZERO, Ticks::QUARTER);
        n.lyric = "あ".into();
        n.phonemes = vec!["a".into()];
        n.phoneme_seconds = vec![0.1];
        score.tracks[0].notes.push(n);
        let temp = tempfile::tempdir().unwrap();
        let source = score.save_snapshot(temp.path()).unwrap();
        let mut draft = Draft::new(
            MidiReference::read(&source).unwrap(),
            "chat".into(),
            Some(source.clone()),
        );
        draft.lyric("い");
        let edited = draft.score.save_snapshot(temp.path()).unwrap();
        assert_eq!(draft.conversation, "chat");
        assert_eq!(draft.replacing.as_ref(), Some(&source));
        assert_ne!(source, edited);
        assert_eq!(MidiReference::read(&source).unwrap(), score);
        let changed = MidiReference::read(&edited).unwrap();
        let note = &changed.tracks[0].notes[0];
        assert_eq!(note.lyric, "い");
        assert!(note.phonemes.is_empty() && note.phoneme_seconds.is_empty());
        draft.apply(Undo);
        assert_eq!(draft.score, score);
    }

    #[test]
    fn compose_edit_undo_and_keep_other_channels() {
        let mut score = MidiReference::new("Test".into(), Default::default(), Default::default());
        let mut part = score.tracks[0].clone();
        part.channel = 9;
        score.tracks.push(part);
        let mut d = Draft::new(score, "chat".into(), None);
        draw(&mut d, 60, 0);
        d.lyric("あ");
        d.apply(Length(1));

        assert_eq!(d.notes().len(), 1);
        d.apply(Pitch(2));
        d.apply(Move(1));
        d.apply(Part(1));
        d.apply(Page(1));
        d.apply(Octave(1));
        let (p, t) = (d.low, d.start);
        draw(&mut d, p, t);
        d.apply(Delete);
        d.apply(Undo);
        assert_eq!(d.current().unwrap().start.0, PAGE);
        assert_eq!(d.current().unwrap().pitch, 72);
        d.apply(Part(-1));
        let n = d.current().unwrap();
        assert_eq!(
            (n.pitch, n.start.0, n.length.0, n.lyric.as_str()),
            (62, STEP, STEP * 2, "あ")
        );
        d.apply(Undo);
        assert_eq!(d.track, 1);
        assert!(d.notes().is_empty());
        assert_eq!(d.score.tracks[1].channel, 9);
        d.score.encode().unwrap();
    }
}
