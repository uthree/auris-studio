use auris_i18n::Key;

use crate::gpui::{Context, Div, Stateful, div, prelude::*, px, rgb};

use super::{PianoRoll, button, ui_language};

fn entry(id: &'static str, title: Key, description: Key, background: u32) -> Stateful<Div> {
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
                .text_color(rgb(0xdbe4f1))
                .child(description.get(lang)),
        )
}

impl PianoRoll {
    pub(super) fn render_startup(&self, cx: &Context<Self>) -> Div {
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
                        .flex_none()
                        .h(px(44.))
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.startup_open = false;
                            cx.notify();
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
                        .child(div().text_xl().child(Key::ChooseProject.get(lang)))
                        .child(div().text_sm().child(Key::ChooseStartHelp.get(lang)))
                        .child(
                            entry(
                                "startup-empty",
                                Key::ChooseEmpty,
                                Key::ChooseEmptyHelp,
                                0x354760,
                            )
                            .on_click(cx.listener(|view, _, _, cx| view.new_empty_project(cx))),
                        )
                        .child(
                            entry(
                                "startup-workshop",
                                Key::WorkshopTitle,
                                Key::ChooseAiHelp,
                                0x603d61,
                            )
                            .on_click(cx.listener(|view, _, _, cx| view.open_workshop(cx))),
                        )
                        .child(
                            button("startup-projects", Key::MobileProjects.get(lang))
                                .h(px(44.))
                                .on_click(cx.listener(|view, _, _, cx| view.show_projects(cx))),
                        )
                        .child(
                            button("startup-recent", Key::ChooseRecent.get(lang))
                                .h(px(44.))
                                .on_click(cx.listener(|view, _, _, cx| view.show_recent(cx))),
                        )
                        .children(resume)
                        .children(self.message.clone()),
                ),
        )
    }
}
