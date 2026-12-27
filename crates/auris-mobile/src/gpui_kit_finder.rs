//! Touch layout for the desktop drum kit finder.
use super::*;
use auris_session::{DrumKitMap, DrumPreviewKind, prelude::DrumRole};
use std::time::Duration;

#[path = "../../auris-gpui/src/ui/drum_search.rs"]
mod search;

#[derive(Default)]
pub(super) struct Finder {
    scan: Option<TimbreMapControl>,
    map: Option<DrumKitMap>,
    scope: String,
    selected: Option<usize>,
    similar: Option<usize>,
    filters: bool,
    plot_open: bool,
    targets: search::Choices,
    group: Option<usize>,
    query: String,
    page: usize,
}

impl Drop for Finder {
    fn drop(&mut self) {
        if let Some(scan) = self.scan.take() {
            scan.cancel();
        }
    }
}

impl Finder {
    pub(super) fn completed(self) -> Option<Self> {
        self.map.is_some().then_some(self)
    }

    fn running(&self, control: &TimbreMapControl) -> bool {
        self.scan.as_ref().is_some_and(|run| run.same_run(control))
    }
}

impl PianoRoll {
    pub(in crate::gpui_roll) fn open_drum_finder(&mut self, cx: &mut Context<Self>) {
        self.show_panel(Panel::TimbreMap, cx);
        self.timbre_finder.drums = self.timbre_finder.cached_drums.take();
        if self.current_kits().is_none() {
            self.scan_kits(false, cx);
        }
    }

