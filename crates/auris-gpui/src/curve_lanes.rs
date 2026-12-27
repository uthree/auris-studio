//! Piano-roll strip visibility shared by desktop layout and Android roll preferences.
use auris_session::prelude::{CONTROLLER_MAX, ClipCurve};
use serde::{Deserialize, Serialize};

/// Bend and vocal tension precede one strip per visible MIDI controller in number order.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct CurveLanes {
    bend_lane: bool,
    tension_lane: bool,
    #[serde(deserialize_with = "controllers")]
    controller_lanes: Vec<u8>,
}

fn controllers<'de, D: serde::Deserializer<'de>>(decoder: D) -> Result<Vec<u8>, D::Error> {
    let mut numbers = Vec::<u8>::deserialize(decoder)?;
    numbers.retain(|n| *n <= CONTROLLER_MAX);
    numbers.sort_unstable();
    numbers.dedup();
    Ok(numbers)
}

impl CurveLanes {
    /// Whether the strip belongs to this layout.
    pub(crate) fn contains(&self, which: ClipCurve) -> bool {
        match which {
            ClipCurve::Bend => self.bend_lane,
            ClipCurve::Tension => self.tension_lane,
            ClipCurve::Controller(n) => self.controller_lanes.binary_search(&n).is_ok(),
        }
    }

    /// Change visibility without moving the other strips relative to one another.
    pub(crate) fn set(&mut self, which: ClipCurve, shown: bool) {
        match which {
            ClipCurve::Bend => self.bend_lane = shown,
            ClipCurve::Tension => self.tension_lane = shown,
            ClipCurve::Controller(n) if n <= CONTROLLER_MAX => {
                match (self.controller_lanes.binary_search(&n), shown) {
                    (Err(i), true) => self.controller_lanes.insert(i, n),
                    (Ok(i), false) => {
                        self.controller_lanes.remove(i);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Visible strips in drawing order.
    pub(crate) fn ordered(&self) -> impl Iterator<Item = ClipCurve> + '_ {
        self.bend_lane
            .then_some(ClipCurve::Bend)
            .into_iter()
            .chain(self.tension_lane.then_some(ClipCurve::Tension))
            .chain(
                self.controller_lanes
                    .iter()
                    .copied()
                    .map(ClipCurve::Controller),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ClipCurve::{Bend, Controller as C};

    #[test]
    fn stored_strips_normalize_without_changing_layout_keys() {
        let mut lanes: CurveLanes =
            serde_json::from_str(r#"{"controller_lanes":[127,11,1,11,255,0],"bend_lane":true}"#)
                .unwrap();
        assert_eq!(
            lanes.ordered().collect::<Vec<_>>(),
            [Bend, C(0), C(1), C(11), C(127)]
        );
        assert!(!lanes.contains(ClipCurve::Tension));
        lanes.set(ClipCurve::Tension, true);
        let restored: CurveLanes =
            serde_json::from_value(serde_json::to_value(&lanes).unwrap()).unwrap();
        assert!(restored.contains(ClipCurve::Tension));
        assert_eq!(
            restored.ordered().collect::<Vec<_>>(),
            [Bend, ClipCurve::Tension, C(0), C(1), C(11), C(127)]
        );
        lanes.set(ClipCurve::Tension, false);
        lanes.set(C(11), false);
        lanes.set(C(7), true);
        lanes.set(C(7), true);
        lanes.set(C(128), true);
        lanes.set(Bend, false);
        assert!(!lanes.contains(C(11)));
        assert_eq!(
            serde_json::to_value(&lanes).unwrap(),
            serde_json::json!({"bend_lane":false,"tension_lane":false,"controller_lanes":[0,1,7,127]})
        );
        assert_eq!(
            serde_json::from_str::<CurveLanes>("{}").unwrap(),
            CurveLanes::default()
        );
    }
}
