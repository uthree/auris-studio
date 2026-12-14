//! Find Voices: every installed singing voice placed by how it sounds, auditioned and chosen
//! for a singer track from its own window.
//!
//! The window is the voice-side twin of Find Sounds. The map's axes are what a sung probe
//! measured — brightness, breathiness and the depth of the vocal tract — and its colours are
//! groups of voices that sound alike in the full measurement, not names. Browsing never edits
//! the song; "Use on Singer Track" is the one command that does, through the same voice load
//! the library's rows take, so it is one undoable step.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::app::AurisApp;
use atelier::plot::{Plot3d, PlotPoint};
use atelier::{
    Button, Card, ControlSize, EmptyState, IconName, Label, ListItem, ProgressBar, SectionHeader,
    Segment, SegmentedControl, StatusBar, TextColor, TextSize,
};
use auris_i18n::Key;
use auris_session::voice_ranges::{RangeFit, RangeScanReport, range_fit, range_offset};
use auris_session::voice_timbres::{PREVIEW_PITCH, VoiceMap, VoiceMapControl, VoiceTargets};
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*};

use super::timbre_map::plot::{TimbreView, plot_data};

/// The three axes, in the map's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VoiceAxis {
    Brightness,
    Breathiness,
    Depth,
}

impl VoiceAxis {
    pub(crate) const ALL: [Self; 3] = [Self::Brightness, Self::Breathiness, Self::Depth];

    fn label(self) -> Key {
        match self {
            Self::Brightness => Key::VoiceAxisBrightness,
            Self::Breathiness => Key::VoiceAxisBreathiness,
            Self::Depth => Key::VoiceAxisDepth,
        }
    }

