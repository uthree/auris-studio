//! The song-wide lyrics: the timeline map of which line is sung when.
//!
//! The words a singer sings ride its notes; the words a *reader* reads ride the timeline, in
//! [`Project::lyrics`](auris_core::Project::lyrics). The commands here edit that map directly,
//! and two of them keep it in step with the notes on request: [`Session::annotate_lyrics_from_vocals`]
//! reads every sung phrase back off a singer track, and the song composer, manual reading entry and the agent's
//! `write_lyrics` write the line they have just set as they set it. Nothing else does — a
//! person who retypes a caption has retyped a caption, and no note changes.

use auris_core::time::{TICKS_PER_QUARTER, Ticks};
use auris_core::{ClipId, TrackId};

use crate::history::Edit;

use super::Session;

/// One sung line, as read back off the notes or written by a lyric command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SungLine {
    /// Where the first word is struck, song-absolute.
    pub start: Ticks,
    /// Where the last note of the line lets go.
    pub end: Ticks,
    /// The words as written.
    pub text: String,
}

/// A rest at least this long between two sung notes ends a line.
///
/// A quarter note: a breath inside a phrase is shorter than that, and a gap a beat long is
/// where a person reading along expects the caption to turn over.
const LINE_BREAK: Ticks = Ticks(TICKS_PER_QUARTER);

impl Session {
    /// Edits the whole caption under the cursor, or starts one in a gap.
    pub fn edit_caption_at(&mut self, at: Ticks, text: String) {
        let start = self
            .project
            .lyrics
            .change_at(at)
            .filter(|change| self.project.lyrics.text_at(*change).is_some());
        self.set_lyric_line(start.unwrap_or(at), Some(text));
    }

    /// Writes the line from `at` onwards, or — with `None` — a silence from there.
    pub fn set_lyric_line(&mut self, at: Ticks, text: Option<String>) {
        self.record(Edit::SetLyricLine);
        self.project.lyrics.set_line(at.max_zero(), text);
    }

    /// Writes one line over exactly `start..end`, keeping what was in force after it.
    pub fn write_lyric_line(&mut self, start: Ticks, end: Ticks, text: &str) {
        self.record(Edit::SetLyricLine);
        self.project.lyrics.write_line(start, end, text);
    }

    /// Removes the line in force at `at`, letting the one before it run through.
    pub fn remove_lyric_line(&mut self, at: Ticks) {
        let Some(at) = self.project.lyrics.change_at(at.max_zero()) else {
            return;
        };
        self.record(Edit::SetLyricLine);
        self.project.lyrics.remove_line(at);
    }

    /// Moves the line change in force at `from` so that it starts at `to`.
    pub fn move_lyric_line(&mut self, from: Ticks, to: Ticks) -> bool {
        let Some(from) = self.project.lyrics.change_at(from.max_zero()) else {
            return false;
        };
        if from == to.max_zero() {
            return true;
        }
        self.record(Edit::MoveLyricLine);
        self.project.lyrics.move_line(from, to)
    }

    /// Silences `from..to`, keeping whatever line was in force after it.
    pub fn clear_lyric_lines(&mut self, from: Ticks, to: Ticks) {
        if to <= from {
            return;
        }
        self.record(Edit::SetLyricLine);
        self.project.lyrics.clear_range(from, to);
    }

    /// The lines a singer track sings, read back off its notes.
    ///
    /// `track` names the singer; `None` takes the first singer track with any words on it,
    /// which is the lead in every song the composer writes. A line ends where a rest of a beat
    /// or more falls, and at the end of a clip; its text is the notes' words in order, with
    /// the `+` that continues a word left out — so a phrase written in kanji, which keeps the
    /// whole word on its first note, reads back exactly as it was typed. Muted clips sing
    /// nothing and give nothing. Loops are written out, as the renderer hears them.
    pub fn sung_lyric_lines(&self, track: Option<TrackId>) -> Vec<SungLine> {
        let singers = self.project.tracks.iter().filter(|candidate| {
            candidate.kind.is_singer() && track.is_none_or(|track| candidate.id == track)
        });
        for singer in singers {
            let lines = self.sung_lines_of(singer);
            if !lines.is_empty() {
                return lines;
            }
        }
        Vec::new()
    }

