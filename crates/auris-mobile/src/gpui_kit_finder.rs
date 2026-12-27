//! Touch presentation for the shared drum library and acoustic search.
use super::{
    drum_search::{drum_scoped_rows, drum_target, drum_targets},
    *,
};
use crate::gpui_roll::{part_recipe::role_key, singer::finder::plot as acoustic};
use auris_session::{DrumKitMap, DrumPreviewKind, prelude::DrumRole};
use std::sync::Arc;

#[derive(Default)]
pub(in crate::gpui_roll) struct Kits {
    pub(in crate::gpui_roll) camera: TimbreView,
    pub(in crate::gpui_roll) orbit: Option<acoustic::Orbit>,
    scope: String,
    map: Option<Arc<DrumKitMap>>,
    control: Option<TimbreMapControl>,
    selected: Option<usize>,
    similar: Option<usize>,
    group: Option<usize>,
    choices: [usize; 3],
    page: usize,
    error: Option<String>,
}

impl Kits {
    pub(super) fn cancel(&mut self) {
        if let Some(c) = self.control.take() {
            c.cancel();
        }
        self.orbit = None;
    }
}

impl PianoRoll {
    pub(super) fn scan_kits(&mut self, refresh: bool, cx: &mut Context<Self>) {
        let Ok(editor) = &self.editor else { return };
        let paths = self.timbre_plugin_paths();
        let scope = editor.session().drum_map_scope(&paths);
        let state = &mut self.timbre_finder.drums;
        if !refresh && state.scope == scope && state.map.is_some() {
            return;
        }
        let job = editor.session().drum_map_job(&paths);
        let job = if refresh { job.refreshed() } else { job };
        let control = TimbreMapControl::default();
        state.cancel();
        *state = Kits {
            scope,
            control: Some(control.clone()),
            ..Default::default()
        };
        self.stop_timbre_preview();
        cx.notify();
        let watching = control.clone();
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(250))
                    .await;
                if !view
                    .update(cx, |v, cx| {
                        let active = v
                            .timbre_finder
                            .drums
                            .control
                            .as_ref()
                            .is_some_and(|run| run.same_run(&watching));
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
            let _ = view.update(cx, |v, cx| {
                let state = &mut v.timbre_finder.drums;
                if !state.control.as_ref().is_some_and(|c| c.same_run(&control)) {
                    return;
                }
                state.control = None;
                match result {
                    Ok(map) => state.map = Some(Arc::new(map)),
                    Err(e) => state.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::gpui_roll) fn select_kit(&mut self, index: usize, cx: &mut Context<Self>) {
        let state = &mut self.timbre_finder.drums;
        if state
            .map
            .as_ref()
            .and_then(|m| m.points().get(index))
            .is_none()
        {
            return;
        }
        state.selected = Some(index);
        self.preview_kit(DrumPreviewKind::Beat, cx);
    }
    fn preview_kit(&mut self, kind: DrumPreviewKind, cx: &mut Context<Self>) {
        self.stop_timbre_preview();
        let Ok(editor) = &self.editor else { return };
        let state = &self.timbre_finder.drums;
        let Some((map, index)) = state.map.as_ref().zip(state.selected) else {
            return;
        };
        let job = match editor.session().drum_preview_job(map, index, kind) {
            Ok(job) => job,
            Err(e) => {
                self.message = Some(e.to_string().into());
                cx.notify();
                return;
            }
        };
        let control = TimbreMapControl::default();
        self.timbre_finder.preview = Some(control.clone());
        cx.notify();
        cx.spawn(async move |view, cx| {
            let worker = control.clone();
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&worker) })
                .await;
            let _ = view.update(cx, |v, cx| {
                if !v
                    .timbre_finder
                    .preview
                    .as_ref()
                    .is_some_and(|c| c.same_run(&control))
                {
                    return;
                }
                v.timbre_finder.preview = None;
                match result {
                    Ok(audio) => {
                        v.play_reference_audio(audio, Default::default(), cx);
                    }
                    Err(e) => v.message = Some(e.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_kits(&self, window: &Window, cx: &Context<Self>) -> Div {
        let state = &self.timbre_finder.drums;
        let row = || div().flex().flex_wrap().gap(px(6.)).flex_none();
        let mut page = div().flex().flex_col().gap(px(8.));
        if let Some(c) = &state.control {
            return page
                .child(format!(
                    "{} {}/{}",
                    t(Key::DrumMapListing),
                    c.completed(),
                    c.total()
                ))
                .child(button("stop-kits", t(Key::Cancel)).on_click(cx.listener(
                    |v, _, _, cx| {
                        v.timbre_finder.drums.cancel();
                        cx.notify();
                    },
                )));
        }
        page = page.child(
            row()
                .child(
                    button("kit-scan", t(Key::DrumMapRescan))
                        .on_click(cx.listener(|v, _, _, cx| v.scan_kits(true, cx))),
                )
                .child(history_controls(cx)),
        );
        let Some(map) = &state.map else {
            return page.child(
                state
                    .error
                    .clone()
                    .unwrap_or_else(|| t(Key::DrumMapReady).into()),
            );
        };
        if map.limited {
            page = page.child(t(Key::DrumMapLimited));
        }
        if !map.skipped.is_empty() {
            page = page.child(format!(
                "{} · {}",
                t(Key::TimbreMapSkipped),
                map.skipped.len()
            ));
        }
        if map.points().is_empty() {
            return page.child(t(Key::DrumMapEmpty));
        }
        let targets = drum_targets(state.choices);
        let rows = drum_scoped_rows(map, &targets, state.similar, state.group);
        let highlights = if state.similar.is_some() || !targets.is_empty() || state.group.is_some()
        {
            rows.iter().take(8).map(|r| r.0).collect()
        } else {
            vec![]
        };
        page = page
            .child(surface::view_buttons("kit-view", state.camera, cx, |v| {
                Some(&mut v.timbre_finder.drums.camera)
            }))
            .child(surface::plot_frame(
                window,
                acoustic::render_points(
                    &map.positions(),
                    map.clusters(),
                    state.selected,
                    highlights,
                    state.camera,
                    true,
                    cx,
                ),
            ))
            .child(t(Key::DrumMapGeometry));
        if let Some((index, p)) = state
            .selected
            .and_then(|i| map.points().get(i).map(|p| (i, p)))
        {
            let sound = p.sound.clone();
            let target = self
                .editor
                .as_ref()
                .ok()
                .and_then(|e| drum_target(e.project(), Some(e.track())));
            page = page
                .child(format!("{} · {}", sound.name, p.library))
                .child(format!(
                    "{} {:.0}% · {} {:.0}% · {} {:.0}%",
                    t(Key::DrumAxisBrightness),
                    p.character.brightness * 100.,
                    t(Key::DrumAxisWeight),
                    p.character.weight * 100.,
                    t(Key::DrumAxisDecay),
                    p.character.decay * 100.
                ))
                .child(
                    row()
                        .child(button("kit-beat", t(Key::DrumMapPlayBeat)).on_click(
                            cx.listener(|v, _, _, cx| v.preview_kit(DrumPreviewKind::Beat, cx)),
                        ))
                        .child(
                            button("kit-near", t(Key::DrumFindSimilar))
                                .when(state.similar.is_some(), |b| b.bg(rgb(palette().selected)))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    let s = &mut v.timbre_finder.drums;
                                    s.similar = (s.similar != Some(index)).then_some(index);
                                    s.page = 0;
                                    cx.notify();
                                })),
                        )
                        .when_some(target, |r, track| {
                            r.child(button("kit-use", t(Key::DrumMapUse)).on_click(cx.listener(
                                move |v, _, _, cx| {
                                    v.stop_timbre_preview();
                                    v.edit_drum_source(
                                        |e| {
                                            e.mixer_session().use_drum_kit_sound(track, &sound)?;
                                            Ok(())
                                        },
                                        cx,
                                    );
                                },
                            )))
                        }),
                )
                .child(
                    row().children(DrumRole::ALL.into_iter().enumerate().map(|(i, role)| {
                        button(("kit-pad", i), t(role_key(role))).on_click(cx.listener(
                            move |v, _, _, cx| v.preview_kit(DrumPreviewKind::Role(role), cx),
                        ))
                    })),
                );
            if target.is_none() {
                page = page.child(t(Key::ErrorNoDrumTrack));
            }
        } else {
            page = page.child(t(Key::DrumMapSelect));
        }
        for (axis, (_, label, choices)) in drum_search::AXES.into_iter().enumerate() {
            page = page.child(row().items_center().child(t(label)).children(
                choices.into_iter().enumerate().map(|(i, key)| {
                    button(("kit-axis", axis * 4 + i), t(key))
                        .when(state.choices[axis] == i && state.similar.is_none(), |b| {
                            b.bg(rgb(palette().selected))
                        })
                        .on_click(cx.listener(move |v, _, _, cx| {
                            let s = &mut v.timbre_finder.drums;
                            s.similar = None;
                            s.choices[axis] = i;
                            s.page = 0;
                            cx.notify();
                        }))
                }),
            ));
        }
        page = page.child(row().children(map.cluster_summaries().iter().map(|g| {
            let id = g.id;
            let label =
                drum_search::group_label(ui_language(), &map.points()[g.representative].sound.name);
            button(("kit-group", id), label)
                .when(state.group == Some(id), |b| b.bg(rgb(palette().selected)))
                .on_click(cx.listener(move |v, _, _, cx| {
                    let s = &mut v.timbre_finder.drums;
                    s.group = (s.group != Some(id)).then_some(id);
                    s.page = 0;
                    cx.notify();
                }))
        })));
        let last = rows.len().saturating_sub(1) / PAGE_SIZE;
        let n = state.page.min(last);
        page = page.child(
            row()
                .items_center()
                .child(format!(
                    "{} · {} · {}/{}",
                    t(Key::DrumMapKits),
                    rows.len(),
                    n + 1,
                    last + 1
                ))
                .when(n > 0, |r| {
                    r.child(
                        button("kit-prev", "‹").on_click(cx.listener(move |v, _, _, cx| {
                            v.timbre_finder.drums.page = n - 1;
                            cx.notify();
                        })),
                    )
                })
                .when(n < last, |r| {
                    r.child(
                        button("kit-next", "›").on_click(cx.listener(move |v, _, _, cx| {
                            v.timbre_finder.drums.page = n + 1;
                            cx.notify();
                        })),
                    )
                }),
        );
        page.children(
            rows.into_iter()
                .skip(n * PAGE_SIZE)
                .take(PAGE_SIZE)
                .map(|(i, _)| {
                    button(("kit-row", i), map.points()[i].sound.name.clone())
                        .when(state.selected == Some(i), |b| b.bg(rgb(palette().selected)))
                        .on_click(cx.listener(move |v, _, _, cx| v.select_kit(i, cx)))
                }),
        )
    }
}
