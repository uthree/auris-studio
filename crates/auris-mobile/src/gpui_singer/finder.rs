//! The desktop voice finder in a scrolling touch inspector.
use super::*;
use crate::gpui_roll::palette;
use crate::gpui_roll::{timbre_finder::plot::TimbreView, voice_finder::*};
use auris_session::{
    voice_ranges::RangeScanReport,
    voice_timbres::{PREVIEW_PITCH, VoiceMap, VoiceMapControl},
};
use gpui::{SharedString, rgb};
#[path = "plot.rs"]
pub(in crate::gpui_roll) mod plot;

pub(super) struct Finder {
    pub(super) track: TrackId,
    settings_open: bool,
    map: Option<Arc<VoiceMap>>,
    scan: Option<Arc<VoiceMapControl>>,
    measuring: Option<Arc<VoiceMapControl>>,
    report: Option<RangeScanReport>,
    scroll: gpui::ScrollHandle,
    selected: Option<usize>,
    similar: Option<usize>,
    group: Option<usize>,
    targets: [usize; 3],
    source: usize,
    manual: (u8, u8),
    map_orbit: Option<plot::Orbit>,
    camera: TimbreView,
    pending: Option<Arc<AtomicBool>>,
    playing: Option<auris_session::OutputPreviewStatus>,
    pitch: Option<u8>,
    error: Option<String>,
}

impl Finder {
    fn stop(&mut self) {
        if let Some(token) = self.pending.take() {
            token.store(true, Ordering::Relaxed);
        }
        if let Some(status) = self.playing.take() {
            status.stop();
        }
        self.pitch = None;
    }

    fn owns(&self, control: &Arc<VoiceMapControl>) -> bool {
        self.scan
            .as_ref()
            .or(self.measuring.as_ref())
            .is_some_and(|current| Arc::ptr_eq(current, control))
    }
}

impl Drop for Finder {
    fn drop(&mut self) {
        self.stop();
        if let Some(control) = self.scan.take().or(self.measuring.take()) {
            control.cancel();
        }
    }
}

impl PianoRoll {
    fn stop_voice_scan(&mut self) {
        if let Menu::Finder(finder) = &mut self.singer.menu
            && let Some(control) = finder.scan.take()
        {
            // Detach first so an already queued completion cannot replace the next scan.
            if let Ok(editor) = &mut self.editor {
                editor.singer_session().cancel_voice_map_scan(&control);
            } else {
                control.cancel();
            }
        }
    }

    pub(in crate::gpui_roll) fn close_voice_finder(&mut self) {
        if matches!(self.singer.menu, Menu::Finder(_)) {
            self.stop_voice_scan();
            self.singer.menu = Menu::Hidden;
        }
    }

    fn finder(&mut self) -> Option<&mut Finder> {
        let Menu::Finder(finder) = &mut self.singer.menu else {
            return None;
        };
        let editor = self.editor.as_ref().ok()?;
        (editor.track() == finder.track
            && (self.panel == crate::gpui_roll::Panel::TimbreMap || editor.is_singer()))
        .then_some(finder)
    }

    pub(in crate::gpui_roll) fn open_voice_map_tab(&mut self, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let track = editor.track();
        self.show_panel(crate::gpui_roll::Panel::TimbreMap, cx);
        self.open_voice_finder(track, false, cx);
    }