    fn sung_lines_of(&self, track: &auris_core::Track) -> Vec<SungLine> {
        let auris_core::TrackKind::Singer(singer) = &track.kind else {
            return Vec::new();
        };
        let mut lines = Vec::new();
        for clip in singer.clips.iter().filter(|clip| !clip.muted) {
            let bpm = self.project.tempo_map.bpm_at(clip.start);
            let mut notes: Vec<_> = clip
                .sounding_notes_with_meter(bpm, self.project.signatures.clone())
                .collect();
            notes.sort_by_key(|note| note.start);
            let mut current: Option<SungLine> = None;
            for note in notes {
                let start = clip.start + note.start;
                let end = start + note.length;
                let word = match note.lyric.trim() {
                    word if continues_word(word) => "",
                    word => word,
                };
                let breaks = current
                    .as_ref()
                    .is_some_and(|line| start - line.end >= LINE_BREAK);
                if breaks && let Some(line) = current.take() {
                    push_line(&mut lines, line);
                }
                match &mut current {
                    Some(line) => {
                        join_word(&mut line.text, word);
                        line.end = line.end.max(end);
                    }
                    None => {
                        current = Some(SungLine {
                            start,
                            end,
                            text: word.to_owned(),
                        });
                    }
                }
            }
            if let Some(line) = current {
                push_line(&mut lines, line);
            }
        }
        lines.sort_by_key(|line| line.start);
        lines
    }

    /// Rewrites the song-wide lyrics from what a singer track sings, as one undo step, and
    /// says how many lines were written.
    ///
    /// The stretch from the first sung line to the last is replaced; the annotation outside it
    /// — an instrumental intro's title card, a second singer's verse — is left alone. A track
    /// with no words on it writes nothing and records nothing.
    pub fn annotate_lyrics_from_vocals(&mut self, track: Option<TrackId>) -> usize {
        let lines = self.sung_lyric_lines(track);
        let (Some(first), Some(last)) = (lines.first(), lines.last()) else {
            return 0;
        };
        let (from, to) = (first.start, last.end);
        // The notes carry kana, so a line rebuilt from them is kana too. A line already written
        // over a sung line, in kanji or otherwise, is kept wherever it still reads to as many
        // moras as are sung there — or cannot be read to check — so a rebuild after a note edit
        // does not turn a verse written in kanji into its pronunciation.
        let existing = self.project.lyrics.spans_in(from, to);
        let dictionary = self.japanese.as_ref();
        let moras = |text: &str| {
            super::lyrics::read_lyrics(text, dictionary)
                .ok()
                .map(|phrases| phrases.iter().map(|p| p.moras.len()).sum::<usize>())
        };
        let kept: Vec<Vec<&auris_core::lyrics::LyricSpan>> = lines
            .iter()
            .map(|line| {
                let written: Vec<_> = existing
                    .iter()
                    .filter(|span| span.change >= line.start && span.change < line.end)
                    .collect();
                let counted: Option<usize> = written.iter().map(|span| moras(&span.text)).sum();
                let agrees = counted.is_none_or(|count| Some(count) == moras(&line.text));
                if !written.is_empty() && agrees {
                    written
                } else {
                    Vec::new()
                }
            })
            .collect();
        self.record(Edit::SetLyricLine);
        self.project.lyrics.clear_range(from, to);
        for (line, written) in lines.iter().zip(&kept) {
            if written.is_empty() {
                self.project
                    .lyrics
                    .write_line(line.start, line.end, &line.text);
            } else {
                let last_idx = written.len() - 1;
                for (idx, span) in written.iter().enumerate() {
                    let start = if idx == 0 {
                        span.change.min(line.start)
                    } else {
                        span.change
                    };
                    let end = if idx == last_idx {
                        span.end.max(line.end)
                    } else {
                        span.end
                    };
                    self.project.lyrics.write_line(start, end, &span.text);
                }
            }
        }
        lines.len()
    }

