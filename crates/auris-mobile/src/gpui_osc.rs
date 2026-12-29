//! Touch navigation for the shared Prism source displays.
use super::{
    PianoRoll, button,
    controls::{Binding, binding_row, history_controls},
    palette, prism_graphs, ui_language,
};
use crate::{
    editor::Editor,
    gpui::{Context, Div, div, prelude::*, px, rgb},
};
use auris_i18n::Key;
use auris_session::{
    SYNTH_ENV_COUNT, SYNTH_FILTER_COUNT, SYNTH_OSC_COUNT,
    prelude::{ParamDescriptor, ParamTarget},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Section {
    Osc(usize),
    SubNoise,
    Filter(usize),
    Env(usize),
    Macros,
}

impl Section {
    fn prefix(self) -> String {
        match self {
            Self::Osc(i) => format!("osc{}_", i + 1),
            Self::Filter(i) => format!("filter{}_", i + 1),
            Self::Env(i) => format!("env{}_", i + 1),
            Self::Macros => "macro_".into(),
            Self::SubNoise => "sub_".into(),
        }
    }
    fn includes(self, prefix: &str, key: &str) -> bool {
        key.starts_with(prefix)
            || match self {
                Self::SubNoise => key.starts_with("noise_"),
                Self::Filter(_) => key == "filter_routing",
                _ => false,
            }
    }
}

pub(super) fn panel(
    editor: &Editor,
    parameters: &[(ParamDescriptor, f32)],
    preview: Option<(ParamTarget, f32)>,
    binding: Option<Binding>,
    section: Section,
    cx: &Context<PianoRoll>,
) -> Div {
    let track = editor.track();
    let target = |d: &ParamDescriptor| ParamTarget::Instrument { track, param: d.id };
    let read = |key: &str| {
        parameters
            .iter()
            .find(|(d, _)| d.key == key)
            .map_or(0., |(d, v)| {
                preview
                    .filter(|(t, _)| *t == target(d))
                    .map_or(*v, |(_, v)| v)
            })
    };
    let frame = editor.session().synth_telemetry(track);
    let colors = prism_graphs::Colors {
        accent: rgb(palette().accent).into(),
        muted: rgb(palette().muted).into(),
    };
    let graph = match section {
        Section::Osc(i) => Some(
            prism_graphs::oscillator(
                i,
                &editor.session().prism_patch(track),
                frame.as_ref(),
                colors,
                &read,
            )
            .into_any_element(),
        ),
        Section::Filter(i) => {
            Some(prism_graphs::filter(i, frame.as_ref(), colors, &read).into_any_element())
        }
        Section::Env(i) => {
            Some(prism_graphs::envelope(i, frame.as_ref(), colors, &read).into_any_element())
        }
        Section::SubNoise | Section::Macros => None,
    };
    let lang = ui_language();
    let choices = (0..SYNTH_OSC_COUNT)
        .map(|i| (Section::Osc(i), format!("OSC {}", i + 1)))
        .chain([(
            Section::SubNoise,
            format!(
                "{} / {}",
                Key::PrismSubOsc.get(lang),
                Key::PrismNoiseOsc.get(lang)
            ),
        )])
        .chain((0..SYNTH_FILTER_COUNT).map(|i| {
            (
                Section::Filter(i),
                format!("{} {}", Key::PrismFilter.get(lang), i + 1),
            )
        }))
        .chain((0..SYNTH_ENV_COUNT).map(|i| (Section::Env(i), format!("ENV {}", i + 1))))
        .chain([(Section::Macros, Key::PrismMacros.get(lang).to_string())]);
    let prefix = section.prefix();
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(7.))
        .child(
            div()
                .flex()
                .flex_wrap()
                .flex_none()
                .gap(px(6.))
                .children(choices.enumerate().map(|(id, (choice, label))| {
                    button(("prism-section", id), label)
                        .min_h(px(44.))
                        .when(choice == section, |b| b.bg(rgb(palette().selected)))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.prism_section = choice;
                            if let Section::Osc(i) = choice {
                                v.prism_osc = i;
                            }
                            cx.notify();
                        }))
                })),
        )
        .when_some(graph, |d, g| {
            d.child(
                div()
                    .h(px(110.))
                    .flex_none()
                    .w_full()
                    .bg(rgb(palette().surface))
                    .rounded_md()
                    .child(g),
            )
        })
        .when(section == Section::Macros, |d| {
            let revision = editor.session().revision();
            d.child(
                div().flex().flex_wrap().flex_none().gap(px(5.)).children(
                    auris_session::prism::ModSource::ALL
                        .into_iter()
                        .map(|source| {
                            let selected = binding.is_some_and(|b| b.source == source);
                            button(("prism-source", source.index()), source.short_label())
                                .min_h(px(44.))
                                .min_w(px(44.))
                                .when(selected, |b| b.bg(rgb(palette().selected)))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.prism_binding = (!selected).then_some(Binding {
                                        track,
                                        revision,
                                        source,
                                    });
                                    cx.notify();
                                }))
                        }),
                ),
            )
        })
        .child(history_controls(cx))
        .children(
            parameters
                .iter()
                .filter(|(d, _)| section.includes(&prefix, &d.key))
                .map(|(d, v)| binding_row(target(d), d.clone(), *v, preview, binding, cx)),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::{Session, SessionOptions, prism::PRISM_ID};

    #[test]
    fn prism_sections_match_registered_parameters() {
        let mut session = Session::new(SessionOptions::headless()).unwrap();
        let track = session.add_instrument_track("Prism", PRISM_ID).unwrap();
        let controls = session.instrument_controls(track);
        let check = |section: Section, key: &str| {
            assert!(controls.iter().any(|d| d.key == key), "{key}");
            assert!(section.includes(&section.prefix(), key), "{key}");
        };
        for i in 0..SYNTH_OSC_COUNT {
            check(Section::Osc(i), &format!("osc{}_table", i + 1));
        }
        for i in 0..SYNTH_FILTER_COUNT {
            check(Section::Filter(i), &format!("filter{}_cutoff", i + 1));
        }
        for i in 0..SYNTH_ENV_COUNT {
            check(Section::Env(i), &format!("env{}_release_curve", i + 1));
        }
        check(Section::Macros, "macro_4");
        check(Section::SubNoise, "sub_enable");
        check(Section::SubNoise, "noise_enable");
        check(Section::Filter(1), "filter_routing");
    }
}
