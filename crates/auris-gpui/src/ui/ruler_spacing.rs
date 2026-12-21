//! Keep ruler numbers anchored to the first bar of each meter as the viewport moves.

pub(super) fn label_every(bar_width: f32) -> u32 {
    if bar_width >= 44. {
        1
    } else if bar_width >= 12. {
        4
    } else {
        16
    }
}

#[test]
fn spacing_changes_at_the_desktop_thresholds() {
    assert_eq!(label_every(11.9), 16);
    assert_eq!(label_every(12.), 4);
    assert_eq!(label_every(43.9), 4);
    assert_eq!(label_every(44.), 1);
}
