//! The sound finder's shared analysis in a one-pane touch layout.

use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use auris_i18n::Key;
use auris_session::{SoundEnvelope, TimbreMap, TimbreMapControl, TimbreSound};

use crate::gpui::{
    Context, Div, PathBuilder, Pixels, Point, Window, canvas, div, point, prelude::*, px, rgb,
};

use super::{
    Panel, PianoRoll, button, controls::history_controls,
    timbre_track_colour::default_cluster_color,
};

#[path = "../../auris-gpui/src/ui/timbre_envelope.rs"]
mod envelope;
#[path = "../../auris-gpui/src/ui/timbre_labels.rs"]
mod labels;
#[path = "gpui_timbre_metadata.rs"]
mod metadata;
#[path = "../../auris-gpui/src/ui/timbre_plot.rs"]
pub(super) mod plot;
#[path = "../../auris-gpui/src/ui/timbre_search.rs"]
mod search;
#[path = "gpui_timbre_plot.rs"]
pub(super) mod surface;

#[path = "../../auris-gpui/src/ui/drum_search.rs"]
mod drum_search;
#[path = "gpui_kit_finder.rs"]
mod kits;
#[path = "../../auris-gpui/src/ui/map_tabs.rs"]
mod map_tabs;
use envelope::{EnvelopeFilter, Stage};
use map_tabs::MapTab;
pub(super) use metadata::TimbreCategories;
use plot::TimbreView;

const PAGE_SIZE: usize = 16;

fn t(key: Key) -> &'static str {
    key.get(ui_language())
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Pane {
    #[default]
    Map,
    Sounds,
    Selected,
}

#[derive(Default)]
pub(super) struct TimbreFinder {
    tab: Option<MapTab>,
    pub(super) drums: kits::Kits,
    pane: Pane,
    camera: TimbreView,
    orbit: Option<surface::Orbit>,
    selected: Option<usize>,
    similar_to: Option<usize>,
    query: String,
    envelope: EnvelopeFilter,
    envelope_open: bool,
    page: usize,
    preview: Option<TimbreMapControl>,
    pitch: Option<u8>,
    metadata: metadata::TimbreMetadata,
}

impl TimbreFinder {
    pub(super) fn pane_index(&self) -> usize {
        self.tab.unwrap_or(MapTab::Sounds).index() * 3 + self.pane as usize
    }

    pub(super) fn clear_selection(&mut self) {
        self.cancel_preview();
        self.metadata.reset_names();
        self.metadata.editing_category = false;
        self.selected = None;
        self.similar_to = None;
        self.pane = Pane::Map;
        self.page = 0;
        self.pitch = None;
    }

    fn cancel_preview(&mut self) {
        if let Some(control) = self.preview.take() {
            control.cancel();
        }
    }
}

impl Drop for TimbreFinder {
    fn drop(&mut self) {
        self.cancel_preview();
        self.drums.cancel();
    }
}

impl PianoRoll {
    pub(super) fn open_timbre_finder(&mut self, cx: &mut Context<Self>) {
        let tab = MapTab::for_track(
            self.editor
                .as_ref()
                .ok()
                .and_then(|e| e.project().track(e.track()))
                .map(|track| &track.kind),
        );
        self.switch_library(tab, cx);
    }
    fn switch_library(&mut self, tab: MapTab, cx: &mut Context<Self>) {
        self.close_timbre_finder();
        self.show_panel(Panel::TimbreMap, cx);
        self.timbre_finder.tab = Some(tab);
        cx.notify();
        match tab {
            MapTab::Voices => return self.open_voice_map_tab(cx),
            MapTab::Drums => return self.scan_kits(false, cx),
            MapTab::Sounds => {}
        }
        let ready = self
            .editor
            .as_ref()
            .ok()
            .is_some_and(|editor| self.current_timbre_map(editor.session()).is_some());
        if !ready {
            self.scan_timbre_finder(false, cx);
        }
    }

    pub(super) fn close_timbre_finder(&mut self) {
        self.close_voice_finder();
        self.timbre_finder.drums.cancel();
        self.timbre_colours.cancel();
        self.timbre_finder.orbit = None;
        self.timbre_finder.metadata.cancel_naming();
        self.stop_timbre_preview();
    }

    fn stop_timbre_preview(&mut self) {
        self.timbre_finder.cancel_preview();
        self.stop_reference_audio();
    }

