//! Smooth time scrolling independent of clip snapping and the transport position.
use auris_session::prelude::Ticks;

/// Scroll the list while a held title approaches an edge. Offsets are nonpositive.
/// Cap elapsed time so a delayed frame cannot skip a whole group of tracks.
#[cfg(any(test, target_os = "android"))]
pub(super) fn reorder_scroll(y: f32, height: f32, offset: f32, limit: f32, seconds: f32) -> f32 {
    if height <= 0. || limit <= 0. {
        return offset;
    }
    let band = (height * 0.25).min(48.);
    let up = (1. - y / band).clamp(0., 1.);
    let down = (1. - (height - y) / band).clamp(0., 1.);
    (offset + (up - down) * 480. * seconds.min(0.05)).clamp(-limit, 0.)
}

pub(super) struct Viewport {
    pub(super) follow: bool,
    pub(super) height: f32,
    window: Option<(Ticks, Ticks)>,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            follow: true,
            height: 1.,
            window: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Pinch {
    pub(super) center: (f32, f32),
    pub(super) span: (f32, f32),
    pub(super) top: f32,
    /// Height above the first track that scrolls but does not zoom.
    pub(super) prefix: f32,
    pub(super) height: f32,
    pub(super) start: Ticks,
    pub(super) width: Ticks,
}

pub(super) fn scale(initial: f32, current: f32) -> f32 {
    if initial < 32. || (current - initial).abs() < 8. {
        1.
    } else {
        (current / initial).clamp(0.2, 5.)
    }
}

impl Viewport {
    // Recompute from touch-down to avoid accumulating rounding and contact jitter.
    pub(super) fn pinch(
        &mut self,
        initial: Pinch,
        center: (f32, f32),
        span: (f32, f32),
        pixels: f32,
        page: Ticks,
    ) -> f32 {
        let x = scale(initial.span.0, span.0);
        self.height = (initial.height * scale(initial.span.1, span.1)).clamp(0.45, 3.);
        let dx = center.0 - initial.center.0;
        let dy = center.1 - initial.center.1;
        let pan = dx.abs() >= 6. && dx.abs() * 3. >= dy.abs();
        if pixels > 0. {
            if pan {
                self.follow = false;
            }
            let width = ((initial.width.raw() as f64 / f64::from(x)).round() as i64)
                .clamp((page.raw() / 16).max(1), page.raw() * 8);
            let anchor = f64::from(initial.center.0) * initial.width.raw() as f64;
            let offset = (anchor - f64::from(center.0) * width as f64) / f64::from(pixels);
            self.window = Some((
                Ticks(initial.start.raw().saturating_add(offset.round() as i64)).max_zero(),
                Ticks(width),
            ));
        }
        // Song strips do not scale with track height. When the gesture starts
        // there, anchor the first visible track while still allowing vertical pan.
        let anchor = (initial.center.1.max(0.) - initial.top - initial.prefix).max(0.);
        (initial.top + dy + anchor * (1. - self.height / initial.height)).min(0.)
    }

    pub(super) fn page(&mut self) {
        self.window = None;
        self.follow = false;
    }

    pub(super) fn visible(
        &mut self,
        start: Ticks,
        end: Ticks,
        playhead: Option<Ticks>,
    ) -> (Ticks, Ticks) {
        let (mut left, width) = self.window.unwrap_or((start, end - start));
        if self.follow
            && let Some(head) = playhead
        {
            left = (head - Ticks(width.raw() / 2)).max_zero();
            self.window = Some((left, width));
        }
        (left, left + width)
    }

