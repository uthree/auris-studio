//! Keyboard selection shared by the desktop start cards and Android start page.

/// Arrow keys stop at the ends. Tab cycles in either direction.
pub(crate) fn next(
    current: usize,
    count: usize,
    key: &str,
    shift: bool,
    modifiers: u8,
) -> Option<usize> {
    if count == 0 || modifiers != u8::from(key == "tab" && shift) {
        return None;
    }
    let current = current.min(count - 1);
    Some(match key {
        "up" => current.saturating_sub(1),
        "down" => (current + 1).min(count - 1),
        "tab" if shift => (current + count - 1) % count,
        "tab" => (current + 1) % count,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn arrows_stop_and_tab_wraps_across_visible_choices() {
        for count in [2, 5, 6] {
            assert_eq!(next(0, count, "up", false, 0), Some(0));
            assert_eq!(next(count - 1, count, "down", false, 0), Some(count - 1));
            assert_eq!(next(count - 1, count, "tab", false, 0), Some(0));
            assert_eq!(next(0, count, "tab", true, 1), Some(count - 1));
        }
        assert_eq!(next(0, 0, "tab", false, 0), None);
        assert_eq!(next(0, 2, "tab", false, 1), None);
        assert_eq!(next(0, 2, "up", true, 1), None);
    }
}
