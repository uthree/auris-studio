//! Dedicated **Prism** (`auris.synth.prism`) synthesiser editor.
//!
//! Presents Prism in a Serum/Vital-style multi-tab layout inside the plugin window:
//!
//! * **Osc & Filter** — 3 wavetable oscillators with live waveform canvases, Dual Warp (FFT
//!   spectral + time-domain / cross-FM), Sub & Noise strip, dual multi-mode filters with
//!   Serial/Parallel/Split routing and live response plots, plus a persistent bottom modulation
//!   dock (Macros, 19 draggable/armable source chips, 3 AHDSR envelopes, and 4 drawable MSEG LFOs).
//! * **Mod Matrix** — full 32-slot modulation table with source/target/aux pickers, bipolar
//!   toggles, depth controls, bypass switches, and live slot activity meters.
//! * **Effects** — 8-slot internal FX rack reorderable live without audio interruption, with
//!   modulated knobs for Distortion, Hyper/Dimension, Phaser, Flanger, Chorus, Delay, Reverb, and
//!   Multiband OTT.
//! * **Wavetable** — WAV/audio wavetable import (`rfd` file picker → `Session::import_prism_wavetable`),
//!   16-frame selector, high-resolution cycle preview, and an interactive 16-partial harmonic editor.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use atelier::{Badge, Card, Label, SectionHeader, TextColor, TextSize};
use auris_i18n::{Key, audio};
use auris_session::prism::{
    CustomWaveTableData, FRAMES, FX_SLOT_COUNT, FxKind, MAX_MOD_ROUTES, MAX_MSEG_POINTS, ModRoute,
    ModSource, MsegPoint, MsegPreset, MsegShape, PRISM_ID, PrismPatch, sample_cycle_preview,
};
use auris_session::{
    SYNTH_ENV_COUNT, SYNTH_LFO_COUNT, SYNTH_OSC_COUNT, SoundPreset, SynthFrame,
    factory_sound_families, prelude::*,
};
use gpui::{
    AnyElement, Bounds, Context, Hsla, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    SharedString, Window, canvas, div, fill, point, prelude::*, px, relative, size,
};

use super::context_menu::{ContextMenu, MenuCommand};
use super::graph_paint::{area_under, polyline, unit_of};
use super::plugin_editor::{KNOB_CELL_WIDTH, param_knob};
use super::plugin_window::PluginSubject;
use super::widgets::{ButtonStyle, button, menu_picker};
use crate::app::{AurisApp, Drag};
use crate::theme::Theme;

/// Active page inside the Prism synthesiser window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PrismTab {
    /// Oscillators, dual filters, envelopes, MSEG LFOs, and macros.
    #[default]
    Main,
    /// Full 32-slot modulation matrix table.
    Matrix,
    /// Reorderable 8-slot internal effects rack.
    Effects,
    /// Custom WAV wavetable importer and 16-partial harmonic editor.
    Wavetable,
}

/// Interactive state for an open Prism editor window.
#[derive(Debug)]
pub(crate) struct PrismView {
    /// Track currently watched for live synth telemetry.
    pub(crate) track: Option<TrackId>,
    /// Active top-level tab.
    pub(crate) tab: PrismTab,
    /// Selected envelope tab (`0..3`).
    pub(crate) selected_env: usize,
    /// Selected MSEG LFO tab (`0..4`).
    pub(crate) selected_lfo: usize,
    /// Selected FX rack position (`0..8`) in `fx_order`.
    pub(crate) selected_fx_pos: usize,
    /// Selected oscillator (`0..3`) in the Wavetable editor tab.
    pub(crate) selected_wt_osc: usize,
    /// Selected frame (`0..16`) in the Wavetable editor tab.
    pub(crate) selected_wt_frame: usize,
    /// Source chip armed via click-to-route (click source → click any knob).
    pub(crate) armed_source: Option<ModSource>,
    /// Source chip actively dragged with the pointer onto a knob.
    pub(crate) dragging_source: Option<ModSource>,
    /// Most recent live telemetry snapshot polled from the audio thread.
    pub(crate) frame: Option<SynthFrame>,
    /// Last painted bounds of the MSEG LFO canvas for click/double-click hit-testing.
    mseg_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl Default for PrismView {
    fn default() -> Self {
        Self {
            track: None,
            tab: PrismTab::Main,
            selected_env: 0,
            selected_lfo: 0,
            selected_fx_pos: 0,
            selected_wt_osc: 0,
            selected_wt_frame: 0,
            armed_source: None,
            dragging_source: None,
            frame: None,
            mseg_bounds: Rc::default(),
        }
    }
}

/// All 8 MSEG LFO factory presets with short display labels.
const MSEG_PRESETS: [(MsegPreset, &str); 8] = [
    (MsegPreset::Triangle, "Tri"),
    (MsegPreset::Sine, "Sine"),
    (MsegPreset::RampDown, "Saw Dn"),
    (MsegPreset::RampUp, "Saw Up"),
    (MsegPreset::Pluck, "Pluck"),
    (MsegPreset::Wobble, "Wobble"),
    (MsegPreset::StepGate, "Gate"),
    (MsegPreset::Pump, "Pump"),
];

/// Common modulation targets presented when cycling target keys in the Mod Matrix.
const COMMON_MOD_TARGETS: &[&str] = &[
    "filter1_cutoff",
    "filter1_resonance",
    "filter1_morph",
    "filter1_drive",
    "filter2_cutoff",
    "filter2_resonance",
    "filter2_morph",
    "osc1_position",
    "osc1_warp",
    "osc1_spec_warp",
    "osc1_detune",
    "osc1_fine",
    "osc1_pan",
    "osc1_level",
    "osc2_position",
    "osc2_warp",
    "osc2_spec_warp",
    "osc2_level",
    "osc3_position",
    "osc3_warp",
    "osc3_level",
    "sub_level",
    "noise_level",
    "lfo1_rate",
    "lfo2_rate",
    "fx_dist_drive",
    "fx_dist_mix",
    "fx_dim_mix",
    "fx_phaser_center",
    "fx_phaser_mix",
    "fx_flanger_depth",
    "fx_chorus_mix",
    "fx_delay_mix",
    "fx_reverb_mix",
    "fx_ott_depth",
    "level",
];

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

/// Evaluates an [`MsegShape`] at normalised phase `phase` (`0..=1`) for UI curve painting.
pub(crate) fn eval_mseg_preview(shape: &MsegShape, phase: f32) -> f32 {
    if shape.points.is_empty() {
        return 0.0;
    }
    if shape.points.len() == 1 {
        return shape.points[0].y.clamp(0.0, 1.0);
    }
    let p = phase.clamp(0.0, 1.0);
    for pair in shape.points.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if p <= b.x || (b.x - a.x).abs() < 1e-6 {
            let span = (b.x - a.x).max(1e-6);
            let t = ((p - a.x) / span).clamp(0.0, 1.0);
            let shaped = shape_curve_preview(t, a.curve);
            return (a.y + (b.y - a.y) * shaped).clamp(0.0, 1.0);
        }
    }
    shape.points.last().map_or(0.0, |pt| pt.y.clamp(0.0, 1.0))
}

fn shape_curve_preview(t: f32, curve: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if curve.abs() < 1e-4 {
        return t;
    }
    let k = curve.clamp(-1.0, 1.0) * 6.0;
    let denom = k.exp() - 1.0;
    if denom.abs() < 1e-6 {
        t
    } else {
        ((k * t).exp() - 1.0) / denom
    }
}

/// Computes the static modulation depth bounds `(neg_depth, pos_depth)` and live audio-thread
/// modulation offset for `param_key`.
fn mod_summary(
    patch: &PrismPatch,
    frame: Option<&SynthFrame>,
    param_key: &str,
) -> (f32, f32, f32, usize) {
    let mut neg = 0.0f32;
    let mut pos = 0.0f32;
    let mut live = 0.0f32;
    let mut count = 0usize;
    let mut active_slot = 0usize;
    for route in &patch.modulations {
        let is_active = !route.bypass && route.amount.is_finite() && route.amount.abs() > 1e-6;
        if route.target == param_key && !route.bypass {
            count += 1;
            if route.bipolar {
                neg -= route.amount.abs();
                pos += route.amount.abs();
            } else if route.amount >= 0.0 {
                pos += route.amount;
            } else {
                neg += route.amount;
            }
            if is_active
                && let Some(f) = frame
                && active_slot < f.mod_outputs.len()
            {
                live += f.mod_outputs[active_slot];
            }
        }
        if is_active {
            active_slot += 1;
        }
    }
    (
        neg.clamp(-1.0, 0.0),
        pos.clamp(0.0, 1.0),
        live.clamp(-1.0, 1.0),
        count,
    )
}