    /// The low, middle and high choices, in the control's order after "Any".
    fn choices(self) -> [Key; 3] {
        match self {
            Self::Brightness => [
                Key::VoiceTargetDark,
                Key::VoiceTargetMiddle,
                Key::VoiceTargetBright,
            ],
            Self::Breathiness => [
                Key::VoiceTargetClean,
                Key::VoiceTargetMiddle,
                Key::VoiceTargetBreathy,
            ],
            Self::Depth => [
                Key::VoiceTargetLight,
                Key::VoiceTargetMiddle,
                Key::VoiceTargetDeep,
            ],
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// The target a choice stands for, on the session's 0..1 scale: 0 is "Any".
pub(crate) fn target_value(choice: usize) -> Option<f64> {
    match choice {
        1 => Some(0.15),
        2 => Some(0.5),
        3 => Some(0.85),
        _ => None,
    }
}

/// The choices, one per axis, as the session's targets.
pub(crate) fn voice_targets(choices: [usize; 3]) -> VoiceTargets {
    VoiceTargets {
        brightness: target_value(choices[0]),
        breathiness: target_value(choices[1]),
        depth: target_value(choices[2]),
    }
}

/// How many neighbours "Find Similar Voices" lists.
const SIMILAR: usize = 12;

/// The rows the list shows, each with the distance that ranked it when something did: every
/// voice in map order; the neighbours of `similar_to`, nearest first; or, with targets, those
/// voices (all of them, or the neighbours) ordered by distance from the targets.
pub(crate) fn voice_rows(
    map: &VoiceMap,
    similar_to: Option<usize>,
    targets: &VoiceTargets,
) -> Vec<(usize, Option<f64>)> {
    let neighbours = similar_to
        .filter(|anchor| *anchor < map.points().len())
        .map(|anchor| map.nearest(anchor, SIMILAR));
    if targets.is_empty() {
        return match neighbours {
            Some(neighbours) => neighbours.into_iter().map(|(i, d)| (i, Some(d))).collect(),
            None => (0..map.points().len()).map(|i| (i, None)).collect(),
        };
    }
    map.search(targets)
        .into_iter()
        .filter(|(i, _)| {
            neighbours
                .as_ref()
                .is_none_or(|neighbours| neighbours.iter().any(|(n, _)| n == i))
        })
        .map(|(i, d)| (i, Some(d)))
        .collect()
}

/// How each mapped voice holds the melody the list is narrowed to: its fit and how far the
/// melody's middle sits from the middle of where the voice is comfortable.
pub(crate) type RangeFits = [(RangeFit, Option<f64>)];

/// Orders `rows` by how each voice holds a melody: comfortable first, then usable, then not
/// measured, and out of range last. Rows something already ranked keep that order within a
/// tier; otherwise a tier is ordered by how centred the melody sits in the voice.
pub(crate) fn rank_by_range(rows: &mut [(usize, Option<f64>)], fits: &RangeFits) {
    let ranked = rows.iter().any(|(_, distance)| distance.is_some());
    rows.sort_by(|a, b| {
        let (fit_a, offset_a) = fits[a.0];
        let (fit_b, offset_b) = fits[b.0];
        let tier = fit_a.cmp(&fit_b);
        if ranked {
            return tier;
        }
        let offset = |offset: Option<f64>| offset.unwrap_or(f64::INFINITY);
        tier.then(offset(offset_a).total_cmp(&offset(offset_b)))
    });
}

/// The lowest and highest note the manual range may name: the span ranges are measured over.
const RANGE_LIMITS: (u8, u8) = (36, 96);

/// The manual range after one step of its low (`low`) or high end by `delta` semitones, kept
/// inside [`RANGE_LIMITS`] and never crossing the other end.
pub(crate) fn step_range(span: (u8, u8), low: bool, delta: i8) -> (u8, u8) {
    let moved = |pitch: u8| {
        (i16::from(pitch) + i16::from(delta))
            .clamp(i16::from(RANGE_LIMITS.0), i16::from(RANGE_LIMITS.1)) as u8
    };
    if low {
        (moved(span.0).min(span.1), span.1)
    } else {
        (span.0, moved(span.1).max(span.0))
    }
}

fn fit_label(fit: RangeFit) -> Key {
    match fit {
        RangeFit::Comfortable => Key::VoiceRangeFits,
        RangeFit::Usable => Key::VoiceRangeEdge,
        RangeFit::Unmeasured => Key::VoiceRangeUnmeasured,
        RangeFit::Outside => Key::VoiceRangeOutside,
    }
}

/// An axis value, −1..1, as the percentage the window shows (0 % the low end).
pub(crate) fn axis_percent(value: f64) -> f64 {
    ((value + 1.0) / 2.0 * 100.0).clamp(0.0, 100.0)
}

/// A MIDI pitch in scientific notation.
fn pitch_name(pitch: u8) -> String {
    super::timeline::pitch_name(pitch)
}

#[derive(Default)]
pub(crate) struct VoiceMapState {
    pub(crate) open: bool,
    camera: TimbreView,
    hovered: Option<usize>,
    /// The voice whose nearest neighbours the list is narrowed to, until the chip is removed.
    similar_to: Option<usize>,
    /// One choice per axis: 0 any, 1 low, 2 middle, 3 high.
    targets: [usize; 3],
    /// Where the melody comes from: 0 none, 1 the singer track's notes, 2 [`Self::manual`].
    range_source: usize,
    /// The melody span typed in by hand.
    manual: (u8, u8),
    /// The range measurement in progress, if one is.
    range_scan: Option<Arc<VoiceMapControl>>,
    /// What the last range measurement left behind.
    range_report: Option<RangeScanReport>,
    pub(crate) map: Option<Arc<VoiceMap>>,
    pub(crate) control: Option<Arc<VoiceMapControl>>,
    generation: u64,
    pub(crate) selected: Option<usize>,
    preview: VoicePreviewState,
    error: Option<String>,
}

#[derive(Default)]
struct VoicePreviewState {
    serial: u64,
    cancelled: Option<Arc<AtomicBool>>,
    status: Option<auris_session::OutputPreviewStatus>,
    pitch: Option<u8>,
}

impl VoicePreviewState {
    fn stop(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        if let Some(cancelled) = self.cancelled.take() {
            cancelled.store(true, Ordering::Relaxed);
        }
        if let Some(status) = self.status.take() {
            status.stop();
        }
    }
}

impl Drop for VoicePreviewState {
    fn drop(&mut self) {
        self.stop();
    }
}

impl VoiceMapState {
    /// Stops the scan and the audition in progress; the map already made is kept.
    pub(crate) fn cancel(&mut self) {
        self.preview.stop();
        if let Some(control) = self.control.take() {
            control.cancel();
        }
        self.generation = self.generation.wrapping_add(1);
        self.cancel_range_scan();
    }

    /// Asks the range measurement in progress to stop at its next speaker. The speakers it has
    /// already measured are kept when it hands its result back.
    pub(crate) fn cancel_range_scan(&mut self) {
        if let Some(control) = &self.range_scan {
            control.cancel();
        }
    }
}

fn pick_source_index(series: &[Vec<usize>], point: Option<PlotPoint>) -> Option<usize> {
    let point = point?;
    series.get(point.series)?.get(point.index).copied()
}

impl AurisApp {
    /// Opens Find Voices, scanning the installed voices the first time in this run.
    pub(crate) fn open_voice_map(&mut self, cx: &mut Context<Self>) {
        self.voice_map.open = true;
        self.raise_auxiliary = Some(crate::auxiliary_window::Surface::VoiceMap);
        if self.voice_map.map.is_none() && self.voice_map.control.is_none() {
            self.scan_voice_map(false, cx);
        }
    }

    pub(crate) fn close_voice_map(&mut self) {
        self.voice_map.cancel();
        self.voice_map.open = false;
    }

    /// Places every installed voice. The book answers for the speakers it already holds;
    /// `rescan` sings every speaker again.
    pub(crate) fn scan_voice_map(&mut self, rescan: bool, cx: &mut Context<Self>) {
        self.voice_map.cancel();
        self.voice_map.selected = None;
        self.voice_map.similar_to = None;
        self.voice_map.hovered = None;
        self.voice_map.error = None;
        self.voice_map.preview.pitch = None;
        self.voice_map.map = None;
        let job = self.session.voice_map_job(&self.settings, rescan);
        let generation = self.voice_map.generation;
        let control = Arc::new(VoiceMapControl::default());
        self.voice_map.control = Some(control.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&control) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.voice_map.generation != generation {
                    return;
                }
                this.voice_map.control = None;
                match result {
                    Ok(result) => {
                        let map = this.session.finish_voice_map(result);
                        this.voice_map.map = Some(Arc::new(map));
                    }
                    Err(error) => this.voice_map.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(200))
                    .await;
                let active = this
                    .update(cx, |this, cx| {
                        let active = this.voice_map.generation == generation
                            && this.voice_map.control.is_some();
                        if active {
                            cx.notify();
                        }
                        active
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
            }
        })
        .detach();
    }

    fn select_voice(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(map) = self.voice_map.map.clone() else {
            return;
        };
        if index >= map.points().len() {
            return;
        }
        self.voice_map.selected = Some(index);
        self.voice_map.error = None;
        self.preview_voice_note(PREVIEW_PITCH, cx);
    }

    /// Sings the selected voice at `pitch`: at once from the scan's own recording where it has
    /// one, otherwise on a worker.
    fn preview_voice_note(&mut self, pitch: u8, cx: &mut Context<Self>) {
        self.voice_map.preview.stop();
        if !self.acquire_audio(cx) {
            return;
        }
        let Some((map, index)) = self.voice_map.map.clone().zip(self.voice_map.selected) else {
            return;
        };
        self.voice_map.preview.pitch = Some(pitch);
        self.voice_map.error = None;
        if let Some(buffer) = self.session.voice_map_preview(&map, index, pitch) {
            self.play_voice_preview(buffer);
            return;
        }
        let job = match self.session.voice_preview_job(&map, index, pitch) {
            Ok(job) => job,
            Err(error) => {
                self.voice_map.error = Some(error.to_string());
                return;
            }
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        self.voice_map.preview.cancelled = Some(cancelled.clone());
        let serial = self.voice_map.preview.serial;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&cancelled) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.voice_map.preview.serial != serial || !this.voice_map.open {
                    return;
                }
                this.voice_map.preview.cancelled = None;
                match result {
                    Ok(Some(preview)) => {
                        let buffer = this.session.voice_preview_buffer(preview);
                        this.play_voice_preview(buffer);
                    }
                    Ok(None) => {}
                    Err(error) => this.voice_map.error = Some(error.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn play_voice_preview(&mut self, buffer: Arc<auris_session::prelude::AudioBuffer>) {
        if self.session.audio_suspended() {
            return;
        }
        let played = if self.session.is_recording() {
            Err(auris_session::SessionError::RecordingInProgress)
        } else {
            self.session.play_output_preview(buffer)
        };
        match played {
            Ok(status) => self.voice_map.preview.status = Some(status),
            Err(error) => self.voice_map.error = Some(error.to_string()),
        }
    }

    /// Points the singer track the library would choose for at the selected voice and speaker.
    fn adopt_voice(&mut self, cx: &mut Context<Self>) {
        let Some(point) = self
            .voice_map
            .map
            .as_ref()
            .and_then(|map| self.voice_map.selected.and_then(|i| map.points().get(i)))
            .cloned()
        else {
            return;
        };
        let Some(track) = self.singer_target() else {
            self.voice_map.error = Some(self.t(Key::ErrorNoSingerTrack).into());
            return;
        };
        self.voice_map.preview.stop();
        self.voice_map.error = None;
        self.apply_singer_voice_selection(
            track,
            point.entry.voice.clone(),
            Some(point.entry.speaker.clone()),
            cx,
        );
    }

    /// A group's name: the voice nearest its centre.
    fn voice_group_name(&self, map: &VoiceMap, group: usize) -> String {
        map.cluster_summaries()
            .iter()
            .find(|summary| summary.id == group)
            .and_then(|summary| map.points().get(summary.representative()))
            .map(|point| {
                self.t(Key::VoiceMapGroupLike)
                    .replace("{name}", point.name())
            })
            .unwrap_or_default()
    }

    fn render_voice_targets(&self, cx: &mut Context<Self>) -> AnyElement {
        let spacing = self.theme.atelier.spacing;
        let mut column = div().flex().flex_col().gap(spacing.xs);
        for axis in VoiceAxis::ALL {
            let choices = axis.choices();
            column = column.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(spacing.xs)
                    .child(
                        Label::new(self.t(axis.label()))
                            .size(TextSize::XSmall)
                            .color(TextColor::Muted),
                    )
                    .child(
                        SegmentedControl::new(
                            SharedString::from(format!("voice-target-{axis:?}")),
                            [
                                Segment::label(self.t(Key::EnvelopeAny)),
                                Segment::label(self.t(choices[0])),
                                Segment::label(self.t(choices[1])),
                                Segment::label(self.t(choices[2])),
                            ],
                            self.voice_map.targets[axis.index()],
                        )
                        .size(ControlSize::Small)
                        .on_select(cx.listener(
                            move |this, choice: &usize, _, cx| {
                                this.voice_map.targets[axis.index()] = *choice;
                                cx.notify();
                            },
                        )),
                    ),
            );
        }
        column.into_any_element()
    }

    fn render_voice_keyboard(&self, cx: &mut Context<Self>) -> AnyElement {
        let spacing = self.theme.atelier.spacing;
        let enabled = self.voice_map.selected.is_some();
        let keyboard = atelier::PianoKeyboard::octave("voice-key")
            .pressed(self.voice_map.preview.pitch)
            .disabled(!enabled)
            .on_press(cx.listener(|this, pitch: &u8, _, cx| {
                this.preview_voice_note(*pitch, cx);
                cx.notify();
            }));
        div()
            .flex()
            .flex_col()
            .gap(spacing.sm)
            .flex_shrink_0()
            .child(Label::new(self.t(Key::VoiceMapKeyboard)).size(TextSize::Small))
            .child(keyboard)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(spacing.sm)
                    .child(
                        Button::new("voice-replay", self.t(Key::TimbreMapReplay))
                            .size(ControlSize::Small)
                            .disabled(!enabled)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.preview_voice_note(PREVIEW_PITCH, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("voice-stop", self.t(Key::TimbreMapStop))
                            .size(ControlSize::Small)
                            .ghost()
                            .disabled(!enabled)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.voice_map.preview.stop();
                                cx.notify();
                            })),
                    )
                    .when(self.voice_map.preview.cancelled.is_some(), |row| {
                        row.child(
                            Label::new(self.t(Key::VoiceMapSinging))
                                .size(TextSize::XSmall)
                                .color(TextColor::Muted),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_voice_figure(
        &self,
        map: &VoiceMap,
        rows: &[(usize, Option<f64>)],
        ranked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = &self.theme.atelier;
        let spacing = theme.spacing;
        let positions: Vec<[f64; 3]> = map
            .points()
            .iter()
            .map(|p| [p.axes.brightness, p.axes.breathiness, p.axes.depth])
            .collect();
        let (positions, extent) = plot_data(&positions);
        let mut plot = Plot3d::new()
            .id("voice-plot-content")
            .labels(
                self.t(Key::VoiceAxisBrightness),
                self.t(Key::VoiceAxisBreathiness),
                self.t(Key::VoiceAxisDepth),
            )
            .x_range(-extent, extent)
            .y_range(-extent, extent)
            .z_range(-extent, extent)
            .view(
                self.voice_map.camera.azimuth,
                self.voice_map.camera.elevation,
            );
        // Plot3d numbers every scatter and curve call as a series; keep the source indices
        // beside them so a pick resolves to a voice whichever series it landed on.
        let mut pick_sources: Vec<Vec<usize>> = Vec::new();
        for summary in map.cluster_summaries() {
            let members: Vec<usize> = (0..map.points().len())
                .filter(|i| map.clusters()[*i] == summary.id)
                .collect();
            let points = members.iter().map(|i| positions[*i]).collect();
            plot = plot.scatter(points, Some(theme.categorical(summary.id)));
            pick_sources.push(members);
        }
        if ranked {
            for (i, _) in rows.iter().take(5) {
                plot = plot.scatter(vec![positions[*i]], Some(theme.colors.accent));
                pick_sources.push(vec![*i]);
            }
        }
        if let Some(index) = self.voice_map.selected.filter(|i| *i < positions.len()) {
            for axis in 0..3 {
                let mut a = positions[index];
                let mut b = a;
                a[axis] -= extent * 0.035;
                b[axis] += extent * 0.035;
                plot = plot.curve(vec![a, b], Some(theme.colors.text));
                pick_sources.push(vec![index, index]);
            }
        }
        let entity = cx.entity().downgrade();
        let pick_sources = Arc::new(pick_sources);
        let count = map.points().len();
        plot = plot
            .on_pick(move |hit: &Option<PlotPoint>, _, app| {
                let Some(entity) = entity.upgrade() else {
                    return;
                };
                let index = pick_source_index(&pick_sources, *hit).filter(|i| *i < count);
                entity.update(app, |this, cx| {
                    this.voice_map.hovered = index;
                    if let Some(index) = index {
                        this.select_voice(index, cx);
                    }
                    cx.notify();
                });
            })
            .on_orbit({
                let entity = cx.entity().downgrade();
                move |angles, _, app| {
                    let Some(entity) = entity.upgrade() else {
                        return;
                    };
                    entity.update(app, |this, cx| {
                        this.voice_map.camera.azimuth = angles.0;
                        this.voice_map.camera.elevation = angles.1;
                        this.voice_map.camera.preset = None;
                        cx.notify();
                    });
                }
            });
        let mut well = div()
            .id("voice-plot")
            .debug_selector(|| "voice-plot".into())
            .relative()
            .flex_1()
            .min_h(gpui::rems(12.))
            .w_full()
            .rounded(theme.shape.radius_sm)
            .bg(theme.colors.sunken)
            .overflow_hidden()
            .child(plot);
        if let Some(index) = self.voice_map.hovered.filter(|i| *i < count) {
            well = well.tooltip(crate::ui::tooltip::text_tip(format!(
                "{} · {}",
                map.points()[index].name(),
                self.voice_group_name(map, map.clusters()[index])
            )));
        }
        let views = SegmentedControl::new(
            "voice-views",
            [
                Key::TimbreMapView3d,
                Key::TimbreMapViewTop,
                Key::TimbreMapViewFront,
                Key::TimbreMapViewSide,
            ]
            .map(|key| Segment::label(self.t(key))),
            self.voice_map.camera.preset.unwrap_or(usize::MAX),
        )
        .size(ControlSize::Small)
        .on_select(cx.listener(|this, index: &usize, _, cx| {
            this.voice_map.camera.set_view(*index);
            cx.notify();
        }));
        // The same turns as dragging, for a keyboard.
        let mut turns = div().flex().items_center().gap(spacing.xs);
        for (id, icon, label, azimuth, elevation) in [
            (
                "voice-left",
                IconName::ChevronLeft,
                Key::TimbreMapTurnLeft,
                -15.,
                0.,
            ),
            (
                "voice-right",
                IconName::ChevronRight,
                Key::TimbreMapTurnRight,
                15.,
                0.,
            ),
            (
                "voice-up",
                IconName::ChevronUp,
                Key::TimbreMapTiltUp,
                0.,
                15.,
            ),
            (
                "voice-down",
                IconName::ChevronDown,
                Key::TimbreMapTiltDown,
                0.,
                -15.,
            ),
        ] {
            turns = turns.child(
                Button::icon_only(id, icon)
                    .ghost()
                    .size(ControlSize::Small)
                    .tooltip(self.t(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.voice_map.camera.turn(azimuth, elevation);
                        cx.notify();
                    })),
            );
        }
        let mut legend = div()
            .id("voice-legend")
            .flex()
            .flex_wrap()
            .gap(spacing.sm)
            .max_h(gpui::rems(6.))
            .overflow_y_scroll();
        for summary in map.cluster_summaries() {
            let names: Vec<&str> = summary
                .members
                .iter()
                .take(6)
                .filter_map(|i| map.points().get(*i).map(|p| p.name()))
                .collect();
            legend = legend.child(
                div()
                    .id(SharedString::from(format!("voice-group-{}", summary.id)))
                    .flex()
                    .items_center()
                    .gap(spacing.xs)
                    .max_w(gpui::rems(15.))
                    .tooltip(crate::ui::tooltip::text_tip(names.join(" · ")))
                    .child(
                        div()
                            .flex_none()
                            .size(gpui::rems(0.6))
                            .rounded_full()
                            .bg(theme.categorical(summary.id)),
                    )
                    .child(
                        div().min_w_0().truncate().child(
                            Label::new(self.voice_group_name(map, summary.id))
                                .size(TextSize::XSmall)
                                .color(TextColor::Muted),
                        ),
                    )
                    .child(
                        div().flex_none().child(
                            Label::new(format!("· {}", summary.size))
                                .size(TextSize::XSmall)
                                .color(TextColor::Muted),
                        ),
                    ),
            );
        }
        Card::new()
            .flex_1()
            .min_w_0()
            .min_h(gpui::rems(24.))
            .p(spacing.lg)
            .gap(spacing.sm)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(spacing.sm)
                    .child(views)
                    .child(turns),
            )
            .child(well)
            .child(
                Label::new(self.t(Key::VoiceMapGeometry))
                    .size(TextSize::XSmall)
                    .color(TextColor::Muted),
            )
            .child(legend)
            .into_any_element()
    }

    /// The melody the list is narrowed to: the singer track's notes, the span typed in, or
    /// nothing.
    fn voice_range_span(&self) -> Option<(u8, u8)> {
        match self.voice_map.range_source {
            1 => self
                .singer_target()
                .and_then(|track| self.session.singer_melody_span(track)),
            2 => Some(self.voice_map.manual),
            _ => None,
        }
    }

    /// How each mapped voice holds `span`, read from the installation's range book.
    fn voice_range_fits(&self, map: &VoiceMap, span: (u8, u8)) -> Vec<(RangeFit, Option<f64>)> {
        map.points()
            .iter()
            .map(|point| {
                let range = self
                    .session
                    .voice_range(&point.entry.voice, Some(&point.entry.speaker))
                    .map(|entry| &entry.range);
                (range_fit(range, span), range_offset(range, span))
            })
            .collect()
    }

    /// Where a speaker is comfortable, as a row or the inspector says it.
    fn voice_range_text(&self, voice: &std::path::Path, speaker: &str) -> String {
        let range = self
            .session
            .voice_range(voice, Some(speaker))
            .and_then(|entry| entry.range.comfortable.or(entry.range.usable));
        match range {
            Some((low, high)) => format!(
                "{} {}–{}",
                self.t(Key::VoiceMapRange),
                pitch_name(low),
                pitch_name(high)
            ),
            None => self.t(Key::VoiceMapNoRange).to_owned(),
        }
    }

    /// Measures the range of every mapped speaker not yet measured, on a worker.
    fn measure_voice_ranges(&mut self, cx: &mut Context<Self>) {
        let Some(map) = self.voice_map.map.clone() else {
            return;
        };
        if self.voice_map.range_scan.is_some() {
            return;
        }
        let job = self.session.voice_range_scan_job(&map);
        if job.speakers() == 0 {
            return;
        }
        self.voice_map.range_report = None;
        let control = Arc::new(VoiceMapControl::default());
        self.voice_map.range_scan = Some(control.clone());
        let worker = control.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&worker) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.voice_map.range_scan = None;
                let report = this.session.finish_voice_range_scan(result);
                this.voice_map.range_report = Some(report);
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                let active = this
                    .update(cx, |this, cx| {
                        let active = this.voice_map.range_scan.is_some();
                        if active {
                            cx.notify();
                        }
                        active
                    })
                    .unwrap_or(false);
                if !active {
                    break;
                }
            }
        })
        .detach();
    }

