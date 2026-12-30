use auris_i18n::Key;

use crate::gpui::{Context, Div, Stateful, div, prelude::*, px, rgb};

use super::{Panel, PianoRoll, button, ui_language};

#[path = "../../auris-gpui/src/ui/start_navigation.rs"]
pub(super) mod navigation;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Choice {
    Settings,
    #[default]
    Empty,
    Workshop,
    Projects,
    Recent,
    Resume,
}

const ORDER: [Choice; 6] = [
    Choice::Settings,
    Choice::Empty,
    Choice::Workshop,
    Choice::Projects,
    Choice::Recent,
    Choice::Resume,
];

#[derive(Default)]
pub(super) struct Selection {
    current: Choice,
    scroll: crate::gpui::ScrollHandle,
}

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
        access: &super::access::Frame,
        label: Key,
        cx: &Context<Self>,
    ) -> Option<Stateful<Div>> {
        (self.projects.is_some()
            && !self.is_recording()
            && !self.workshop.open
            && self.document_transfer.is_none())
        .then(|| {
            super::access::control(
                Some(access),
                button("editor-start", label.get(ui_language())).flex_none(),
                label as usize,
                label.get(ui_language()).to_owned(),
                false,
                cx,
                |view, cx| view.show_editor_start(cx),
            )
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
        self.startup_keys = Selection::default();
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

    pub(super) fn startup_access_action(&mut self, id: usize, cx: &mut Context<Self>) {
        if let Some(choice) = ORDER.get(id) {
            self.activate_startup(*choice, cx);
        }
    }

    fn activate_startup(&mut self, choice: Choice, cx: &mut Context<Self>) {
        if !self.startup_open
            || self.document_transfer.is_some()
            || self.workshop.open
            || self.project_browser.open
            || self.settings_page.is_some()
        {
            return;
        }
        match choice {
            Choice::Settings => self.settings_page = Some(super::settings::Page::General),
            Choice::Empty => self.new_empty_project(cx),
            Choice::Workshop => self.open_workshop(cx),
            Choice::Projects => self.show_projects(cx),
            Choice::Recent => self.show_recent(cx),
            Choice::Resume if self.editor.is_ok() => self.resume_editor(cx),
            Choice::Resume => return,
        }
        cx.notify();
    }

    fn startup_key(
        &mut self,
        event: &crate::gpui::KeyDownEvent,
        window: &mut crate::gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.roll_focus.is_focused(window) || self.document_transfer.is_some() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        let order = ORDER;
        let count = order.len() - usize::from(self.editor.is_err());
        let current = order[..count]
            .iter()
            .position(|choice| *choice == self.startup_keys.current)
            .unwrap_or(1);
        if let Some(next) =
            navigation::next(current, count, key, mods.shift, mods.number_of_modifiers())
        {
            self.startup_keys.current = order[next];
            // The help paragraph follows the settings header.
            self.startup_keys
                .scroll
                .scroll_to_item(if next == 0 { 0 } else { next + 1 });
        } else if !event.is_held && mods.number_of_modifiers() == 0 {
            match key {
                "escape" if self.startup_from_editor => self.resume_editor(cx),
                "enter" => self.activate_startup(order[current], cx),
                _ => return,
            }
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn render_startup(
        &mut self,
        colors: crate::glass_palette::GlassPalette,
        cx: &Context<Self>,
    ) -> Div {
        let lang = ui_language();
        let frame = self
            .accessibility
            .frame(None, self.startup_keys.scroll.clone(), cx);
        let mark = |button: Stateful<Div>, choice| {
            let key = match choice {
                Choice::Settings => Key::Settings,
                Choice::Empty => Key::ChooseEmpty,
                Choice::Workshop => Key::WorkshopTitle,
                Choice::Projects => Key::MobileProjects,
                Choice::Recent => Key::ChooseRecent,
                Choice::Resume => Key::ResumeProject,
            };
            let label = match choice {
                Choice::Empty => format!("{}. {}", key.get(lang), Key::ChooseEmptyHelp.get(lang)),
                Choice::Workshop => format!("{}. {}", key.get(lang), Key::ChooseAiHelp.get(lang)),
                _ => key.get(lang).to_owned(),
            };
            let button = frame.mark(button, choice as usize, label, false);
            button
                .border_2()
                .border_color(if self.startup_keys.current == choice {
                    crate::gpui::rgba((colors.accent << 8) | 0xff)
                } else {
                    crate::gpui::rgba(0)
                })
        };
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
                    mark(
                        button("startup-resume", Key::ResumeProject.get(lang)),
                        Choice::Resume,
                    )
                    .bg(rgb(colors.raised))
                    .text_color(rgb(colors.text))
                    .flex_none()
                    .h_auto()
                    .min_h(px(48.))
                    .py_1()
                    .whitespace_normal()
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.resume_editor(cx);
                    })),
                )
                .children(name.map(|name| div().min_w_0().truncate().child(name.into_owned())))
        });
        let panel = div().flex().flex_col().flex_1().min_h_0().child(
            div()
                .track_focus(&self.roll_focus)
                .on_key_down(cx.listener(Self::startup_key))
                .flex()
                .flex_col()
                .items_center()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .max_w(px(520.))
                        .max_h_full()
                        .id("startup")
                        .track_scroll(&self.startup_keys.scroll)
                        .overflow_y_scroll()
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
                                .child(mark(
                                    self.settings_button(None, cx).size(px(48.)),
                                    Choice::Settings,
                                )),
                        )
                        .child(div().text_sm().child(Key::ChooseStartHelp.get(lang)))
                        .child(
                            mark(
                                entry(
                                    "startup-empty",
                                    Key::ChooseEmpty,
                                    Key::ChooseEmptyHelp,
                                    colors.surface,
                                    colors.muted,
                                ),
                                Choice::Empty,
                            )
                            .on_click(cx.listener(|view, _, _, cx| view.new_empty_project(cx))),
                        )
                        .child(
                            mark(
                                entry(
                                    "startup-workshop",
                                    Key::WorkshopTitle,
                                    Key::ChooseAiHelp,
                                    colors.soft,
                                    colors.text,
                                ),
                                Choice::Workshop,
                            )
                            .on_click(cx.listener(|view, _, _, cx| view.open_workshop(cx))),
                        )
                        .child(
                            mark(
                                button("startup-projects", Key::MobileProjects.get(lang)),
                                Choice::Projects,
                            )
                            .bg(rgb(colors.raised))
                            .text_color(rgb(colors.text))
                            .h_auto()
                            .min_h(px(48.))
                            .py_1()
                            .whitespace_normal()
                            .on_click(cx.listener(|view, _, _, cx| view.show_projects(cx))),
                        )
                        .child(
                            mark(
                                button("startup-recent", Key::ChooseRecent.get(lang)),
                                Choice::Recent,
                            )
                            .bg(rgb(colors.raised))
                            .text_color(rgb(colors.text))
                            .h_auto()
                            .min_h(px(48.))
                            .py_1()
                            .whitespace_normal()
                            .on_click(cx.listener(|view, _, _, cx| view.show_recent(cx))),
                        )
                        .children(resume)
                        .children(self.message.clone()),
                ),
        );
        panel.relative().child(frame.publish())
    }
}