    /// Assigns sung syllables and writes the original spelling as timed captions
    /// in one undo step. The caller may include this in a larger transaction.
    pub fn write_captioned_lyrics(
        &mut self,
        clip: ClipId,
        indices: &[usize],
        text: &str,
        reading: Option<&str>,
    ) -> Result<(usize, Vec<SungLine>), crate::SessionError> {
        let own = self.transaction.is_none();
        if own {
            self.begin_transaction(Edit::WriteLyrics);
        }
        let result = self
            .write_lyrics_with_reading(clip, indices, text, reading)
            .map(|filled| {
                let mut order = indices.to_vec();
                if let Some((_, target)) = self.project.midi_clip(clip) {
                    order.retain(|&index| index < target.notes.len());
                    order.sort_by_key(|&index| (target.notes[index].start, index));
                    order.dedup();
                }
                order.truncate(filled);
                let lines = self.written_lyric_lines(clip, &order, text, reading);
                self.annotate_written_lines(&lines);
                (filled, lines)
            });
        if own {
            self.end_transaction();
        }
        result
    }

    /// Re-syncs song-wide lyric captions when a note edit shifts a sung line's onset.
    pub(crate) fn sync_missing_lyric_captions(&mut self, track: TrackId) -> usize {
        if self.project.lyrics.is_empty()
            || !self
                .project
                .track(track)
                .is_some_and(|candidate| candidate.kind.is_singer())
        {
            return 0;
        }
        let has_uncovered = self.sung_lyric_lines(Some(track)).into_iter().any(|line| {
            !line.text.trim().is_empty() && self.project.lyrics.text_at(line.start).is_none()
        });
        if !has_uncovered {
            return 0;
        }
        self.annotate_lyrics_from_vocals(Some(track))
    }

    /// The lines one call of [`Self::write_lyrics_with_reading`] has just laid on `clip`,
    /// given the notes it filled in time order.
    ///
    /// A text of several lines is split back into them when each line's own reading accounts
    /// for exactly its share of the notes — which it does for kana, for kanji with a reading
    /// written line for line, and for kanji the dictionary reads. Otherwise the phrase is one
    /// line from its first note to its last.
    pub(crate) fn written_lyric_lines(
        &self,
        clip: ClipId,
        filled: &[usize],
        text: &str,
        reading: Option<&str>,
    ) -> Vec<SungLine> {
        let Some((_, target)) = self.project.midi_clip(clip) else {
            return Vec::new();
        };
        let notes: Vec<_> = filled
            .iter()
            .filter_map(|index| target.notes.get(*index))
            .collect();
        if notes.is_empty() {
            return Vec::new();
        }
        let span = |run: &[&auris_core::Note], text: &str| SungLine {
            start: target.start + run[0].start,
            end: target.start
                + run
                    .iter()
                    .map(|note| note.start + note.length)
                    .max()
                    .unwrap_or(run[0].start),
            text: text.to_owned(),
        };

        let written: Vec<&str> = lines_of(text);
        let readings: Option<Vec<&str>> = reading.map(lines_of);
        if let Some(lines) = self.split_written_lines(&notes, &written, readings.as_deref(), &span)
        {
            return lines;
        }
        // When a whole section was passed on one line with spaces between phrases (e.g.
        // "夜風が頬を撫でていく 街灯の影伸びてゆく ..."), split into natural phrase captions so
        // subtitles follow breath boundaries instead of triggering long_lyric_line warnings.
        if written.len() == 1 && written[0].chars().count() >= 16 {
            let phrases: Vec<&str> = written[0]
                .split([' ', '\u{3000}'])
                .map(str::trim)
                .filter(|piece| !piece.is_empty())
                .collect();
            if phrases.len() > 1 && phrases.iter().all(|piece| piece.chars().count() >= 2) {
                let phrase_readings: Option<Vec<&str>> = readings.as_deref().and_then(|r| {
                    let pieces: Vec<&str> = r[0]
                        .split([' ', '\u{3000}'])
                        .map(str::trim)
                        .filter(|piece| !piece.is_empty())
                        .collect();
                    (pieces.len() == phrases.len()).then_some(pieces)
                });
                if let Some(lines) =
                    self.split_written_lines(&notes, &phrases, phrase_readings.as_deref(), &span)
                {
                    return lines;
                }
            }
        }
        vec![span(&notes, &written.join(" "))]
    }

