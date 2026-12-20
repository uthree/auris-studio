//! Shared clip-process form, detached work, and cancellation state.

#[cfg(target_os = "android")]
use crate::gpui;
use auris_i18n::{Key, Language};
use auris_session::prelude::{ClipId, Session};
use auris_session::session::audio_assets::{AudioProcessing, Job, Prepared};
use gpui::{AnyElement, Div, SharedString, div, prelude::*, px};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// A numeric field in the audio clip processor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcessField {
    /// Pitch in semitones.
    Pitch,
    /// Duration multiplier.
    Stretch,
    /// Crop start within the clip window.
    CropStart,
    /// Crop end within the clip window.
    CropEnd,
    /// Linear fade-in in seconds.
    FadeIn,
    /// Linear fade-out in seconds.
    FadeOut,
    /// Peak target in dBFS.
    Peak,
}

impl ProcessField {
    const ALL: [Self; 7] = [
        Self::Pitch,
        Self::Stretch,
        Self::CropStart,
        Self::CropEnd,
        Self::FadeIn,
        Self::FadeOut,
        Self::Peak,
    ];

    pub(crate) fn label(self) -> Key {
        match self {
            Self::Pitch => Key::ClipProcessPitch,
            Self::Stretch => Key::ClipProcessStretch,
            Self::CropStart => Key::ClipProcessCropStart,
            Self::CropEnd => Key::ClipProcessCropEnd,
            Self::FadeIn => Key::ClipProcessFadeIn,
            Self::FadeOut => Key::ClipProcessFadeOut,
            Self::Peak => Key::ClipProcessPeak,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum ProcessAction {
    Edit(ProcessField),
    Reverse,
    KeepLength,
    Apply,
    Cancel,
}

impl ProcessAction {
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Edit(ProcessField::Pitch) => "process-pitch",
            Self::Edit(ProcessField::Stretch) => "process-stretch",
            Self::Edit(ProcessField::CropStart) => "process-crop-start",
            Self::Edit(ProcessField::CropEnd) => "process-crop-end",
            Self::Edit(ProcessField::FadeIn) => "process-fade-in",
            Self::Edit(ProcessField::FadeOut) => "process-fade-out",
            Self::Edit(ProcessField::Peak) => "process-peak",
            Self::Reverse => "process-reverse",
            Self::KeepLength => "process-keep-length",
            Self::Apply => "process-apply",
            Self::Cancel => "process-cancel",
        }
    }
}

pub(crate) type PendingProcess = (Job, Arc<AtomicBool>);

pub(crate) struct ClipProcessor {
    clip: ClipId,
    processing: AudioProcessing,
    crop: (Option<f64>, Option<f64>),
    running: Option<Arc<AtomicBool>>,
    error: Option<String>,
}

impl ClipProcessor {
    pub(crate) fn new(clip: ClipId) -> Self {
        Self {
            clip,
            processing: AudioProcessing {
                keep_length: true,
                ..Default::default()
            },
            crop: (None, None),
            running: None,
            error: None,
        }
    }

    pub(crate) fn value(&self, field: ProcessField) -> Option<String> {
        match field {
            ProcessField::Pitch => self
                .processing
                .pitch_semitones
                .map(|value| value.to_string()),
            ProcessField::Stretch => self.processing.stretch.map(|value| value.to_string()),
            ProcessField::CropStart => self.crop.0.map(|value| value.to_string()),
            ProcessField::CropEnd => self.crop.1.map(|value| value.to_string()),
            ProcessField::FadeIn => self
                .processing
                .fade_in_seconds
                .map(|value| value.to_string()),
            ProcessField::FadeOut => self
                .processing
                .fade_out_seconds
                .map(|value| value.to_string()),
            ProcessField::Peak => self
                .processing
                .normalize_peak_db
                .map(|value| value.to_string()),
        }
    }

