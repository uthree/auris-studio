use auris_i18n::Key;

use crate::gpui::{Context, Div, Stateful, div, prelude::*, px, rgb};

use super::{Panel, PianoRoll, button, ui_language};

fn entry(
    id: &'static str,
    title: Key,
    description: Key,
    background: u32,
    muted: u32,
) -> Stateful<Div> {
    let lang = ui_language();
    div()
        .id(id)
        .flex()
        .flex_col()
        .w_full()
        .gap(px(4.))
        .p(px(14.))
        .rounded(px(8.))
        .bg(rgb(background))
        .child(div().text_lg().child(title.get(lang)))
        .child(
            div()
                .text_sm()
                .text_color(rgb(muted))
                .child(description.get(lang)),
        )
}

impl PianoRoll {
    pub(super) fn editor_start_button(
        &self,
        label: Key,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        (self.projects.is_some()
            && !self.is_recording()
            && !self.workshop.open
            && self.document_transfer.is_none())
        .then(|| {
            button("editor-start", label.get(ui_language()))
                .flex_none()
                .on_click(cx.listener(|view, _, _, cx| view.show_editor_start(cx)))
        })
    }

    fn show_editor_start(&mut self, cx: &mut Context<Self>) {
        // Keep the editor and its undo stack alive. Actual project changes still
        // go through prepare_project_switch, including its recovery checks.
        if self.is_recording() || self.workshop.open || self.document_transfer.is_some() {
            return;
        }
        if let Err(error) = self
            .agent
            .can_leave_project()
            .and_then(|_| self.suspend_audio().map_err(|e| e.to_string()))
        {
            self.message = Some(error.into());
            cx.notify();
            return;
        }
        self.release_audition();
        self.close_agent_file_preview();
        if self.panel == Panel::History
            && let Ok(editor) = &mut self.editor
        {
            editor.end_version_audition();
        }
        self.watch_signal_flow(false);
        self.grid.cancel_paste();
        self.message = None;
        self.startup_from_editor = true;
        self.startup_open = true;
        cx.notify();
    }

    pub(super) fn resume_editor(&mut self, cx: &mut Context<Self>) {
        self.startup_open = false;
        self.startup_from_editor = false;
        self.watch_signal_flow(self.panel == Panel::SignalFlow);
        cx.notify();
    }

    pub(super) fn render_startup(
        &self,
        colors: crate::glass_palette::GlassPalette,
        cx: &Context<Self>,
    ) -> Div {
        let lang = ui_language();
        let resume = self.editor.as_ref().ok().map(|editor| {
            let name = editor
                .document()
                .file_stem()
                .map(|name| name.to_string_lossy());
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    button("startup-resume", Key::ResumeProject.get(lang))
                        .bg(rgb(colors.raised))
                        .text_color(rgb(colors.text))
                        .flex_none()
                        .h(px(44.))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.resume_editor(cx);
                        })),
                )
                .children(name.map(|name| div().min_w_0().truncate().child(name.into_owned())))
        });
        div().flex().flex_col().flex_1().min_h_0().child(
            div()
                .id("startup")
                .flex()
                .flex_col()
                .items_center()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .max_w(px(520.))
                        .flex_none()
                        .gap(px(12.))
                        .p(px(8.))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_base()
                                        .child(Key::ChooseProject.get(lang)),
                                )
                                .child(self.settings_button(cx)),
                        )
                        .child(div().text_sm().child(Key::ChooseStartHelp.get(lang)))
                        .child(
                            entry(
                                "startup-empty",
                                Key::ChooseEmpty,
                                Key::ChooseEmptyHelp,
                                colors.surface,
                                colors.muted,
                            )
                            .on_click(cx.listener(|view, _, _, cx| view.new_empty_project(cx))),
                        )
                        .child(
                            entry(
                                "startup-workshop",
                                Key::WorkshopTitle,
                                Key::ChooseAiHelp,
                                colors.soft,
                                colors.text,
                            )
                            .on_click(cx.listener(|view, _, _, cx| view.open_workshop(cx))),
                        )
                        .child(
                            button("startup-projects", Key::MobileProjects.get(lang))
                                .bg(rgb(colors.raised))
                                .text_color(rgb(colors.text))
                                .h(px(44.))
                                .on_click(cx.listener(|view, _, _, cx| view.show_projects(cx))),
                        )
                        .child(
                            button("startup-recent", Key::ChooseRecent.get(lang))
                                .bg(rgb(colors.raised))
                                .text_color(rgb(colors.text))
                                .h(px(44.))
                                .on_click(cx.listener(|view, _, _, cx| view.show_recent(cx))),
                        )
                        .children(resume)
                        .children(self.message.clone()),
                ),
        )
    }
}