    fn split_written_lines(
        &self,
        notes: &[&auris_core::Note],
        written: &[&str],
        readings: Option<&[&str]>,
        span: &impl Fn(&[&auris_core::Note], &str) -> SungLine,
    ) -> Option<Vec<SungLine>> {
        if written.len() <= 1 {
            return None;
        }
        for fold_sokuon in [false, true] {
            let counts: Option<Vec<usize>> = written
                .iter()
                .enumerate()
                .map(|(at, line)| {
                    let reading = match readings {
                        Some(readings) if readings.len() == written.len() => Some(readings[at]),
                        Some(_) => return None,
                        None => None,
                    };
                    self.lyric_portions(line, reading).ok().map(|portions| {
                        if fold_sokuon {
                            portions
                                .iter()
                                .enumerate()
                                .filter(|(i, (_, ph))| !(*i > 0 && ph == &["ʔ"]))
                                .count()
                        } else {
                            portions.len()
                        }
                    })
                })
                .collect();
            if let Some(counts) = counts
                && counts.iter().all(|count| *count > 0)
                && counts.iter().sum::<usize>() == notes.len()
            {
                let mut lines = Vec::with_capacity(written.len());
                let mut at = 0;
                for (line, count) in written.iter().zip(counts) {
                    lines.push(span(&notes[at..at + count], line));
                    at += count;
                }
                return Some(lines);
            }
        }
        None
    }

    /// Writes `lines` into the song-wide lyrics, without an undo step of its own: the caller
    /// is the lyric command that set them, and this is part of that edit.
    pub(crate) fn annotate_written_lines(&mut self, lines: &[SungLine]) {
        for line in lines {
            self.project
                .lyrics
                .write_line(line.start, line.end, &line.text);
        }
    }

    /// A singer clip's name in its written spelling: the song's lyric lines that start inside
    /// the clip, joined by spaces, or `fallback` on one line where none do.
    ///
    /// The notes carry kana, one mora each, so the lyric lines are the only place the kanji a
    /// phrase was written in survive; a name read from them is what a person reads the song by.
    pub(crate) fn written_clip_name(&self, clip: ClipId, fallback: &str) -> Option<String> {
        let (_, target) = self.project.midi_clip(clip)?;
        let (from, to) = (target.start, target.start + target.length);
        let lines: Vec<String> = self
            .project
            .lyrics
            .spans_in(from, to)
            .into_iter()
            .filter(|span| span.change >= from)
            .map(|span| span.text)
            .collect();
        let name = if lines.is_empty() {
            lines_of(fallback).join(" ")
        } else {
            lines.join(" ")
        };
        (!name.is_empty()).then_some(name)
    }
}

fn lines_of(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect()
}

fn push_line(lines: &mut Vec<SungLine>, line: SungLine) {
    if !line.text.trim().is_empty() {
        lines.push(line);
    }
}

/// Whether a note's lyric is the `+` that carries on the word an earlier note began.
pub(super) fn continues_word(lyric: &str) -> bool {
    lyric.trim() == "+"
}

