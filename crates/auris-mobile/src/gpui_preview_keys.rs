//! Touch geometry for the C4–C5 octave used by the desktop Atelier piano keyboard.

pub(super) const WHITE: [u8; 8] = [60, 62, 64, 65, 67, 69, 71, 72];
pub(super) const BLACK: [(usize, u8); 5] = [(1, 61), (2, 63), (4, 66), (5, 68), (6, 70)];
pub(super) const WIDTH: f32 = 0.6;
pub(super) const HEIGHT: f32 = 0.6;

pub(super) fn pitch(x: f32, y: f32) -> Option<u8> {
    if !(0.0..1.0).contains(&x) || !(0.0..1.0).contains(&y) {
        return None;
    }
    let key = x * WHITE.len() as f32;
    if y < HEIGHT
        && let Some((_, pitch)) = BLACK
            .iter()
            .find(|(seam, _)| (key - *seam as f32).abs() < WIDTH / 2.)
    {
        return Some(*pitch);
    }
    WHITE.get(key as usize).copied()
}

#[derive(Default)]
pub(super) struct Drag {
    down: bool,
    last: Option<u8>,
}

impl Drag {
    pub(super) fn start(&mut self) {
        self.down = true;
        self.last = None;
    }

    pub(super) fn update(&mut self, x: f32, y: f32) -> Option<u8> {
        if !self.down {
            return None;
        }
        let next = pitch(x, y);
        if self.last == next {
            return None;
        }
        self.last = next;
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_thirteen_keys_and_uncovered_white_seams() {
        for (index, note) in WHITE.into_iter().enumerate() {
            assert_eq!(pitch((index as f32 + 0.5) / 8., 0.8), Some(note));
        }
        for (seam, note) in BLACK {
            assert_eq!(pitch(seam as f32 / 8., 0.59), Some(note));
            assert_eq!(pitch(seam as f32 / 8., HEIGHT), Some(note + 1));
        }
        assert_eq!(pitch(3. / 8., 0.1), Some(65));
        assert_eq!(pitch(7. / 8., 0.1), Some(72));
        assert_eq!(pitch(1., 0.5), None);
        assert_eq!(pitch(0.5, -0.1), None);
    }

    #[test]
    fn drag_only_retriggers_on_entry_or_a_fresh_press() {
        let mut drag = Drag::default();
        assert_eq!(drag.update(0., 0.), None);
        drag.start();
        assert_eq!(drag.update(0., 0.), Some(60));
        assert_eq!(drag.update(0.04, 0.2), None);
        assert_eq!(drag.update(0.125, 0.2), Some(61));
        assert_eq!(drag.update(0.125, 0.8), Some(62));
        assert_eq!(drag.update(-0.1, 0.8), None);
        assert_eq!(drag.update(0.125, 0.8), Some(62));
        drag.start();
        assert_eq!(drag.update(0.125, 0.8), Some(62));
    }
}
