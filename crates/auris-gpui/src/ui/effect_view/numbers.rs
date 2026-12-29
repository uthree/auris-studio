/// A number with a minus that is as wide as a plus, to so many decimal places.
pub(crate) fn number(value: f32, places: usize) -> String {
    let text = format!("{value:.places$}");
    // Nought is not negative, however little was rounded off to reach it.
    match text.strip_prefix('-') {
        Some(rest) if rest.chars().any(|digit| ('1'..='9').contains(&digit)) => {
            format!("−{rest}")
        }
        Some(rest) => rest.into(),
        None => text,
    }
}

/// A change: a number that says which way it goes.
pub(crate) fn change(value: f32, places: usize) -> String {
    let text = number(value, places);
    if text.starts_with('−') || !text.chars().any(|digit| ('1'..='9').contains(&digit)) {
        text
    } else {
        format!("+{text}")
    }
}