    pub(crate) fn set(
        &mut self,
        field: ProcessField,
        text: &str,
        language: Language,
    ) -> Result<(), String> {
        let text = text.trim();
        let number = if text.is_empty() {
            None
        } else {
            Some(
                text.parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| Key::ClipProcessInvalidNumber.get(language).to_owned())?,
            )
        };
        let mut next = self.processing.clone();
        match field {
            ProcessField::Pitch => next.pitch_semitones = number.map(|value| value as f32),
            ProcessField::Stretch => next.stretch = number,
            ProcessField::FadeIn => next.fade_in_seconds = number,
            ProcessField::FadeOut => next.fade_out_seconds = number,
            ProcessField::Peak => next.normalize_peak_db = number.map(|value| value as f32),
            ProcessField::CropStart | ProcessField::CropEnd => {
                if number.is_some_and(|value| value < 0.0) {
                    return Err(Key::ClipProcessInvalidNumber.get(language).into());
                }
                if field == ProcessField::CropStart {
                    self.crop.0 = number;
                } else {
                    self.crop.1 = number;
                }
            }
        }
        next.validate()?;
        self.processing = next;
        self.error = None;
        Ok(())
    }

    pub(crate) fn set_error(&mut self, error: String) {
        self.error = Some(error);
    }

    pub(crate) fn toggle(&mut self, action: ProcessAction) {
        match action {
            ProcessAction::Reverse => self.processing.reverse = !self.processing.reverse,
            ProcessAction::KeepLength => self.processing.keep_length = !self.processing.keep_length,
            _ => return,
        }
        self.error = None;
    }

    pub(crate) fn start(&mut self, session: &Session) -> Option<PendingProcess> {
        if self.running.is_some() {
            return None;
        }
        match session.begin_clip_processing(self.clip, self.crop, self.processing.clone()) {
            Ok(job) => {
                self.error = None;
                let cancelled = Arc::new(AtomicBool::new(false));
                self.running = Some(cancelled.clone());
                Some((job, cancelled))
            }
            Err(error) => {
                self.set_error(error);
                None
            }
        }
    }

    /// False on failure, or if these results are from a superseded dialog.
    pub(crate) fn finish(
        &mut self,
        session: &mut Session,
        request: &Arc<AtomicBool>,
        result: Result<Prepared, String>,
    ) -> bool {
        if !self
            .running
            .as_ref()
            .is_some_and(|running| Arc::ptr_eq(running, request))
        {
            return false;
        }
        self.running = None;
        match result.and_then(|prepared| session.continue_audio_assets(prepared, request)) {
            Ok(_) => true,
            Err(error) => {
                self.set_error(error);
                false
            }
        }
    }
}

impl Drop for ClipProcessor {
    fn drop(&mut self) {
        if let Some(running) = &self.running {
            running.store(true, Ordering::Relaxed);
        }
    }
}

pub(crate) fn processor_view(
    form: &ClipProcessor,
    language: Language,
    mut button: impl FnMut(ProcessAction, SharedString, bool) -> AnyElement,
) -> Div {
    let mut body = div().flex().flex_col().gap(px(8.)).min_h_0();
    if form.running.is_some() {
        return body
            .child(Key::ClipProcessRunning.get(language))
            .child(button(
                ProcessAction::Cancel,
                Key::Cancel.get(language).into(),
                false,
            ));
    }
    body = body.child(
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(button(
                ProcessAction::Reverse,
                Key::ClipProcessReverse.get(language).into(),
                form.processing.reverse,
            ))
            .child(button(
                ProcessAction::KeepLength,
                Key::ClipProcessKeepLength.get(language).into(),
                form.processing.keep_length,
            )),
    );
    body = body.child(
        div()
            .id("process-fields")
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(6.))
            .children(ProcessField::ALL.into_iter().map(|field| {
                let value = form.value(field);
                let label = field.label().get(language);
                let value = value
                    .as_deref()
                    .unwrap_or(Key::ClipProcessDefault.get(language));
                div().flex_shrink_0().child(button(
                    ProcessAction::Edit(field),
                    format!("{label} · {value}").into(),
                    false,
                ))
            })),
    );
    body.children(form.error.clone()).child(
        div()
            .flex()
            .gap(px(6.))
            .justify_end()
            .child(button(
                ProcessAction::Cancel,
                Key::Cancel.get(language).into(),
                false,
            ))
            .child(button(
                ProcessAction::Apply,
                Key::ClipProcessApply.get(language).into(),
                false,
            )),
    )
}
