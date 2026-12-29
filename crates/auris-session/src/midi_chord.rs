//! Shared MIDI keyboard chord entry.
use crate::prelude::{Chord, MusicalKey};

/// Latch state for feeding an open chord prompt from a MIDI keyboard.
///
/// Tracks the highest simultaneous note count seen during the current press gesture so releasing
/// keys one by one never overwrites a detected four-note chord with a partial triad or dyad.
#[derive(Default, Debug, Clone)]
pub struct MidiChordLatch {
    /// Highest simultaneous note count seen in the current gesture.
    peak_notes: usize,
    /// Last chord symbol written into the open prompt.
    last_written: Option<String>,
}

impl MidiChordLatch {
    /// Clears the latch after all keys have been released.
    fn reset(&mut self) {
        self.peak_notes = 0;
        self.last_written = None;
    }

    /// Resets the latch when a new prompt opens; if keys are already held, requires either
    /// releasing them or adding another note before overwriting the initial text.
    pub fn reset_with_held(&mut self, held_notes: usize) {
        self.peak_notes = if held_notes > 0 { held_notes + 1 } else { 0 };
        self.last_written = None;
    }

    /// Returns a new symbol only when the current gesture should replace the field.
    pub fn update(&mut self, pitches: &[u8], key: MusicalKey) -> Option<String> {
        if pitches.is_empty() {
            self.reset();
            return None;
        }
        if pitches.len() < self.peak_notes {
            return None;
        }
        let name = Chord::identify(pitches)?.name_in(key);
        self.peak_notes = pitches.len();
        if self.last_written.as_ref() == Some(&name) {
            return None;
        }
        self.last_written = Some(name.clone());
        Some(name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_keys_do_not_replace_manual_text_or_shrink_a_chord_on_release() {
        let key = MusicalKey::parse("C major").unwrap();
        let mut latch = MidiChordLatch::default();
        latch.reset_with_held(3);
        assert_eq!(latch.update(&[60, 64, 67], key), None);
        assert_eq!(
            latch.update(&[60, 64, 67, 71], key).as_deref(),
            Some("Cmaj7")
        );
        assert_eq!(latch.update(&[60, 64, 67, 71], key), None);
        assert_eq!(latch.update(&[64, 67, 71], key), None);
        assert_eq!(latch.update(&[], key), None);
        assert_eq!(latch.update(&[64, 67, 71], key).as_deref(), Some("Em"));
    }
}