    fn scan_kits(&mut self, refresh: bool, cx: &mut Context<Self>) {
        self.stop_timbre_preview();
        let Ok(editor) = &self.editor else { return };
        let session = editor.session();
        let scope = session.drum_map_scope(&[]);
        let job = session.portable_drum_map_job();
        let job = if refresh { job.refreshed() } else { job };
        let control = TimbreMapControl::default();
        let mut finder = Finder::default();
        finder.scan = Some(control.clone());
        finder.scope = scope;
        self.timbre_finder.drums = Some(finder);
        self.message = None;
        cx.notify();
        let progress = control.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(Duration::from_millis(160)).await;
                if !view
                    .update(cx, |view, cx| {
                        let active = view
                            .timbre_finder
                            .drums
                            .as_ref()
                            .is_some_and(|s| s.running(&progress));
                        if active {
                            cx.notify();
                        }
                        active
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |view, cx| {
            let worker = control.clone();
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&worker) })
                .await;
            let _ = view.update(cx, |view, cx| {
                let Some(state) = &mut view.timbre_finder.drums else {
                    return;
                };
                if !state.running(&control) {
                    return;
                }
                state.scan = None;
                cx.notify();
                if !view
                    .editor
                    .as_ref()
                    .is_ok_and(|e| e.session().drum_map_scope(&[]) == state.scope)
                {
                    return;
                }
                match result {
                    Ok(map) => state.map = Some(map),
                    Err(error) => view.message = Some(error.to_string().into()),
                }
            });
        })
        .detach();
    }

    fn current_kits(&self) -> Option<&DrumKitMap> {
        let state = self.timbre_finder.drums.as_ref()?;
        state.map.as_ref().filter(|_| {
            self.editor
                .as_ref()
                .is_ok_and(|e| e.session().drum_map_scope(&[]) == state.scope)
        })
    }

    pub(super) fn select_kit(&mut self, index: usize, cx: &mut Context<Self>) {
        if !self
            .current_kits()
            .is_some_and(|map| index < map.points().len())
        {
            return;
        }
        if let Some(state) = &mut self.timbre_finder.drums {
            state.selected = Some(index);
            self.audition_kit(index, DrumPreviewKind::Beat, cx);
        }
    }

    fn audition_kit(&mut self, index: usize, kind: DrumPreviewKind, cx: &mut Context<Self>) {
        self.stop_timbre_preview();
        let (Ok(editor), Some(map)) = (&self.editor, self.current_kits()) else {
            return;
        };
        match editor.session().drum_preview_job(map, index, kind) {
            Ok(job) => self.start_sound_preview(move |worker| job.run(worker), cx),
            Err(error) => {
                self.message = Some(error.to_string().into());
                cx.notify();
            }
        }
    }

    fn use_selected_kit(
        &mut self,
        target: auris_session::prelude::TrackId,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.timbre_finder.drums.as_ref().and_then(|s| s.selected) else {
            return;
        };
        let Some(point) = self.current_kits().and_then(|map| map.points().get(index)) else {
            return;
        };
        let sound = point.sound.clone();
        self.stop_timbre_preview();
        let path = self.drum_analysis.book_path.clone();
        self.edit(
            move |editor| {
                if search::target(editor.project(), Some(editor.track())) != Some(target) {
                    return Err(t(Key::ErrorNoDrumTrack).into());
                }
                editor.edit_drum_source_at(path.as_deref(), Some(target), |editor| {
                    editor.mixer_session().use_drum_kit_sound(target, &sound)?;
                    Ok(())
                })
            },
            cx,
        );
    }

    pub(super) fn drum_finder_rows(
        &self,
        rows: Div,
        state: &Finder,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let row = || div().flex().flex_wrap().items_center().gap(px(6.));
        if let Some(control) = &state.scan {
            return rows
                .child(crate::sound_scan::Scan::Drums.summary(control, ui_language()))
                .child(
                    button("cancel-kits", t(Key::Cancel))
                        .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Sound, cx))),
                );
        }
        let rows = rows.child(
            row()
                .child(
                    button("scan-kits", t(Key::DrumMapRescan))
                        .on_click(cx.listener(|view, _, _, cx| view.scan_kits(true, cx))),
                )
                .child(history_controls(cx)),
        );
        let Some(map) = self.current_kits() else {
            return rows.child(t(Key::DrumMapEmpty));
        };
        let mut rows = rows
            .children(map.limited.then(|| t(Key::DrumMapLimited)))
            .children(
                (!map.skipped.is_empty())
                    .then(|| format!("{} {}", t(Key::TimbreMapSkipped), map.skipped.len())),
            );
        rows = rows.child(
            button("kit-plot", t(Key::SoundMap))
                .when(state.plot_open, |b| b.bg(rgb(palette().selected)))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.timbre_finder.plot.orbit = None;
                    if let Some(s) = &mut view.timbre_finder.drums {
                        s.plot_open = !s.plot_open;
                        cx.notify();
                    }
                })),
        );
        let targets = search::drum_targets(state.targets);
        let mut kits = search::rows(map, &targets, state.similar, state.group);
        let words = state.query.to_lowercase();
        if !words.is_empty() {
            kits.retain(|(i, _)| {
                let p = &map.points()[*i];
                let text = format!("{} {} {}", p.sound.name, p.library, p.tags).to_lowercase();
                words.split_whitespace().all(|w| text.contains(w))
            });
        }
        if state.plot_open {
            let highlighted = kits
                .iter()
                .filter(|(_, distance)| distance.is_some())
                .take(5)
                .map(|(i, _)| *i)
                .collect();
            rows = rows.child(
                self.render_sound_plot(
                    (&map.positions(), map.clusters()),
                    window,
                    state.selected,
                    highlighted,
                    Key::DrumMapGeometry,
                    cx,
                )
                .flex_shrink_0(),
            );
        }
        if let Some(index) = state.selected {
            let point = &map.points()[index];
            let Ok(editor) = &self.editor else {
                return rows;
            };
            let target = search::target(editor.project(), Some(editor.track()));
            rows = rows
                .child(point.sound.name.clone())
                .child(search::target_hint(editor.project(), target, ui_language()))
                .child(
                    row()
                        .child(
                            button("apply-kit", t(Key::DrumMapUse))
                                .when_some(target, |button, track| {
                                    button.on_click(cx.listener(move |view, _, _, cx| {
                                        view.use_selected_kit(track, cx)
                                    }))
                                })
                                .when(target.is_none(), |button| button.opacity(0.45)),
                        )
                        .child(
                            button("kit-beat", t(Key::DrumMapPlayBeat)).on_click(cx.listener(
                                move |view, _, _, cx| {
                                    view.audition_kit(index, DrumPreviewKind::Beat, cx)
                                },
                            )),
                        )
                        .child(button("kit-similar", t(Key::DrumMapNearest)).on_click(
                            cx.listener(move |view, _, _, cx| {
                                if let Some(s) = &mut view.timbre_finder.drums {
                                    s.similar = Some(index);
                                    s.targets = Default::default();
                                    s.group = None;
                                    s.query.clear();
                                    s.page = 0;
                                    cx.notify();
                                }
                            }),
                        )),
                )
                .child(
                    row().children(DrumRole::ALL.into_iter().enumerate().map(|(i, role)| {
                        button(
                            ("kit-pad", i),
                            t(crate::gpui_roll::part_recipe::role_key(role)),
                        )
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.audition_kit(index, DrumPreviewKind::Role(role), cx)
                        }))
                    })),
                );
        } else {
            rows = rows.child(t(Key::DrumMapSelect));
        }
        let query = state.query.clone();
        let filtered = state.similar.is_some()
            || !query.is_empty()
            || !targets.is_empty()
            || state.group.is_some();
        rows = rows.child(
            row()
                .child(
                    button("kit-search", t(Key::TimbreSearch)).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.request_text(
                                Key::TimbreSearchPlaceholder,
                                &query,
                                |view, value, cx| {
                                    if let Some(s) = &mut view.timbre_finder.drums {
                                        s.query = value.trim().into();
                                        s.page = 0;
                                        cx.notify();
                                    }
                                },
                                cx,
                            );
                        },
                    )),
                )
                .child(
                    button("kit-filters", t(Key::DrumMapFilters))
                        .when(
                            state.filters || state.group.is_some() || !targets.is_empty(),
                            |b| b.bg(rgb(palette().selected)),
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            if let Some(s) = &mut view.timbre_finder.drums {
                                s.filters = !s.filters;
                                cx.notify();
                            }
                        })),
                )
                .children(filtered.then(|| {
                    button("clear-kit-search", t(Key::TimbreSearchClear)).on_click(cx.listener(
                        |view, _, _, cx| {
                            if let Some(s) = &mut view.timbre_finder.drums {
                                s.query.clear();
                                s.similar = None;
                                s.targets = Default::default();
                                s.group = None;
                                s.page = 0;
                                cx.notify();
                            }
                        },
                    ))
                }))
                .children(state.similar.map(|i| {
                    t(Key::DrumMapGroupLike).replace("{name}", &map.points()[i].sound.name)
                }))
                .children((!state.query.is_empty()).then(|| state.query.clone())),
        );
        if state.filters {
            for (axis, id, label, choices) in search::AXES {
                rows = rows.child(row().child(t(label)).children(
                    choices.into_iter().enumerate().map(|(i, key)| {
                        button((id, i), t(key))
                            .when(state.targets[axis] == i, |b| b.bg(rgb(palette().selected)))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if let Some(s) = &mut view.timbre_finder.drums {
                                    s.targets[axis] = i;
                                    s.similar = None;
                                    s.page = 0;
                                    cx.notify();
                                }
                            }))
                    }),
                ));
            }
            rows = rows.child(
                row().children(map.cluster_summaries().iter().map(|cluster| {
                    let group = cluster.id;
                    let label = format!(
                        "{} ({})",
                        search::group_name(map, group, ui_language()),
                        cluster.kit_count
                    );
                    button(("kit-group", group), label)
                        .when(state.group == Some(group), |b| {
                            b.bg(rgb(palette().selected))
                        })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Some(s) = &mut view.timbre_finder.drums {
                                s.group = (s.group != Some(group)).then_some(group);
                                s.page = 0;
                                cx.notify();
                            }
                        }))
                })),
            );
        }
        if kits.is_empty() {
            return rows.child(t(Key::TimbreSearchEmpty));
        }
        let last = (kits.len() - 1) / PAGE_SIZE;
        let page = state.page.min(last);
        let start = page * PAGE_SIZE;
        let end = (start + PAGE_SIZE).min(kits.len());
        let page_button = |id: &'static str, label: Key, next: usize| {
            button(id, t(label)).on_click(cx.listener(move |view, _, _, cx| {
                if let Some(s) = &mut view.timbre_finder.drums {
                    s.page = next;
                    cx.notify();
                }
            }))
        };
        rows.child(
            row()
                .children(
                    (page > 0).then(|| page_button("prev-kits", Key::MobilePrevious, page - 1)),
                )
                .child(format!("{}–{} / {}", start + 1, end, kits.len()))
                .children(
                    (page < last).then(|| page_button("next-kits", Key::MobileNext, page + 1)),
                ),
        )
        .children(kits[start..end].iter().map(|&(i, _)| {
            button(("kit-choice", i), map.points()[i].sound.name.clone())
                .flex_shrink_0()
                .when(state.selected == Some(i), |b| b.bg(rgb(palette().selected)))
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.select_kit(i, cx);
                }))
        }))
    }
}
