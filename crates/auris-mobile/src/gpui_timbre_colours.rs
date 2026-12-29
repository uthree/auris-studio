//! The touch track-colour panel uses the same sound groups as the desktop map.

use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use std::{path::PathBuf, time::Duration};

use auris_i18n::Key;
use auris_session::{
    Session, TimbreMap, TimbreMapControl,
    prelude::{Color, TrackId},
};

use crate::gpui::{Context, Div, div, prelude::*, px, rgb};

use super::{
    PianoRoll, button,
    colour_swatch::colour_swatch,
    controls::history_controls,
    timbre_track_colour::{default_cluster_color, may_colour, track_colors},
};

#[derive(Default)]
pub(super) struct TimbreColours {
    map: Option<(String, TimbreMap)>,
    control: Option<TimbreMapControl>,
}

enum ScanAction {
    Colour(Option<TrackId>),
    Browse,
    Rescan,
}

impl TimbreColours {
    pub(super) fn cancel(&mut self) {
        if let Some(control) = self.control.take() {
            control.cancel();
        }
    }

    fn is_running(&self, control: &TimbreMapControl) -> bool {
        self.control
            .as_ref()
            .is_some_and(|run| run.same_run(control))
    }
}

impl Drop for TimbreColours {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl PianoRoll {
    pub(super) fn timbre_plugin_paths(&self) -> Vec<PathBuf> {
        self.projects.as_ref().map_or_else(
            Vec::new,
            crate::projects::ProjectLibrary::timbre_plugin_paths,
        )
    }

    pub(super) fn assign_timbre_group(&mut self, index: usize, target: Option<usize>) -> bool {
        let Ok(editor) = &self.editor else {
            return false;
        };
        if self.current_timbre_map(editor.session()).is_none() {
            return false;
        }
        let Some((_, map)) = &mut self.timbre_colours.map else {
            return false;
        };
        if index >= map.sounds.len()
            || target.is_some_and(|id| {
                map.clusters()[index] == id
                    || !map.cluster_summaries().iter().any(|group| group.id == id)
            })
        {
            return false;
        }
        map.assign_cluster(index, target);
        true
    }

    pub(super) fn current_timbre_map(&self, session: &Session) -> Option<&TimbreMap> {
        self.timbre_colours
            .map
            .as_ref()
            .filter(|(scope, _)| *scope == session.timbre_map_scope(&self.timbre_plugin_paths()))
            .map(|(_, map)| map)
    }

    pub(super) fn timbre_colour_choice(
        &self,
        session: &Session,
        track: TrackId,
    ) -> (bool, Option<Color>) {
        if let Some(map) = self.current_timbre_map(session) {
            let colour = track_colors(session, map, Some(track), default_cluster_color)
                .first()
                .map(|(_, colour)| *colour);
            (colour.is_some(), colour)
        } else {
            (session.project().track(track).is_some_and(may_colour), None)
        }
    }

    pub(super) fn colour_by_timbre(&mut self, only: Option<TrackId>, cx: &mut Context<Self>) {
        self.scan_timbre(ScanAction::Colour(only), cx);
    }

    pub(super) fn scan_timbre_finder(&mut self, rescan: bool, cx: &mut Context<Self>) {
        let action = if rescan {
            ScanAction::Rescan
        } else {
            ScanAction::Browse
        };
        self.scan_timbre(action, cx);
    }

