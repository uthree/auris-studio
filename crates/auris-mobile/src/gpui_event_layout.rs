//! Logical dimensions for the mobile MIDI event inspector.

/// Leave at least the original minimum grid width beside a large-text table.
pub(super) fn pane_width(width: f32, body: f32) -> f32 {
    (370. * (body / 16.).max(1.)).min(width - 530.)
}

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub(super) scale: f32,
    pub(super) columns: usize,
    pub(super) cell_height: f32,
}

impl Layout {
    pub(super) fn new(width: f32, body: f32) -> Self {
        let scale = (body / 16.).max(1.);
        let columns = if width >= 350. * scale {
            6
        } else if width >= 264. * scale {
            3
        } else if width >= 160. * scale {
            2
        } else {
            1
        };
        let cell_height = if columns == 6 {
            48_f32.max(26. * scale)
        } else {
            52. * scale
        };
        Self {
            scale,
            columns,
            cell_height,
        }
    }

    pub(super) fn height(self) -> f32 {
        self.cell_height * (6 / self.columns) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_layout_keeps_whole_rows_and_touch_targets() {
        for body in [16., 24., 32.] {
            for width in [240., 320., 370., 420., 540., 800.] {
                let layout = Layout::new(width, body);
                assert!(layout.cell_height >= 48.);
                assert_eq!(
                    layout.height() * layout.columns as f32,
                    6. * layout.cell_height
                );
                assert!(width / layout.columns as f32 >= 48.);
                assert_eq!(layout.scale, body / 16.);
            }
        }
        assert_eq!(Layout::new(370., 16.).columns, 6);
        assert_eq!(Layout::new(370., 20.).columns, 3);
        assert_eq!(Layout::new(370., 32.).columns, 2);
        assert_eq!(Layout::new(240., 32.).columns, 1);
        assert_eq!(pane_width(900., 32.), 370.);
        assert_eq!(pane_width(1400., 32.), 740.);
    }
}
