//! Caption hit testing shared by the arrangement and the touch timeline.
use auris_session::prelude::{Project, Ticks};

/// A press inside a short line must not snap into its neighbour.
pub(crate) fn target(project: &Project, tick: Ticks, snap: impl FnOnce(Ticks) -> Ticks) -> Ticks {
    if project.lyrics.text_at(tick).is_some() {
        tick
    } else {
        snap(tick).max_zero()
    }
}

/// Resolve any point in an existing line to the same editor. In a gap
/// the chosen grid point is the start of a new caption.
pub(crate) fn edit_point(project: &Project, at: Ticks) -> (Ticks, &str) {
    match (project.lyrics.change_at(at), project.lyrics.text_at(at)) {
        (Some(start), Some(text)) => (start, text),
        _ => (at, ""),
    }
}

/// Snap the line start, keeping the point grabbed under the pointer.
pub(crate) fn destination(tick: Ticks, offset: Ticks, snap: impl FnOnce(Ticks) -> Ticks) -> Ticks {
    snap(tick - offset).max_zero()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hit_before_a_boundary_keeps_the_line_under_the_pointer() {
        let mut project = Project::new("Captions", 48000.0);
        project.lyrics.set_line(Ticks(90), Some("海".into()));
        project.lyrics.set_line(Ticks(120), Some("空".into()));
        let grid = |tick: Ticks| tick.snap_nearest(Ticks(120));
        assert_eq!(target(&project, Ticks(35), grid), Ticks::ZERO);
        assert_eq!(edit_point(&project, Ticks(20)), (Ticks(20), ""));
        assert_eq!(edit_point(&project, Ticks(119)).0, Ticks(90));
        assert_eq!(edit_point(&project, Ticks(120)).0, Ticks(120));
        project.lyrics.set_line(Ticks(240), None);
        assert_eq!(edit_point(&project, Ticks(360)), (Ticks(360), ""));
        let hit = target(&project, Ticks(115), grid);
        assert_eq!(project.lyrics.text_at(hit), Some("海"));
        assert_eq!(
            project.lyrics.text_at(target(&project, Ticks(120), grid)),
            Some("空")
        );
    }

    #[test]
    fn grabbing_inside_a_line_moves_the_start_by_the_pointer_delta() {
        let offset = Ticks(420) - Ticks(120);
        let grid = |tick: Ticks| tick.snap_nearest(Ticks(120));
        assert_eq!(destination(Ticks(540), offset, grid), Ticks(240));
        assert_eq!(destination(Ticks(10), offset, grid), Ticks::ZERO);
        assert_eq!(destination(Ticks(531), offset, |t| t), Ticks(231));
    }
}