    /// The range condition: where the melody comes from, its span, and the measurement the
    /// voices not yet measured need before the list can say whether they sing it.
    fn render_voice_range(
        &self,
        map: &VoiceMap,
        fits: Option<&RangeFits>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let spacing = self.theme.atelier.spacing;
        let muted = |text: String| {
            Label::new(text)
                .size(TextSize::XSmall)
                .color(TextColor::Muted)
        };
        let mut column = div()
            .flex()
            .flex_col()
            .gap(spacing.xs)
            .child(muted(self.t(Key::VoiceRangeLabel).to_owned()))
            .child(
                SegmentedControl::new(
                    "voice-range-source",
                    [
                        Segment::label(self.t(Key::EnvelopeAny)),
                        Segment::label(self.t(Key::VoiceRangeFromTrack)),
                        Segment::label(self.t(Key::VoiceRangeManual)),
                    ],
                    self.voice_map.range_source,
                )
                .size(ControlSize::Small)
                .on_select(cx.listener(|this, choice: &usize, _, cx| {
                    if *choice == 2 && this.voice_map.manual == (0, 0) {
                        this.voice_map.manual = this
                            .singer_target()
                            .and_then(|track| this.session.singer_melody_span(track))
                            .unwrap_or((60, 72));
                    }
                    this.voice_map.range_source = *choice;
                    cx.notify();
                })),
            );
        match self.voice_map.range_source {
            1 => {
                let target = self.singer_target();
                let line = match (target, self.voice_range_span()) {
                    (Some(track), Some((low, high))) => format!(
                        "{} {}–{}",
                        self.project()
                            .track(track)
                            .map(|track| track.name.as_str())
                            .unwrap_or_default(),
                        pitch_name(low),
                        pitch_name(high)
                    ),
                    (Some(_), None) => self.t(Key::VoiceRangeNoNotes).to_owned(),
                    (None, _) => self.t(Key::SingerSelectTrack).to_owned(),
                };
                column = column.child(muted(line));
            }
            2 => {
                let (low, high) = self.voice_map.manual;
                let mut row = div().flex().flex_wrap().items_center().gap(spacing.xs);
                for (is_low, label, pitch) in [
                    (true, Key::VoiceRangeLowest, low),
                    (false, Key::VoiceRangeHighest, high),
                ] {
                    let side = if is_low { "low" } else { "high" };
                    row = row
                        .child(muted(self.t(label).to_owned()))
                        .child(
                            Button::icon_only(
                                SharedString::from(format!("voice-range-{side}-down")),
                                IconName::ChevronDown,
                            )
                            .ghost()
                            .size(ControlSize::Small)
                            .tooltip(self.t(Key::VoiceRangeDown))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.voice_map.manual =
                                        step_range(this.voice_map.manual, is_low, -1);
                                    cx.notify();
                                },
                            )),
                        )
                        .child(Label::new(pitch_name(pitch)).mono().size(TextSize::Small))
                        .child(
                            Button::icon_only(
                                SharedString::from(format!("voice-range-{side}-up")),
                                IconName::ChevronUp,
                            )
                            .ghost()
                            .size(ControlSize::Small)
                            .tooltip(self.t(Key::VoiceRangeUp))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.voice_map.manual =
                                        step_range(this.voice_map.manual, is_low, 1);
                                    cx.notify();
                                },
                            )),
                        );
                }
                column = column.child(row);
            }
            _ => {}
        }
        if let Some(control) = &self.voice_map.range_scan {
            column = column
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(spacing.sm)
                        .child(div().w(gpui::rems(6.)).child(ProgressBar::new(
                            control.completed() as f32 / control.total().max(1) as f32,
                        )))
                        .child(muted(format!(
                            "{} {}/{}",
                            self.t(Key::VoiceRangeMeasuring),
                            control.completed(),
                            control.total()
                        )))
                        .child(
                            Button::new("voice-range-cancel", self.t(Key::Cancel))
                                .ghost()
                                .size(ControlSize::Small)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.voice_map.cancel_range_scan();
                                    cx.notify();
                                })),
                        ),
                )
                // Measuring costs tens of seconds a speaker; say so for as long as it runs.
                .child(muted(self.t(Key::VoiceRangeSlow).to_owned()));
        } else if let Some(fits) = fits {
            let unmeasured = fits
                .iter()
                .filter(|(fit, _)| *fit == RangeFit::Unmeasured)
                .count()
                .min(map.points().len());
            if unmeasured > 0 {
                column = column
                    .child(muted(
                        self.t(Key::VoiceRangeUnmeasuredCount)
                            .replace("{count}", &unmeasured.to_string()),
                    ))
                    .child(
                        Button::new(
                            "voice-range-measure",
                            self.t(Key::VoiceRangeMeasure)
                                .replace("{count}", &unmeasured.to_string()),
                        )
                        .size(ControlSize::Small)
                        .tooltip(self.t(Key::VoiceRangeSlow))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.measure_voice_ranges(cx);
                            cx.notify();
                        })),
                    );
            }
        }
        if let Some(report) = &self.voice_map.range_report {
            if let Some(error) = &report.unsaved {
                column = column.child(
                    Label::new(format!("! {error}"))
                        .size(TextSize::XSmall)
                        .color(TextColor::Danger),
                );
            }
            for failure in report.failures.iter().take(3) {
                let who = match &failure.speaker {
                    Some(speaker) => format!("{} / {speaker}", failure.voice),
                    None => failure.voice.clone(),
                };
                column = column.child(muted(format!("{who}: {}", failure.reason)));
            }
        }
        column.into_any_element()
    }

    fn render_voice_finder(
        &self,
        map: &VoiceMap,
        rows: Vec<(usize, Option<f64>)>,
        fits: Option<&RangeFits>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let spacing = self.theme.atelier.spacing;
        let range_section = self.render_voice_range(map, fits, cx);
        let mut chips = div().flex().flex_wrap().gap(spacing.xs);
        if let Some(anchor) = self.voice_map.similar_to.and_then(|i| map.points().get(i)) {
            chips = chips.child(
                Button::new(
                    "voice-similar-chip",
                    format!("{}: {}", self.t(Key::VoiceMapNearest), anchor.name()),
                )
                .icon_after(IconName::Close)
                .size(ControlSize::Small)
                .tooltip(self.t(Key::TimbreRemoveCondition))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.voice_map.similar_to = None;
                    cx.notify();
                })),
            );
        }
        let list_id = if self.voice_map.similar_to.is_some() {
            "voice-neighbors"
        } else {
            "voice-all"
        };
        div()
            .id("voice-finder")
            .debug_selector(|| "voice-finder".into())
            .flex()
            .flex_col()
            .gap(spacing.sm)
            .min_w_0()
            .min_h_0()
            .child(SectionHeader::new(self.t(Key::VoiceMapVoices)))
            .child(self.render_voice_targets(cx))
            .child(range_section)
            .child(chips)
            .child(
                div()
                    .id(list_id)
                    .debug_selector(move || list_id.into())
                    .flex_1()
                    .min_h(gpui::rems(10.))
                    .p(spacing.xs)
                    .overflow_y_scroll()
                    .children(rows.into_iter().map(|(i, distance)| {
                        let point = &map.points()[i];
                        let group = map.clusters()[i];
                        let mut row = ListItem::new(
                            SharedString::from(format!("{list_id}-{i}")),
                            point.name().to_owned(),
                        )
                        .selected(self.voice_map.selected == Some(i))
                        .icon(IconName::Mic)
                        .icon_color(self.theme.atelier.categorical(group))
                        .description(match fits {
                            Some(_) => format!(
                                "{} · {}",
                                point.entry.voice_name,
                                self.voice_range_text(&point.entry.voice, &point.entry.speaker)
                            ),
                            None => point.entry.voice_name.clone(),
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.select_voice(i, cx);
                            cx.notify();
                        }));
                        if let Some((fit, _)) = fits.and_then(|fits| fits.get(i)) {
                            row = row.trailing(
                                Label::new(self.t(fit_label(*fit)))
                                    .size(TextSize::XSmall)
                                    .color(match fit {
                                        RangeFit::Outside => TextColor::Danger,
                                        _ => TextColor::Muted,
                                    }),
                            );
                        } else if let Some(distance) = distance {
                            row = row.trailing(
                                Label::new(format!("{distance:.2}"))
                                    .mono()
                                    .size(TextSize::XSmall)
                                    .color(TextColor::Muted),
                            );
                        }
                        row
                    })),
            )
    }

    fn render_voice_inspector(
        &self,
        map: &VoiceMap,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let spacing = self.theme.atelier.spacing;
        let shown = self.voice_map.selected.filter(|i| *i < map.points().len());
        let point = shown.map(|i| &map.points()[i]);
        let target = self
            .singer_target()
            .and_then(|track| self.project().track(track));
        let mut inspector = div()
            .id("voice-inspector")
            .debug_selector(|| "voice-inspector".into())
            .flex()
            .flex_col()
            .gap(spacing.md)
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .child(SectionHeader::new(point.map_or_else(
                || self.t(Key::VoiceMapSelect).to_owned(),
                |p| p.name().to_owned(),
            )));
        if let Some((index, point)) = shown.zip(point) {
            let axes = point.axes;
            let range = self
                .session
                .voice_range(&point.entry.voice, Some(&point.entry.speaker))
                .and_then(|entry| entry.range.comfortable.or(entry.range.usable));
            inspector = inspector
                .child(
                    Label::new(point.entry.voice_name.clone())
                        .size(TextSize::XSmall)
                        .color(TextColor::Muted),
                )
                .child(
                    Label::new(self.voice_group_name(map, map.clusters()[index]))
                        .size(TextSize::XSmall)
                        .color(TextColor::Muted),
                )
                .child(
                    Label::new(format!(
                        "{} {:.0}% · {} {:.0}% · {} {:.0}%",
                        self.t(Key::VoiceAxisBrightness),
                        axis_percent(axes.brightness),
                        self.t(Key::VoiceAxisBreathiness),
                        axis_percent(axes.breathiness),
                        self.t(Key::VoiceAxisDepth),
                        axis_percent(axes.depth),
                    ))
                    .size(TextSize::XSmall)
                    .color(TextColor::Muted),
                )
                .child(
                    Label::new(match range {
                        Some((low, high)) => format!(
                            "{} {}–{}",
                            self.t(Key::VoiceMapRange),
                            pitch_name(low),
                            pitch_name(high)
                        ),
                        None => self.t(Key::VoiceMapNoRange).to_owned(),
                    })
                    .size(TextSize::XSmall)
                    .color(TextColor::Muted),
                );
        }
        let hint = target
            .map(|track| auris_i18n::messages::voice_target(self.language(), &track.name))
            .unwrap_or_else(|| self.t(Key::SingerSelectTrack).to_string());
        inspector
            .child(self.render_voice_keyboard(cx))
            .child(
                Button::new("voice-use", self.t(Key::VoiceMapUse))
                    .primary()
                    .disabled(point.is_none() || target.is_none())
                    .full_width()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.adopt_voice(cx);
                        cx.notify();
                    })),
            )
            .child(
                Label::new(hint)
                    .size(TextSize::XSmall)
                    .color(TextColor::Muted),
            )
            .child(
                Button::new("voice-find-similar", self.t(Key::VoiceFindSimilar))
                    .disabled(point.is_none())
                    .full_width()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.voice_map.similar_to = this.voice_map.selected;
                        cx.notify();
                    })),
            )
    }

    /// The voice finder: the map, the list it narrows, and the voice chosen from either — the
    /// same three columns as Find Sounds, stacked the same way in a narrower window.
    pub(crate) fn render_voice_map(
        &self,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.voice_map.open {
            return None;
        }
        let theme = &self.theme.atelier;
        let spacing = theme.spacing;
        let busy = self.voice_map.control.is_some();
        let mut content = div().flex().flex_col().flex_1().min_h_0().gap(spacing.md);
        if let Some(error) = &self.voice_map.error {
            content = content.child(
                Label::new(format!("! {error}"))
                    .color(TextColor::Danger)
                    .size(TextSize::Small),
            );
        }
        if let Some(map) = &self.voice_map.map {
            if map.points().is_empty() {
                content = content.child(EmptyState::new(IconName::Mic, self.t(Key::VoiceMapEmpty)));
            } else {
                let targets = voice_targets(self.voice_map.targets);
                let mut rows = voice_rows(map, self.voice_map.similar_to, &targets);
                let span = self.voice_range_span();
                let fits = span.map(|span| self.voice_range_fits(map, span));
                if let Some(fits) = &fits {
                    rank_by_range(&mut rows, fits);
                }
                let ranked = !targets.is_empty() || fits.is_some();
                let figure = self.render_voice_figure(map, &rows, ranked, cx);
                let finder = self.render_voice_finder(map, rows, fits.as_deref(), cx);
                let inspector = self.render_voice_inspector(map, cx);
                let width = window.viewport_size().width;
                let body = div()
                    .id("voice-map-body")
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap(spacing.lg)
                    .overflow_y_scroll();
                let body = if width >= window.rem_size() * 64. {
                    body.child(figure)
                        .child(finder.w(gpui::rems(18.)).flex_shrink_0())
                        .child(inspector.w(gpui::rems(18.)).flex_shrink_0())
                } else if width >= window.rem_size() * 48. {
                    body.child(
                        div()
                            .id("voice-main")
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(spacing.lg)
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(figure)
                            .child(finder.h(gpui::rems(24.)).flex_shrink_0()),
                    )
                    .child(inspector.w(gpui::rems(18.)).flex_shrink_0())
                } else {
                    body.flex_col()
                        .child(figure)
                        .child(finder.w_full().h(gpui::rems(24.)).flex_shrink_0())
                        .child(inspector.w_full().flex_shrink_0())
                };
                content = content.child(body);
            }
        } else if !busy {
            content = content.child(EmptyState::new(IconName::Mic, self.t(Key::VoiceMapReady)));
        }
        let summary = match (&self.voice_map.control, &self.voice_map.map) {
            (Some(control), _) if control.total() == 0 => self.t(Key::VoiceMapListing).to_owned(),
            (Some(control), _) => format!(
                "{} {}/{}",
                self.t(Key::AnalysisRunning),
                control.completed(),
                control.total()
            ),
            (None, Some(map)) => {
                let mut line = format!(
                    "{}: {}",
                    self.t(Key::TimbreMapSkipped),
                    map.failures().len()
                );
                if map.limited() {
                    line = format!("{line} · {}", self.t(Key::VoiceMapLimited));
                }
                line
            }
            (None, None) => String::new(),
        };
        // Singing a probe costs seconds a speaker the first time; say so while it runs.
        let singing_notice = self
            .voice_map
            .control
            .as_ref()
            .filter(|control| control.singing() > 0)
            .map(|control| {
                div().px(spacing.lg).pb(spacing.sm).child(
                    Label::new(
                        self.t(Key::VoiceMapSlow)
                            .replace("{count}", &control.singing().to_string()),
                    )
                    .size(TextSize::XSmall)
                    .color(TextColor::Muted),
                )
            });
        let progress = self.voice_map.control.as_ref().map(|control| {
            div().w(gpui::rems(8.)).child(ProgressBar::new(
                control.completed() as f32 / control.total().max(1) as f32,
            ))
        });
        let failures = self
            .voice_map
            .map
            .as_ref()
            .filter(|map| !map.failures().is_empty() && !busy)
            .map(|map| {
                let lines: Vec<String> = map
                    .failures()
                    .iter()
                    .map(|failure| match &failure.speaker {
                        Some(speaker) => {
                            format!("{} / {speaker}: {}", failure.voice, failure.reason)
                        }
                        None => format!("{}: {}", failure.voice, failure.reason),
                    })
                    .collect();
                div()
                    .id("voice-failures")
                    .px(spacing.lg)
                    .pb(spacing.sm)
                    .max_h(gpui::rems(5.))
                    .overflow_y_scroll()
                    .child(
                        Label::new(lines.join("\n"))
                            .size(TextSize::XSmall)
                            .color(TextColor::Muted),
                    )
            });
        Some(
            div()
                .id("voice-map")
                .size_full()
                .flex()
                .flex_col()
                .bg(theme.window_fill())
                .text_color(theme.colors.text)
                .font(theme.typography.ui.clone())
                .occlude()
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_end()
                        .gap(spacing.sm)
                        .p(spacing.md)
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(theme.colors.separator)
                        .child(if busy {
                            Button::new("voice-cancel", self.t(Key::Cancel))
                                .size(ControlSize::Small)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.voice_map.cancel();
                                    cx.notify();
                                }))
                        } else {
                            Button::new("voice-rescan", self.t(Key::VoiceMapRescan))
                                .size(ControlSize::Small)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.scan_voice_map(true, cx);
                                    cx.notify();
                                }))
                        })
                        .child(
                            Button::new("voice-close", self.t(Key::Close))
                                .ghost()
                                .size(ControlSize::Small)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_voice_map();
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .p(spacing.lg)
                        .child(content),
                )
                .children(singing_notice)
                .children(failures)
                .child(
                    StatusBar::new()
                        .message(summary)
                        .busy(busy)
                        .trailing(div().children(progress)),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests;