/// Inserts or removes an MSEG node on canvas click / double-click.
pub(crate) fn edit_mseg_on_click(
    shape: &mut MsegShape,
    x: f32,
    y: f32,
    double_click: bool,
) -> bool {
    let x = x.clamp(0.0, 1.0);
    let y = y.clamp(0.0, 1.0);
    // Double-click near an interior node removes it.
    if double_click {
        if shape.points.len() <= 2 {
            return false;
        }
        let hit = shape
            .points
            .iter()
            .enumerate()
            .skip(1)
            .take(shape.points.len().saturating_sub(2))
            .min_by(|(_, a), (_, b)| {
                let da = (a.x - x).hypot(a.y - y);
                let db = (b.x - x).hypot(b.y - y);
                da.total_cmp(&db)
            })
            .filter(|(_, pt)| (pt.x - x).hypot(pt.y - y) < 0.09)
            .map(|(i, _)| i);
        if let Some(index) = hit {
            shape.points.remove(index);
            return true;
        }
        return false;
    }

    // Single click near an existing point moves its vertical value (and x if interior).
    if let Some((idx, _)) = shape
        .points
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            (a.x - x)
                .hypot(a.y - y)
                .total_cmp(&(b.x - x).hypot(b.y - y))
        })
        .filter(|(_, pt)| (pt.x - x).hypot(pt.y - y) < 0.06)
    {
        let last = shape.points.len() - 1;
        if idx > 0 && idx < last {
            let min_x = shape.points[idx - 1].x + 0.01;
            let max_x = shape.points[idx + 1].x - 0.01;
            shape.points[idx].x = x.clamp(min_x, max_x);
        }
        shape.points[idx].y = y;
        return true;
    }

    if shape.points.len() >= MAX_MSEG_POINTS {
        return false;
    }
    shape.points.push(MsegPoint::new(x, y, 0.0));
    shape.points.sort_by(|a, b| a.x.total_cmp(&b.x));
    true
}

impl AurisApp {
    /// Whether the currently open plugin window is editing a Prism synthesiser.
    pub(crate) fn is_prism_open(&self) -> Option<TrackId> {
        let subject = self.plugin_window?.subject;
        let PluginSubject::Instrument(track) = subject else {
            return None;
        };
        let (id, _) = self.resolve_plugin(subject)?;
        (id == PRISM_ID).then_some(track)
    }

    /// Stops watching Prism live telemetry when the plugin window closes or switches plugins.
    pub(crate) fn close_prism_view(&mut self) {
        if self.prism_view.track.take().is_some() {
            self.session.watch_synth_telemetry(None);
        }
        self.prism_view.frame = None;
        self.prism_view.armed_source = None;
        self.prism_view.dragging_source = None;
    }

    /// Polls the audio thread's lock-free `SynthMonitor` while the Prism window is open.
    pub(crate) fn poll_prism_view(&mut self) {
        let open = self.is_prism_open();
        if open != self.prism_view.track {
            self.prism_view.track = open;
            self.prism_view.frame = None;
            self.session.watch_synth_telemetry(open);
        }
        if let Some(track) = open {
            self.prism_view.frame = self.session.synth_telemetry(track);
        }
    }

    /// Binds a modulation source to `param_key` in `track`'s `PrismPatch` live without rebuild.
    fn bind_prism_modulation(&mut self, track: TrackId, source: ModSource, param_key: &str) {
        let mut patch = self.session.prism_patch(track);
        if let Some(existing) = patch
            .modulations
            .iter_mut()
            .find(|r| r.source == source && r.target == param_key)
        {
            existing.bypass = false;
            existing.amount = (existing.amount + 0.25).clamp(-1.0, 1.0);
        } else if patch.modulations.len() < MAX_MOD_ROUTES {
            patch
                .modulations
                .push(ModRoute::new(source, param_key.to_string(), 0.35));
        }
        let _ = self.session.set_prism_patch(track, &patch);
        self.prism_view.armed_source = None;
        self.prism_view.dragging_source = None;
    }

    /// Removes all modulation routes targeting `param_key` on `track`.
    fn clear_prism_modulation(&mut self, track: TrackId, param_key: &str) {
        let mut patch = self.session.prism_patch(track);
        let before = patch.modulations.len();
        patch.modulations.retain(|r| r.target != param_key);
        if patch.modulations.len() != before {
            let _ = self.session.set_prism_patch(track, &patch);
        }
    }

    /// Swaps two adjacent slots in Prism's internal FX rack order live.
    fn move_prism_fx(&mut self, track: TrackId, from: usize, to: usize) {
        if from >= FX_SLOT_COUNT || to >= FX_SLOT_COUNT || from == to {
            return;
        }
        let mut patch = self.session.prism_patch(track);
        patch.fx_order.swap(from, to);
        if self.session.set_prism_patch(track, &patch).is_ok() {
            self.prism_view.selected_fx_pos = to;
        }
    }

