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
use crate::ui::map_tabs::MapTab;
use atelier::plot::{Plot3d, PlotPoint};
use atelier::{
    Button, Card, ControlSize, EmptyState, IconName, Label, ListItem, ProgressBar, SectionHeader,
    Segment, SegmentedControl, StatusBar, TextColor, TextSize,
};
use auris_i18n::Key;
use auris_session::voice_ranges::RangeScanReport;
use auris_session::voice_timbres::{PREVIEW_PITCH, VoiceMap, VoiceMapControl};
use gpui::{
    AnyElement, App, Context, IntoElement, SharedString, WeakEntity, Window, div, prelude::*,
};

use super::timbre_map::plot::{TURNS, TimbreView, VIEW_LABELS, plot_data};

use super::voice_finder::{
    self, KeyboardControls, RangeControls, RangeFits, VoiceFinderAction, VoiceFinderButton,
    VoiceFinderButtonKind, VoiceFinderControls, VoiceFinderRow, VoiceFinderText, VoiceRows,
    initial_manual_range, rank_by_range, step_range, voice_group_name, voice_range_fits,
    voice_targets,
};

struct DesktopVoiceFinderControls<'a> {
    theme: &'a atelier::Theme,
    entity: WeakEntity<AurisApp>,
}

impl DesktopVoiceFinderControls<'_> {
    fn handler<E>(
        &self,
        action: impl Fn(&E) -> VoiceFinderAction + 'static,
    ) -> impl Fn(&E, &mut Window, &mut App) + 'static {
        let entity = self.entity.clone();
        move |event, _, cx| {
            if let Some(entity) = entity.upgrade() {
                entity.update(cx, |app, cx| {
                    app.handle_voice_finder_action(action(event), cx)
                });
            }
        }
    }

    fn label(text: String, style: VoiceFinderText) -> Label {
        let label = Label::new(text);
        match style {
            VoiceFinderText::Caption => label.size(TextSize::XSmall).color(TextColor::Muted),
            VoiceFinderText::Text => label.size(TextSize::Small),
            VoiceFinderText::Pitch => label.mono().size(TextSize::Small),
            VoiceFinderText::Distance => {
                label.mono().size(TextSize::XSmall).color(TextColor::Muted)
            }
            VoiceFinderText::Danger => label.size(TextSize::XSmall).color(TextColor::Danger),
        }
    }
}

impl VoiceFinderControls for DesktopVoiceFinderControls<'_> {
    fn text(&self, text: String, style: VoiceFinderText) -> AnyElement {
        Self::label(text, style).into_any_element()
    }

    fn segments(
        &self,
        id: SharedString,
        choices: &[&'static str],
        selected: usize,
        action: impl Fn(usize) -> VoiceFinderAction + 'static,
    ) -> AnyElement {
        SegmentedControl::new(
            id,
            choices.iter().map(|label| Segment::label(*label)),
            selected,
        )
        .size(ControlSize::Small)
        .on_select(self.handler(move |choice| action(*choice)))
        .into_any_element()
    }

    fn button(&self, button: VoiceFinderButton, action: VoiceFinderAction) -> AnyElement {
        let element = match button.kind {
            VoiceFinderButtonKind::Plain => Button::new(button.id, button.label),
            VoiceFinderButtonKind::Ghost => Button::new(button.id, button.label).ghost(),
            VoiceFinderButtonKind::ArrowDown => {
                Button::icon_only(button.id, IconName::ChevronDown).ghost()
            }
            VoiceFinderButtonKind::ArrowUp => {
                Button::icon_only(button.id, IconName::ChevronUp).ghost()
            }
            VoiceFinderButtonKind::Chip => {
                Button::new(button.id, button.label).icon_after(IconName::Close)
            }
        }
        .size(ControlSize::Small)
        .disabled(!button.enabled)
        .on_click(self.handler(move |_| action));
        match button.tooltip {
            Some(tooltip) => element.tooltip(tooltip).into_any_element(),
            None => element.into_any_element(),
        }
    }

    fn piano(&self, enabled: bool, pressed: Option<u8>) -> AnyElement {
        atelier::PianoKeyboard::octave("voice-key")
            .pressed(pressed)
            .disabled(!enabled)
            .on_press(self.handler(|pitch| VoiceFinderAction::Preview(*pitch)))
            .into_any_element()
    }

    fn progress(&self, ratio: f32) -> AnyElement {
        ProgressBar::new(ratio).into_any_element()
    }

    fn row(&self, id: SharedString, row: VoiceFinderRow) -> AnyElement {
        let index = row.index;
        let element = ListItem::new(id, row.name)
            .selected(row.selected)
            .icon(IconName::Mic)
            .icon_color(self.theme.categorical(row.group))
            .description(row.description)
            .on_click(self.handler(move |_| VoiceFinderAction::Select(index)));
        match row.trailing {
            Some((text, style)) => element
                .trailing(Self::label(text, style))
                .into_any_element(),
            None => element.into_any_element(),
        }
    }
}