    fn select_timbre_sound(&mut self, index: usize, from_list: bool, cx: &mut Context<Self>) {
        self.timbre_finder.selected = Some(index);
        self.timbre_finder.metadata.editing_category = false;
        if from_list {
            self.timbre_finder.pane = Pane::Selected;
        }
        self.preview_timbre_note(60, cx);
    }

    fn preview_timbre_note(&mut self, pitch: u8, cx: &mut Context<Self>) {
        self.stop_timbre_preview();
        let Ok(editor) = &self.editor else { return };
        let session = editor.session();
        let Some((map, index)) = self
            .current_timbre_map(session)
            .zip(self.timbre_finder.selected)
        else {
            return;
        };
        let job = match session.timbre_preview_job(map, index, pitch) {
            Ok(job) => job,
            Err(error) => {
                self.message = Some(error.to_string().into());
                cx.notify();
                return;
            }
        };
        let control = TimbreMapControl::default();
        self.timbre_finder.preview = Some(control.clone());
        self.timbre_finder.pitch = Some(pitch);
        self.message = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let worker = control.clone();
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&worker) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if view.panel != Panel::TimbreMap
                    || !view
                        .timbre_finder
                        .preview
                        .as_ref()
                        .is_some_and(|run| run.same_run(&control))
                {
                    return;
                }
                view.timbre_finder.preview = None;
                match result {
                    Ok(audio) => {
                        view.play_reference_audio(audio, Default::default(), cx);
                    }
                    Err(error) => view.message = Some(error.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn selected_timbre_sound(&self) -> Option<&TimbreSound> {
        let session = self.editor.as_ref().ok()?.session();
        self.current_timbre_map(session)?
            .sounds
            .get(self.timbre_finder.selected?)
    }

    fn attach_timbre_sound(&mut self, cx: &mut Context<Self>) {
        let Some(sound) = self.selected_timbre_sound() else {
            return;
        };
        let Ok(editor) = &self.editor else { return };
        let value = auris_session::music_reference::sound_reference(editor.session(), sound);
        let label = format!("sound-{}", sound.name);
        match self.attach_agent_music_reference(&value, &label, cx) {
            Ok(()) => self.show_panel(Panel::Agent, cx),
            Err(error) => {
                self.message = Some(error.into());
                cx.notify();
            }
        }
    }

    fn adopt_timbre_sound(&mut self, cx: &mut Context<Self>) {
        let Some(sound) = self.selected_timbre_sound().cloned() else {
            return;
        };
        self.edit_drum_source(
            move |editor| {
                let track = editor.track();
                if !editor.accepts_generated_part(track) {
                    return Err(t(Key::LibraryNeedsInstrumentTrack).into());
                }
                editor.mixer_session().use_timbre_sound(track, &sound)?;
                Ok(())
            },
            cx,
        );
    }

    pub(super) fn library_tabs(&self, cx: &Context<Self>) -> Div {
        let active = self.timbre_finder.tab.unwrap_or(MapTab::Sounds);
        div()
            .flex()
            .flex_wrap()
            .flex_none()
            .gap(px(6.))
            .child(
                button("map-back", t(Key::WorkshopBack))
                    .on_click(cx.listener(|v, _, _, cx| v.show_panel(Panel::Sound, cx))),
            )
            .children(MapTab::ALL.into_iter().map(|tab| {
                let index = tab.index();
                button(("map-tab", index), t(tab.label()))
                    .when(tab == active, |b| b.bg(rgb(palette().selected)))
                    .on_click(cx.listener(move |v, _, _, cx| {
                        if let Some(next) = MapTab::from_index(index)
                            && (next != active
                                || next == MapTab::Voices && !v.voice_finder_active())
                        {
                            v.switch_library(next, cx);
                        }
                    }))
            }))
    }
    pub(super) fn render_timbre_finder(&self, window: &Window, cx: &Context<Self>) -> Div {
        let rows = div().flex().flex_col().gap(px(6.));
        match self.timbre_finder.tab {
            Some(MapTab::Drums) => return self.render_kits(window, cx),
            Some(MapTab::Voices) => return rows.child(t(Key::VoiceMapReady)),
            _ => {}
        }
        if let Some(progress) = self.timbre_scan_progress(cx) {
            return rows.child(progress);
        }
        let map = self
            .editor
            .as_ref()
            .ok()
            .and_then(|editor| self.current_timbre_map(editor.session()));
        let Some(map) = map else {
            return rows.child(t(Key::TimbreMapReady)).child(
                button("timbre-scan", t(Key::TimbreMapRescan))
                    .on_click(cx.listener(|view, _, _, cx| view.scan_timbre_finder(false, cx))),
            );
        };
        let width = window.viewport_size().width;
        if width >= window.rem_size() * 48. && !map.sounds.is_empty() {
            let figure = self.render_timbre_plot(map, window, cx);
            let finder = self.render_timbre_sounds(map, cx);
            let inspector = self
                .render_timbre_selected(map, cx)
                .w(window.rem_size() * 18.)
                .flex_shrink_0();
            let split = div().flex().items_start().gap(px(10.));
            let split = if width >= window.rem_size() * 64. {
                split
                    .child(figure.flex_1().min_w_0())
                    .child(finder.w(window.rem_size() * 18.).flex_shrink_0())
            } else {
                split.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(8.))
                        .child(figure)
                        .child(finder),
                )
            };
            return rows
                .child(split.child(inspector))
                .child(self.timbre_map_footer(map, cx));
        }
        let rows = rows.child(
            div().flex().flex_wrap().gap(px(6.)).children(
                [
                    (Pane::Map, Key::TimbreMap),
                    (Pane::Sounds, Key::TimbreMapSounds),
                    (Pane::Selected, Key::TimbreMapSelected),
                ]
                .into_iter()
                .enumerate()
                .map(|(i, (pane, label))| {
                    button(("timbre-pane", i), t(label))
                        .when(self.timbre_finder.pane == pane, |tab| {
                            tab.bg(rgb(palette().selected))
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.timbre_finder.pane = pane;
                            cx.notify();
                        }))
                }),
            ),
        );
        let selected = self
            .timbre_finder
            .selected
            .and_then(|index| map.sounds.get(index));
        let rows = match self.timbre_finder.pane {
            Pane::Map if map.sounds.is_empty() => rows.child(t(Key::TimbreMapEmpty)),
            Pane::Map => rows.child(self.render_timbre_plot(map, window, cx)),
            Pane::Sounds => rows.child(self.render_timbre_sounds(map, cx)),
            Pane::Selected => rows.child(self.render_timbre_selected(map, cx)),
        };
        rows.when_some(
            selected.filter(|_| self.timbre_finder.pane == Pane::Map),
            |rows, sound| {
                rows.child(button("timbre-show-selected", sound.name.clone()).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.timbre_finder.pane = Pane::Selected;
                        cx.notify();
                    }),
                ))
            },
        )
        .child(self.timbre_map_footer(map, cx))
    }

    fn timbre_map_footer(&self, map: &TimbreMap, cx: &Context<Self>) -> Div {
        let can_colour = self
            .editor
            .as_ref()
            .ok()
            .is_some_and(|editor| !editor.session().timbre_track_clusters(map).is_empty());
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .when(map.limited, |rows| rows.child(t(Key::TimbreMapLimited)))
            .when(!map.skipped.is_empty(), |rows| {
                rows.child(format!(
                    "{} · {}",
                    t(Key::TimbreMapSkipped),
                    map.skipped.len()
                ))
            })
            .when(can_colour, |rows| {
                rows.child(
                    button("timbre-map-colour", t(Key::TimbreMapColorTracks))
                        .on_click(cx.listener(|view, _, _, cx| view.colour_by_timbre(None, cx))),
                )
            })
            .child(
                button("timbre-rescan", t(Key::TimbreMapRescan))
                    .on_click(cx.listener(|view, _, _, cx| view.scan_timbre_finder(true, cx))),
            )
    }

    fn render_timbre_sounds(&self, map: &TimbreMap, cx: &Context<Self>) -> Div {
        let state = &self.timbre_finder;
        let query = state.query.clone();
        let have_query = !query.is_empty();
        let open = state.envelope_open;
        let mut filter = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(
                button(
                    "timbre-search",
                    if have_query {
                        query.clone()
                    } else {
                        t(Key::TimbreSearch).to_owned()
                    },
                )
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.request_text(
                        t(Key::TimbreSearchPlaceholder),
                        &query,
                        |view, value, cx| {
                            if view.panel == Panel::TimbreMap {
                                view.timbre_finder.query = value.trim().into();
                                view.timbre_finder.page = 0;
                                cx.notify();
                            }
                        },
                        cx,
                    );
                })),
            )
            .when(have_query, |filter| {
                filter.child(
                    button("timbre-clear-search", t(Key::TimbreSearchClear)).on_click(cx.listener(
                        |view, _, _, cx| {
                            view.timbre_finder.query.clear();
                            view.timbre_finder.page = 0;
                            cx.notify();
                        },
                    )),
                )
            })
            .child(
                button("timbre-envelope-toggle", t(Key::TimbreEnvelopeFilter))
                    .when(open, |row| row.bg(rgb(palette().selected)))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.timbre_finder.envelope_open = !view.timbre_finder.envelope_open;
                        cx.notify();
                    })),
            );
        for (condition, label) in
            search::conditions(map, state.similar_to, &state.envelope, ui_language())
        {
            filter = filter.child(super::filter_chip(condition.id().into(), label).on_click(
                cx.listener(move |view, _, _, cx| {
                    let state = &mut view.timbre_finder;
                    condition.remove(&mut state.similar_to, &mut state.envelope);
                    state.page = 0;
                    cx.notify();
                }),
            ));
        }
        let mut list = div().flex().flex_col().gap(px(6.)).child(filter);
        if open {
            for stage in Stage::ALL {
                let current = state.envelope.get(stage);
                let choices = std::iter::once(Key::EnvelopeAny).chain(stage.choices());
                list = list.child(div().text_sm().child(t(stage.label()))).child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.))
                        .children(choices.enumerate().map(|(i, key)| {
                            button(("timbre-envelope-range", stage as usize * 4 + i), t(key))
                                .when(current == i, |row| row.bg(rgb(palette().selected)))
                                .on_click(cx.listener(move |view, _, _, cx| {
                                    view.set_timbre_envelope(stage, i, cx)
                                }))
                        })),
                );
            }
        }
        let ranked = search::ranked_sounds(
            map,
            &state.query,
            &state.envelope.targets(),
            state.similar_to,
        );
        let indices = ranked.map_or_else(
            || search::candidates(map, state.similar_to),
            |ranked| ranked.into_iter().map(|(i, _)| i).collect(),
        );
        if indices.is_empty() {
            return list.child(t(Key::TimbreSearchEmpty));
        }
        let last_page = (indices.len() - 1) / PAGE_SIZE;
        let page = state.page.min(last_page);
        let first = page * PAGE_SIZE;
        let end = (first + PAGE_SIZE).min(indices.len());
        list.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.))
                .children((page > 0).then(|| {
                    button("timbre-previous", "‹").on_click(cx.listener(move |view, _, _, cx| {
                        view.timbre_finder.page = page - 1;
                        cx.notify();
                    }))
                }))
                .child(format!("{}–{} / {}", first + 1, end, indices.len()))
                .children((page < last_page).then(|| {
                    button("timbre-next", "›").on_click(cx.listener(move |view, _, _, cx| {
                        view.timbre_finder.page = page + 1;
                        cx.notify();
                    }))
                })),
        )
        .children(indices[first..end].iter().map(|&index| {
            let sound = &map.sounds[index];
            let color = default_cluster_color(map.clusters()[index]);
            let row = button(("timbre-sound", index), sound.name.clone())
                .w_full()
                .justify_between()
                .when(state.selected == Some(index), |row| {
                    row.bg(rgb(palette().selected))
                })
                .child(metadata::icon(self.timbre_category(map, index), color.0))
                .on_click(
                    cx.listener(move |view, _, _, cx| view.select_timbre_sound(index, true, cx)),
                );
            div().flex().flex_col().child(row).children(
                map.envelopes()[index]
                    .as_ref()
                    .filter(|_| !state.envelope.is_empty())
                    .map(|envelope| {
                        div()
                            .px(px(6.))
                            .text_sm()
                            .child(envelope::summary(&envelope.summary))
                    }),
            )
        }))
    }

    fn set_timbre_envelope(&mut self, stage: Stage, choice: usize, cx: &mut Context<Self>) {
        self.timbre_finder.envelope.set(stage, choice);
        self.timbre_finder.page = 0;
        cx.notify();
    }

    fn render_timbre_selected(&self, map: &TimbreMap, cx: &Context<Self>) -> Div {
        let rows = div().flex().flex_col().gap(px(6.));
        let Some(index) = self
            .timbre_finder
            .selected
            .filter(|i| *i < map.sounds.len())
        else {
            return rows.child(t(Key::TimbreMapSelect));
        };
        let sound = &map.sounds[index];
        let cluster = map.clusters()[index];
        let axes = map.axes()[index];
        let target = self
            .editor
            .as_ref()
            .ok()
            .filter(|editor| editor.accepts_generated_part(editor.track()));
        let playing = self.reference_audio().is_some();
        let preparing = self.timbre_finder.preview.is_some();
        rows.child(div().text_lg().child(sound.name.clone()))
            .children(
                map.cluster_summaries()
                    .iter()
                    .find(|row| row.id == cluster)
                    .map(|group| self.timbre_group_label(map, group)),
            )
            .child(format!(
                "{} {:.0}% · {} {:.0}%",
                t(Key::TimbreAxisBrightness),
                axes.brightness * 100.,
                t(Key::TimbreAxisNoise),
                axes.noise * 100.
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(
                        button("timbre-play-c4", t(Key::TimbreMapReplay)).on_click(
                            cx.listener(|view, _, _, cx| view.preview_timbre_note(60, cx)),
                        ),
                    )
                    .child(
                        button("timbre-stop-preview", t(Key::TimbreMapStop))
                            .when(!playing && !preparing, |row| row.opacity(0.48))
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.stop_timbre_preview();
                                cx.notify();
                            })),
                    )
                    .child(
                        button("timbre-similar", t(Key::TimbreFindSimilar)).on_click(cx.listener(
                            move |view, _, _, cx| {
                                view.timbre_finder.similar_to = Some(index);
                                view.timbre_finder.pane = Pane::Sounds;
                                view.timbre_finder.page = 0;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(
                button("timbre-use", t(Key::TimbreMapUse))
                    .when(target.is_none(), |row| row.opacity(0.48))
                    .on_click(cx.listener(|view, _, _, cx| view.adopt_timbre_sound(cx))),
            )
            .child(
                button("timbre-attach-chat", t(Key::AgentSoundAttach))
                    .when(!self.agent.can_attach_music(), |row| row.opacity(0.48))
                    .on_click(cx.listener(|view, _, _, cx| view.attach_timbre_sound(cx))),
            )
            .child(history_controls(cx))
            .children(preparing.then_some(t(Key::TimbreMapPreparing)))
            .child(t(Key::TimbreMapKeyboard))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(5.))
                    .children((60..=72).map(|pitch| {
                        button(("timbre-note", pitch as usize), envelope::pitch_name(pitch))
                            .when(
                                (playing || preparing) && self.timbre_finder.pitch == Some(pitch),
                                |row| row.bg(rgb(palette().selected)),
                            )
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.preview_timbre_note(pitch, cx)
                            }))
                    })),
            )
            .child(self.render_timbre_categories(map, index, cx))
            .child(
                map.envelopes()[index]
                    .as_ref()
                    .map_or_else(|| div().child(t(Key::TimbreEnvelopeMissing)), draw_envelope),
            )
    }
}

