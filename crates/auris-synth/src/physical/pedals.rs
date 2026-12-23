//! A concert harp's pedals: which one a note needs moved.
//!
//! A harp is strung diatonically, seven strings an octave, and its seven pedals each raise every
//! string of one letter a semitone or two: C sharp is the C strings with the C pedal at the
//! bottom notch. So a note sounds only if its letter's pedal is set for it, and a line that
//! goes from F to F sharp needs a foot to move the F pedal — or, spelled G flat, the G pedal.
//! MIDI says which key and not which letter, so a harpist's choice is made here: a note is
//! spelled on a pedal already set for it if there is one; a natural that needs a pedal moved
//! is spelled as a natural; and otherwise the note goes on whichever of its two letters was
//! played longest ago, which is the pedal a harpist would rather move.
//!
//! A pedal is not moved until a note needs it: the first time a letter is played, its pedal is
//! taken to have been set before the piece began, as a harpist sets them all before playing.

/// The letters' natural pitch classes, C to B.
const NATURALS: [u8; 7] = [0, 2, 4, 5, 7, 9, 11];

/// The seven pedals as a harpist has set them.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Pedals {
    /// Each letter's pedal: flat, natural or sharp as minus one, zero or one, and whether it
    /// has been set at all.
    set: [Option<i8>; 7],
    /// Notes played so far, and the count at which each letter was last played.
    played: u32,
    last: [u32; 7],
}

impl Pedals {
    /// Nothing has been played, and no pedal set.
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    /// Whether the pedal bank is still within its initial diatonic setup notes.
    pub(super) fn is_fresh(&self) -> bool {
        self.played <= 7
    }

    /// Sounding MIDI pitch of diatonic string `letter` (`0..7`, C to B) in the octave starting
    /// at `octave_c`, given the current pedal notch (natural while unset).
    pub(super) fn tuned_pitch(&self, octave_c: u8, letter: usize) -> u8 {
        let natural = NATURALS[letter.min(6)];
        let accidental = self.set[letter.min(6)].unwrap_or(0);
        (i32::from(octave_c) + i32::from(natural) + i32::from(accidental)).clamp(12, 120) as u8
    }

    /// The note at `key`, a MIDI key, is played. Returns the letter whose pedal had to move for
    /// it, from C at zero, if one did.
    pub(super) fn play(&mut self, key: f32) -> Option<usize> {
        let class = (key.round() as i32).rem_euclid(12) as u8;
        // The one or two letters the key can be spelled on, with the accidental each needs.
        let mut spellings = [(0_usize, 0_i8); 2];
        let mut count = 0;
        for (letter, natural) in NATURALS.iter().enumerate() {
            let accidental = match (i32::from(class) - i32::from(*natural)).rem_euclid(12) {
                0 => 0,
                1 => 1,
                11 => -1,
                _ => continue,
            };
            if count < spellings.len() {
                spellings[count] = (letter, accidental);
                count += 1;
            }
        }
        let spellings = &spellings[..count];
        self.played = self.played.wrapping_add(1);
        // Natural before an enharmonic: a B sharp is a C unless the C pedal is set elsewhere
        // and the B pedal already sharp.
        let natural = spellings
            .iter()
            .position(|(_, accidental)| *accidental == 0);
        let ready = spellings
            .iter()
            .position(|(letter, accidental)| self.set[*letter] == Some(*accidental));
        let unset = spellings
            .iter()
            .enumerate()
            .filter(|(_, (letter, _))| self.set[*letter].is_none())
            .map(|(at, _)| at)
            .min_by_key(|at| if Some(*at) == natural { 0 } else { 1 });
        let (choice, moved) = match (ready, unset) {
            (Some(at), _) => (at, false),
            (None, Some(at)) => (at, false),
            // A pedal has to move. A natural is spelled as one, never as E sharp or C flat,
            // and otherwise the letter played longest ago is the one to change.
            (None, None) => {
                let at = natural.unwrap_or_else(|| {
                    (0..spellings.len())
                        .min_by_key(|at| self.last[spellings[*at].0])
                        .unwrap_or(0)
                });
                (at, true)
            }
        };
        let (letter, accidental) = spellings[choice];
        self.set[letter] = Some(accidental);
        self.last[letter] = self.played;
        moved.then_some(letter)
    }
}

/// Whether the pedal for `letter`, from C at zero, is worked by the right foot: E, F, G and A
/// are; D, C and B are the left's.
pub(super) fn right_foot(letter: usize) -> bool {
    (2..=5).contains(&letter)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scale_in_one_key_moves_no_pedal() {
        let mut pedals = Pedals::default();
        // D major, twice up and down.
        for _ in 0..2 {
            for key in [62, 64, 66, 67, 69, 71, 73, 74, 73, 71, 69, 67, 66, 64, 62] {
                assert_eq!(pedals.play(key as f32), None, "key {key}");
            }
        }
    }

    #[test]
    fn a_chromatic_note_moves_the_pedal_played_longest_ago() {
        let mut pedals = Pedals::default();
        for key in [60, 62, 64, 65, 67] {
            assert_eq!(pedals.play(key as f32), None);
        }
        // F sharp or G flat: G was played last, so the F pedal, played before it, moves.
        assert_eq!(pedals.play(66.0), Some(3));
        // F natural again moves it back, not the E pedal to E sharp.
        assert_eq!(pedals.play(65.0), Some(3));
        // A and B have not been played: their pedals are set before the piece, silently.
        assert_eq!(pedals.play(70.0), None);
    }

    #[test]
    fn the_same_pitch_class_in_another_octave_needs_nothing_new() {
        let mut pedals = Pedals::default();
        pedals.play(60.0);
        pedals.play(61.0);
        assert_eq!(pedals.play(73.0), None);
        assert_eq!(pedals.play(49.0), None);
    }

    #[test]
    fn the_feet_are_divided_as_a_harp_s_are() {
        let right: Vec<usize> = (0..7).filter(|letter| right_foot(*letter)).collect();
        assert_eq!(right, vec![2, 3, 4, 5]);
    }
}
