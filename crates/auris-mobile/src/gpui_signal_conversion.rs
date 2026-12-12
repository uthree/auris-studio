//! Render a track through the shared converter and land it as one document edit.

use crate::gpui_roll::ui_language;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    time::Duration,
};

use auris_i18n::Key;
use auris_session::{BackendKind, prelude::TrackId};

use crate::gpui::{Context, Div, div, prelude::*, px};

use super::{Panel, PianoRoll, button};

#[derive(Default)]
pub(super) struct Conversion {
    cancel: AtomicBool,
    progress: AtomicU32,
}

impl Conversion {
    pub(super) fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl PianoRoll {
    pub(super) fn render_signal_conversion(&self, cx: &Context<Self>) -> Option<Div> {
        let conversion = self.signal_flow.as_ref()?.conversion.as_ref()?;
        let progress = f32::from_bits(conversion.progress.load(Ordering::Relaxed));
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(format!(
                    "{} · {:.0}%",
                    Key::MenuConvertTrackToAudio.get(ui_language()),
                    progress * 100.
                ))
                .children((!conversion.cancel.load(Ordering::Relaxed)).then(|| {
                    button("signal-cancel-conversion", Key::Cancel.get(ui_language())).on_click(
                        cx.listener(|view, _, _, cx| {
                            if let Some(conversion) = view
                                .signal_flow
                                .as_ref()
                                .and_then(|flow| flow.conversion.as_ref())
                            {
                                conversion.cancel();
                            }
                            cx.notify();
                        }),
                    )
                })),
        )
    }

    pub(super) fn convert_signal_track(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Some(flow) = &mut self.signal_flow else {
            return;
        };
        if flow.conversion.is_some() {
            self.message = Some(Key::ExportAlreadyRunning.get(ui_language()).into());
            cx.notify();
            return;
        }
        let Ok(editor) = &mut self.editor else { return };
        let session = editor.mixer_session();
        let remote_voice = session
            .singer_voice_info(track)
            .ok()
            .flatten()
            .is_some_and(|info| info.backend == BackendKind::Voicevox);
        let job = if remote_voice {
            session.convert_track_job_from_take(track)
        } else {
            session.convert_track_job(track)
        };
        let job = match job {
            Ok(job) => job,
            Err(error) => {
                self.message = Some(error.to_string().into());
                cx.notify();
                return;
            }
        };
        let work = Arc::new(Conversion::default());
        let worker = Arc::clone(&work);
        let progress = Arc::clone(&work);
        flow.conversion = Some(Arc::clone(&work));
        self.message = None;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let rendered = cx
                .background_executor()
                .spawn(async move {
                    job.render(
                        &mut |fraction| {
                            worker.progress.store(fraction.to_bits(), Ordering::Relaxed)
                        },
                        &worker.cancel,
                    )
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let Some(flow) = view.signal_flow.as_mut() else {
                    return;
                };
                if !flow
                    .conversion
                    .as_ref()
                    .is_some_and(|active| Arc::ptr_eq(active, &work))
                {
                    return;
                }
                flow.conversion = None;
                if work.cancel.load(Ordering::Relaxed)
                    || rendered
                        .as_ref()
                        .is_err_and(|error| error.is_cancellation())
                {
                    view.message = Some(Key::ExportCancelled.get(ui_language()).into());
                    cx.notify();
                    return;
                }
                view.edit(
                    |editor| {
                        let clip = editor.mixer_session().land_track_conversion(rendered?)?;
                        editor.select_clip(clip)
                    },
                    cx,
                );
                if view.message.is_none() {
                    view.message = Some(Key::TrackConvertedToAudio.get(ui_language()).into());
                    cx.notify();
                }
            });
        })
        .detach();
        cx.spawn(async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let active = view
                    .update(cx, |view, cx| {
                        let active = view
                            .signal_flow
                            .as_ref()
                            .and_then(|flow| flow.conversion.as_ref())
                            .is_some_and(|active| Arc::ptr_eq(active, &progress));
                        if active && view.panel == Panel::SignalFlow {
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
}
