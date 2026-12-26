//! Solo dimming and the compact track status strip on desktop and Android.

use super::gpui::{Div, div, prelude::*};
use auris_i18n::Key;

pub(super) const SOLO_DIM: f32 = 0.55;

pub(super) fn dimmed(has_solo: bool, soloed: bool) -> bool {
    has_solo && !soloed
}

/// Explicit switches only. An implicit recording target is not an armed track.
pub(super) struct Switches {
    pub(super) muted: bool,
    pub(super) soloed: bool,
    pub(super) armed: bool,
    pub(super) monitored: bool,
}

impl Switches {
    fn label(&self, translate: impl Fn(Key) -> &'static str) -> String {
        [
            (self.muted, Key::MuteInitial),
            (self.soloed, Key::SoloInitial),
            (self.armed, Key::RecordInitial),
            (self.monitored, Key::MonitorInitial),
        ]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, key)| translate(key))
        .collect::<Vec<_>>()
        .join(" ")
    }

    pub(super) fn strip(&self, translate: impl Fn(Key) -> &'static str) -> Option<Div> {
        let label = self.label(translate);
        (!label.is_empty()).then(|| div().flex_shrink_0().text_xs().child(label))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_switches_keep_order_and_omit_inactive_controls() {
        let t = |key: Key| key.get(auris_i18n::Language::English);
        let mut switches = Switches {
            muted: false,
            soloed: false,
            armed: false,
            monitored: false,
        };
        assert!(switches.strip(t).is_none());
        switches.armed = true;
        switches.muted = true;
        assert_eq!(switches.label(t), "M R");
        switches.soloed = true;
        switches.monitored = true;
        assert_eq!(switches.label(t), "M S R I");
        assert!(dimmed(true, false));
        assert!(!dimmed(true, true));
        assert!(!dimmed(false, false));
    }
}