    /// Renders the complete Prism synthesiser editor body inside the plugin window.
    pub(crate) fn render_prism_editor(
        &mut self,
        track: TrackId,
        host_window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.prism_view.track != Some(track) {
            self.prism_view.track = Some(track);
            self.session.watch_synth_telemetry(Some(track));
        }
        let descriptors = self.session.instrument_controls(track);
        let by_key: HashMap<String, ParamDescriptor> = descriptors
            .iter()
            .map(|d| (d.key.to_string(), d.clone()))
            .collect();
        let patch = self.session.prism_patch(track);
        let frame = self.prism_view.frame;
        let theme = self.theme.clone();
        let wide = host_window.viewport_size().width >= host_window.rem_size() * 62.;

        let header = self.prism_top_bar(track, &by_key, frame.as_ref(), &theme, cx);

        let content = match self.prism_view.tab {
            PrismTab::Main => {
                self.prism_main_tab(track, &by_key, &patch, frame.as_ref(), wide, &theme, cx)
            }
            PrismTab::Matrix => {
                self.prism_matrix_tab(track, &by_key, &patch, frame.as_ref(), &theme, cx)
            }
            PrismTab::Effects => {
                self.prism_effects_tab(track, &by_key, &patch, frame.as_ref(), &theme, cx)
            }
            PrismTab::Wavetable => self.prism_wavetable_tab(track, &by_key, &patch, &theme, cx),
        };

        div()
            .id("prism-editor")
            .debug_selector(|| "prism-editor".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(theme.surface)
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.prism_view.dragging_source.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .child(header)
            .child(
                div()
                    .id("prism-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_2()
                    .child(content),
            )
            .into_any_element()
    }

    /// Top tab bar, global voice controls, preset toggle, and mini live output oscilloscope.
    fn prism_top_bar(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        frame: Option<&SynthFrame>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tabs = [
            (PrismTab::Main, Key::PrismTabMain, "prism-tab-main"),
            (PrismTab::Matrix, Key::PrismTabMatrix, "prism-tab-matrix"),
            (PrismTab::Effects, Key::PrismTabEffects, "prism-tab-effects"),
            (
                PrismTab::Wavetable,
                Key::PrismTabWavetable,
                "prism-tab-wavetable",
            ),
        ];
        let active_voices = frame.map_or(0, |f| f.active_voices);
        let armed = self
            .prism_view
            .armed_source
            .or(self.prism_view.dragging_source);

        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .px_2()
            .py_1p5()
            .bg(theme.surface_raised)
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .children(tabs.into_iter().map(|(tab, key, id)| {
                        let selected = self.prism_view.tab == tab;
                        button(
                            id,
                            self.t(key),
                            if selected {
                                ButtonStyle::Primary
                            } else {
                                ButtonStyle::Ghost
                            },
                            selected,
                            theme.accent,
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                this.prism_view.tab = tab;
                                cx.notify();
                            }),
                        )
                        .debug_selector(move || id.into())
                    }))
                    .child(
                        menu_picker(
                            "prism-presets",
                            div()
                                .flex()
                                .items_center()
                                .h_full()
                                .truncate()
                                .child(self.prism_active_preset_label(track)),
                            theme,
                            Self::opens_menu(cx, move |this, at| this.prism_preset_menu(at, track)),
                        )
                        .min_w(px(176.0))
                        .max_w(px(240.0)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(armed.map(|src| {
                        Badge::new(format!(
                            "{} · {}",
                            src.short_label(),
                            self.t(Key::PrismModArmed)
                        ))
                        .into_any_element()
                    }))
                    .child(Badge::new(format!("{active_voices}v")))
                    .children(self.prism_compact_choice(track, by_key, "voice_mode", theme, cx))
                    .children(self.prism_mini_scope(frame, theme))
                    .children(self.prism_knob_by_key(
                        track,
                        by_key,
                        "level",
                        &self.session.prism_patch(track),
                        frame,
                        theme,
                        cx,
                    )),
            )
            .into_any_element()
    }

    /// Returns the localized name of the currently active Prism preset, or the generic label if edited.
    fn prism_active_preset_label(&self, track: TrackId) -> String {
        if let Some(family) = factory_sound_families()
            .iter()
            .find(|f| f.instrument_id == PRISM_ID)
            && let Some(preset) = family
                .presets
                .iter()
                .find(|p| self.session.sound_is_applied(track, p))
        {
            return audio::plugin_name(&preset.name, self.language).to_string();
        }
        if let Some(user_preset) = self
            .sounds
            .entries()
            .iter()
            .filter(|p| p.instrument_id == PRISM_ID)
            .find(|p| self.session.sound_is_applied(track, p))
        {
            return user_preset.name.clone();
        }
        self.t(Key::PrismPresets).to_string()
    }

    /// Builds the dropdown menu listing all factory and user-saved Prism presets.
    fn prism_preset_menu(&self, at: Point<Pixels>, track: TrackId) -> ContextMenu {
        let mut menu = ContextMenu::new(at, self.t(Key::PrismPresets));
        if let Some(family) = factory_sound_families()
            .iter()
            .find(|f| f.instrument_id == PRISM_ID)
        {
            for preset in &family.presets {
                let label = audio::plugin_name(&preset.name, self.language).to_string();
                let checked = self.session.sound_is_applied(track, preset);
                menu = menu.toggle(
                    label,
                    MenuCommand::ApplySoundPreset {
                        track,
                        sound: Arc::new(preset.clone()),
                    },
                    checked,
                );
            }
        }
        let user_presets: Vec<&SoundPreset> = self
            .sounds
            .entries()
            .iter()
            .filter(|p| p.instrument_id == PRISM_ID)
            .collect();
        if !user_presets.is_empty() {
            menu = menu.separator();
            for preset in user_presets {
                let checked = self.session.sound_is_applied(track, preset);
                menu = menu.toggle(
                    preset.name.clone(),
                    MenuCommand::ApplySoundPreset {
                        track,
                        sound: Arc::new(preset.clone()),
                    },
                    checked,
                );
            }
        }
        menu
    }

    /// Small live oscilloscope displaying the audio thread's latest `SynthFrame::wave_preview`.
    fn prism_mini_scope(&self, frame: Option<&SynthFrame>, theme: &Theme) -> Option<AnyElement> {
        let samples: Vec<f32> = frame
            .map(|f| f.wave_preview.to_vec())
            .unwrap_or_else(|| vec![0.0; 32]);
        let stroke = theme.accent;
        let bg = theme.surface;
        let border = theme.border;
        Some(
            div()
                .w(px(92.0))
                .h(px(30.0))
                .rounded_sm()
                .bg(bg)
                .border_1()
                .border_color(border)
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let n = samples.len().max(2);
                            let mid = bounds.origin.y + bounds.size.height * 0.5;
                            let amp = bounds.size.height * 0.42;
                            let pts: Vec<Point<Pixels>> = samples
                                .iter()
                                .enumerate()
                                .map(|(i, &s)| {
                                    let x = bounds.origin.x
                                        + bounds.size.width * (i as f32 / (n - 1) as f32);
                                    let y = mid - amp * s.clamp(-1.0, 1.0);
                                    point(x, y)
                                })
                                .collect();
                            polyline(window, &pts, px(1.5), stroke);
                        },
                    )
                    .size_full(),
                )
                .into_any_element(),
        )
    }

    /// Main Synth Face: 3 Oscillators, Sub & Noise, Dual Filters, and Persistent Modulation Dock.
    #[allow(clippy::too_many_arguments)]
    fn prism_main_tab(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        patch: &PrismPatch,
        frame: Option<&SynthFrame>,
        wide: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            // Row 1: 3 Wavetable Oscillators
            .child(
                div()
                    .flex()
                    .when(!wide, |el| el.flex_col())
                    .gap_2()
                    .children((0..SYNTH_OSC_COUNT).map(|osc| {
                        self.prism_osc_card(track, osc, by_key, patch, frame, theme, cx)
                    })),
            )
            // Row 2: Sub + Noise + Dual Multi-Mode Filters
            .child(
                div()
                    .flex()
                    .when(!wide, |el| el.flex_col())
                    .gap_2()
                    .child(self.prism_sub_noise_card(track, by_key, patch, frame, theme, cx))
                    .child(self.prism_filter_card(track, 0, by_key, patch, frame, theme, cx))
                    .child(self.prism_filter_card(track, 1, by_key, patch, frame, theme, cx)),
            )
            // Row 3: Persistent Modulation Dock (Sources/Macros + Envelopes + MSEG LFOs)
            .child(self.prism_mod_dock(track, by_key, patch, frame, wide, theme, cx))
            .into_any_element()
    }

    /// One Oscillator card (OSC 1–3) with live waveform canvas, unison, and Dual Warp controls.
    #[allow(clippy::too_many_arguments)]
    fn prism_osc_card(
        &self,
        track: TrackId,
        osc: usize,
        by_key: &HashMap<String, ParamDescriptor>,
        patch: &PrismPatch,
        frame: Option<&SynthFrame>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = |suffix: &str| format!("osc{}_{suffix}", osc + 1);
        let enabled = self.prism_val(track, by_key, &p("enable")) >= 0.5;
        let table_idx = self.prism_val(track, by_key, &p("table")).round().max(0.0) as usize;
        let base_pos = self.prism_val(track, by_key, &p("position"));
        let display_pos = frame
            .filter(|f| f.active_voices > 0)
            .map_or(base_pos, |f| f.osc_position[osc]);
        let custom_table = patch.custom_tables[osc].as_ref();
        let cycle = sample_cycle_preview(table_idx, display_pos, custom_table, 96);

        let wave_color = if enabled {
            theme.accent
        } else {
            theme.text_muted
        };
        let fill_color = Hsla {
            a: 0.16,
            ..wave_color
        };

        Card::new()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Label::new(format!("{} {}", self.t(Key::PrismOscillator), osc + 1))
                                    .size(TextSize::Small),
                            )
                            .children(self.prism_toggle_chip(
                                track,
                                by_key,
                                &p("enable"),
                                theme,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .children(
                                custom_table.map(|c| {
                                    Badge::new(format!("WAV: {}", c.name)).into_any_element()
                                }),
                            )
                            .children(self.prism_compact_choice(
                                track,
                                by_key,
                                &p("table"),
                                theme,
                                cx,
                            )),
                    ),
            )
            // Live Wavetable Cycle Canvas
            .child(
                div()
                    .h(px(64.0))
                    .w_full()
                    .rounded_sm()
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, _| {
                                let n = cycle.len().max(2);
                                let mid = bounds.origin.y + bounds.size.height * 0.5;
                                let amp = bounds.size.height * 0.42;
                                let pts: Vec<Point<Pixels>> = cycle
                                    .iter()
                                    .enumerate()
                                    .map(|(i, &s)| {
                                        let x = bounds.origin.x
                                            + bounds.size.width * (i as f32 / (n - 1) as f32);
                                        let y = mid - amp * s.clamp(-1.0, 1.0);
                                        point(x, y)
                                    })
                                    .collect();
                                area_under(window, &pts, mid, fill_color);
                                polyline(window, &pts, px(1.6), wave_color);
                            },
                        )
                        .size_full(),
                    ),
            )
            // Core Oscillator Knobs
            .child(
                div().flex().flex_wrap().gap_1().children(
                    [
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &p("position"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                        self.prism_knob_by_key(track, by_key, &p("level"), patch, frame, theme, cx),
                        self.prism_knob_by_key(track, by_key, &p("pan"), patch, frame, theme, cx),
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &p("unison"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &p("detune"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                        self.prism_knob_by_key(track, by_key, &p("blend"), patch, frame, theme, cx),
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &p("octave"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                        self.prism_knob_by_key(track, by_key, &p("fine"), patch, frame, theme, cx),
                    ]
                    .into_iter()
                    .flatten(),
                ),
            )
            // Dual Warp Row (Time Warp + Spectral FFT Warp)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .pt_1()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(
                        Label::new(self.t(Key::PrismTimeWarp))
                            .size(TextSize::XSmall)
                            .color(TextColor::Muted),
                    )
                    .children(self.prism_compact_choice(track, by_key, &p("warp_mode"), theme, cx))
                    .children(self.prism_knob_by_key(
                        track,
                        by_key,
                        &p("warp"),
                        patch,
                        frame,
                        theme,
                        cx,
                    ))
                    .child(
                        Label::new(self.t(Key::PrismSpectralWarp))
                            .size(TextSize::XSmall)
                            .color(TextColor::Muted),
                    )
                    .children(self.prism_compact_choice(track, by_key, &p("spec_mode"), theme, cx))
                    .children(self.prism_knob_by_key(
                        track,
                        by_key,
                        &p("spec_warp"),
                        patch,
                        frame,
                        theme,
                        cx,
                    ))
                    .children(self.prism_compact_choice(track, by_key, &p("stack"), theme, cx)),
            )
            .into_any_element()
    }

    /// Compact Sub Oscillator & Noise Generator card.
    fn prism_sub_noise_card(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        patch: &PrismPatch,
        frame: Option<&SynthFrame>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Card::new()
            .w(px(230.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(Label::new(self.t(Key::PrismSubOsc)).size(TextSize::Small))
                    .children(self.prism_toggle_chip(track, by_key, "sub_enable", theme, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .children(self.prism_compact_choice(track, by_key, "sub_shape", theme, cx))
                    .children(self.prism_toggle_chip(track, by_key, "sub_direct", theme, cx))
                    .children(self.prism_knob_by_key(
                        track,
                        by_key,
                        "sub_octave",
                        patch,
                        frame,
                        theme,
                        cx,
                    ))
                    .children(self.prism_knob_by_key(
                        track,
                        by_key,
                        "sub_level",
                        patch,
                        frame,
                        theme,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt_1()
                    .border_t_1()
                    .border_color(theme.border)
                    .child(Label::new(self.t(Key::PrismNoiseOsc)).size(TextSize::Small))
                    .children(self.prism_toggle_chip(track, by_key, "noise_enable", theme, cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .children(self.prism_compact_choice(track, by_key, "noise_type", theme, cx))
                    .children(self.prism_knob_by_key(
                        track,
                        by_key,
                        "noise_pitch",
                        patch,
                        frame,
                        theme,
                        cx,
                    ))
                    .children(self.prism_knob_by_key(
                        track,
                        by_key,
                        "noise_level",
                        patch,
                        frame,
                        theme,
                        cx,
                    )),
            )
            .into_any_element()
    }

    /// Filter 1 or Filter 2 card with live frequency response plot and multi-mode controls.
    #[allow(clippy::too_many_arguments)]
    fn prism_filter_card(
        &self,
        track: TrackId,
        filter_idx: usize,
        by_key: &HashMap<String, ParamDescriptor>,
        patch: &PrismPatch,
        frame: Option<&SynthFrame>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let f = |suffix: &str| format!("filter{}_{suffix}", filter_idx + 1);
        let enabled = self.prism_val(track, by_key, &f("enable")) >= 0.5;
        let cutoff = frame.filter(|fr| fr.active_voices > 0).map_or_else(
            || self.prism_val(track, by_key, &f("cutoff")),
            |fr| fr.filter_cutoff_hz[filter_idx],
        );
        let res = self.prism_val(track, by_key, &f("resonance"));
        let morph = self.prism_val(track, by_key, &f("morph"));
        let curve_color = if enabled {
            theme.accent
        } else {
            theme.text_muted
        };
        let fill_color = Hsla {
            a: 0.14,
            ..curve_color
        };

        Card::new()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                Label::new(format!(
                                    "{} {}",
                                    self.t(Key::PrismFilter),
                                    filter_idx + 1
                                ))
                                .size(TextSize::Small),
                            )
                            .children(self.prism_toggle_chip(
                                track,
                                by_key,
                                &f("enable"),
                                theme,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .children(self.prism_compact_choice(
                                track,
                                by_key,
                                &f("model"),
                                theme,
                                cx,
                            ))
                            .children(self.prism_compact_choice(
                                track,
                                by_key,
                                &f("slope"),
                                theme,
                                cx,
                            ))
                            .children(
                                (filter_idx == 1)
                                    .then(|| {
                                        self.prism_compact_choice(
                                            track,
                                            by_key,
                                            "filter_routing",
                                            theme,
                                            cx,
                                        )
                                    })
                                    .flatten(),
                            ),
                    ),
            )
            // Live Filter Response Curve
            .child(
                div()
                    .h(px(52.0))
                    .w_full()
                    .rounded_sm()
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, _| {
                                let n = 64usize;
                                let fc_norm = ((cutoff.clamp(20.0, 20_000.0) / 20.0).ln()
                                    / 1_000.0f32.ln())
                                .clamp(0.0, 1.0);
                                let q = 0.6 + res.clamp(0.0, 1.0) * 6.0;
                                let pts: Vec<Point<Pixels>> = (0..n)
                                    .map(|i| {
                                        let u = i as f32 / (n - 1) as f32;
                                        let ratio = (2.0f32).powf((u - fc_norm) * 10.0);
                                        let denom = ((1.0 - ratio * ratio).powi(2)
                                            + (ratio / q).powi(2))
                                        .sqrt()
                                        .max(0.08);
                                        let lp = 1.0 / denom;
                                        let bp = (ratio / q) / denom;
                                        let hp = (ratio * ratio) / denom;
                                        let m = morph.clamp(0.0, 1.0);
                                        let gain = if m < 0.5 {
                                            lp * (1.0 - 2.0 * m) + bp * (2.0 * m)
                                        } else {
                                            bp * (2.0 - 2.0 * m) + hp * (2.0 * m - 1.0)
                                        };
                                        let y_norm = (0.5 + 0.35 * (gain.max(1e-3).log10()))
                                            .clamp(0.04, 0.96);
                                        let x = bounds.origin.x + bounds.size.width * u;
                                        let y =
                                            bounds.origin.y + bounds.size.height * (1.0 - y_norm);
                                        point(x, y)
                                    })
                                    .collect();
                                area_under(window, &pts, bounds.bottom(), fill_color);
                                polyline(window, &pts, px(1.6), curve_color);
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(
                div().flex().flex_wrap().gap_1().children(
                    [
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &f("cutoff"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &f("resonance"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                        self.prism_knob_by_key(track, by_key, &f("morph"), patch, frame, theme, cx),
                        self.prism_knob_by_key(track, by_key, &f("drive"), patch, frame, theme, cx),
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &f("key_track"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                        self.prism_knob_by_key(track, by_key, &f("mix"), patch, frame, theme, cx),
                    ]
                    .into_iter()
                    .flatten(),
                ),
            )
            .into_any_element()
    }

    /// Persistent bottom modulation dock: Macros/Source chips + Envelopes + Drawable MSEG LFOs.
    #[allow(clippy::too_many_arguments)]
    fn prism_mod_dock(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        patch: &PrismPatch,
        frame: Option<&SynthFrame>,
        wide: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .when(!wide, |el| el.flex_col())
            .gap_2()
            .child(self.prism_macros_sources_card(track, by_key, patch, frame, theme, cx))
            .child(self.prism_env_card(track, by_key, patch, frame, theme, cx))
            .child(self.prism_lfo_card(track, by_key, patch, frame, theme, cx))
            .into_any_element()
    }

    /// Left dock panel: 4 Macro knobs + 19 draggable/armable modulation source chips.
    fn prism_macros_sources_card(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        patch: &PrismPatch,
        frame: Option<&SynthFrame>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let armed = self
            .prism_view
            .armed_source
            .or(self.prism_view.dragging_source);
        Card::new()
            .w(px(285.0))
            .flex_shrink_0()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .child(SectionHeader::new(self.t(Key::PrismMacros)))
            .child(
                div().flex().flex_wrap().gap_1().children(
                    [
                        self.prism_knob_by_key(track, by_key, "macro_1", patch, frame, theme, cx),
                        self.prism_knob_by_key(track, by_key, "macro_2", patch, frame, theme, cx),
                        self.prism_knob_by_key(track, by_key, "macro_3", patch, frame, theme, cx),
                        self.prism_knob_by_key(track, by_key, "macro_4", patch, frame, theme, cx),
                    ]
                    .into_iter()
                    .flatten(),
                ),
            )
            .child(
                Label::new(self.t(Key::PrismModDragHint))
                    .size(TextSize::XSmall)
                    .color(TextColor::Muted),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(ModSource::ALL.into_iter().map(|src| {
                        let is_armed = armed == Some(src);
                        let id = SharedString::from(format!("prism-mod-src-{}", src.index()));
                        let sel = format!("prism-mod-src-{}", src.index());
                        div()
                            .id(id)
                            .debug_selector(move || sel.clone())
                            .px_1p5()
                            .py_0p5()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if is_armed {
                                theme.accent
                            } else {
                                theme.surface
                            })
                            .text_color(if is_armed { theme.surface } else { theme.text })
                            .border_1()
                            .border_color(if is_armed { theme.accent } else { theme.border })
                            .child(src.short_label())
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.prism_view.dragging_source = Some(src);
                                    this.prism_view.armed_source =
                                        if this.prism_view.armed_source == Some(src) {
                                            None
                                        } else {
                                            Some(src)
                                        };
                                    cx.notify();
                                }),
                            )
                    })),
            )
            .into_any_element()
    }

    /// Center dock panel: 3 curved AHDSR envelopes with live curve preview.
    fn prism_env_card(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        patch: &PrismPatch,
        frame: Option<&SynthFrame>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let env = self.prism_view.selected_env.min(SYNTH_ENV_COUNT - 1);
        let e = |suffix: &str| format!("env{}_{suffix}", env + 1);
        let attack = self.prism_val(track, by_key, &e("attack"));
        let hold = self.prism_val(track, by_key, &e("hold"));
        let decay = self.prism_val(track, by_key, &e("decay"));
        let sustain = self.prism_val(track, by_key, &e("sustain"));
        let release = self.prism_val(track, by_key, &e("release"));
        let attack_curve = self.prism_val(track, by_key, &e("attack_curve"));
        let decay_curve = self.prism_val(track, by_key, &e("decay_curve"));
        let live_lvl = frame.map_or(0.0, |f| f.env_level[env]);
        let stroke = theme.accent;
        let fill_c = Hsla { a: 0.16, ..stroke };

        Card::new()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(SectionHeader::new(self.t(Key::PrismEnvelopes)))
                    .child(div().flex().gap_1().children((0..SYNTH_ENV_COUNT).map(|i| {
                        let id = SharedString::from(format!("prism-env-tab-{i}"));
                        button(
                            id,
                            format!("ENV {}", i + 1),
                            if i == env {
                                ButtonStyle::Primary
                            } else {
                                ButtonStyle::Ghost
                            },
                            i == env,
                            theme.accent,
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                this.prism_view.selected_env = i;
                                cx.notify();
                            }),
                        )
                    }))),
            )
            // AHDSR Curve Canvas
            .child(
                div()
                    .h(px(72.0))
                    .w_full()
                    .rounded_sm()
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, _| {
                                let norm = |t: f32| (t.max(0.0) / 10.0).clamp(0.0, 1.0).cbrt();
                                let xa = 0.22 * norm(attack);
                                let xh = xa + 0.12 * norm(hold);
                                let xd = xh + 0.26 * norm(decay);
                                let xs = xd + 0.18;
                                let xr = (xs + 0.22 * norm(release)).min(1.0);
                                let s = sustain.clamp(0.0, 1.0);
                                let to_pt = |ux: f32, uy: f32| {
                                    point(
                                        bounds.origin.x + bounds.size.width * ux,
                                        bounds.origin.y
                                            + bounds.size.height * (1.0 - uy * 0.88 - 0.06),
                                    )
                                };
                                let mut pts = Vec::with_capacity(48);
                                for step in 0..=12 {
                                    let t = step as f32 / 12.0;
                                    pts.push(to_pt(t * xa, shape_curve_preview(t, attack_curve)));
                                }
                                pts.push(to_pt(xh, 1.0));
                                for step in 1..=12 {
                                    let t = step as f32 / 12.0;
                                    let y = 1.0 + (s - 1.0) * shape_curve_preview(t, decay_curve);
                                    pts.push(to_pt(xh + t * (xd - xh), y));
                                }
                                pts.push(to_pt(xs, s));
                                for step in 1..=12 {
                                    let t = step as f32 / 12.0;
                                    let y = s * (1.0 - shape_curve_preview(t, decay_curve));
                                    pts.push(to_pt(xs + t * (xr - xs), y));
                                }
                                area_under(window, &pts, bounds.bottom(), fill_c);
                                polyline(window, &pts, px(1.6), stroke);
                                if live_lvl > 1e-3 {
                                    let y = bounds.origin.y
                                        + bounds.size.height
                                            * (1.0 - live_lvl.clamp(0.0, 1.0) * 0.88 - 0.06);
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(bounds.origin.x + px(4.0), y - px(3.0)),
                                            size(px(6.0), px(6.0)),
                                        ),
                                        stroke,
                                    ));
                                }
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(
                div().flex().flex_wrap().gap_1().children(
                    [
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &e("attack"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                        self.prism_knob_by_key(track, by_key, &e("hold"), patch, frame, theme, cx),
                        self.prism_knob_by_key(track, by_key, &e("decay"), patch, frame, theme, cx),
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &e("sustain"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &e("release"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &e("attack_curve"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                        self.prism_knob_by_key(
                            track,
                            by_key,
                            &e("decay_curve"),
                            patch,
                            frame,
                            theme,
                            cx,
                        ),
                    ]
                    .into_iter()
                    .flatten(),
                ),
            )
            .into_any_element()
    }

    /// Right dock panel: 4 drawable MSEG LFOs with interactive curve canvas and preset chips.
    fn prism_lfo_card(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        patch: &PrismPatch,
        frame: Option<&SynthFrame>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let lfo = self.prism_view.selected_lfo.min(SYNTH_LFO_COUNT - 1);
        let l = |suffix: &str| format!("lfo{}_{suffix}", lfo + 1);
        let shape = patch.lfo_shapes[lfo].clone();
        let live_phase = frame.map_or(0.0, |f| f.lfo_phase[lfo]);
        let live_val = frame.map_or(0.0, |f| f.lfo_value[lfo]);
        let has_voices = frame.is_some_and(|f| f.active_voices > 0);
        let stroke = theme.accent;
        let fill_c = Hsla { a: 0.16, ..stroke };
        let node_color = theme.text;
        let bounds_cell = Rc::clone(&self.prism_view.mseg_bounds);

        Card::new()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1p5()
            .p_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(SectionHeader::new(self.t(Key::PrismLfos)))
                    .child(div().flex().gap_1().children((0..SYNTH_LFO_COUNT).map(|i| {
                        let id = SharedString::from(format!("prism-lfo-tab-{i}"));
                        button(
                            id,
                            format!("LFO {}", i + 1),
                            if i == lfo {
                                ButtonStyle::Primary
                            } else {
                                ButtonStyle::Ghost
                            },
                            i == lfo,
                            theme.accent,
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                this.prism_view.selected_lfo = i;
                                cx.notify();
                            }),
                        )
                    }))),
            )
            // Interactive Drawable MSEG Canvas
            .child(
                div()
                    .id("prism-mseg-canvas")
                    .debug_selector(|| "prism-mseg-canvas".into())
                    .h(px(82.0))
                    .w_full()
                    .rounded_sm()
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .cursor_crosshair()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            let Some(bounds) = this.prism_view.mseg_bounds.get() else {
                                return;
                            };
                            let (ux, uy) = unit_of(bounds, event.position);
                            let mut next = this.session.prism_patch(track);
                            if edit_mseg_on_click(
                                &mut next.lfo_shapes[lfo],
                                ux,
                                uy,
                                event.click_count >= 2,
                            ) {
                                let _ = this.session.set_prism_patch(track, &next);
                                cx.notify();
                            }
                        }),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                bounds_cell.set(Some(bounds));
                            },
                            move |bounds, (), window, _| {
                                let n = 80usize;
                                let pts: Vec<Point<Pixels>> = (0..n)
                                    .map(|i| {
                                        let u = i as f32 / (n - 1) as f32;
                                        let v = eval_mseg_preview(&shape, u);
                                        point(
                                            bounds.origin.x + bounds.size.width * u,
                                            bounds.origin.y
                                                + bounds.size.height * (1.0 - v * 0.88 - 0.06),
                                        )
                                    })
                                    .collect();
                                area_under(window, &pts, bounds.bottom(), fill_c);
                                polyline(window, &pts, px(1.6), stroke);
                                for pt in &shape.points {
                                    let cx_pt = bounds.origin.x + bounds.size.width * pt.x;
                                    let cy_pt = bounds.origin.y
                                        + bounds.size.height * (1.0 - pt.y * 0.88 - 0.06);
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(cx_pt - px(3.0), cy_pt - px(3.0)),
                                            size(px(6.0), px(6.0)),
                                        ),
                                        node_color,
                                    ));
                                }
                                if has_voices {
                                    let px_live = bounds.origin.x
                                        + bounds.size.width * live_phase.clamp(0.0, 1.0);
                                    let py_live = bounds.origin.y
                                        + bounds.size.height
                                            * (1.0 - live_val.clamp(0.0, 1.0) * 0.88 - 0.06);
                                    window.paint_quad(fill(
                                        Bounds::new(
                                            point(px_live - px(3.5), py_live - px(3.5)),
                                            size(px(7.0), px(7.0)),
                                        ),
                                        stroke,
                                    ));
                                }
                            },
                        )
                        .size_full(),
                    ),
            )
            // MSEG Presets row
            .child(
                div().flex().flex_wrap().gap_1().children(
                    MSEG_PRESETS
                        .into_iter()
                        .enumerate()
                        .map(|(pi, (preset, label))| {
                            let id = SharedString::from(format!("prism-lfo-preset-{pi}"));
                            let sel = format!("prism-lfo-preset-{pi}");
                            button(
                                id,
                                label,
                                ButtonStyle::Ghost,
                                false,
                                theme.accent_soft,
                                theme,
                                cx.listener(move |this, _, _, cx| {
                                    let mut next = this.session.prism_patch(track);
                                    next.lfo_shapes[lfo] = MsegShape::preset(preset);
                                    let _ = this.session.set_prism_patch(track, &next);
                                    cx.notify();
                                }),
                            )
                            .debug_selector(move || sel.clone())
                        }),
                ),
            )
            .child(
                Label::new(self.t(Key::PrismMsegHint))
                    .size(TextSize::XSmall)
                    .color(TextColor::Muted),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .children(self.prism_knob_by_key(
                        track,
                        by_key,
                        &l("rate"),
                        patch,
                        frame,
                        theme,
                        cx,
                    ))
                    .children(self.prism_compact_choice(track, by_key, &l("sync"), theme, cx))
                    .children(self.prism_compact_choice(track, by_key, &l("mode"), theme, cx))
                    .children(self.prism_knob_by_key(
                        track,
                        by_key,
                        &l("smooth"),
                        patch,
                        frame,
                        theme,
                        cx,
                    )),
            )
            .into_any_element()
    }

    /// Tab 2: Full 32-slot Modulation Matrix table.
    fn prism_matrix_tab(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        patch: &PrismPatch,
        frame: Option<&SynthFrame>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let can_add = patch.modulations.len() < MAX_MOD_ROUTES;
        Card::new()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(SectionHeader::new(format!(
                        "{} ({}/{MAX_MOD_ROUTES})",
                        self.t(Key::PrismTabMatrix),
                        patch.modulations.len()
                    )))
                    .child(
                        button(
                            "prism-mod-add",
                            self.t(Key::PrismModAddRoute),
                            ButtonStyle::Primary,
                            false,
                            theme.accent,
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                if !can_add {
                                    return;
                                }
                                let mut next = this.session.prism_patch(track);
                                if next.modulations.len() < MAX_MOD_ROUTES {
                                    next.modulations.push(ModRoute::new(
                                        ModSource::Lfo1,
                                        "filter1_cutoff",
                                        0.35,
                                    ));
                                    let _ = this.session.set_prism_patch(track, &next);
                                }
                                cx.notify();
                            }),
                        )
                        .debug_selector(|| "prism-mod-add".into()),
                    ),
            )
            .when(patch.modulations.is_empty(), |el| {
                el.child(
                    Label::new(self.t(Key::PrismModEmpty))
                        .size(TextSize::Small)
                        .color(TextColor::Muted),
                )
            })
            .children(patch.modulations.iter().enumerate().map(|(idx, route)| {
                let target_label = by_key
                    .get(&route.target)
                    .map(|d| self.param_label(&d.name))
                    .unwrap_or_else(|| route.target.clone());
                let live_out: f32 = frame
                    .and_then(|f| f.mod_outputs.get(idx).copied())
                    .unwrap_or(0.0);
                let bipolar = route.bipolar;
                let bypass = route.bypass;
                let amt_pct = (route.amount * 100.0).round() as i32;
                let aux_text = route
                    .aux_source
                    .map(|s| s.short_label().to_string())
                    .unwrap_or_else(|| self.t(Key::PrismModNone).to_string());

                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .p_1p5()
                    .rounded_sm()
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .child(Badge::new(format!("#{}", idx + 1)))
                    // Source cycle button
                    .child(
                        button(
                            SharedString::from(format!("prism-mod-src-row-{idx}")),
                            route.source.label(),
                            ButtonStyle::Normal,
                            false,
                            theme.accent_soft,
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                let mut next = this.session.prism_patch(track);
                                if let Some(r) = next.modulations.get_mut(idx) {
                                    let cur = r.source.index();
                                    r.source = ModSource::ALL[(cur + 1) % ModSource::COUNT];
                                    let _ = this.session.set_prism_patch(track, &next);
                                }
                                cx.notify();
                            }),
                        )
                        .debug_selector(move || format!("prism-mod-src-row-{idx}")),
                    )
                    .child(
                        Label::new("→")
                            .size(TextSize::XSmall)
                            .color(TextColor::Muted),
                    )
                    // Target cycle button
                    .child(
                        button(
                            SharedString::from(format!("prism-mod-tgt-row-{idx}")),
                            target_label,
                            ButtonStyle::Normal,
                            false,
                            theme.accent_soft,
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                let mut next = this.session.prism_patch(track);
                                if let Some(r) = next.modulations.get_mut(idx) {
                                    let pos = COMMON_MOD_TARGETS
                                        .iter()
                                        .position(|&k| k == r.target)
                                        .unwrap_or(0);
                                    r.target = COMMON_MOD_TARGETS
                                        [(pos + 1) % COMMON_MOD_TARGETS.len()]
                                    .to_string();
                                    let _ = this.session.set_prism_patch(track, &next);
                                }
                                cx.notify();
                            }),
                        )
                        .debug_selector(move || format!("prism-mod-tgt-row-{idx}")),
                    )
                    // Depth - / value / +
                    .child(button(
                        SharedString::from(format!("prism-mod-dec-{idx}")),
                        "−",
                        ButtonStyle::Ghost,
                        false,
                        theme.accent_soft,
                        theme,
                        cx.listener(move |this, _, _, cx| {
                            let mut next = this.session.prism_patch(track);
                            if let Some(r) = next.modulations.get_mut(idx) {
                                r.amount = (r.amount - 0.1).clamp(-1.0, 1.0);
                                let _ = this.session.set_prism_patch(track, &next);
                            }
                            cx.notify();
                        }),
                    ))
                    .child(
                        div()
                            .w(px(52.0))
                            .text_xs()
                            .text_color(theme.text)
                            .child(format!("{amt_pct:+}%")),
                    )
                    .child(button(
                        SharedString::from(format!("prism-mod-inc-{idx}")),
                        "+",
                        ButtonStyle::Ghost,
                        false,
                        theme.accent_soft,
                        theme,
                        cx.listener(move |this, _, _, cx| {
                            let mut next = this.session.prism_patch(track);
                            if let Some(r) = next.modulations.get_mut(idx) {
                                r.amount = (r.amount + 0.1).clamp(-1.0, 1.0);
                                let _ = this.session.set_prism_patch(track, &next);
                            }
                            cx.notify();
                        }),
                    ))
                    // Bipolar toggle
                    .child(button(
                        SharedString::from(format!("prism-mod-bi-{idx}")),
                        self.t(if bipolar {
                            Key::PrismModBipolar
                        } else {
                            Key::PrismModUnipolar
                        }),
                        ButtonStyle::Normal,
                        bipolar,
                        theme.accent_soft,
                        theme,
                        cx.listener(move |this, _, _, cx| {
                            let mut next = this.session.prism_patch(track);
                            if let Some(r) = next.modulations.get_mut(idx) {
                                r.bipolar = !r.bipolar;
                                let _ = this.session.set_prism_patch(track, &next);
                            }
                            cx.notify();
                        }),
                    ))
                    // Aux source cycle
                    .child(button(
                        SharedString::from(format!("prism-mod-aux-{idx}")),
                        format!("{}: {aux_text}", self.t(Key::PrismModAux)),
                        ButtonStyle::Ghost,
                        route.aux_source.is_some(),
                        theme.accent_soft,
                        theme,
                        cx.listener(move |this, _, _, cx| {
                            let mut next = this.session.prism_patch(track);
                            if let Some(r) = next.modulations.get_mut(idx) {
                                r.aux_source = match r.aux_source {
                                    None => Some(ModSource::ModWheel),
                                    Some(ModSource::ModWheel) => Some(ModSource::Macro1),
                                    Some(ModSource::Macro1) => Some(ModSource::Velocity),
                                    Some(ModSource::Velocity) => Some(ModSource::Expression),
                                    _ => None,
                                };
                                let _ = this.session.set_prism_patch(track, &next);
                            }
                            cx.notify();
                        }),
                    ))
                    // Live meter pill
                    .child(
                        div()
                            .w(px(46.0))
                            .h(px(6.0))
                            .rounded_sm()
                            .bg(theme.surface_raised)
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(live_out.abs().clamp(0.0, 1.0)))
                                    .bg(theme.accent),
                            ),
                    )
                    // Bypass toggle
                    .child(button(
                        SharedString::from(format!("prism-mod-byp-{idx}")),
                        self.t(if bypass { Key::ValueOff } else { Key::ValueOn }),
                        ButtonStyle::Normal,
                        !bypass,
                        theme.accent,
                        theme,
                        cx.listener(move |this, _, _, cx| {
                            let mut next = this.session.prism_patch(track);
                            if let Some(r) = next.modulations.get_mut(idx) {
                                r.bypass = !r.bypass;
                                let _ = this.session.set_prism_patch(track, &next);
                            }
                            cx.notify();
                        }),
                    ))
                    // Delete button
                    .child(
                        button(
                            SharedString::from(format!("prism-mod-del-{idx}")),
                            "×",
                            ButtonStyle::Ghost,
                            false,
                            theme.accent_soft,
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                let mut next = this.session.prism_patch(track);
                                if idx < next.modulations.len() {
                                    next.modulations.remove(idx);
                                    let _ = this.session.set_prism_patch(track, &next);
                                }
                                cx.notify();
                            }),
                        )
                        .debug_selector(move || format!("prism-mod-del-{idx}")),
                    )
            }))
            .into_any_element()
    }

    /// Tab 3: Reorderable 8-Slot Internal FX Rack.
    fn prism_effects_tab(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        patch: &PrismPatch,
        frame: Option<&SynthFrame>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_pos = self.prism_view.selected_fx_pos.min(FX_SLOT_COUNT - 1);

        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                Card::new()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .p_2()
                    .child(
                        Label::new(self.t(Key::PrismFxOrderHint))
                            .size(TextSize::XSmall)
                            .color(TextColor::Muted),
                    )
                    .child(div().flex().flex_wrap().gap_1p5().children(
                        patch.fx_order.iter().enumerate().map(|(pos, &kind)| {
                            let enabled = self.prism_val(track, by_key, fx_enable_key(kind)) >= 0.5;
                            let selected = pos == selected_pos;
                            div()
                                .flex()
                                .items_center()
                                .gap_0p5()
                                .p_1()
                                .rounded_sm()
                                .bg(if selected {
                                    theme.surface_raised
                                } else {
                                    theme.surface
                                })
                                .border_1()
                                .border_color(if selected { theme.accent } else { theme.border })
                                .children((pos > 0).then(|| {
                                    let id = SharedString::from(format!("prism-fx-left-{pos}"));
                                    let sel = format!("prism-fx-left-{pos}");
                                    button(
                                        id,
                                        "←",
                                        ButtonStyle::Ghost,
                                        false,
                                        theme.accent_soft,
                                        theme,
                                        cx.listener(move |this, _, _, cx| {
                                            this.move_prism_fx(track, pos, pos - 1);
                                            cx.notify();
                                        }),
                                    )
                                    .debug_selector(move || sel.clone())
                                }))
                                .child(
                                    button(
                                        SharedString::from(format!("prism-fx-slot-{pos}")),
                                        format!("{}. {}", pos + 1, fx_label(kind)),
                                        if enabled {
                                            ButtonStyle::Primary
                                        } else {
                                            ButtonStyle::Ghost
                                        },
                                        enabled,
                                        theme.accent,
                                        theme,
                                        cx.listener(move |this, _, _, cx| {
                                            this.prism_view.selected_fx_pos = pos;
                                            cx.notify();
                                        }),
                                    )
                                    .debug_selector(move || format!("prism-fx-slot-{pos}")),
                                )
                                .children(self.prism_toggle_chip(
                                    track,
                                    by_key,
                                    fx_enable_key(kind),
                                    theme,
                                    cx,
                                ))
                                .children((pos + 1 < FX_SLOT_COUNT).then(|| {
                                    let id = SharedString::from(format!("prism-fx-right-{pos}"));
                                    let sel = format!("prism-fx-right-{pos}");
                                    button(
                                        id,
                                        "→",
                                        ButtonStyle::Ghost,
                                        false,
                                        theme.accent_soft,
                                        theme,
                                        cx.listener(move |this, _, _, cx| {
                                            this.move_prism_fx(track, pos, pos + 1);
                                            cx.notify();
                                        }),
                                    )
                                    .debug_selector(move || sel.clone())
                                }))
                        }),
                    )),
            )
            // Render all 8 FX module cards in current live signal order
            .child(div().flex().flex_wrap().gap_2().children(
                patch.fx_order.iter().enumerate().map(|(pos, &kind)| {
                    let enabled = self.prism_val(track, by_key, fx_enable_key(kind)) >= 0.5;
                    Card::new()
                        .w(px(330.0))
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .p_2()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    Label::new(format!("{}. {}", pos + 1, fx_label(kind)))
                                        .size(TextSize::Small),
                                )
                                .children(self.prism_toggle_chip(
                                    track,
                                    by_key,
                                    fx_enable_key(kind),
                                    theme,
                                    cx,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1()
                                .opacity(if enabled { 1.0 } else { 0.55 })
                                .children(fx_param_keys(kind).iter().filter_map(|&key| {
                                    let desc = by_key.get(key)?;
                                    if desc.unit == ParamUnit::Choice {
                                        self.prism_compact_choice(track, by_key, key, theme, cx)
                                    } else {
                                        self.prism_knob_by_key(
                                            track, by_key, key, patch, frame, theme, cx,
                                        )
                                    }
                                })),
                        )
                }),
            ))
            .into_any_element()
    }

    /// Tab 4: WAV Wavetable Importer & 16-Partial Harmonic Editor.
    fn prism_wavetable_tab(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        patch: &PrismPatch,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let osc = self.prism_view.selected_wt_osc.min(SYNTH_OSC_COUNT - 1);
        let frame_idx = self.prism_view.selected_wt_frame.min(FRAMES - 1);
        let table_idx = self
            .prism_val(track, by_key, &format!("osc{}_table", osc + 1))
            .round()
            .max(0.0) as usize;
        let custom = patch.custom_tables[osc].as_ref();
        let pos = frame_idx as f32 / (FRAMES - 1) as f32;
        let cycle = sample_cycle_preview(table_idx, pos, custom, 160);
        let preview_data = custom
            .cloned()
            .unwrap_or_else(|| CustomWaveTableData::from_factory(table_idx));

        let stroke = theme.accent;
        let fill_c = Hsla { a: 0.16, ..stroke };

        Card::new()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .children((0..SYNTH_OSC_COUNT).map(|i| {
                                button(
                                    SharedString::from(format!("prism-wt-osc-{i}")),
                                    format!("{} {}", self.t(Key::PrismOscillator), i + 1),
                                    if i == osc {
                                        ButtonStyle::Primary
                                    } else {
                                        ButtonStyle::Ghost
                                    },
                                    i == osc,
                                    theme.accent,
                                    theme,
                                    cx.listener(move |this, _, _, cx| {
                                        this.prism_view.selected_wt_osc = i;
                                        cx.notify();
                                    }),
                                )
                            }))
                            .child(Badge::new(if let Some(c) = custom {
                                format!("{}: {}", self.t(Key::PrismCustomActive), c.name)
                            } else {
                                self.t(Key::PrismFactoryActive).to_string()
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                button(
                                    "prism-wt-import",
                                    self.t(Key::PrismImportWav),
                                    ButtonStyle::Primary,
                                    false,
                                    theme.accent,
                                    theme,
                                    cx.listener(move |this, _, _, cx| {
                                        if let Some(path) = rfd::FileDialog::new()
                                            .add_filter("Audio", &["wav", "flac", "mp3", "ogg"])
                                            .pick_file()
                                        {
                                            let _ = this
                                                .session
                                                .import_prism_wavetable(track, osc, &path, None);
                                            cx.notify();
                                        }
                                    }),
                                )
                                .debug_selector(|| "prism-wt-import".into()),
                            )
                            .child(
                                button(
                                    "prism-wt-from-factory",
                                    self.t(Key::PrismEditFromFactory),
                                    ButtonStyle::Normal,
                                    false,
                                    theme.accent_soft,
                                    theme,
                                    cx.listener(move |this, _, _, cx| {
                                        let mut next = this.session.prism_patch(track);
                                        next.custom_tables[osc] =
                                            Some(CustomWaveTableData::from_factory(table_idx));
                                        let _ = this.session.set_prism_patch(track, &next);
                                        cx.notify();
                                    }),
                                )
                                .debug_selector(|| "prism-wt-from-factory".into()),
                            )
                            .children(custom.is_some().then(|| {
                                button(
                                    "prism-wt-clear",
                                    self.t(Key::PrismClearCustom),
                                    ButtonStyle::Ghost,
                                    false,
                                    theme.accent_soft,
                                    theme,
                                    cx.listener(move |this, _, _, cx| {
                                        let _ = this.session.clear_prism_wavetable(track, osc);
                                        cx.notify();
                                    }),
                                )
                                .debug_selector(|| "prism-wt-clear".into())
                            })),
                    ),
            )
            // Frame selector strip (1..16)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(
                        Label::new(self.t(Key::PrismFrame))
                            .size(TextSize::XSmall)
                            .color(TextColor::Muted),
                    )
                    .children((0..FRAMES).map(|f| {
                        button(
                            SharedString::from(format!("prism-wt-frame-{f}")),
                            format!("{}", f + 1),
                            if f == frame_idx {
                                ButtonStyle::Primary
                            } else {
                                ButtonStyle::Ghost
                            },
                            f == frame_idx,
                            theme.accent,
                            theme,
                            cx.listener(move |this, _, _, cx| {
                                this.prism_view.selected_wt_frame = f;
                                cx.notify();
                            }),
                        )
                    })),
            )
            // High-resolution Waveform Preview
            .child(
                div()
                    .h(px(120.0))
                    .w_full()
                    .rounded_sm()
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, (), window, _| {
                                let n = cycle.len().max(2);
                                let mid = bounds.origin.y + bounds.size.height * 0.5;
                                let amp = bounds.size.height * 0.42;
                                let pts: Vec<Point<Pixels>> = cycle
                                    .iter()
                                    .enumerate()
                                    .map(|(i, &s)| {
                                        let x = bounds.origin.x
                                            + bounds.size.width * (i as f32 / (n - 1) as f32);
                                        let y = mid - amp * s.clamp(-1.0, 1.0);
                                        point(x, y)
                                    })
                                    .collect();
                                area_under(window, &pts, mid, fill_c);
                                polyline(window, &pts, px(2.0), stroke);
                            },
                        )
                        .size_full(),
                    ),
            )
            // 16-Partial Harmonic Bar Editor
            .child(SectionHeader::new(self.t(Key::PrismHarmonicsTitle)))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap_1p5()
                    .h(px(110.0))
                    .p_2()
                    .rounded_sm()
                    .bg(theme.surface)
                    .border_1()
                    .border_color(theme.border)
                    .children((0..16usize).map(|h| {
                        let amp = preview_data.harmonic_at(frame_idx, h).abs().clamp(0.0, 1.0);
                        let id = SharedString::from(format!("prism-wt-harm-{h}"));
                        let sel = format!("prism-wt-harm-{h}");
                        div()
                            .id(id)
                            .debug_selector(move || sel.clone())
                            .flex_1()
                            .h_full()
                            .flex()
                            .flex_col()
                            .justify_end()
                            .items_center()
                            .gap_0p5()
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    let mut next = this.session.prism_patch(track);
                                    let data = next.custom_tables[osc].get_or_insert_with(|| {
                                        CustomWaveTableData::from_factory(table_idx)
                                    });
                                    let current = data.harmonic_at(frame_idx, h).abs();
                                    let stepped = if current < 0.15 {
                                        0.35
                                    } else if current < 0.55 {
                                        0.75
                                    } else if current < 0.9 {
                                        1.0
                                    } else {
                                        0.0
                                    };
                                    data.set_harmonic(frame_idx, h, stepped);
                                    let _ = this.session.set_prism_patch(track, &next);
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .flex_1()
                                    .flex()
                                    .items_end()
                                    .bg(theme.surface_raised)
                                    .rounded_sm()
                                    .child(
                                        div().w_full().h(relative(amp.max(0.04))).rounded_sm().bg(
                                            if amp > 0.01 {
                                                theme.accent
                                            } else {
                                                theme.border
                                            },
                                        ),
                                    ),
                            )
                            .child(
                                Label::new(format!("{}", h + 1))
                                    .size(TextSize::XSmall)
                                    .color(TextColor::Muted),
                            )
                    })),
            )
            .into_any_element()
    }

    // ── Control helpers ───────────────────────────────────────────────────────

    fn prism_val(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        key: &str,
    ) -> f32 {
        let Some(desc) = by_key.get(key) else {
            return 0.0;
        };
        self.session.param_value(
            ParamTarget::Instrument {
                track,
                param: desc.id,
            },
            desc,
        )
    }

    /// Renders a Prism knob with modulation drop/click-bind target, colored modulation range bar,
    /// and live animated modulation marker driven by `SynthFrame`.
    #[allow(clippy::too_many_arguments)]
    fn prism_knob_by_key(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        key: &str,
        patch: &PrismPatch,
        frame: Option<&SynthFrame>,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let descriptor = by_key.get(key)?;
        let target = ParamTarget::Instrument {
            track,
            param: descriptor.id,
        };
        let value = self.session.param_value(target, descriptor);
        let reading = descriptor.normalize(value);
        let label = self.param_label(&descriptor.name);
        let menu_label = label.clone();
        let value_text = self.format_param(descriptor, value);
        let param_key = descriptor.key.to_string();
        let param_key_up = param_key.clone();
        let param_key_clear = param_key.clone();
        let param_id = descriptor.id.0;
        let (neg, pos, live_delta, route_count) = mod_summary(patch, frame, &param_key);
        let armed =
            self.prism_view.armed_source.is_some() || self.prism_view.dragging_source.is_some();

        let lo = (reading + neg).clamp(0.0, 1.0);
        let hi = (reading + pos).clamp(0.0, 1.0);
        let live_pos = (reading + live_delta).clamp(0.0, 1.0);

        Some(
            div()
                .id(SharedString::from(format!("prism-knob-{param_id}")))
                .debug_selector(move || format!("prism-knob-{param_id}"))
                .w(KNOB_CELL_WIDTH)
                .flex()
                .flex_col()
                .items_center()
                .rounded_sm()
                .border_1()
                .border_color(if armed {
                    theme.accent
                } else {
                    gpui::transparent_black()
                })
                .child(
                    param_knob(descriptor, label, value_text, value).on_change(cx.listener(
                        move |this, next_reading: &f32, window, cx| {
                            if this.prism_view.armed_source.is_some() {
                                return;
                            }
                            this.turn_knob(target, *next_reading, window.modifiers().shift);
                            cx.notify();
                        },
                    )),
                )
                // Modulation Range Arc Bar + Live Animated Marker
                .when(route_count > 0, |el| {
                    let accent = theme.accent;
                    let muted = theme.surface_raised;
                    let text_c = theme.text;
                    el.child(
                        div()
                            .w(px(54.0))
                            .h(px(6.0))
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(4.0))
                                    .rounded_sm()
                                    .bg(muted)
                                    .relative()
                                    .child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .bottom_0()
                                            .left(relative(lo))
                                            .w(relative((hi - lo).max(0.05)))
                                            .rounded_sm()
                                            .bg(accent),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(-1.0))
                                            .w(px(3.0))
                                            .h(px(6.0))
                                            .left(relative(live_pos))
                                            .bg(text_c),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("prism-knob-clr-{param_id}")))
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .cursor_pointer()
                                    .child("×")
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.clear_prism_modulation(track, &param_key_clear);
                                            cx.notify();
                                        }),
                                    ),
                            ),
                    )
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        if let Some(src) = this.prism_view.armed_source {
                            this.bind_prism_modulation(track, src, &param_key);
                            cx.notify();
                            return;
                        }
                        if event.click_count >= 2 {
                            return;
                        }
                        this.begin_drag(Drag::Knob {
                            target,
                            anchor_reading: Some(reading),
                            anchor_value: reading,
                            fine: event.modifiers.shift,
                        });
                    }),
                )
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(move |this, _event: &MouseUpEvent, _, cx| {
                        if let Some(src) = this.prism_view.dragging_source.take() {
                            this.bind_prism_modulation(track, src, &param_key_up);
                            cx.notify();
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    Self::opens_menu(cx, move |this, at| {
                        this.param_menu(at, target, menu_label.clone())
                    }),
                )
                .into_any_element(),
        )
    }

    fn prism_toggle_chip(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        key: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let descriptor = by_key.get(key)?.clone();
        let target = ParamTarget::Instrument {
            track,
            param: descriptor.id,
        };
        let on = self.session.param_value(target, &descriptor) >= 0.5;
        let id = SharedString::from(format!("prism-tog-{}", descriptor.id.0));
        let sel = format!("prism-tog-{}", descriptor.id.0);
        Some(
            button(
                id,
                self.t(if on { Key::ValueOn } else { Key::ValueOff }),
                ButtonStyle::Normal,
                on,
                theme.accent,
                theme,
                cx.listener(move |this, _, _, cx| {
                    let cur = this.session.param_value(target, &descriptor);
                    let next = descriptor.next_discrete_value(cur);
                    this.session.set_param(target, next);
                    cx.notify();
                }),
            )
            .debug_selector(move || sel.clone())
            .into_any_element(),
        )
    }

    fn prism_compact_choice(
        &self,
        track: TrackId,
        by_key: &HashMap<String, ParamDescriptor>,
        key: &str,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let descriptor = by_key.get(key)?.clone();
        let target = ParamTarget::Instrument {
            track,
            param: descriptor.id,
        };
        let value = self.session.param_value(target, &descriptor);
        let text = self.format_param(&descriptor, value);
        let id = SharedString::from(format!("prism-choice-{}", descriptor.id.0));
        let sel = format!("prism-choice-{}", descriptor.id.0);
        Some(
            button(
                id,
                text,
                ButtonStyle::Normal,
                false,
                theme.accent_soft,
                theme,
                Self::opens_menu(cx, move |this, at| {
                    this.param_choice_menu(at, target, &descriptor)
                }),
            )
            .debug_selector(move || sel.clone())
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auxiliary_window::Surface;
    use crate::harness::{choose, click, paint, resize, with_a_clip};
    use auris_i18n::Language;
    use gpui::{TestAppContext, VisualTestContext};

    #[test]
    fn mseg_click_adds_moves_and_double_click_removes_points() {
        let mut shape = MsegShape::preset(MsegPreset::Triangle);
        assert_eq!(shape.points.len(), 3);
        assert!(edit_mseg_on_click(&mut shape, 0.25, 0.8, false));
        assert_eq!(shape.points.len(), 4);
        assert!(edit_mseg_on_click(&mut shape, 0.25, 0.8, true));
        assert_eq!(shape.points.len(), 3);
    }

    #[gpui::test]
    fn prism_editor_renders_all_tabs_and_edits_matrix_fx_order_and_mseg(cx: &mut TestAppContext) {
        let (app, cx, track, _) = with_a_clip(cx);
        app.update(cx, |this, cx| {
            this.session
                .set_track_instrument(track, PRISM_ID)
                .expect("set Prism instrument");
            this.open_plugin_window(PluginSubject::Instrument(track));
            this.poll_prism_view();
            cx.notify();
        });
        paint(&app, cx);
        let handle = app.read_with(cx, |this, _| this.auxiliary_windows[&Surface::Plugin]);
        let mut utility = VisualTestContext::from_window(handle.into(), cx);
        resize(&app, &mut utility, size(px(1280.), px(1400.)));
        paint(&app, &mut utility);

        // Preset dropdown opens a context menu with all 10 factory presets and applies selection.
        click("prism-presets", &mut utility);
        paint(&app, &mut utility);
        let supersaw = factory_sound_families()
            .iter()
            .find(|f| f.instrument_id == PRISM_ID)
            .unwrap()
            .presets
            .iter()
            .find(|p| p.name == "Prism Hyper Supersaw")
            .unwrap()
            .clone();
        app.read_with(&utility, |this, _| {
            let menu = this.menu.as_ref().expect("preset dropdown menu opened");
            assert!(menu.entries.len() >= 10);
        });
        choose(
            &app,
            &mut utility,
            &MenuCommand::ApplySoundPreset {
                track,
                sound: Arc::new(supersaw.clone()),
            },
        );
        paint(&app, &mut utility);
        app.read_with(&utility, |this, _| {
            assert!(this.session.sound_is_applied(track, &supersaw));
        });

        // Main tab renders and MSEG preset click updates the document live.
        click("prism-lfo-preset-5", &mut utility); // Wobble
        paint(&app, &mut utility);
        app.read_with(&utility, |this, _| {
            assert_eq!(
                this.session.prism_patch(track).lfo_shapes[0],
                MsegShape::preset(MsegPreset::Wobble)
            );
        });

        // Arm a source chip and click a knob to bind a new modulation route.
        let routes_before = app.read_with(&utility, |this, _| {
            this.session.prism_patch(track).modulations.len()
        });
        click("prism-mod-src-3", &mut utility); // LFO 1
        paint(&app, &mut utility);
        click("prism-knob-2", &mut utility); // osc1_position
        paint(&app, &mut utility);
        app.read_with(&utility, |this, _| {
            let patch = this.session.prism_patch(track);
            assert_eq!(patch.modulations.len(), routes_before + 1);
            assert!(
                patch
                    .modulations
                    .iter()
                    .any(|r| { r.source == ModSource::Lfo1 && r.target == "osc1_position" })
            );
        });

        // Mod Matrix tab: add a route.
        click("prism-tab-matrix", &mut utility);
        paint(&app, &mut utility);
        click("prism-mod-add", &mut utility);
        paint(&app, &mut utility);
        app.read_with(&utility, |this, _| {
            assert_eq!(
                this.session.prism_patch(track).modulations.len(),
                routes_before + 2
            );
        });

        // Effects tab: reorder slot 1 left onto slot 0 and verify Undo restores it.
        click("prism-tab-effects", &mut utility);
        paint(&app, &mut utility);
        let original_order =
            app.read_with(&utility, |this, _| this.session.prism_patch(track).fx_order);
        click("prism-fx-left-1", &mut utility);
        paint(&app, &mut utility);
        app.read_with(&utility, |this, _| {
            let swapped = this.session.prism_patch(track).fx_order;
            assert_eq!(swapped[0], original_order[1]);
            assert_eq!(swapped[1], original_order[0]);
        });
        app.update(&mut utility, |this, _| {
            this.session.undo();
        });
        app.read_with(&utility, |this, _| {
            assert_eq!(this.session.prism_patch(track).fx_order, original_order);
        });

        // Wavetable tab + Japanese language render cleanly without panicking.
        click("prism-tab-wavetable", &mut utility);
        paint(&app, &mut utility);
        click("prism-wt-from-factory", &mut utility);
        paint(&app, &mut utility);
        app.update(&mut utility, |this, _| {
            this.language = Language::Japanese;
        });
        paint(&app, &mut utility);
        app.read_with(&utility, |this, _| {
            assert!(this.session.prism_patch(track).custom_tables[0].is_some());
        });
    }
}
