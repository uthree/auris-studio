//! Find Drums: every measurable drum kit placed in 3-D acoustic space, auditioned via a demo
//! beat or individual drum pads, and adopted on a drum track in one undoable flow.
//!
//! This window is the drum-side twin of Find Sounds (`timbre_map`) and Find Voices (`voice_map`).
//! Kits are placed by fixed acoustic descriptors — brightness, low-end weight and decay length —
//! and coloured by acoustic clusters fitted in full feature space.

use std::sync::Arc;

use atelier::plot::{Plot3d, PlotPoint};
use atelier::{
    Button, Card, ControlSize, EmptyState, IconName, Label, ListItem, ProgressBar, SectionHeader,
    Segment, SegmentedControl, StatusBar, TextColor, TextSize,
};
use auris_i18n::Key;
use auris_session::prelude::*;
use auris_session::{DrumKitMap, DrumPreviewKind, DrumTargets, TimbreMapControl};
use gpui::{AnyElement, Context, IntoElement, SharedString, div, prelude::*};

use crate::app::AurisApp;
use crate::ui::drums::role_key;
use crate::ui::timbre_map::plot::{TURNS, TimbreView, VIEW_LABELS, plot_data};

/// State for the Find Drums auxiliary window.
#[derive(Default)]
pub(crate) struct DrumMapState {
    pub(crate) open: bool,
    camera: TimbreView,
    hovered: Option<usize>,
    /// The kit whose nearest neighbours the list is narrowed to, until the chip is removed.
    similar_to: Option<usize>,
    /// Selected cluster filter.
    group: Option<usize>,
    /// One choice per axis (brightness, weight, decay): 0 any, 1 low, 2 middle, 3 high.
    targets: [usize; 3],
    pub(crate) map: Option<Arc<DrumKitMap>>,
    pub(crate) control: Option<TimbreMapControl>,
    generation: u64,
    pub(crate) selected: Option<usize>,
    preview: DrumPreviewState,
    error: Option<String>,
}

#[derive(Default)]
struct DrumPreviewState {
    serial: u64,
    control: Option<TimbreMapControl>,
    status: Option<auris_session::OutputPreviewStatus>,
    active_kind: Option<DrumPreviewKind>,
}

impl DrumPreviewState {
    fn stop(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        if let Some(control) = self.control.take() {
            control.cancel();
        }
        if let Some(status) = self.status.take() {
            status.stop();
        }
        self.active_kind = None;
    }
}

impl Drop for DrumPreviewState {
    fn drop(&mut self) {
        self.stop();
    }
}

impl DrumMapState {
    /// Stops any scan or audition in progress while keeping an already built map.
    pub(crate) fn cancel(&mut self) {
        self.preview.stop();
        if let Some(control) = self.control.take() {
            control.cancel();
        }
        self.generation = self.generation.wrapping_add(1);
    }
}

fn pick_source_index(series: &[Vec<usize>], point: Option<PlotPoint>) -> Option<usize> {
    let point = point?;
    series.get(point.series)?.get(point.index).copied()
}

fn target_value(choice: usize) -> Option<f64> {
    match choice {
        1 => Some(0.15),
        2 => Some(0.5),
        3 => Some(0.85),
        _ => None,
    }
}

fn drum_targets(choices: [usize; 3]) -> DrumTargets {
    DrumTargets {
        brightness: target_value(choices[0]),
        weight: target_value(choices[1]),
        decay: target_value(choices[2]),
        noise: None,
    }
}

impl AurisApp {
    /// The drum track Find Drums would apply a kit to: the selected track if it is a drum track,
    /// otherwise the sole drum track in the project.
    pub(crate) fn drum_target(&self) -> Option<TrackId> {
        self.selected_track
            .filter(|track| {
                self.project()
                    .track(*track)
                    .is_some_and(|track| track.kind.is_drum())
            })
            .or_else(|| {
                let mut drums = self
                    .project()
                    .tracks
                    .iter()
                    .filter(|track| track.kind.is_drum())
                    .map(|track| track.id);
                let only = drums.next()?;
                drums.next().is_none().then_some(only)
            })
    }

