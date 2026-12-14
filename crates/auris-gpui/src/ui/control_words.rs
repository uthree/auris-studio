//! Local chat controls used by both composers.
use auris_session::agent_policy::Mode;

pub(crate) fn mode(command: &str, value: &str) -> Option<Mode> {
    match command {
        "/read-only" => Some(Mode::ReadOnly),
        "/edit" => Some(Mode::Edit),
        "/plan" => Some(Mode::Plan),
        "/auto-review" => Some(Mode::AutoReview),
        "/bypass" => Some(Mode::Bypass),
        "/mode" => match value {
            "read_only" | "read-only" => Some(Mode::ReadOnly),
            "edit" => Some(Mode::Edit),
            "plan" => Some(Mode::Plan),
            "auto_review" | "auto-review" => Some(Mode::AutoReview),
            "bypass" => Some(Mode::Bypass),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn approval_mode_aliases_agree() {
        for (name, expected) in [
            ("read-only", Mode::ReadOnly),
            ("auto-review", Mode::AutoReview),
            ("edit", Mode::Edit),
            ("plan", Mode::Plan),
            ("bypass", Mode::Bypass),
        ] {
            assert_eq!(mode(&format!("/{name}"), ""), Some(expected));
            assert_eq!(mode("/mode", name), Some(expected));
            assert_eq!(mode("/mode", &name.replace('-', "_")), Some(expected));
        }
        assert_eq!(mode("/mode", "bypass later"), None);
        assert_eq!(mode("/review", ""), None);
    }
}
