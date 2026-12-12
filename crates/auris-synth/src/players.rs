//! Who plays the next note: the people behind the voices.
//!
//! A voice is a string or a tube, and the allocator hands out whichever is free. What a player
//! has left — of the bow, of the breath — belongs to the player instead, and follows them from
//! one note to the next whichever voice each is given.

/// Furthest from a player's last note, in semitones, that a note is still taken to be theirs
/// while somebody else has yet to play.
const REACH: f32 = 12.0;

#[derive(Clone, Copy, Debug, Default)]
struct Chair {
    /// The voice this player is holding a note on.
    voice: Option<usize>,
    /// Where their last note was, once there has been one.
    pitch: Option<f32>,
    /// Moments since they let it go, as [`Players::rest`] counts them.
    rested: u64,
}

/// The players of an instrument, as many as it has voices.
#[derive(Clone, Debug, Default)]
pub(crate) struct Players {
    chairs: Vec<Chair>,
}

impl Players {
    /// Sizes the group. The only method that allocates.
    pub(crate) fn prepare(&mut self, count: usize) {
        self.chairs = vec![Chair::default(); count];
    }

    /// Nobody has played anything yet.
    pub(crate) fn reset(&mut self) {
        self.chairs.fill(Chair::default());
    }

    /// Gives a note at `pitch` on `voice` to a player, and says who and how many moments they
    /// have rested — `None` for a first note.
    ///
    /// A line goes on being played by whoever is playing it: of those with nothing to hold, the
    /// one whose last note was nearest, as long as it was within an octave or has only this
    /// moment been let go. A note further off is somebody else's, if there is anybody who has
    /// not played.
    pub(crate) fn take(&mut self, voice: usize, pitch: f32) -> Option<(usize, Option<u64>)> {
        self.release(voice);
        let mut nearest: Option<(usize, f32)> = None;
        let mut letting_go: Option<(usize, f32)> = None;
        let mut fresh = None;
        for (index, chair) in self.chairs.iter().enumerate() {
            if chair.voice.is_some() {
                continue;
            }
            match chair.pitch {
                Some(last) => {
                    let apart = (last - pitch).abs();
                    if nearest.is_none_or(|(_, least)| apart < least) {
                        nearest = Some((index, apart));
                    }
                    if chair.rested == 0 && letting_go.is_none_or(|(_, least)| apart < least) {
                        letting_go = Some((index, apart));
                    }
                }
                None if fresh.is_none() => fresh = Some(index),
                None => {}
            }
        }
        let index = match (nearest, fresh) {
            (Some((index, apart)), Some(fresh)) => {
                if apart <= REACH {
                    index
                } else {
                    letting_go.map_or(fresh, |(index, _)| index)
                }
            }
            (Some((index, _)), None) => index,
            (None, fresh) => fresh?,
        };
        let chair = self.chairs.get_mut(index)?;
        let rested = chair.pitch.map(|_| chair.rested);
        *chair = Chair {
            voice: Some(voice),
            pitch: Some(pitch),
            rested: 0,
        };
        Some((index, rested))
    }

    /// How many moments player `index` has rested, if they have played and hold nothing now.
    pub(crate) fn resting(&self, index: usize) -> Option<u64> {
        self.chairs
            .get(index)
            .filter(|chair| chair.voice.is_none() && chair.pitch.is_some())
            .map(|chair| chair.rested)
    }

    /// The player holding a note on `voice`.
    pub(crate) fn on(&self, voice: usize) -> Option<usize> {
        self.chairs
            .iter()
            .position(|chair| chair.voice == Some(voice))
    }

    /// The note on `voice` has moved to `pitch` under a slur.
    pub(crate) fn slur(&mut self, voice: usize, pitch: f32) {
        if let Some(index) = self.on(voice)
            && let Some(chair) = self.chairs.get_mut(index)
        {
            chair.pitch = Some(pitch);
        }
    }

    /// Whoever was playing `voice` has let the note go.
    pub(crate) fn release(&mut self, voice: usize) {
        if let Some(index) = self.on(voice)
            && let Some(chair) = self.chairs.get_mut(index)
        {
            chair.voice = None;
            chair.rested = 0;
        }
    }

    /// Everybody with nothing to hold rests for another `moments`: ticks or samples, whichever
    /// the instrument counts in.
    pub(crate) fn rest(&mut self, moments: u64) {
        for chair in self.chairs.iter_mut().filter(|chair| chair.voice.is_none()) {
            chair.rested = chair.rested.saturating_add(moments);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn group(count: usize) -> Players {
        let mut players = Players::default();
        players.prepare(count);
        players
    }

    #[test]
    fn a_line_stays_with_its_player_whichever_voice_it_is_given() {
        let mut players = group(4);
        assert_eq!(players.take(2, 60.0), Some((0, None)));
        players.release(2);
        players.rest(25);
        assert_eq!(players.take(3, 64.0), Some((0, Some(25))));
    }

    #[test]
    fn notes_held_together_are_different_players_and_each_takes_its_own_line_up_again() {
        let mut players = group(4);
        for (voice, pitch) in [(0, 60.0), (1, 64.0), (2, 67.0)] {
            assert_eq!(players.take(voice, pitch), Some((voice, None)));
        }
        for voice in 0..3 {
            players.release(voice);
        }
        assert_eq!(players.take(3, 69.0).map(|(index, _)| index), Some(2));
        assert_eq!(players.take(0, 59.0).map(|(index, _)| index), Some(0));
        assert_eq!(players.take(1, 65.0).map(|(index, _)| index), Some(1));
    }

    #[test]
    fn a_note_out_of_reach_is_somebody_elses_until_everybody_has_played() {
        let mut players = group(2);
        players.take(0, 40.0);
        players.release(0);
        players.rest(1);
        assert_eq!(players.take(0, 80.0).map(|(index, _)| index), Some(1));
        players.release(0);
        players.rest(1);
        assert_eq!(players.take(0, 59.0).map(|(index, _)| index), Some(0));
    }

    #[test]
    fn a_leap_from_a_note_only_now_let_go_is_still_the_same_players() {
        let mut players = group(2);
        players.take(0, 40.0);
        players.release(0);
        assert_eq!(players.take(1, 80.0), Some((0, Some(0))));
    }

    #[test]
    fn a_stolen_voice_lets_its_player_go_before_anybody_is_chosen() {
        let mut players = group(1);
        players.take(0, 60.0);
        assert_eq!(players.take(0, 62.0), Some((0, Some(0))));
        assert_eq!(players.on(0), Some(0));
    }
}