/// Appends one note's word to a line: run together, as Japanese is written, except between two
/// words of Latin script, which a reader needs a space between.
pub(super) fn join_word(line: &mut String, word: &str) {
    if word.is_empty() {
        return;
    }
    let latin = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric());
    if latin(line.chars().last()) && latin(word.chars().next()) {
        line.push(' ');
    }
    line.push_str(word);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::fixtures::session;
    use auris_core::Note;
    use auris_core::time::TimeSignature;

    fn bar(n: i64) -> Ticks {
        TimeSignature::default().ticks_per_bar() * n
    }

    #[test]
    fn lines_are_read_back_off_the_notes_split_at_a_rest() {
        let mut session = session();
        let vocal = session
            .project
            .add_singer_track("Vocal", auris_synth::Vocal::ID);
        let clip = session
            .project
            .add_midi_clip(vocal, "verse", bar(1), bar(2))
            .unwrap();
        let notes = ["さ", "く", "ら", "は", "る"]
            .iter()
            .enumerate()
            .map(|(at, word)| {
                // さくら on beats 1–3, a bar's rest, はる after it.
                let start = if at < 3 { at as i64 } else { at as i64 + 3 };
                let mut note = Note::new(67, Ticks(start * 960), Ticks(960));
                note.lyric = (*word).into();
                note
            })
            .collect();
        session.project.midi_clip_mut(clip).unwrap().notes = notes;

        let lines = session.sung_lyric_lines(None);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "さくら");
        assert_eq!(
            (lines[0].start, lines[0].end),
            (bar(1), bar(1) + Ticks(2880))
        );
        assert_eq!(lines[1].text, "はる");

        assert_eq!(session.annotate_lyrics_from_vocals(None), 2);
        assert_eq!(
            session.project().lyrics.text_at(bar(1) + Ticks(10)),
            Some("さくら")
        );
        assert_eq!(session.project().lyrics.text_at(bar(1) + Ticks(3000)), None);
        assert_eq!(
            session.project().lyrics.text_at(bar(2) + Ticks(2000)),
            Some("はる")
        );
        assert!(session.undo().is_some());
        assert!(session.project().lyrics.is_empty(), "one undo step");
    }

    /// The notes say only kana; a rebuild keeps the written line over them unless it reads to
    /// a different number of moras than are sung.
    #[test]
    fn rebuilding_from_the_notes_keeps_lines_written_in_kanji() {
        let mut session = session();
        let vocal = session
            .project
            .add_singer_track("Vocal", auris_synth::Vocal::ID);
        let clip = session
            .project
            .add_midi_clip(vocal, "verse", bar(1), bar(2))
            .unwrap();
        session.project.midi_clip_mut(clip).unwrap().notes = ["さ", "く", "ら", "は", "る"]
            .iter()
            .enumerate()
            .map(|(at, word)| {
                let start = if at < 3 { at as i64 } else { at as i64 + 3 };
                let mut note = Note::new(67, Ticks(start * 960), Ticks(960));
                note.lyric = (*word).into();
                note
            })
            .collect();
        let lyrics = &mut session.project.lyrics;
        lyrics.write_line(bar(1), bar(1) + Ticks(2880), "桜");
        // Three moras over two sung ones: stale, so the notes' kana replace it.
        lyrics.write_line(bar(2) + Ticks(960), bar(2) + Ticks(2880), "はるか");

        assert_eq!(session.annotate_lyrics_from_vocals(None), 2);
        let lyrics = &session.project().lyrics;
        assert_eq!(lyrics.text_at(bar(1) + Ticks(10)), Some("桜"));
        assert_eq!(lyrics.text_at(bar(2) + Ticks(2000)), Some("はる"));
    }

    #[test]
    fn sung_notes_read_back_as_one_line_and_latin_words_are_spaced() {
        let mut line = String::new();
        for word in ["Hello", "world", "、", "君"] {
            join_word(&mut line, word);
        }
        assert_eq!(line, "Hello world、君");

        let mut session = session();
        let vocal = session
            .project
            .add_singer_track("Vocal", auris_synth::Vocal::ID);
        let clip = session
            .project
            .add_midi_clip(vocal, "verse", Ticks::ZERO, bar(1))
            .unwrap();
        session.project.midi_clip_mut(clip).unwrap().notes = (0..3)
            .map(|at| {
                let mut note = Note::new(67, Ticks(at * 480), Ticks(480));
                note.lyric = ["さ", "く", "ら"][at as usize].into();
                note
            })
            .collect();
        assert_eq!(session.sung_lyric_lines(None)[0].text, "さくら");
    }

    #[test]
    fn nothing_sung_writes_nothing_and_records_nothing() {
        let mut session = session();
        session
            .project
            .add_singer_track("Vocal", auris_synth::Vocal::ID);
        assert_eq!(session.annotate_lyrics_from_vocals(None), 0);
        assert!(session.undo().is_none());
    }

    #[test]
    fn editing_inside_a_caption_preserves_its_start_but_a_gap_starts_a_new_line() {
        let mut s = session();
        s.write_lyric_line(bar(1), bar(2), "first");
        s.edit_caption_at(bar(1) + Ticks(120), "changed".into());
        assert_eq!(s.project().lyrics.text_at(bar(1)), Some("changed"));
        assert_eq!(s.project().lyrics.text_at(bar(2)), None);
        s.edit_caption_at(bar(3), "next".into());
        assert_eq!(s.project().lyrics.text_at(bar(2)), None);
        assert_eq!(s.project().lyrics.text_at(bar(3)), Some("next"));
        s.undo();
        assert_eq!(s.project().lyrics.text_at(bar(3)), None);
    }

    #[test]
    fn line_edits_are_undoable_and_move_from_inside_the_line() {
        let mut session = session();
        session.write_lyric_line(bar(1), bar(2), "一行目");
        assert!(session.move_lyric_line(bar(1) + Ticks(100), bar(0)));
        assert_eq!(
            session.project().lyrics.text_at(Ticks::ZERO),
            Some("一行目")
        );
        session.remove_lyric_line(Ticks(10));
        assert!(session.project().lyrics.text_at(Ticks::ZERO).is_none());
        assert!(session.undo().is_some());
        assert!(session.undo().is_some());
        assert_eq!(session.project().lyrics.text_at(bar(1)), Some("一行目"));
    }

    #[test]
    fn written_lyric_lines_splits_spaced_phrases_and_accounts_for_sokuon_rests() {
        let mut session = session();
        let vocal = session.add_singer_track("Vocal");
        let clip = session
            .add_midi_clip(vocal, "Verse", Ticks::ZERO, bar(5))
            .unwrap();
        // 20 moras across 2 long phrases (with っ inside the first phrase -> 19 surviving notes).
        for at in 0..20 {
            session
                .add_note(clip, Note::new(64, Ticks(at * 480), Ticks(480)))
                .unwrap();
        }
        let all: Vec<usize> = (0..20).collect();
        let text = "ずっときみとあいたい はしりだすなつのよる";
        let outcome = session
            .write_lyrics_with_sokuon_rests(clip, &all, text, None)
            .unwrap();
        assert_eq!(outcome.sokuon_rests, 1);
        let lines = session.written_lyric_lines(clip, &outcome.filled_indices, text, None);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(lines[0].text, "ずっときみとあいたい");
        assert_eq!(lines[1].text, "はしりだすなつのよる");
    }

    #[test]
    fn sync_missing_lyric_captions_extends_kanji_caption_back_to_pickup() {
        let mut session = session();
        let vocal = session.add_singer_track("Vocal");
        let clip = session
            .add_midi_clip(vocal, "Verse", Ticks::ZERO, bar(4))
            .unwrap();
        // Start line at bar 2 beat 1 (3840..5760).
        for (i, at) in [3840, 4320, 4800, 5280].into_iter().enumerate() {
            session
                .add_note(clip, Note::new(64 + i as u8, Ticks(at), Ticks(480)))
                .unwrap();
        }
        let all: Vec<usize> = (0..4).collect();
        session
            .write_lyrics_with_sokuon_rests(clip, &all, "夏の夜", Some("なつのよ"))
            .unwrap();
        session.write_lyric_line(Ticks(3840), Ticks(5760), "夏の夜");

        // Move the first note earlier into a pickup at bar 1 beat 4.5 (3360).
        let mut notes = session.midi_clip(clip).unwrap().notes.clone();
        notes[0].start = Ticks(3360);
        session.replace_notes(clip, notes).unwrap();
        assert!(session.project().lyrics.text_at(Ticks(3360)).is_none());

        assert_eq!(session.sync_missing_lyric_captions(vocal), 1);
        assert_eq!(
            session.project().lyrics.text_at(Ticks(3360)),
            Some("夏の夜"),
            "pickup onset must be covered while preserving the kanji caption"
        );
    }
}
