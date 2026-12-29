//! Shared Prism matrix controls in reading order.
use auris_i18n::{Key, Language};
use auris_session::prism::{MatrixEdit, ModRoute};

pub(super) enum Cell {
    Control {
        id: String,
        label: String,
        edit: MatrixEdit,
        active: bool,
        quiet: bool,
    },
    Arrow,
    Depth(String),
    Meter,
}

pub(super) fn cells(idx: usize, route: &ModRoute, target: String, lang: Language) -> [Cell; 11] {
    use MatrixEdit::*;
    let control = |name: &str, label, edit, active, quiet| Cell::Control {
        id: format!("prism-mod-{name}-{idx}"),
        label,
        edit,
        active,
        quiet,
    };
    let aux = route
        .aux_source
        .map(|s| s.short_label().to_string())
        .unwrap_or_else(|| Key::PrismModNone.get(lang).to_owned());
    let polarity = if route.bipolar {
        Key::PrismModBipolar
    } else {
        Key::PrismModUnipolar
    };
    let enabled = if route.bypass {
        Key::ValueOff
    } else {
        Key::ValueOn
    };
    let amount = (route.amount * 100.).round() as i32;
    [
        control(
            "src-row",
            route.source.label().to_string(),
            Source(idx),
            false,
            false,
        ),
        Cell::Arrow,
        control("tgt-row", target, Target(idx), false, false),
        control("dec", "−".into(), Decrease(idx), false, true),
        Cell::Depth(format!("{amount:+}%")),
        control("inc", "+".into(), Increase(idx), false, true),
        control(
            "bi",
            polarity.get(lang).to_owned(),
            Polarity(idx),
            route.bipolar,
            false,
        ),
        control(
            "aux",
            format!("{}: {aux}", Key::PrismModAux.get(lang)),
            Auxiliary(idx),
            route.aux_source.is_some(),
            true,
        ),
        Cell::Meter,
        control(
            "byp",
            enabled.get(lang).to_owned(),
            Bypass(idx),
            !route.bypass,
            false,
        ),
        control("del", "×".into(), Remove(idx), false, true),
    ]
}

// Prism compacts the meter buffer to the routes compiled for audio.
pub(super) fn rows<'a>(
    routes: &'a [ModRoute],
    outputs: &'a [f32],
    target_label: impl Fn(&str) -> Option<String> + 'a,
) -> impl Iterator<Item = (usize, &'a ModRoute, String, f32)> + 'a {
    let mut outputs = outputs.iter();
    routes.iter().enumerate().map(move |(idx, route)| {
        let label = target_label(&route.target);
        let level = if label.is_some()
            && !route.bypass
            && route.amount.is_finite()
            && route.amount.abs() > 1e-6
        {
            outputs.next().copied().unwrap_or_default()
        } else {
            0.0
        };
        (
            idx,
            route,
            label.unwrap_or_else(|| route.target.clone()),
            level,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::prism::ModSource;

    #[test]
    fn prism_matrix_meters_skip_inactive_and_unknown_routes() {
        let mut routes = vec![ModRoute::new(ModSource::Lfo1, "x", 0.35); 6];
        routes[0].bypass = true;
        routes[2].amount = 0.;
        routes[3].target = "missing".into();
        routes[4].amount = f32::NAN;
        let levels = rows(&routes, &[0.25, -0.5], |key| {
            (key == "x").then(|| key.to_owned())
        })
        .map(|(_, _, _, level)| level)
        .collect::<Vec<_>>();
        assert_eq!(levels, [0., 0.25, 0., 0., 0., -0.5]);
    }
}
