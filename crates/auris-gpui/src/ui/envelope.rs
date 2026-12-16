//! The amplitude envelope, drawn as the shape it is rather than as four numbers.
//!
//! Attack, decay, sustain and release were four sliders, which is a correct and unreadable way to
//! present them: nobody hears four numbers, they hear a shape, and the shape is the thing being
//! adjusted. Logic draws it as a polyline with handles on the corners, and so does this.
//!
//! The sliders stay underneath. A graph is how a shape is *found* and a number is how it is
//! *said* — five milliseconds is a value somebody types, not a pixel they aim at — and neither
//! answers for the other.
//!
//! The touch and desktop views share the graph and its geometry in `envelope_ui`.

pub use super::envelope_ui::{Adsr, Handle};
use super::envelope_ui::{handle_at, moved, paint_envelope, read_envelope};

// ---------------------------------------------------------------- the view

use auris_session::prelude::*;
use gpui::{IntoElement, MouseDownEvent, Pixels, Point, canvas, div, prelude::*, px};

use crate::app::{AurisApp, Drag};
use crate::ui::paint::unit_of;
use crate::ui::plugin_window::PluginSubject;

/// How tall the graph is drawn.
pub(crate) const GRAPH_HEIGHT: f32 = 84.0;

/// How near a corner a press has to land to take hold of it, in pixels.
const GRAB: f32 = 9.0;

/// How large a corner is drawn.
const HANDLE_RADIUS: f32 = 3.5;

impl AurisApp {
    /// The envelope of `subject`'s plugin, if it has all four of the numbers one is made of.
    ///
    /// All four or none. Three of them is not an envelope with a piece missing, it is a different
    /// shape — the drum synth has a decay and nothing else, and drawing a ramp with two corners
    /// invented for it would be a picture of something that is not happening.
    ///
    /// An instrument is asked for the controls it answers right now, not every control it has: a
    /// sampler playing a SoundFont with its envelope switch off plays the font's own envelope, and
    /// a graph of the controls would be a picture of a shape nobody hears.
    pub(crate) fn envelope_of(&mut self, subject: PluginSubject, plugin_id: &str) -> Option<Adsr> {
        let descriptors = match subject {
            PluginSubject::Instrument(track) => self.session.instrument_controls(track),
            PluginSubject::Insert { .. } => self.session.param_descriptors(plugin_id),
        };
        read_envelope(|key| {
            let descriptor = descriptors.iter().find(|entry| entry.key == key)?;
            Some((
                self.session
                    .param_value(subject.param_target(descriptor.id), descriptor),
                descriptor.max,
            ))
        })
    }

    /// The parameter behind one of the envelope's keys.
    fn envelope_target(
        &mut self,
        subject: PluginSubject,
        plugin_id: &str,
        key: &str,
    ) -> Option<ParamTarget> {
        self.session
            .param_descriptors(plugin_id)
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| subject.param_target(entry.id))
    }

    /// The envelope graph, drawn above the plugin's own controls.
    pub(crate) fn envelope_display(
        &mut self,
        subject: PluginSubject,
        env: Adsr,
        cx: &mut gpui::Context<Self>,
    ) -> gpui::AnyElement {
        let theme = self.theme.clone();
        let recorded = self.canvas.envelope.clone();
        let accent = theme.accent;
        div()
            .debug_selector(|| "pw-envelope".into())
            .h(px(GRAPH_HEIGHT))
            // Stretched by the window's column rather than given `w_full`. A percentage width
            // came out sixteen pixels wide — the padding and nothing else — in a window with no
            // sample map below it, which is how a SoundFont sampler is drawn.
            .min_w_0()
            .flex_shrink_0()
            .px_2()
            .py_1()
            .bg(theme.surface_sunken)
            .border_b_1()
            .border_color(theme.border)
            .child(
                canvas(
                    move |bounds, _, _| recorded.set(Some(bounds)),
                    move |bounds, _, window, _| {
                        paint_envelope(window, bounds, env, accent, HANDLE_RADIUS)
                    },
                )
                .size_full(),
            )
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.press_envelope(subject, event.position);
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    /// Takes hold of whichever corner the press landed on.
    fn press_envelope(&mut self, subject: PluginSubject, at: Point<Pixels>) {
        let Some(bounds) = self.canvas.envelope.get() else {
            return;
        };
        let Some((plugin_id, _)) = self.resolve_plugin(subject) else {
            return;
        };
        let Some(env) = self.envelope_of(subject, &plugin_id) else {
            return;
        };
        let radius = (
            GRAB / f32::from(bounds.size.width).max(1.0),
            GRAB / f32::from(bounds.size.height).max(1.0),
        );
        let Some(handle) = handle_at(env, unit_of(bounds, at), radius) else {
            return;
        };
        let Some(target) = self.envelope_target(subject, &plugin_id, handle.key()) else {
            return;
        };
        self.begin_drag(Drag::EnvelopeHandle {
            subject,
            handle,
            target,
        });
    }

    /// Moves the corner in hand to where the pointer is.
    ///
    /// The values are read afresh rather than carried in the drag, so the two numbers the decay
    /// corner moves stay consistent with each other and with anything else that changed underneath.
    pub(crate) fn drag_envelope_handle(
        &mut self,
        subject: PluginSubject,
        handle: Handle,
        at: Point<Pixels>,
    ) {
        let Some(bounds) = self.canvas.envelope.get() else {
            return;
        };
        let Some((plugin_id, _)) = self.resolve_plugin(subject) else {
            return;
        };
        let Some(env) = self.envelope_of(subject, &plugin_id) else {
            return;
        };
        let after = moved(env, handle, unit_of(bounds, at));
        for (key, value) in [
            ("attack", after.attack),
            ("decay", after.decay),
            ("sustain", after.sustain),
            ("release", after.release),
        ] {
            if let Some(target) = self.envelope_target(subject, &plugin_id, key) {
                self.session.set_param(target, value);
            }
        }
    }
}