fn draw_envelope(measured: &SoundEnvelope) -> Div {
    let span = envelope::span(measured);
    let curves = measured
        .by_pitch
        .iter()
        .map(|(_, shape)| (envelope::curve(shape, span), rgb(palette().border), px(1.)))
        .chain(std::iter::once((
            envelope::curve(&measured.summary, span),
            rgb(palette().accent),
            px(2.),
        )))
        .collect::<Vec<_>>();
    div()
        .flex()
        .flex_col()
        .gap(px(5.))
        .child(envelope::summary(&measured.summary))
        .child(t(Key::TimbreEnvelopeMeasured))
        .when(measured.summary.decaying, |rows| {
            rows.child(t(Key::TimbreEnvelopeDecaying))
        })
        .child(
            div()
                .relative()
                .h(px(105.))
                .bg(rgb(palette().background))
                .child(
                    canvas(
                        |_, _, _| {},
                        move |bounds, (), window, _| {
                            for (curve, color, width) in &curves {
                                let coordinates = curve.iter().map(|&(seconds, db)| {
                                    point(
                                        bounds.left()
                                            + px(8.)
                                            + (bounds.size.width - px(16.))
                                                * (seconds / span as f32),
                                        bounds.top()
                                            + px(8.)
                                            + (bounds.size.height - px(16.))
                                                * (db / envelope::FLOOR_DB),
                                    )
                                });
                                if let Some(path) = line(coordinates, *width) {
                                    window.paint_path(path, *color);
                                }
                            }
                        },
                    )
                    .size_full(),
                ),
        )
}

fn line(
    points: impl IntoIterator<Item = Point<Pixels>>,
    width: Pixels,
) -> Option<crate::gpui::Path<Pixels>> {
    let mut coordinates = points.into_iter();
    let mut path = PathBuilder::stroke(width);
    path.move_to(coordinates.next()?);
    for vertex in coordinates {
        path.line_to(vertex);
    }
    path.build().ok()
}