    pub(super) fn open_voice_finder(
        &mut self,
        track: TrackId,
        refresh: bool,
        cx: &mut Context<Self>,
    ) {
        if self.singer.work.is_some() {
            return;
        }
        let shelf = self
            .project_library()
            .ok()
            .map(|library| library.voices_directory());
        let Ok(editor) = &mut self.editor else { return };
        if editor.track() != track
            || (self.panel != crate::gpui_roll::Panel::TimbreMap && !editor.is_singer())
            || editor.session().is_recording()
        {
            return;
        }
        let voices = editor.available_voices(shelf.as_deref());
        let job = editor
            .singer_session()
            .catalog_voice_map_job(voices, refresh);
        let control = Arc::new(VoiceMapControl::default());
        self.singer.menu = Menu::Finder(Box::new(Finder {
            track,
            settings_open: false,
            map: None,
            scan: Some(control.clone()),
            measuring: None,
            report: None,
            scroll: gpui::ScrollHandle::new(),
            selected: None,
            similar: None,
            group: None,
            targets: [0; 3],
            source: 0,
            manual: (0, 0),
            map_orbit: None,
            camera: Default::default(),
            pending: None,
            playing: None,
            pitch: None,
            error: None,
        }));
        self.watch_voice_scan(control.clone(), cx);
        cx.spawn(async move |this, cx| {
            let worker = control.clone();
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&worker) })
                .await;
            let _ = this.update(cx, |view, cx| {
                if !view.finder().is_some_and(|f| f.owns(&control)) {
                    return;
                }
                let Ok(editor) = &mut view.editor else { return };
                let result =
                    result.map(|result| Arc::new(editor.singer_session().finish_voice_map(result)));
                if let Some(f) = view.finder() {
                    f.scan = None;
                    match result {
                        Ok(map) => f.map = Some(map),
                        Err(e) => f.error = Some(e.to_string()),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::gpui_roll) fn leave_finder_settings(&mut self) -> bool {
        self.finder()
            .is_some_and(|f| std::mem::take(&mut f.settings_open))
    }

    fn settings_rescan_track(&self) -> Option<TrackId> {
        let Menu::Finder(f) = &self.singer.menu else {
            return None;
        };
        let editor = self.editor.as_ref().ok()?;
        if self.singer.work.is_some()
            || self.document_transfer.is_some()
            || !f.settings_open
            || editor.track() != f.track
            || editor.session().is_recording()
            || (self.panel != crate::gpui_roll::Panel::TimbreMap && !editor.is_singer())
        {
            return None;
        }
        Some(f.track)
    }

    pub(super) fn finder_rescan_button(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let track = self.settings_rescan_track()?;
        Some(
            button("settings-rescan", Key::VoiceMapRescan.get(ui_language()))
                .min_h(px(44.))
                .on_click(cx.listener(move |v, _, _, cx| {
                    // Measuring voices can synthesize previews. Only do it on explicit request.
                    if v.settings_rescan_track() == Some(track) {
                        v.message = None;
                        v.settings_page = None;
                        v.open_voice_finder(track, true, cx);
                        cx.notify();
                    }
                }))
                .into_any_element(),
        )
    }

    fn watch_voice_scan(&self, control: Arc<VoiceMapControl>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(300))
                    .await;
                if !this
                    .update(cx, |view, cx| {
                        if !view.finder().is_some_and(|f| f.owns(&control)) {
                            control.cancel();
                            return false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }

    fn measure_mapped_ranges(&mut self, cx: &mut Context<Self>) {
        if self.singer.range_worker.active().is_some() {
            return;
        }
        let Some(f) = self.finder() else { return };
        let Some(map) = f.map.clone() else { return };
        f.stop();
        let Ok(editor) = &mut self.editor else { return };
        if editor.session().is_recording() {
            return;
        }
        let job = editor.singer_session().catalog_voice_range_scan_job(&map);
        if job.speakers() == 0 {
            return;
        }
        let Menu::Finder(f) = &mut self.singer.menu else {
            return;
        };
        let Some(control) = self.singer.range_worker.begin() else {
            return;
        };
        f.measuring = Some(control.clone());
        f.report = None;
        self.watch_voice_scan(control.clone(), cx);
        cx.spawn(async move |this, cx| {
            let worker = control.clone();
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&worker) })
                .await;
            let _ = this.update(cx, |view, cx| {
                // The session owns the measurements. Only the original picker owns the report.
                let Ok(editor) = &mut view.editor else { return };
                let Some(report) = view.singer.range_worker.finish(&control, || {
                    editor.singer_session().finish_voice_range_scan(result)
                }) else {
                    return;
                };
                if let Some(f) = view.finder().filter(|f| f.owns(&control)) {
                    f.measuring = None;
                    f.report = Some(report);
                } else if let Some(error) = report.unsaved {
                    log::warn!("Could not save partial voice ranges: {error}");
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn select_mapped_voice(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(f) = self.finder() else { return };
        if !f.map.as_ref().is_some_and(|map| index < map.points().len()) {
            return;
        }
        f.selected = Some(index);
        f.scroll.set_offset(Default::default());
        self.audition_mapped_voice(PREVIEW_PITCH, cx);
        cx.notify();
    }

    fn map_camera(&mut self, camera: TimbreView, cx: &mut Context<Self>) {
        if let Some(f) = self.finder() {
            f.camera = camera;
            cx.notify();
        }
    }

    fn play_mapped_voice(
        &mut self,
        buffer: Arc<auris_session::prelude::AudioBuffer>,
        cx: &mut Context<Self>,
    ) {
        let ok = self.play_reference_audio(buffer, Default::default(), cx);
        let status = if ok {
            self.reference_audio().cloned()
        } else {
            None
        };
        if let Some(f) = self.finder() {
            f.playing = status;
        }
    }

    fn audition_mapped_voice(&mut self, pitch: u8, cx: &mut Context<Self>) {
        if self.singer.range_worker.active().is_some() {
            return;
        }
        let Some(f) = self.finder() else { return };
        f.stop();
        let Some((map, index)) = f.map.clone().zip(f.selected) else {
            return;
        };
        f.error = None;
        f.pitch = Some(pitch);
        let Ok(editor) = &mut self.editor else { return };
        if editor.session().is_recording() {
            return;
        }
        let session = editor.singer_session();
        if let Some(buffer) = session.voice_map_preview(&map, index, pitch) {
            self.play_mapped_voice(buffer, cx);
            return;
        }
        let released = session.release_other_singer_models(&map.points()[index].entry.voice);
        let job = match session.catalog_voice_preview_job(&map, index, pitch) {
            Ok(job) => job,
            Err(e) => {
                if let Some(f) = self.finder() {
                    f.error = Some(e.to_string());
                }
                return;
            }
        };
        let flag = Arc::new(AtomicBool::new(false));
        if let Some(f) = self.finder() {
            f.pending = Some(flag.clone());
        }
        cx.spawn(async move |this, cx| {
            let worker = flag.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    drop(released);
                    job.run(&worker)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                let Some(f) = view.finder() else { return };
                if !f
                    .pending
                    .as_ref()
                    .is_some_and(|current| Arc::ptr_eq(current, &flag))
                {
                    return;
                }
                f.pending = None;
                match result {
                    Ok(Some(preview)) => {
                        let Ok(editor) = &mut view.editor else { return };
                        let buffer = editor.singer_session().voice_preview_buffer(preview);
                        view.play_mapped_voice(buffer, cx);
                    }
                    Ok(None) => {}
                    Err(e) => f.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn use_mapped_voice(&mut self, cx: &mut Context<Self>) {
        if !self.editor.as_ref().is_ok_and(|editor| editor.is_singer())
            || self.singer.range_worker.active().is_some()
        {
            return;
        }
        let Some(f) = self.finder() else { return };

        let Some(point) = f.map.as_ref().and_then(|map| map.points().get(f.selected?)) else {
            return;
        };
        let action = Action::Choose(point.entry.voice.clone(), Some(point.entry.speaker.clone()));
        let track = f.track;
        self.close_voice_finder();
        if self.panel == crate::gpui_roll::Panel::TimbreMap {
            self.show_panel(crate::gpui_roll::Panel::Sound, cx);
        }
        self.run_singer_action(track, action, cx);
    }
}

struct Touch<'a, 'b>(&'a Context<'b, PianoRoll>);
impl VoiceFinderControls for Touch<'_, '_> {
    fn text(&self, text: String, style: VoiceFinderText) -> AnyElement {
        div()
            .text_size(crate::gpui::rems(13. / 16.))
            .when(matches!(style, VoiceFinderText::Danger), |d| {
                d.text_color(rgb(palette().danger))
            })
            .child(text)
            .into_any_element()
    }
    fn segments(
        &self,
        id: SharedString,
        choices: &[&'static str],
        selected: usize,
        action: impl Fn(usize) -> VoiceFinderAction + 'static,
    ) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .gap(px(3.))
            .children(choices.iter().enumerate().map(|(i, &label)| {
                let a = action(i);
                button(SharedString::from(format!("{id}-{i}")), label)
                    .px(px(7.))
                    .min_h(px(44.))
                    .when(selected == i, |b| b.bg(rgb(palette().selected)))
                    .on_click(self.0.listener(move |v, _, _, cx| v.finder_action(a, cx)))
            }))
            .into_any_element()
    }
    fn button(&self, b: VoiceFinderButton, a: VoiceFinderAction) -> AnyElement {
        if let VoiceFinderButtonKind::Chip = b.kind {
            return crate::gpui_roll::filter_chip(b.id, b.label)
                .when(!b.enabled, |chip| chip.opacity(0.45))
                .when(b.enabled, |chip| {
                    chip.on_click(self.0.listener(move |v, _, _, cx| v.finder_action(a, cx)))
                })
                .into_any_element();
        }
        let caption = b.tooltip;
        let label = match b.kind {
            VoiceFinderButtonKind::ArrowDown => "-".to_owned(),
            VoiceFinderButtonKind::ArrowUp => "+".to_owned(),
            _ => b.label,
        };
        button(
            b.id,
            if label.is_empty() {
                caption.unwrap_or_default().to_owned()
            } else {
                label
            },
        )
        .min_h(px(44.))
        .when(!b.enabled, |b| b.opacity(0.45))
        .when(b.enabled, |b| {
            b.on_click(self.0.listener(move |v, _, _, cx| v.finder_action(a, cx)))
        })
        .into_any_element()
    }
    fn piano(&self, enabled: bool, pressed: Option<u8>) -> AnyElement {
        let mut keys = div().flex().flex_col().gap(px(2.));
        for (black, notes) in [
            (true, &[61u8, 63, 66, 68, 70][..]),
            (false, &[60, 62, 64, 65, 67, 69, 71, 72][..]),
        ] {
            keys = keys.child(div().flex().gap(px(2.)).children(notes.iter().map(|&p| {
                let label = [
                    "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
                ][p as usize % 12];
                button(("vf-key", p as usize), format!("{label}{}", p / 12 - 1))
                    .px(px(0.))
                    .justify_center()
                    .flex_1()
                    .min_w_0()
                    .h(px(46.))
                    .rounded_sm()
                    .bg(rgb(if pressed == Some(p) {
                        0x5082bd
                    } else if black {
                        0x151921
                    } else {
                        0xe8eef7
                    }))
                    .text_color(rgb(if black { 0xffffff } else { 0x121626 }))
                    .when(enabled, |b| {
                        b.on_click(self.0.listener(move |v, _, _, cx| {
                            v.finder_action(VoiceFinderAction::Preview(p), cx)
                        }))
                    })
            })));
        }
        keys.into_any_element()
    }
    fn progress(&self, ratio: f32) -> AnyElement {
        div()
            .w_full()
            .h(px(4.))
            .bg(rgb(palette().raised))
            .child(
                div()
                    .h_full()
                    .w(gpui::relative(ratio.clamp(0., 1.)))
                    .bg(rgb(palette().accent)),
            )
            .into_any_element()
    }
    fn row(&self, id: SharedString, r: VoiceFinderRow) -> AnyElement {
        let i = r.index;
        div()
            .id(id)
            .rounded_lg()
            .p(px(8.))
            .flex_shrink_0()
            .bg(rgb(if r.selected {
                palette().selected
            } else {
                palette().surface
            }))
            .border_l_4()
            .border_color(rgb(
                crate::gpui_roll::timbre_track_colour::default_cluster_color(r.group).0,
            ))
            .child(r.name)
            .child(self.text(r.description, VoiceFinderText::Caption))
            .children(r.trailing.map(|(s, t)| self.text(s, t)))
            .on_click(
                self.0
                    .listener(move |v, _, _, cx| v.finder_action(VoiceFinderAction::Select(i), cx)),
            )
            .into_any_element()
    }
}
impl PianoRoll {
    fn finder_action(&mut self, a: VoiceFinderAction, cx: &mut Context<Self>) {
        use VoiceFinderAction::*;
        let span = self
            .editor
            .as_ref()
            .ok()
            .and_then(|e| e.session().singer_melody_span(e.track()));
        let Some(f) = self.finder() else { return };
        match a {
            SingingSettings => {
                f.settings_open = true;
                self.open_singing_settings(cx);
            }
            Target(axis, value) => f.targets[axis] = value,
            RangeSource(source) => {
                if source == 2 {
                    f.manual = initial_manual_range(f.manual, span);
                }
                f.source = source;
            }
            StepRange(low, delta) => f.manual = step_range(f.manual, low, delta),
            MeasureRanges => self.measure_mapped_ranges(cx),
            CancelRangeScan => {
                if let Some(c) = &f.measuring {
                    c.cancel();
                }
            }
            ClearGroup => f.group = None,
            ClearSimilar => f.similar = None,
            Select(i) => self.select_mapped_voice(i, cx),
            Preview(p) => self.audition_mapped_voice(p, cx),
            StopPreview => f.stop(),
        }
        cx.notify();
    }
    pub(in crate::gpui_roll) fn voice_finder_active(&mut self) -> bool {
        self.finder().is_some()
    }

    pub(in crate::gpui_roll) fn render_voice_finder(
        &self,
        window: &crate::gpui::Window,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let Menu::Finder(f) = &self.singer.menu else {
            return None;
        };
        let editor = self.editor.as_ref().ok()?;
        let in_map = self.panel == crate::gpui_roll::Panel::TimbreMap;
        let singer = editor.is_singer();
        if editor.track() != f.track || (!in_map && !singer) {
            return None;
        }
        let session = editor.session();
        let track = f.track;
        let singer_track = singer.then(|| session.project().track(track)).flatten();
        let range_scan = self.singer.range_worker.active();
        let lang = ui_language();
        let t = |k: Key| k.get(lang);
        let c = Touch(cx);
        let gap = px(8.);
        let header = div()
            .flex()
            .flex_wrap()
            .gap(gap)
            .flex_shrink_0()
            .when(!in_map, |d| {
                d.child(
                    button("vf-back", t(Key::WorkshopBack)).on_click(cx.listener(|v, _, _, cx| {
                        if let Some(target) = v.singer_back_target() {
                            v.dismiss_singer(target);
                        }
                        cx.notify();
                    })),
                )
            })
            .when(f.scan.is_some(), |d| {
                d.child(
                    button("vf-cancel", t(Key::Cancel)).on_click(cx.listener(|v, _, _, cx| {
                        v.stop_voice_scan();
                        cx.notify();
                    })),
                )
            })
            .when(f.scan.is_none() && range_scan.is_none(), |d| {
                let refresh = f.map.is_some();
                d.child(button("vf-refresh", t(Key::VoiceMapRescan)).on_click(
                    cx.listener(move |v, _, _, cx| v.open_voice_finder(track, refresh, cx)),
                ))
            })
            .when_some(range_scan, |bar, scan| {
                bar.child(render_range_progress(&c, lang, scan, gap))
            });
        let mut page = div()
            .id("voice-finder-touch")
            .track_scroll(&f.scroll)
            .flex()
            .flex_col()
            .gap(gap)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .children(f.error.clone().map(|e| c.text(e, VoiceFinderText::Danger)));
        if let Some(scan) = &f.scan {
            let total = scan.total();
            let done = scan.completed();
            page = page.child(scan_summary(lang, done, total));
            if total > 0 {
                page = page.child(c.progress(done as f32 / total as f32));
            }
            if scan.singing() > 0 {
                page = page
                    .child(t(Key::VoiceMapSlow).replace("{count}", &scan.singing().to_string()));
            }
        }
        if f.scan.is_none() && f.map.is_none() && f.error.is_none() {
            page = page.child(t(Key::AnalysisCancelled));
        }
        if let Some(map) = &f.map {
            page = page.child(c.text(map_summary(lang, map), VoiceFinderText::Caption));
            if map.points().is_empty() {
                page = page.child(t(Key::VoiceMapEmpty));
                if f.scan.is_none() && f.measuring.is_none() {
                    page = page.child(setup_button(&c, lang));
                }
            } else {
                let track_span = singer.then(|| session.singer_melody_span(track)).flatten();
                let targets = voice_targets(f.targets);
                let mut rows = scoped_rows(map, f.similar, f.group, &targets);
                let fits = range_span(f.source, track_span, f.manual)
                    .map(|span| voice_range_fits(session, map, span));
                if let Some(fits) = &fits {
                    rank_by_range(&mut rows, fits);
                }
                let section = |el: AnyElement| div().flex_shrink_0().child(el);
                if let Some(index) = f.selected
                    && let Some(p) = map.points().get(index)
                {
                    page = page
                        .child(p.name().to_owned())
                        .children(render_selected_details(&c, session, lang, map, index))
                        .child(c.text(
                            target_hint(lang, singer_track.map(|track| track.name.as_str())),
                            VoiceFinderText::Caption,
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .flex_shrink_0()
                                .gap(gap)
                                .when(singer && range_scan.is_none(), |d| {
                                    d.child(button("vf-use", t(Key::VoiceMapUse)).on_click(
                                        cx.listener(|v, _, _, cx| v.use_mapped_voice(cx)),
                                    ))
                                })
                                .child(button("vf-similar", t(Key::VoiceFindSimilar)).on_click(
                                    cx.listener(|v, _, _, cx| {
                                        if let Some(f) = v.finder() {
                                            f.group = None;
                                            f.similar = f.selected;
                                        }
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(section(render_keyboard(
                            &c,
                            lang,
                            &KeyboardControls {
                                enabled: range_scan.is_none(),
                                pressed: f.pitch,
                                singing: f.pending.is_some(),
                            },
                            gap,
                        )));
                } else {
                    page = page.child(t(Key::VoiceMapSelect));
                }
                page = page
                    .child(crate::gpui_roll::timbre_finder::surface::view_buttons("voice-view", f.camera,cx, |v| {
                        let f = v.finder()?;
                        f.map_orbit = None;
                        Some(&mut f.camera)
                    }))
                    .child(section(
                        crate::gpui_roll::timbre_finder::surface::plot_frame(window,plot::render(map, f.selected, highlighted_voices(&rows,!targets.is_empty()||fits.is_some()).collect(), f.camera, cx)).into_any_element(),
                    ))
                    .child(c.text(t(Key::VoiceMapGeometry).to_owned(),VoiceFinderText::Caption))
                    .child(div().flex().flex_wrap().flex_shrink_0().gap(gap).children(map.cluster_summaries().iter().map(|group| {
                        let id=group.id;
                        button(("vf-group",id),"").min_h(px(44.)).gap(px(5.)).when(f.group==Some(id),|b|b.bg(rgb(palette().selected)))
 .on_click(cx.listener(move |v,_,_,cx|{
 if let Some(f)=v.finder(){f.group=(f.group!=Some(id)).then_some(id);f.similar=None;cx.notify();}
 })).child(div().size(px(10.)).rounded_full().bg(rgb(crate::gpui_roll::timbre_track_colour::default_cluster_color(group.id).0)))
                        .child(c.text(format!("{} · {}",voice_group_name(lang,map,group.id),group.size),VoiceFinderText::Caption))
                    })))
                    .child(section(render_targets(&c, lang, f.targets, gap)))
                    .child(section(render_range(
                        &c,
                        lang,
                        &RangeControls {
                            progress_in_header: true,
                            source: f.source,
                            manual: f.manual,
                            track: singer_track.map(|track| track.name.as_str()),
                            track_span,
                            scan: range_scan,
                            report: f.report.as_ref(),
                            fits: fits.as_deref(),
                        },
                        gap,
                    )))
                    .children(render_group_chip(&c,lang,map,f.group))
                    .children(render_similarity_chip(&c, lang, map, f.similar))
                    .child(t(Key::VoiceMapVoices))
                    .children(render_rows(
                        &c,
                        lang,
                        &VoiceRows {
                            session,
                            map,
                            rows: &rows,
                            fits: fits.as_deref(),
                            selected: f.selected,
                            similar_to: f.similar,
                        },
                    ));
            }
            for failure in map.failures() {
                page = page.child(format!("{}: {}", failure.voice, failure.reason));
            }
        }
        Some(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap(gap)
                .child(header)
                .child(page)
                .into_any_element(),
        )
    }
}
