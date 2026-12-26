//! The sound finder's shared analysis in a one-pane touch layout.

use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use crate::sound_scan::MapTab;
use auris_i18n::Key;
use auris_session::{SoundEnvelope, TimbreMap, TimbreMapControl, TimbreSound};

use crate::gpui::{
    Context, Div, PathBuilder, Pixels, Point, Window, canvas, div, point, prelude::*, px, rgb,
};

use super::{
    Panel, PianoRoll, button, controls::history_controls,
    timbre_track_colour::default_cluster_color,
};

#[path = "gpui_timbre_audio.rs"]
mod audio;
#[path = "../../auris-gpui/src/ui/timbre_envelope.rs"]
mod envelope;
#[path = "../../auris-gpui/src/ui/timbre_labels.rs"]
mod labels;
#[path = "gpui_timbre_metadata.rs"]
mod metadata;
#[path = "../../auris-gpui/src/ui/timbre_plot.rs"]
pub(super) mod plot;
#[path = "gpui_preview_keys.rs"]
mod preview_keys;
#[path = "../../auris-gpui/src/ui/timbre_search.rs"]
mod search;
#[path = "gpui_timbre_plot.rs"]
pub(super) mod surface;

#[path = "gpui_drum_finder.rs"]
mod drums;
use envelope::{EnvelopeFilter, Stage};
pub(super) use metadata::TimbreCategories;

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
    drums: Option<drums::Finder>,
    cached_drums: Option<drums::Finder>,
    pane: Pane,
    plot: surface::PlotState,
    selected: Option<usize>,
    editing_group: bool,
    similar_to: Option<usize>,
    query: String,
    audio: audio::Reference,
    envelope: EnvelopeFilter,
    envelope_open: bool,
    page: usize,
    preview: Option<TimbreMapControl>,
    pitch: Option<u8>,
    key_drag: preview_keys::Drag,
    metadata: metadata::TimbreMetadata,
}

impl TimbreFinder {
    pub(super) fn pane_index(&self) -> usize {
        if self.drums.is_some() {
            3
        } else {
            self.pane as usize
        }
    }

    pub(super) fn clear_selection(&mut self) {
        self.key_drag = Default::default();
        self.plot.zoomed = false;
        self.cancel_preview();
        self.audio = Default::default();
        self.metadata.reset_names();
        self.metadata.editing_category = false;
        self.editing_group = false;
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
    }
}

impl PianoRoll {
    pub(super) fn sound_map_tabs(&self, current: MapTab, cx: &Context<Self>) -> Div {
        div()
            .flex()
            .gap(px(5.))
            .flex_shrink_0()
            .children(MapTab::ALL.into_iter().enumerate().map(|(i, tab)| {
                let item = button(("sound-map-tab", i), t(tab.label()))
                    .flex_1()
                    .min_h(px(44.))
                    .justify_center();
                if tab == current {
                    return item.bg(rgb(palette().selected));
                }
                item.on_click(cx.listener(move |view, _, _, cx| {
                    // Instrument and drum maps share a panel, so switching between them
                    // must also stop the old scan and release its preview.
                    if view.panel == Panel::TimbreMap && tab != MapTab::Voices {
                        view.close_timbre_finder();
                    }
                    match tab {
                        MapTab::Sounds => view.open_timbre_finder(cx),
                        MapTab::Drums => view.open_drum_finder(cx),
                        MapTab::Voices => view.browse_voice_map(cx),
                    }
                }))
            }))
    }

    pub(super) fn open_timbre_finder(&mut self, cx: &mut Context<Self>) {
        self.show_panel(Panel::TimbreMap, cx);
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
        if let Some(state) = self.timbre_finder.drums.take() {
            self.timbre_finder.cached_drums = state.completed();
        }
        self.timbre_colours.cancel();
        self.timbre_finder.key_drag = Default::default();
        self.timbre_finder.plot.zoomed = false;
        self.timbre_finder.plot.orbit = None;
        self.timbre_finder.audio.cancel();
        self.timbre_finder.metadata.cancel_naming();
        self.stop_timbre_preview();
    }

    fn stop_timbre_preview(&mut self) {
        self.timbre_finder.pitch = None;
        self.timbre_finder.cancel_preview();
        self.stop_reference_audio();
    }

    fn select_timbre_sound(&mut self, index: usize, from_list: bool, cx: &mut Context<Self>) {
        self.timbre_finder.editing_group = false;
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
        self.timbre_finder.pitch = Some(pitch);
        self.start_sound_preview(move |worker| job.run(worker), cx);
    }