#[derive(Default)]
pub(crate) struct VoiceMapState {
    pub(crate) open: bool,
    camera: TimbreView,
    hovered: Option<usize>,
    /// The voice whose nearest neighbours the list is narrowed to, until the chip is removed.
    similar_to: Option<usize>,
    group: Option<usize>,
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
        self.close_timbre_map();
        self.close_drum_map();
        self.voice_map.open = true;
        self.raise_auxiliary = Some(crate::auxiliary_window::Surface::TimbreMap);
        if self.voice_map.map.is_none() && self.voice_map.control.is_none() {
            self.scan_voice_map(false, cx);
        }
    }

    fn stop_voice_map_scan(&mut self) {
        if let Some(control) = &self.voice_map.control {
            let entries = control.cancel_and_take_measurements();
            if !entries.is_empty()
                && let Err(error) = self.session.keep_voice_timbres(entries)
            {
                log::warn!("could not save partial voice scan: {error}");
            }
        }
        self.voice_map.cancel();
    }

    pub(crate) fn close_voice_map(&mut self) {
        self.stop_voice_map_scan();
        self.voice_map.open = false;
    }

    /// Places every installed voice. The book answers for the speakers it already holds;
    /// `rescan` sings every speaker again.
    pub(crate) fn scan_voice_map(&mut self, rescan: bool, cx: &mut Context<Self>) {
        self.stop_voice_map_scan();
        self.voice_map.selected = None;
        self.voice_map.similar_to = None;
        self.voice_map.group = None;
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

    fn voice_finder_controls(&self, cx: &Context<Self>) -> DesktopVoiceFinderControls<'_> {
        DesktopVoiceFinderControls {
            theme: &self.theme.atelier,
            entity: cx.entity().downgrade(),
        }
    }

    fn handle_voice_finder_action(&mut self, action: VoiceFinderAction, cx: &mut Context<Self>) {
        match action {
            VoiceFinderAction::SingingSettings => {
                self.open_settings_tab(crate::settings_window::SettingsTab::Singing, cx)
            }
            VoiceFinderAction::Target(axis, choice) => self.voice_map.targets[axis] = choice,
            VoiceFinderAction::RangeSource(source) => {
                if source == 2 && self.voice_map.manual == (0, 0) {
                    self.voice_map.manual = initial_manual_range(
                        self.voice_map.manual,
                        self.singer_target()
                            .and_then(|track| self.session.singer_melody_span(track)),
                    );
                }
                self.voice_map.range_source = source;
            }
            VoiceFinderAction::StepRange(low, delta) => {
                self.voice_map.manual = step_range(self.voice_map.manual, low, delta);
            }
            VoiceFinderAction::MeasureRanges => self.measure_voice_ranges(cx),
            VoiceFinderAction::CancelRangeScan => self.voice_map.cancel_range_scan(),
            VoiceFinderAction::ClearGroup => self.voice_map.group = None,
            VoiceFinderAction::ClearSimilar => self.voice_map.similar_to = None,
            VoiceFinderAction::Select(index) => self.select_voice(index, cx),
            VoiceFinderAction::Preview(pitch) => self.preview_voice_note(pitch, cx),
            VoiceFinderAction::StopPreview => self.voice_map.preview.stop(),
        }
        cx.notify();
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
        let [brightness, breathiness, depth] = voice_finder::voice_axis_labels(self.language());
        let mut plot = Plot3d::new()
            .id("voice-plot-content")
            .labels(brightness, breathiness, depth)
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
        for i in voice_finder::highlighted_voices(rows, ranked) {
            plot = plot.scatter(vec![positions[i]], Some(theme.colors.accent));
            pick_sources.push(vec![i]);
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
                voice_finder::voice_group_caption(self.language(), map, index)
            )));
        }
        let views = SegmentedControl::new(
            "voice-views",
            VIEW_LABELS.map(|key| Segment::label(self.t(key))),
            self.voice_map.camera.preset.unwrap_or(usize::MAX),
        )
        .size(ControlSize::Small)
        .on_select(cx.listener(|this, index: &usize, _, cx| {
            this.voice_map.camera.set_view(*index);
            cx.notify();
        }));
        // The same turns as dragging, for a keyboard.
        let mut turns = div().flex().items_center().gap(spacing.xs);
        for ((id, icon), (label, azimuth, elevation)) in [
            ("voice-left", IconName::ChevronLeft),
            ("voice-right", IconName::ChevronRight),
            ("voice-up", IconName::ChevronUp),
            ("voice-down", IconName::ChevronDown),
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
            let group = summary.id;
            let names: Vec<&str> = summary
                .members
                .iter()
                .take(6)
                .filter_map(|i| map.points().get(*i).map(|p| p.name()))
                .collect();
            legend = legend.child(
                div()
                    .id(SharedString::from(format!("voice-group-{}", summary.id)))
                    .debug_selector(move || format!("voice-group-{group}"))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.voice_map.group =
                            (this.voice_map.group != Some(group)).then_some(group);
                        this.voice_map.similar_to = None;
                        cx.notify();
                    }))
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
                            Label::new(voice_group_name(self.language(), map, summary.id))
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

    /// The melody the list is narrowed to.
    fn voice_range_span(&self) -> Option<(u8, u8)> {
        let source = self.voice_map.range_source;
        let track_span = (source == 1)
            .then(|| self.singer_target())
            .flatten()
            .and_then(|track| self.session.singer_melody_span(track));
        voice_finder::range_span(source, track_span, self.voice_map.manual)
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

    fn render_voice_finder(
        &self,
        map: &VoiceMap,
        rows: &[(usize, Option<f64>)],
        span: Option<(u8, u8)>,
        fits: Option<&RangeFits>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let spacing = self.theme.atelier.spacing;
        let controls = self.voice_finder_controls(cx);
        let language = self.language();
        let target = self.singer_target();
        let similar_to = self.voice_map.similar_to;
        let list_id = voice_finder::voice_list_id(similar_to);
        let range = RangeControls {
            source: self.voice_map.range_source,
            manual: self.voice_map.manual,
            track: target.map(|track| {
                self.project()
                    .track(track)
                    .map(|track| track.name.as_str())
                    .unwrap_or_default()
            }),
            track_span: span,
            scan: self.voice_map.range_scan.as_deref(),
            report: self.voice_map.range_report.as_ref(),
            fits,
        };
        let voices = VoiceRows {
            session: &self.session,
            map,
            rows,
            fits,
            selected: self.voice_map.selected,
            similar_to,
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
            .child(voice_finder::render_targets(
                &controls,
                language,
                self.voice_map.targets,
                spacing.xs,
            ))
            .child(voice_finder::render_range(
                &controls, language, &range, spacing.xs,
            ))
            .children(voice_finder::render_group_chip(
                &controls,
                language,
                map,
                self.voice_map.group,
            ))
            .child(div().flex().flex_wrap().gap(spacing.xs).children(
                voice_finder::render_similarity_chip(&controls, language, map, similar_to),
            ))
            .child(
                div()
                    .id(list_id)
                    .debug_selector(move || list_id.into())
                    .flex_1()
                    .min_h(gpui::rems(10.))
                    .p(spacing.xs)
                    .overflow_y_scroll()
                    .children(voice_finder::render_rows(&controls, language, &voices)),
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
        if let Some(index) = shown {
            inspector = inspector.children(voice_finder::render_selected_details(
                &self.voice_finder_controls(cx),
                &self.session,
                self.language(),
                map,
                index,
            ));
        }
        let hint =
            voice_finder::target_hint(self.language(), target.map(|track| track.name.as_str()));
        inspector
            .child(voice_finder::render_keyboard(
                &self.voice_finder_controls(cx),
                self.language(),
                &KeyboardControls {
                    enabled: shown.is_some(),
                    pressed: self.voice_map.preview.pitch,
                    singing: self.voice_map.preview.cancelled.is_some(),
                },
                spacing.sm,
            ))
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
                        this.voice_map.group = None;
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
                if !busy {
                    content = content.child(voice_finder::setup_button(
                        &self.voice_finder_controls(cx),
                        self.language(),
                    ));
                }
            } else {
                let targets = voice_targets(self.voice_map.targets);
                let mut rows = voice_finder::scoped_rows(
                    map,
                    self.voice_map.similar_to,
                    self.voice_map.group,
                    &targets,
                );
                let span = self.voice_range_span();
                let fits = span.map(|span| voice_range_fits(&self.session, map, span));
                if let Some(fits) = &fits {
                    rank_by_range(&mut rows, fits);
                }
                let ranked = !targets.is_empty() || fits.is_some();
                let figure = self.render_voice_figure(map, &rows, ranked, cx);
                let finder = self.render_voice_finder(map, &rows, span, fits.as_deref(), cx);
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
        } else if let Some(control) = &self.voice_map.control {
            let total = control.total();
            let title = if total == 0 {
                self.t(Key::VoiceMapListing).to_owned()
            } else {
                self.t(Key::AnalysisRunning).to_owned()
            };
            let detail = (control.singing() > 0).then(|| {
                self.t(Key::VoiceMapSlow)
                    .replace("{count}", &control.singing().to_string())
            });
            content = content.child(self.render_sound_map_progress(
                title,
                control.completed(),
                total,
                detail,
            ));
        } else {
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
                        .justify_between()
                        .gap(spacing.sm)
                        .p(spacing.md)
                        .flex_shrink_0()
                        .border_b_1()
                        .border_color(theme.colors.separator)
                        .child(self.render_sound_map_tabs(MapTab::Voices, cx))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(spacing.sm)
                                .child(if busy {
                                    Button::new("voice-cancel", self.t(Key::Cancel))
                                        .size(ControlSize::Small)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.stop_voice_map_scan();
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