    /// Opens Find Drums, scanning the library the first time in this run.
    pub(crate) fn open_drum_map(&mut self, cx: &mut Context<Self>) {
        self.close_timbre_map();
        self.close_voice_map();
        self.drum_map.open = true;
        self.raise_auxiliary = Some(crate::auxiliary_window::Surface::TimbreMap);
        if self.drum_map.map.is_none() && self.drum_map.control.is_none() {
            self.scan_drum_map(false, cx);
        }
    }

    pub(crate) fn close_drum_map(&mut self) {
        self.drum_map.cancel();
        self.drum_map.open = false;
    }

    /// Scans the library's drum kits in the background.
    pub(crate) fn scan_drum_map(&mut self, rescan: bool, cx: &mut Context<Self>) {
        self.drum_map.cancel();
        self.drum_map.selected = None;
        self.drum_map.similar_to = None;
        self.drum_map.group = None;
        self.drum_map.hovered = None;
        self.drum_map.error = None;
        self.drum_map.map = None;
        let mut job = self.session.drum_map_job(&self.settings.plugin_paths);
        if rescan {
            job = job.refreshed();
        }
        let generation = self.drum_map.generation;
        let control = TimbreMapControl::default();
        self.drum_map.control = Some(control.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&control) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.drum_map.generation != generation {
                    return;
                }
                this.drum_map.control = None;
                match result {
                    Ok(map) => this.drum_map.map = Some(Arc::new(map)),
                    Err(error) => this.drum_map.error = Some(error.to_string()),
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
                        let active = this.drum_map.generation == generation
                            && this.drum_map.control.is_some();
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

    fn select_drum_kit(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(map) = self.drum_map.map.clone() else {
            return;
        };
        if index >= map.points().len() {
            return;
        }
        self.drum_map.selected = Some(index);
        self.drum_map.error = None;
        self.preview_drum_kit(DrumPreviewKind::Beat, cx);
    }

    fn preview_drum_kit(&mut self, kind: DrumPreviewKind, cx: &mut Context<Self>) {
        self.drum_map.preview.stop();
        if !self.acquire_audio(cx) {
            return;
        }
        let Some((map, index)) = self.drum_map.map.clone().zip(self.drum_map.selected) else {
            return;
        };
        self.drum_map.preview.active_kind = Some(kind);
        self.drum_map.error = None;
        let job = match self.session.drum_preview_job(&map, index, kind) {
            Ok(job) => job,
            Err(error) => {
                self.drum_map.error = Some(error.to_string());
                return;
            }
        };
        let control = TimbreMapControl::default();
        self.drum_map.preview.control = Some(control.clone());
        let serial = self.drum_map.preview.serial;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&control) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.drum_map.preview.serial != serial || !this.drum_map.open {
                    return;
                }
                this.drum_map.preview.control = None;
                match result {
                    Ok(buffer) => this.play_drum_preview(buffer),
                    Err(error) => {
                        this.drum_map.preview.active_kind = None;
                        this.drum_map.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn play_drum_preview(&mut self, buffer: Arc<AudioBuffer>) {
        if self.session.audio_suspended() {
            return;
        }
        let played = if self.session.is_recording() {
            Err(auris_session::SessionError::RecordingInProgress)
        } else {
            self.session.play_output_preview(buffer)
        };
        match played {
            Ok(status) => self.drum_map.preview.status = Some(status),
            Err(error) => {
                self.drum_map.preview.active_kind = None;
                self.drum_map.error = Some(error.to_string());
            }
        }
    }

    fn adopt_drum_kit(&mut self) {
        let Some(point) = self
            .drum_map
            .map
            .as_ref()
            .and_then(|map| self.drum_map.selected.and_then(|i| map.points().get(i)))
            .cloned()
        else {
            return;
        };
        let Some(track) = self.drum_target() else {
            self.drum_map.error = Some(self.t(Key::ErrorNoDrumTrack).into());
            return;
        };
        self.drum_map.preview.stop();
        self.drum_map.error = None;
        if let Err(error) = self.session.use_drum_kit_sound(track, &point.sound) {
            self.drum_map.error = Some(error.to_string());
        }
    }

    fn drum_group_name(&self, map: &DrumKitMap, group: usize) -> String {
        let representative = map
            .cluster_summaries()
            .iter()
            .find(|summary| summary.id == group)
            .and_then(|summary| map.points().get(summary.representative))
            .map(|point| point.sound.name.as_str())
            .unwrap_or("—");
        self.t(Key::DrumMapGroupLike)
            .replace("{{name}}", representative)
    }

    fn drum_scoped_rows(
        &self,
        map: &DrumKitMap,
        targets: &DrumTargets,
    ) -> Vec<(usize, Option<f64>)> {
        let ranked: Vec<(usize, Option<f64>)> = match self.drum_map.similar_to {
            Some(anchor) => map
                .nearest(anchor, map.points().len())
                .into_iter()
                .map(|(i, d)| (i, Some(d)))
                .collect(),
            None if !targets.is_empty() => map
                .search_character(targets)
                .into_iter()
                .map(|(i, d)| (i, Some(d)))
                .collect(),
            None => (0..map.points().len()).map(|i| (i, None)).collect(),
        };
        match self.drum_map.group {
            Some(group) => ranked
                .into_iter()
                .filter(|(i, _)| map.clusters().get(*i) == Some(&group))
                .collect(),
            None => ranked,
        }
    }

    fn render_drum_figure(
        &self,
        map: &DrumKitMap,
        rows: &[(usize, Option<f64>)],
        ranked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = &self.theme.atelier;
        let spacing = theme.spacing;
        let (positions, extent) = plot_data(&map.positions());
        let mut plot = Plot3d::new()
            .id("drum-plot-content")
            .labels(
                self.t(Key::DrumAxisBrightness),
                self.t(Key::DrumAxisWeight),
                self.t(Key::DrumAxisDecay),
            )
            .x_range(-extent, extent)
            .y_range(-extent, extent)
            .z_range(-extent, extent)
            .view(self.drum_map.camera.azimuth, self.drum_map.camera.elevation);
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
            for &(i, _) in rows.iter().take(5) {
                plot = plot.scatter(vec![positions[i]], Some(theme.colors.accent));
                pick_sources.push(vec![i]);
            }
        }
        if let Some(index) = self.drum_map.selected.filter(|i| *i < positions.len()) {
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
                    this.drum_map.hovered = index;
                    if let Some(index) = index {
                        this.select_drum_kit(index, cx);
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
                        this.drum_map.camera.azimuth = angles.0;
                        this.drum_map.camera.elevation = angles.1;
                        this.drum_map.camera.preset = None;
                        cx.notify();
                    });
                }
            });
        let mut well = div()
            .id("drum-plot")
            .debug_selector(|| "drum-plot".into())
            .relative()
            .flex_1()
            .min_h(gpui::rems(12.))
            .w_full()
            .rounded(theme.shape.radius_sm)
            .bg(theme.colors.sunken)
            .overflow_hidden()
            .child(plot);
        if let Some(index) = self.drum_map.hovered.filter(|i| *i < count) {
            well = well.tooltip(crate::ui::tooltip::text_tip(format!(
                "{} · {}",
                map.points()[index].sound.name,
                self.drum_group_name(map, map.clusters()[index])
            )));
        }
        let views = SegmentedControl::new(
            "drum-views",
            VIEW_LABELS.map(|key| Segment::label(self.t(key))),
            self.drum_map.camera.preset.unwrap_or(usize::MAX),
        )
        .size(ControlSize::Small)
        .on_select(cx.listener(|this, index: &usize, _, cx| {
            this.drum_map.camera.set_view(*index);
            cx.notify();
        }));
        let mut turns = div().flex().items_center().gap(spacing.xs);
        for ((id, icon), (label, azimuth, elevation)) in [
            ("drum-left", IconName::ChevronLeft),
            ("drum-right", IconName::ChevronRight),
            ("drum-up", IconName::ChevronUp),
            ("drum-down", IconName::ChevronDown),
        ]
        .into_iter()
        .zip(TURNS)
        {
            turns = turns.child(
                Button::icon_only(id, icon)
                    .ghost()
                    .size(ControlSize::Small)
                    .tooltip(self.t(label))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.drum_map.camera.turn(azimuth, elevation);
                        cx.notify();
                    })),
            );
        }
        let mut legend = div()
            .id("drum-legend")
            .flex()
            .flex_wrap()
            .gap(spacing.sm)
            .max_h(gpui::rems(6.))
            .overflow_y_scroll();
        for summary in map.cluster_summaries() {
            let group = summary.id;
            legend = legend.child(
                div()
                    .id(SharedString::from(format!("drum-group-{}", summary.id)))
                    .debug_selector(move || format!("drum-group-{group}"))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.drum_map.group = (this.drum_map.group != Some(group)).then_some(group);
                        this.drum_map.similar_to = None;
                        cx.notify();
                    }))
                    .flex()
                    .items_center()
                    .gap(spacing.xs)
                    .max_w(gpui::rems(15.))
                    .tooltip(crate::ui::tooltip::text_tip(summary.examples.join(" · ")))
                    .child(
                        div()
                            .flex_none()
                            .size(gpui::rems(0.6))
                            .rounded_full()
                            .bg(theme.categorical(summary.id)),
                    )
                    .child(
                        div().min_w_0().truncate().child(
                            Label::new(self.drum_group_name(map, summary.id))
                                .size(TextSize::XSmall)
                                .color(TextColor::Muted),
                        ),
                    )
                    .child(
                        div().flex_none().child(
                            Label::new(format!("· {}", summary.kit_count))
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
                Label::new(self.t(Key::DrumMapGeometry))
                    .size(TextSize::XSmall)
                    .color(TextColor::Muted),
            )
            .child(legend)
            .into_any_element()
    }

    fn render_drum_finder(
        &self,
        map: &DrumKitMap,
        rows: &[(usize, Option<f64>)],
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = &self.theme.atelier;
        let spacing = theme.spacing;
        let axis_controls = [
            (
                0usize,
                "drum-axis-brightness",
                self.t(Key::DrumAxisBrightness),
                [
                    self.t(Key::EnvelopeAny),
                    self.t(Key::VoiceTargetDark),
                    self.t(Key::VoiceTargetMiddle),
                    self.t(Key::VoiceTargetBright),
                ],
            ),
            (
                1usize,
                "drum-axis-weight",
                self.t(Key::DrumAxisWeight),
                [
                    self.t(Key::EnvelopeAny),
                    self.t(Key::VoiceTargetLight),
                    self.t(Key::VoiceTargetMiddle),
                    self.t(Key::DrumTargetHeavy),
                ],
            ),
            (
                2usize,
                "drum-axis-decay",
                self.t(Key::DrumAxisDecay),
                [
                    self.t(Key::EnvelopeAny),
                    self.t(Key::DrumTargetTight),
                    self.t(Key::VoiceTargetMiddle),
                    self.t(Key::DrumTargetLong),
                ],
            ),
        ];
        let mut target_rows = div().flex().flex_col().gap(spacing.xs);
        for (axis, id, label, choices) in axis_controls {
            target_rows = target_rows.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(spacing.xs)
                    .child(
                        Label::new(label)
                            .size(TextSize::XSmall)
                            .color(TextColor::Muted),
                    )
                    .child(
                        SegmentedControl::new(
                            id,
                            choices.into_iter().map(Segment::label),
                            self.drum_map.targets[axis],
                        )
                        .size(ControlSize::Small)
                        .on_select(cx.listener(
                            move |this, choice: &usize, _, cx| {
                                this.drum_map.targets[axis] = *choice;
                                cx.notify();
                            },
                        )),
                    ),
            );
        }
        let group_chip = self.drum_map.group.map(|group| {
            Button::new("drum-clear-group", self.drum_group_name(map, group))
                .icon_after(IconName::Close)
                .size(ControlSize::Small)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.drum_map.group = None;
                    cx.notify();
                }))
        });
        let similar_chip = self
            .drum_map
            .similar_to
            .and_then(|anchor| map.points().get(anchor))
            .map(|anchor| {
                Button::new(
                    "drum-clear-similar",
                    format!("{}: {}", self.t(Key::DrumMapNearest), anchor.sound.name),
                )
                .icon_after(IconName::Close)
                .size(ControlSize::Small)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.drum_map.similar_to = None;
                    cx.notify();
                }))
            });
        let list_items: Vec<AnyElement> = rows
            .iter()
            .filter_map(|&(index, distance)| {
                let point = map.points().get(index)?;
                let group = map.clusters().get(index).copied().unwrap_or(0);
                let mut item = ListItem::new(
                    SharedString::from(format!("drum-row-{index}")),
                    point.sound.name.clone(),
                )
                .selected(self.drum_map.selected == Some(index))
                .icon(IconName::Music)
                .icon_color(theme.categorical(group))
                .description(point.library.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_drum_kit(index, cx);
                    cx.notify();
                }));
                if let Some(distance) = distance {
                    item = item.trailing(
                        Label::new(format!("{distance:.2}"))
                            .mono()
                            .size(TextSize::XSmall)
                            .color(TextColor::Muted),
                    );
                }
                Some(item.into_any_element())
            })
            .collect();
        div()
            .id("drum-finder")
            .debug_selector(|| "drum-finder".into())
            .flex()
            .flex_col()
            .gap(spacing.sm)
            .min_w_0()
            .min_h_0()
            .child(SectionHeader::new(self.t(Key::DrumMapKits)))
            .child(target_rows)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(spacing.xs)
                    .children(group_chip)
                    .children(similar_chip),
            )
            .child(
                div()
                    .id("drum-list")
                    .debug_selector(|| "drum-list".into())
                    .flex_1()
                    .min_h(gpui::rems(10.))
                    .p(spacing.xs)
                    .overflow_y_scroll()
                    .children(list_items),
            )
    }

    fn render_drum_inspector(
        &self,
        map: &DrumKitMap,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let spacing = self.theme.atelier.spacing;
        let shown = self.drum_map.selected.filter(|i| *i < map.points().len());
        let point = shown.map(|i| &map.points()[i]);
        let target = self
            .drum_target()
            .and_then(|track| self.project().track(track));
        let mut inspector = div()
            .id("drum-inspector")
            .debug_selector(|| "drum-inspector".into())
            .flex()
            .flex_col()
            .gap(spacing.md)
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .child(SectionHeader::new(point.map_or_else(
                || self.t(Key::DrumMapSelect).to_owned(),
                |p| p.sound.name.clone(),
            )));
        if let Some(point) = point {
            let c = point.character;
            inspector = inspector
                .child(
                    Label::new(point.library.clone())
                        .size(TextSize::XSmall)
                        .color(TextColor::Muted),
                )
                .child(
                    div().flex().flex_col().gap(spacing.xs).child(
                        Label::new(format!(
                            "{}: {:.0}% · {}: {:.0}% · {}: {:.0}%",
                            self.t(Key::DrumAxisBrightness),
                            c.brightness * 100.0,
                            self.t(Key::DrumAxisWeight),
                            c.weight * 100.0,
                            self.t(Key::DrumAxisDecay),
                            c.decay * 100.0,
                        ))
                        .mono()
                        .size(TextSize::XSmall)
                        .color(TextColor::Muted),
                    ),
                );
        }
        let playing = self.drum_map.preview.control.is_some();
        let mut pad_grid = div().flex().flex_wrap().gap(spacing.xs);
        for role in DrumRole::ALL {
            let label = self.t(role_key(role));
            let active = self.drum_map.preview.active_kind == Some(DrumPreviewKind::Role(role));
            let mut pad = Button::new(SharedString::from(format!("drum-pad-{role:?}")), label)
                .size(ControlSize::Small)
                .disabled(point.is_none())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.preview_drum_kit(DrumPreviewKind::Role(role), cx);
                    cx.notify();
                }));
            if active {
                pad = pad.primary();
            }
            pad_grid = pad_grid.child(pad);
        }
        let audition = div()
            .flex()
            .flex_col()
            .gap(spacing.xs)
            .child(Label::new(self.t(Key::DrumMapAudition)).size(TextSize::Small))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(spacing.xs)
                    .child(
                        Button::new("drum-play-beat", self.t(Key::DrumMapPlayBeat))
                            .icon(IconName::Play)
                            .size(ControlSize::Small)
                            .disabled(point.is_none())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.preview_drum_kit(DrumPreviewKind::Beat, cx);
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("drum-stop-preview", self.t(Key::TimbreMapStop))
                            .icon(IconName::Stop)
                            .ghost()
                            .size(ControlSize::Small)
                            .disabled(
                                self.drum_map.preview.status.is_none()
                                    && self.drum_map.preview.control.is_none(),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.drum_map.preview.stop();
                                cx.notify();
                            })),
                    )
                    .children(playing.then(|| {
                        Label::new(self.t(Key::TimbreMapPreparing))
                            .size(TextSize::XSmall)
                            .color(TextColor::Muted)
                    })),
            )
            .child(pad_grid);
        let target_hint = match target {
            Some(track) => format!("→ {}", track.name),
            None => self.t(Key::ErrorNoDrumTrack).to_owned(),
        };
        inspector
            .child(audition)
            .child(
                Button::new("drum-use", self.t(Key::DrumMapUse))
                    .primary()
                    .disabled(point.is_none() || target.is_none())
                    .full_width()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.adopt_drum_kit();
                        cx.notify();
                    })),
            )
            .child(
                Label::new(target_hint)
                    .size(TextSize::XSmall)
                    .color(TextColor::Muted),
            )
            .child(
                Button::new("drum-find-similar", self.t(Key::DrumFindSimilar))
                    .disabled(point.is_none())
                    .full_width()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.drum_map.group = None;
                        this.drum_map.similar_to = this.drum_map.selected;
                        cx.notify();
                    })),
            )
    }

    /// Renders the Find Drums auxiliary window.
    pub(crate) fn render_drum_map(
        &self,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.drum_map.open {
            return None;
        }
        let theme = &self.theme.atelier;
        let spacing = theme.spacing;
        let busy = self.drum_map.control.is_some();
        let mut content = div().flex().flex_col().flex_1().min_h_0().gap(spacing.md);
        if let Some(error) = &self.drum_map.error {
            content = content.child(
                Label::new(format!("! {error}"))
                    .color(TextColor::Danger)
                    .size(TextSize::Small),
            );
        }
        if let Some(map) = &self.drum_map.map {
            if map.points().is_empty() {
                content =
                    content.child(EmptyState::new(IconName::Music, self.t(Key::DrumMapEmpty)));
            } else {
                let targets = drum_targets(self.drum_map.targets);
                let rows = self.drum_scoped_rows(map, &targets);
                let ranked = !targets.is_empty() || self.drum_map.similar_to.is_some();
                let figure = self.render_drum_figure(map, &rows, ranked, cx);
                let finder = self.render_drum_finder(map, &rows, cx);
                let inspector = self.render_drum_inspector(map, cx);
                let width = window.viewport_size().width;
                let body = div()
                    .id("drum-map-body")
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
                            .id("drum-main")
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
        } else if let Some(control) = &self.drum_map.control {
            let total = control.total();
            let title = if total == 0 {
                self.t(Key::DrumMapListing).to_owned()
            } else {
                self.t(Key::AnalysisRunning).to_owned()
            };
            content = content.child(self.render_sound_map_progress(
                title,
                control.completed(),
                total,
                Some(self.t(Key::DrumMapReady).to_owned()),
            ));
        } else {
            content = content.child(EmptyState::new(IconName::Music, self.t(Key::DrumMapReady)));
        }
        let summary = match (&self.drum_map.control, &self.drum_map.map) {
            (Some(control), _) if control.total() == 0 => self.t(Key::DrumMapListing).to_owned(),
            (Some(control), _) => format!(
                "{} {}/{}",
                self.t(Key::AnalysisRunning),
                control.completed(),
                control.total()
            ),
            (None, Some(map)) => {
                let mut line = format!("{}: {}", self.t(Key::TimbreMapSkipped), map.skipped.len());
                if map.limited {
                    line = format!("{line} · {}", self.t(Key::DrumMapLimited));
                }
                line
            }
            (None, None) => String::new(),
        };
        let progress = self.drum_map.control.as_ref().map(|control| {
            div().w(gpui::rems(8.)).child(ProgressBar::new(
                control.completed() as f32 / control.total().max(1) as f32,
            ))
        });
        Some(
            div()
                .id("drum-map")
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
                        .justify_between()
                        .gap(spacing.sm)
                        .p(spacing.md)
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(theme.colors.separator)
                        .child(self.render_sound_map_tabs(2, cx))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(spacing.sm)
                                .child(if busy {
                                    Button::new("drum-cancel", self.t(Key::Cancel))
                                        .size(ControlSize::Small)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.drum_map.cancel();
                                            cx.notify();
                                        }))
                                } else {
                                    Button::new("drum-rescan", self.t(Key::DrumMapRescan))
                                        .size(ControlSize::Small)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.scan_drum_map(true, cx);
                                            cx.notify();
                                        }))
                                })
                                .child(
                                    Button::new("drum-close", self.t(Key::Close))
                                        .ghost()
                                        .size(ControlSize::Small)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.close_sound_map();
                                            cx.notify();
                                        })),
                                ),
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
mod tests {
    use super::*;
    use crate::harness::{open, paint};
    use gpui::TestAppContext;

