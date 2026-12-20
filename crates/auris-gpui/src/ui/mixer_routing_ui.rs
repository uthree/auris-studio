//! Routing labels and choices shared by the mixer on desktop and Android.

use auris_i18n::{Key, Language};
use auris_session::prelude::{Destination, EffectSlotId, Output, Project, Session, TrackId};

/// The name of a destination as shown in a mixer strip.
pub(super) fn destination_name(project: &Project, to: Destination, language: Language) -> String {
    to.bus().and_then(|bus| project.track(bus)).map_or_else(
        || Key::Master.get(language).to_string(),
        |bus| bus.name.clone(),
    )
}

/// The output button's summary of the destinations already connected.
pub(super) fn output_summary(project: &Project, outputs: &[Output], language: Language) -> String {
    let mut labels = Vec::new();
    for output in outputs {
        let label = destination_name(project, output.to, language);
        if !labels.contains(&label) {
            labels.push(label);
        }
    }
    if labels.is_empty() {
        Key::MixerNoOutput.get(language).to_string()
    } else {
        labels.join(", ")
    }
}

/// One row of the output picker.
pub(super) struct OutputChoice {
    pub(super) to: Destination,
    pub(super) label: String,
    pub(super) checked: bool,
    pub(super) enabled: bool,
}

/// The master and every bus, with cyclic routes visible but disabled.
pub(super) fn output_choices(
    session: &Session,
    track: TrackId,
    language: Language,
) -> impl Iterator<Item = OutputChoice> + '_ {
    let outputs = session
        .project()
        .track(track)
        .map_or(&[][..], |track| &track.outputs);
    std::iter::once((Destination::Master, Key::Master.get(language).to_string()))
        .chain(
            session
                .buses()
                .map(|bus| (Destination::Bus(bus.id), bus.name.clone())),
        )
        .map(move |(to, label)| {
            let checked = outputs.iter().any(|output| output.to == to);
            OutputChoice {
                to,
                label,
                checked,
                enabled: checked || to.bus().is_none_or(|bus| session.can_route(track, bus)),
            }
        })
}

/// One row of an insert's sidechain source picker.
pub(super) struct SidechainChoice {
    pub(super) source: Option<TrackId>,
    pub(super) label: String,
    pub(super) checked: bool,
}

/// The disconnected state and all valid key sources in project order.
pub(super) fn sidechain_choices(
    session: &Session,
    track: Option<TrackId>,
    slot: EffectSlotId,
    language: Language,
) -> impl Iterator<Item = SidechainChoice> + '_ {
    let current = session.effect_sidechain(track, slot);
    std::iter::once((None, Key::MenuSidechainNone.get(language).to_string()))
        .chain(
            session
                .sidechain_sources(track)
                .into_iter()
                .filter_map(move |id| Some((Some(id), session.project().track(id)?.name.clone()))),
        )
        .map(move |(source, label)| SidechainChoice {
            source,
            label,
            checked: current == source,
        })
}
