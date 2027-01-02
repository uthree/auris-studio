//! Shared order, navigation and parameter groups for the Prism effects rack.
use auris_session::prism::{FX_SLOT_COUNT, FxKind};

pub(super) struct Slot {
    pub(super) position: usize,
    pub(super) label: String,
    pub(super) enable: &'static str,
    pub(super) parameters: &'static [&'static str],
    pub(super) previous: Option<usize>,
    pub(super) next: Option<usize>,
}

pub(super) fn slots(order: &[FxKind; FX_SLOT_COUNT]) -> impl Iterator<Item = Slot> + '_ {
    order.iter().enumerate().map(|(position, &kind)| Slot {
        position,
        label: format!("{}. {}", position + 1, fx_label(kind)),
        enable: fx_enable_key(kind),
        parameters: fx_param_keys(kind),
        previous: position.checked_sub(1),
        next: (position + 1 < FX_SLOT_COUNT).then_some(position + 1),
    })
}

fn fx_label(kind: FxKind) -> &'static str {
    match kind {
        FxKind::Distortion => "Distortion",
        FxKind::Dimension => "Hyper / Dim",
        FxKind::Phaser => "Phaser",
        FxKind::Flanger => "Flanger",
        FxKind::Chorus => "Chorus",
        FxKind::Delay => "Delay",
        FxKind::Reverb => "Reverb",
        FxKind::Multiband => "Multiband OTT",
    }
}

fn fx_enable_key(kind: FxKind) -> &'static str {
    match kind {
        FxKind::Distortion => "fx_dist_enable",
        FxKind::Dimension => "fx_dim_enable",
        FxKind::Phaser => "fx_phaser_enable",
        FxKind::Flanger => "fx_flanger_enable",
        FxKind::Chorus => "fx_chorus_enable",
        FxKind::Delay => "fx_delay_enable",
        FxKind::Reverb => "fx_reverb_enable",
        FxKind::Multiband => "fx_ott_enable",
    }
}

fn fx_param_keys(kind: FxKind) -> &'static [&'static str] {
    match kind {
        FxKind::Distortion => &["fx_dist_mode", "fx_dist_drive", "fx_dist_mix"],
        FxKind::Dimension => &[
            "fx_dim_detune",
            "fx_dim_hyper_mix",
            "fx_dim_size",
            "fx_dim_mix",
        ],
        FxKind::Phaser => &[
            "fx_phaser_rate",
            "fx_phaser_depth",
            "fx_phaser_center",
            "fx_phaser_feedback",
            "fx_phaser_mix",
        ],
        FxKind::Flanger => &[
            "fx_flanger_rate",
            "fx_flanger_depth",
            "fx_flanger_feedback",
            "fx_flanger_mix",
        ],
        FxKind::Chorus => &["fx_chorus_rate", "fx_chorus_depth", "fx_chorus_mix"],
        FxKind::Delay => &["fx_delay_time", "fx_delay_feedback", "fx_delay_mix"],
        FxKind::Reverb => &["fx_reverb_size", "fx_reverb_damping", "fx_reverb_mix"],
        FxKind::Multiband => &[
            "fx_ott_depth",
            "fx_ott_upward",
            "fx_ott_downward",
            "fx_ott_time",
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::{Session, SessionOptions, prism::PRISM_ID};
    use std::collections::BTreeSet;

    #[test]
    fn prism_rack_covers_all_effect_parameters_exactly_once() {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_instrument_track("Prism", PRISM_ID).unwrap();
        let controls = session.instrument_controls(track);
        let expected = controls
            .iter()
            .map(|p| p.key.as_ref())
            .filter(|key| key.starts_with("fx_"))
            .collect::<BTreeSet<_>>();
        let mut actual = BTreeSet::new();
        for slot in slots(&session.prism_patch(track).fx_order) {
            assert_eq!(slot.previous.is_none(), slot.position == 0);
            assert_eq!(slot.next.is_none(), slot.position == FX_SLOT_COUNT - 1);
            for key in std::iter::once(slot.enable).chain(slot.parameters.iter().copied()) {
                assert!(actual.insert(key), "duplicate rack control {key}");
            }
        }
        assert_eq!(actual, expected);
    }
}
