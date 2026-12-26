//! Opens the shared audio-clip processor from the desktop arrangement.

use auris_i18n::Key;
use auris_session::prelude::ClipId;
use gpui::{AnyElement, Context, div, prelude::*, px, rgba};

use super::audio_process_ui::{ClipProcessor, ProcessAction, processor_view};
use super::prompt::{Prompt, PromptTarget};
use super::widgets::{ButtonState, ButtonStyle, Latch, button_enabled};
use crate::app::AurisApp;

impl AurisApp {
    pub(crate) fn open_clip_processor(&mut self, clip: ClipId) {
        if self.session.project().audio_clip(clip).is_some() {
            self.clip_processor = Some(ClipProcessor::new(clip));
        }
    }

    pub(crate) fn render_clip_processor(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let form = self.clip_processor.as_ref()?;
        let theme = &self.theme;
        let body = processor_view(form, self.language(), |action, title, selected| {
            button_enabled(
                action.id(),
                title,
                ButtonStyle::Normal,
                ButtonState::Enabled(Latch::from(selected)),
                theme.accent,
                theme,
                cx.listener(move |this, _, _, cx| this.handle_clip_process(action, cx)),
            )
            .into_any_element()
        });
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(rgba(0x00000080))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .w(px(490.))
                        .max_w_full()
                        .max_h_full()
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .bg(theme.surface_raised)
                        .border_1()
                        .border_color(theme.border)
                        .rounded(px(8.))
                        .p(px(16.))
                        .child(self.t(Key::ClipProcessTitle))
                        .child(body),
                )
                .into_any_element(),
        )
    }

    fn handle_clip_process(&mut self, action: ProcessAction, cx: &mut Context<Self>) {
        match action {
            ProcessAction::Cancel => self.clip_processor = None,
            ProcessAction::Reverse | ProcessAction::KeepLength => {
                if let Some(form) = self.clip_processor.as_mut() {
                    form.toggle(action);
                }
            }
            ProcessAction::Edit(field) => {
                if let Some(form) = self.clip_processor.as_ref() {
                    self.open_prompt(Prompt::new(
                        self.t(field.label()),
                        PromptTarget::ClipProcess(field),
                        form.value(field).unwrap_or_default(),
                    ));
                }
            }
            ProcessAction::Apply => {
                if let Some((job, request)) = self
                    .clip_processor
                    .as_mut()
                    .and_then(|form| form.start(&self.session))
                {
                    let cancelled = request.clone();
                    let worker = cx
                        .background_executor()
                        .spawn(async move { job.run(&cancelled) });
                    cx.spawn(async move |view, cx| {
                        let result = worker.await;
                        let _ = view.update(cx, |this, cx| {
                            if let Some(form) = this.clip_processor.as_mut()
                                && form.finish(&mut this.session, &request, result)
                            {
                                this.clip_processor = None;
                                let done = this.t(Key::ClipProcessDone).to_owned();
                                let title = this.t(Key::NotifyTaskDoneTitle).to_owned();
                                this.set_status(done.clone());
                                this.notify_background_task(title, done, cx);
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
            }
        }
        cx.notify();
    }
}