    fn scan_timbre(&mut self, action: ScanAction, cx: &mut Context<Self>) {
        if self.timbre_colours.control.is_some() {
            return;
        }
        let Ok(editor) = &self.editor else { return };
        let session = editor.session();
        let paths = self.timbre_plugin_paths();
        let scope = session.timbre_map_scope(&paths);
        if let ScanAction::Colour(only) = action
            && let Some((cached_scope, map)) = &self.timbre_colours.map
            && *cached_scope == scope
        {
            let colors = track_colors(session, map, only, default_cluster_color);
            self.apply_timbre_colours(&colors, cx);
            return;
        }
        let job = session.timbre_map_job(&paths);
        let job = if matches!(action, ScanAction::Rescan) {
            job.refreshed()
        } else {
            job
        };
        let control = TimbreMapControl::default();
        self.timbre_colours.map = None;
        self.timbre_colours.control = Some(control.clone());
        self.timbre_finder.clear_selection();
        if self.panel == super::Panel::TimbreMap {
            self.stop_reference_audio();
        }
        self.message = None;
        cx.notify();

        let progress = control.clone();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(Duration::from_millis(160)).await;
                if !view
                    .update(cx, |view, cx| {
                        let running = view.timbre_colours.is_running(&progress);
                        if running {
                            cx.notify();
                        }
                        running
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();

        cx.spawn(async move |view, cx| {
            let worker_control = control.clone();
            let result = cx
                .background_executor()
                .spawn(async move { job.run(&worker_control) })
                .await;
            let _ = view.update(cx, |view, cx| {
                if !view.timbre_colours.is_running(&control) {
                    return;
                }
                view.timbre_colours.control = None;
                cx.notify();
                let Ok(editor) = &view.editor else { return };
                let session = editor.session();
                if session.timbre_map_scope(&view.timbre_plugin_paths()) != scope {
                    return;
                }
                match result {
                    Ok(map) => {
                        let empty = map.sounds.is_empty();
                        let colors = match action {
                            ScanAction::Colour(only) => {
                                track_colors(session, &map, only, default_cluster_color)
                            }
                            ScanAction::Browse | ScanAction::Rescan => Vec::new(),
                        };
                        view.timbre_colours.map = Some((scope, map));
                        if !colors.is_empty() {
                            view.apply_timbre_colours(&colors, cx);
                        }
                        if empty {
                            view.message = Some(Key::TimbreMapEmpty.get(ui_language()).into());
                        }
                    }
                    Err(error) => view.message = Some(error.to_string().into()),
                }
            });
        })
        .detach();
    }

    fn apply_timbre_colours(&mut self, colors: &[(TrackId, Color)], cx: &mut Context<Self>) {
        self.edit(
            |editor| {
                editor.mixer_session().set_track_colors(colors)?;
                Ok(())
            },
            cx,
        );
    }

    pub(super) fn timbre_scan_progress(&self, cx: &Context<Self>) -> Option<Div> {
        let control = self.timbre_colours.control.as_ref()?;
        let progress = crate::sound_scan::Scan::Instruments.summary(control, ui_language());
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(progress)
                .when(control.worker_sounds() > 0, |rows| {
                    rows.child(
                        Key::TimbreMapPluginsSlow
                            .get(ui_language())
                            .replace("{count}", &control.worker_sounds().to_string()),
                    )
                })
                .child(
                    button("cancel-timbre-colours", Key::Cancel.get(ui_language())).on_click(
                        cx.listener(|view, _, _, cx| {
                            view.timbre_colours.cancel();
                            cx.notify();
                        }),
                    ),
                ),
        )
    }

    pub(super) fn timbre_colour_controls(&self, track: TrackId, cx: &Context<Self>) -> Option<Div> {
        let session = self.editor.as_ref().ok()?.session();
        let map = self.current_timbre_map(session);
        let has_candidates = session.project().tracks.iter().any(may_colour);
        if !has_candidates {
            return None;
        }
        let rows = div().flex().flex_col().gap(px(6.));
        if let Some(progress) = self.timbre_scan_progress(cx) {
            return Some(progress);
        }
        let (show_track, color) = self.timbre_colour_choice(session, track);
        let checked = color.is_some_and(|color| {
            session
                .project()
                .track(track)
                .is_some_and(|track| track.color == color)
        });
        let show_all = map.is_none_or(|map| !session.timbre_track_clusters(map).is_empty());
        Some(
            rows.when(show_track, |rows| {
                rows.child(
                    button(
                        "colour-track-by-timbre",
                        Key::MenuTrackColorByTimbre.get(ui_language()),
                    )
                    .justify_between()
                    .when(checked, |row| row.bg(rgb(palette().selected)))
                    .children(color.map(|color| colour_swatch(rgb(color.0).into())))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.colour_by_timbre(Some(track), cx);
                    })),
                )
            })
            .when(show_all, |rows| {
                rows.child(
                    button(
                        "colour-tracks-by-timbre",
                        Key::TimbreMapColorTracks.get(ui_language()),
                    )
                    .on_click(cx.listener(|view, _, _, cx| view.colour_by_timbre(None, cx))),
                )
            })
            .when(map.is_some(), |rows| {
                rows.child(
                    button(
                        "rescan-timbre-colours",
                        Key::TimbreMapRescan.get(ui_language()),
                    )
                    .on_click(
                        cx.listener(|view, _, _, cx| view.scan_timbre(ScanAction::Rescan, cx)),
                    ),
                )
            })
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette().muted))
                    .child(Key::TimbreMapColorTracksHint.get(ui_language())),
            )
            .child(history_controls(cx)),
        )
    }
}