    fn start_sound_preview(
        &mut self,
        render: impl FnOnce(
            &TimbreMapControl,
        ) -> Result<
            std::sync::Arc<auris_session::prelude::AudioBuffer>,
            auris_session::SessionError,
        > + Send
        + 'static,
        cx: &mut Context<Self>,
    ) {
        let control = TimbreMapControl::default();
        self.timbre_finder.preview = Some(control.clone());
        self.message = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let worker = control.clone();
            let result = cx
                .background_executor()
                .spawn(async move { render(&worker) })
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

    pub(super) fn render_timbre_finder(&self, window: &Window, cx: &Context<Self>) -> Div {
        let rows = div().flex().flex_col().gap(px(6.)).child(
            button("timbre-back", Panel::Sound.label())
                .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Sound, cx))),
        );
        let rows = rows.child(self.sound_map_tabs(
            if self.timbre_finder.drums.is_some() {
                MapTab::Drums
            } else {
                MapTab::Sounds
            },
            cx,
        ));
        if let Some(finder) = &self.timbre_finder.drums {
            return self.drum_finder_rows(rows, finder, cx);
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
            let figure = self.render_timbre_plot(map, cx);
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
            Pane::Map => rows.child(self.render_timbre_plot(map, cx)),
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
                        Key::TimbreSearchPlaceholder,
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
        let mut list = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(filter)
            .child(self.audio_search_controls(cx));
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
        let ranked = if let Some((_, ranking)) = &state.audio.result {
            Some(search::ranked_audio(
                map,
                ranking,
                &state.query,
                &state.envelope.targets(),
            ))
        } else {
            search::ranked_sounds(
                map,
                &state.query,
                &state.envelope.targets(),
                state.similar_to,
            )
        };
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

    fn preview_keyboard(&self, active: bool, cx: &Context<Self>) -> impl crate::gpui::IntoElement {
        use super::pointer_input::{Pointer, pointer_input};
        use crate::gpui::relative;
        use preview_keys::{BLACK, HEIGHT, WHITE, WIDTH};
        let colors = palette();
        let count = WHITE.len() as f32;
        let key = |pitch, left, width, height, fill| {
            let lit = active && self.timbre_finder.pitch == Some(pitch);
            div()
                .absolute()
                .top_0()
                .left(relative(left))
                .w(relative(width))
                .h(relative(height))
                .rounded_b_sm()
                .border_1()
                .border_color(rgb(colors.border))
                .bg(rgb(if lit { colors.accent } else { fill }))
                .flex()
                .items_end()
                .justify_center()
                .pb(px(6.))
                .text_xs()
                .text_color(rgb(if lit { colors.on_accent } else { colors.text }))
                .when(pitch % 12 == 0, |key| {
                    key.child(envelope::pitch_name(pitch))
                })
        };
        let surface = div()
            .id("timbre-key")
            .relative()
            .w_full()
            .h(px(112.))
            .flex_shrink_0()
            .children(
                WHITE
                    .into_iter()
                    .enumerate()
                    .map(|(i, pitch)| key(pitch, i as f32 / count, 1. / count, 1., colors.raised)),
            )
            .children(BLACK.into_iter().map(|(seam, pitch)| {
                key(
                    pitch,
                    (seam as f32 - WIDTH / 2.) / count,
                    WIDTH / count,
                    HEIGHT,
                    if colors.background < colors.text {
                        colors.sunken
                    } else {
                        colors.text
                    },
                )
            }));
        pointer_input(surface, cx, |view, area, phase, position, cx| {
            let drag = &mut view.timbre_finder.key_drag;
            match phase {
                Pointer::Start => drag.start(),
                Pointer::End | Pointer::Cancel => {
                    *drag = Default::default();
                    return;
                }
                Pointer::Move => {}
            }
            let at = position - area.origin;
            if let Some(pitch) = drag.update(
                f32::from(at.x) / f32::from(area.size.width),
                f32::from(at.y) / f32::from(area.size.height),
            ) {
                view.preview_timbre_note(pitch, cx);
            }
        })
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
                                view.timbre_finder.audio = Default::default();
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
                    .when(target.is_some(), |row| {
                        row.on_click(cx.listener(|view, _, _, cx| view.adopt_timbre_sound(cx)))
                    }),
            )
            .child(
                target
                    .and_then(|editor| editor.project().track(editor.track()))
                    .map_or_else(
                        || t(Key::LibraryNeedsInstrumentTrack).to_owned(),
                        |track| format!("→ {}", track.name),
                    ),
            )
            .child(
                button("timbre-attach-chat", t(Key::AgentSoundAttach))
                    .when(!self.agent.can_attach_music(), |row| row.opacity(0.48))
                    .on_click(cx.listener(|view, _, _, cx| view.attach_timbre_sound(cx))),
            )
            .child(history_controls(cx))
            .children(preparing.then_some(t(Key::TimbreMapPreparing)))
            .child(t(Key::TimbreMapKeyboard))
            .child(self.preview_keyboard(playing || preparing, cx))
            .child(self.render_timbre_categories(map, index, cx))
            .child(self.render_timbre_groups(map, index, cx))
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