    #[test]
    fn drum_target_choices_map_to_ordered_axis_values() {
        assert_eq!(target_value(0), None);
        assert!(target_value(1).unwrap() < target_value(2).unwrap());
        assert!(target_value(2).unwrap() < target_value(3).unwrap());
        let targets = drum_targets([3, 1, 2]);
        assert_eq!(targets.brightness, target_value(3));
        assert_eq!(targets.weight, target_value(1));
        assert_eq!(targets.decay, target_value(2));
        assert_eq!(targets.noise, None);
    }

    #[gpui::test]
    fn drum_map_window_renders_and_adopts_selected_kit(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        let control = TimbreMapControl::default();
        let (drum_track, map) = cx.update(|_, cx| {
            app.update(cx, |app, _| {
                let track = app
                    .session
                    .add_default_drum_track("Kit")
                    .expect("add drum track");
                let map = app
                    .session
                    .drum_map_job(&[])
                    .without_plugins()
                    .run(&control)
                    .expect("measure built-in drum kits");
                (track, Arc::new(map))
            })
        });
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.selected_track = Some(drum_track);
                app.drum_map.open = true;
                app.drum_map.map = Some(map.clone());
                app.drum_map.selected = Some(0);
                cx.notify();
            });
        });
        paint(&app, cx);
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                assert_eq!(app.drum_target(), Some(drum_track));
                app.adopt_drum_kit();
                assert_eq!(app.drum_map.error, None);
            });
        });
    }

    #[gpui::test]
    fn open_sound_map_picks_tab_matching_selected_track(cx: &mut TestAppContext) {
        let (app, cx) = open(cx);
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                let drum = app.session.add_default_drum_track("Drums").unwrap();
                let singer = app.session.add_singer_track("Lead");
                let synth = app.session.add_default_instrument_track("Keys").unwrap();

                app.selected_track = Some(drum);
                app.open_sound_map(cx);
                assert!(app.drum_map.open);
                assert!(!app.timbre_map.open && !app.voice_map.open);

                app.selected_track = Some(singer);
                app.open_sound_map(cx);
                assert!(app.voice_map.open);
                assert!(!app.timbre_map.open && !app.drum_map.open);

                app.selected_track = Some(synth);
                app.open_sound_map(cx);
                assert!(app.timbre_map.open);
                assert!(!app.voice_map.open && !app.drum_map.open);

                app.close_sound_map();
                assert!(!app.timbre_map.open && !app.voice_map.open && !app.drum_map.open);
            });
        });
    }
}