    /// All offsets are relative to touch-down, including after a redraw.
    pub(super) fn drag(
        &mut self,
        start: Ticks,
        width: Ticks,
        dx: f32,
        dy: f32,
        pixels: f32,
    ) -> bool {
        if dx.abs() < 4. || dx.abs() * 2. < dy.abs() || pixels <= 0. {
            return false;
        }
        let shift = (dx as f64 / pixels as f64 * width.raw() as f64).round() as i64;
        self.follow = false;
        self.window = Some((Ticks(start.raw().saturating_sub(shift)).max_zero(), width));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_edges_scroll_in_both_directions_and_stop_at_limits() {
        let step = |y, top| reorder_scroll(y, 400., top, 300., 0.025);
        assert_eq!(step(200., -80.), -80.);
        assert_eq!(step(24., -80.), -74.);
        assert_eq!(step(376., -80.), -86.);
        assert_eq!(step(-90., -4.), 0.);
        assert_eq!(step(500., -299.), -300.);
        assert_eq!(reorder_scroll(40., 80., -20., 80., 1.), -20.);
        assert_eq!(reorder_scroll(80., 80., -20., 80., 1.), -44.);
        assert_eq!(reorder_scroll(80., 80., 0., 0., 1.), 0.);
        assert_eq!(
            step(400., step(400., -80.)),
            reorder_scroll(400., 400., -80., 300., 0.05)
        );
    }

    #[test]
    fn two_finger_pan_and_independent_zoom_keep_the_point_under_the_fingers() {
        let mut v = Viewport::default();
        let p = Pinch {
            center: (100., 100.),
            span: (80., 80.),
            top: -50.,
            prefix: 0.,
            height: 1.,
            start: Ticks(200),
            width: Ticks(400),
        };
        assert_eq!(
            v.pinch(p, (100., 100.), (160., 81.), 200., Ticks(400)),
            -50.
        );
        assert_eq!(v.window, Some((Ticks(300), Ticks(200))));
        assert!(v.follow);
        assert_eq!(
            v.pinch(p, (100., 100.), (160., 160.), 200., Ticks(400)),
            -200.
        );
        assert_eq!(v.height, 2.);
        let with_lyrics = Pinch { prefix: 60., ..p };
        assert_eq!(
            v.pinch(with_lyrics, (100., 100.), (160., 160.), 200., Ticks(400)),
            -140.
        );
        assert_eq!(v.pinch(p, (50., 80.), (81., 80.), 200., Ticks(400)), -70.);
        assert_eq!(v.window, Some((Ticks(300), Ticks(400))));
        assert!(!v.follow);
    }

    #[test]
    fn chord_strip_pinches_keep_the_first_visible_track_and_pan_time() {
        for (y, top, prefix, expected) in [(-16., -50., 0., -100.), (18., 0., 60., 0.)] {
            let mut view = Viewport::default();
            let pinch = Pinch {
                center: (120., y),
                span: (80., 40.),
                top,
                prefix,
                height: 1.,
                start: Ticks(0),
                width: Ticks(400),
            };
            let offset = view.pinch(pinch, (80., y), (160., 80.), 200., Ticks(400));
            assert_eq!(offset, expected);
            assert_eq!(view.window, Some((Ticks(160), Ticks(200))));
            assert_eq!(view.height, 2.);
            assert!(!view.follow);
            assert_eq!(
                view.pinch(pinch, (80., y - 20.), (160., 80.), 200., Ticks(400)),
                expected - 20.
            );
        }
    }

    #[test]
    fn follow_is_on_by_default_until_manual_paging() {
        let mut view = Viewport::default();
        assert!(view.follow);
        view.page();
        assert!(!view.follow);
    }

    #[test]
    fn follow_scrolls_at_half_width_and_returns_to_the_loop() {
        let mut viewport = Viewport {
            follow: true,
            ..Default::default()
        };
        for (head, left) in [(0, 0), (200, 0), (201, 1), (2033, 1833), (20, 0)] {
            assert_eq!(
                viewport.visible(Ticks(800), Ticks(1200), Some(Ticks(head))),
                (Ticks(left), Ticks(left + 400))
            );
        }
    }

    #[test]
    fn only_a_horizontal_swipe_detaches_follow_and_paging_resets_the_offset() {
        let mut view = Viewport {
            follow: true,
            ..Default::default()
        };
        assert!(!view.drag(Ticks(80), Ticks(400), 7., -100., 200.));
        assert!(view.follow);
        assert!(view.drag(Ticks(80), Ticks(400), -50., 3., 200.));
        assert!(!view.follow);
        assert_eq!(
            view.visible(Ticks(0), Ticks(400), Some(Ticks(900))),
            (Ticks(180), Ticks(580))
        );
        view.drag(Ticks(80), Ticks(400), 120., 0., 200.);
        assert_eq!(view.visible(Ticks(0), Ticks(400), None).0, Ticks::ZERO);
        view.page();
        assert_eq!(
            view.visible(Ticks(400), Ticks(720), None),
            (Ticks(400), Ticks(720))
        );
    }
}
