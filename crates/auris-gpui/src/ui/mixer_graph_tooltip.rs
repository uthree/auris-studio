//! Live route details in the same card as ordinary control tooltips.

use super::*;
use gpui::{AnyView, App, Context, Render, Subscription, WeakEntity, Window};

struct WireTooltip {
    app: WeakEntity<AurisApp>,
    id: SharedString,
    _updates: Option<Subscription>,
}

/// Build a card that follows the application's normal meter refresh cadence.
pub(super) fn build(app: WeakEntity<AurisApp>, id: SharedString, cx: &mut App) -> AnyView {
    cx.new(|cx| {
        // The normal UI pulse already reads the lock-free meters. Reuse it while this card is
        // open instead of adding another timer or capturing the level at hover time.
        let updates = app
            .upgrade()
            .map(|app| cx.observe(&app, |_, _, cx| cx.notify()));
        WireTooltip {
            app,
            id,
            _updates: updates,
        }
    })
    .into()
}

impl Render for WireTooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(app) = self.app.upgrade() else {
            return div().into_any_element();
        };
        let app = app.read(cx);
        let Some(edge) = app
            .mixer_canvas
            .as_ref()
            .and_then(|canvas| {
                canvas
                    .document
                    .edges
                    .iter()
                    .find(|edge| edge_id(edge) == self.id)
            })
            .copied()
        else {
            return div().into_any_element();
        };
        let Some(shared::WireDetails {
            kind,
            source,
            target,
            level,
        }) = shared::wire_details(
            app.project(),
            &edge,
            app.session.mixer_edge_peak(&edge),
            app.language(),
            |effect| app.effect_label(effect.id, &effect.effect_id),
        )
        else {
            return div().into_any_element();
        };
        let theme = cx.global::<Theme>();
        let mut card = div()
            .id("mixer-wire-tooltip")
            .debug_selector(|| "mixer-wire-tooltip".to_string())
            .flex()
            .flex_col()
            .gap_1()
            .px_2()
            .py_1()
            .max_w_96()
            .rounded(Metrics::RADIUS_MD)
            .bg(theme.surface_raised)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .font(theme.font.clone())
            .text_xs()
            .text_color(theme.text)
            .child(
                div()
                    .debug_selector({
                        let kind = kind.clone();
                        move || format!("mixer-wire-tooltip-kind:{kind}")
                    })
                    .text_color(theme.text_muted)
                    .child(kind),
            );
        for (key, value, field) in [
            (Key::MixerConnectionFrom, source, "from"),
            (Key::MixerConnectionTo, target, "to"),
            (Key::MixerSignalLevel, level, "level"),
        ] {
            let selector = format!("mixer-wire-tooltip-{field}:{value}");
            card = card.child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_color(theme.text_muted).child(app.t(key)))
                    .child(div().debug_selector(move || selector.clone()).child(value)),
            );
        }
        card.into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::shared::dbfs;

    #[test]
    fn dbfs_reports_silence_full_scale_clipping_and_very_quiet_signals() {
        for peak in [0., -1., f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(dbfs(peak), "−∞ dBFS");
        }
        for (peak, expected) in [
            (0.5, "-6.0 dBFS"),
            (0.1, "-20.0 dBFS"),
            (1., "0.0 dBFS"),
            (0.9999, "0.0 dBFS"),
            (2., "+6.0 dBFS"),
            (1e-8, "-160.0 dBFS"),
        ] {
            assert_eq!(dbfs(peak), expected);
        }
    }
}
