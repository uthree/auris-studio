//! Local reference recordings for the Android sound finder.
use super::*;
use auris_session::AudioTimbreQuery;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[derive(Default)]
pub(super) struct Reference {
    running: Option<Arc<AtomicBool>>,
    pub(super) result: Option<(AudioTimbreQuery, Vec<(usize, f64)>)>,
    error: Option<String>,
}

impl Reference {
    pub(super) fn cancel(&mut self) {
        if let Some(flag) = self.running.take() {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for Reference {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl PianoRoll {
    fn pick_sound_reference(&mut self, cx: &mut Context<Self>) -> crate::editor::Result<()> {
        let Ok(editor) = &self.editor else {
            return Ok(());
        };
        let rate = editor.session().sample_rate();
        let staging = tempfile::tempdir()?;
        let reply = crate::gpui_document_picker::pick_import(
            staging.path(),
            auris_session::supported_audio_extensions(),
            Some(AudioTimbreQuery::MAX_FILE_BYTES),
        )?;
        let flag = Arc::new(AtomicBool::new(false));
        let audio = &mut self.timbre_finder.audio;
        audio.cancel();
        audio.error = None;
        audio.running = Some(flag.clone());
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            let result = match crate::gpui_roll::media::picked_file(&executor, reply).await {
                Ok(Some(path)) if !flag.load(Ordering::Relaxed) => {
                    let worker = flag.clone();
                    executor
                        .spawn(async move {
                            let _staging = staging;
                            AudioTimbreQuery::from_file(&path, Some(rate), Some(&worker))
                                .map(Some)
                                .map_err(|error| search::audio_error(&error, ui_language()))
                        })
                        .await
                }
                Ok(_) => Ok(None),
                Err(error) => Err(error.to_string()),
            };
            let _ = view.update(cx, |view, cx| {
                if !view
                    .timbre_finder
                    .audio
                    .running
                    .as_ref()
                    .is_some_and(|run| Arc::ptr_eq(run, &flag))
                {
                    return;
                }
                view.timbre_finder.audio.running = None;
                if view.panel != Panel::TimbreMap {
                    return;
                }
                let Some(map) = view
                    .editor
                    .as_ref()
                    .ok()
                    .and_then(|e| view.current_timbre_map(e.session()))
                else {
                    return;
                };
                let result = result.and_then(|query| {
                    query
                        .map(|q| {
                            map.nearest_to_audio(&q)
                                .map(|ranking| (q, ranking))
                                .map_err(|e| e.to_string())
                        })
                        .transpose()
                });
                let state = &mut view.timbre_finder;
                match result {
                    Ok(Some(found)) => {
                        state.audio.result = Some(found);
                        state.similar_to = None;
                        state.page = 0;
                    }
                    Ok(None) => {}
                    Err(error) => state.audio.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }

    pub(super) fn audio_search_controls(&self, cx: &Context<Self>) -> Div {
        let audio = &self.timbre_finder.audio;
        let mut rows = div().flex().flex_col().gap(px(6.));
        if audio.running.is_some() {
            rows = rows.child(t(Key::TimbreAudioAnalyzing)).child(
                button("cancel-timbre-audio", t(Key::Cancel)).on_click(cx.listener(
                    |view, _, _, cx| {
                        view.timbre_finder.audio.cancel();
                        cx.notify();
                    },
                )),
            );
        } else {
            rows = rows.child(
                button("pick-timbre-audio", t(Key::TimbreAudioSearch)).on_click(cx.listener(
                    |view, _, _, cx| {
                        if let Err(error) = view.pick_sound_reference(cx) {
                            view.timbre_finder.audio.error = Some(error.to_string());
                        }
                        cx.notify();
                    },
                )),
            );
        }
        if let Some(error) = &audio.error {
            rows = rows.child(error.clone());
        }
        if let Some((query, _)) = &audio.result {
            rows = rows
                .child(
                    crate::gpui_roll::filter_chip(
                        "audio-reference".into(),
                        format!("{} · {}", t(Key::TimbreAudioMatch), query.label),
                    )
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.stop_timbre_preview();
                        view.timbre_finder.audio = Default::default();
                        view.timbre_finder.page = 0;
                        cx.notify();
                    })),
                )
                .child(search::audio_summary(query, ui_language()));
            if let Some(buffer) = query.preview_audio() {
                rows = rows.child(
                    button("play-timbre-audio", t(Key::TimbreAudioPlay)).on_click(cx.listener(
                        move |view, _, _, cx| {
                            view.stop_timbre_preview();
                            view.play_reference_audio(buffer.clone(), Default::default(), cx);
                        },
                    )),
                );
            }
        }
        rows
    }
}
