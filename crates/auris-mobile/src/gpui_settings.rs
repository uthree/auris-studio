//! A project-independent settings entry shared by the chooser and editor.
use super::{Panel, PianoRoll, button, palette, ui_language};
use crate::gpui::{Context, Div, Stateful, div, prelude::*, px, rgb};
use auris_i18n::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    General,
    Agent,
    Singing,
    Personalization { from_agent: bool },
}

impl PianoRoll {
    pub(super) fn open_singing_settings(&mut self, cx: &mut Context<Self>) {
        self.message = None;
        self.refresh_connections();
        self.settings_page = Some(Page::Singing);
        cx.notify();
    }

    pub(crate) fn open_personalization(&mut self, cx: &mut Context<Self>) {
        if self.workshop.open || !matches!(self.settings_page, Some(Page::Agent | Page::General)) {
            return;
        }
        self.settings_page = Some(Page::Personalization {
            from_agent: self.in_agent_settings(),
        });
        self.load_personalization(cx);
    }

    pub(crate) fn in_agent_settings(&self) -> bool {
        self.settings_page == Some(Page::Agent)
    }

    pub(super) fn settings_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        // SVG avoids missing gear glyphs on Android fonts.
        let icon: &'static [u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.8" stroke-linejoin="round"><path d="M10 2h4l.6 2.6 2.1.9 2.3-1.4 2.9 2.9-1.4 2.3.9 2.1L24 12v4l-2.6.6-.9 2.1 1.4 2.3-2.9 2.9-2.3-1.4-2.1.9L14 26h-4l-.6-2.6-2.1-.9L5 23.9 2.1 21l1.4-2.3-.9-2.1L0 16v-4l2.6-.6.9-2.1L2.1 7 5 4.1l2.3 1.4 2.1-.9Z" transform="translate(2 .33) scale(.8333)"/><circle cx="12" cy="12" r="3.5"/></svg>"#;
        button("app-settings", "")
            .size(px(super::TOUCH_TARGET))
            .px_0()
            .flex_none()
            .justify_center()
            .child(
                crate::gpui::svg()
                    .data(icon)
                    .size(px(23.))
                    .text_color(rgb(palette().text)),
            )
            .on_click(cx.listener(|view, _, _, cx| {
                view.settings_query.clear();
                view.settings_page = Some(Page::General);
                cx.notify();
            }))
    }

    fn search_settings(&mut self, cx: &mut Context<Self>) {
        use crate::gpui_text_input::{composer_height, focus_search, take_search_preview};
        use std::sync::mpsc::TryRecvError;

        if self.settings_search_height.is_some() {
            return;
        }
        let receiver = match focus_search(Key::SearchSettings, &self.settings_query) {
            Ok(receiver) => receiver,
            Err(error) => {
                self.message = Some(error.into());
                cx.notify();
                return;
            }
        };
        self.settings_search_height = Some(64);
        cx.notify();
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(std::time::Duration::from_millis(55)).await;
                let (value, done) = match receiver.try_recv() {
                    Ok(value) => (value, true),
                    Err(TryRecvError::Disconnected) => (None, true),
                    Err(TryRecvError::Empty) => (take_search_preview(), false),
                };
                let height = (!done).then(|| composer_height().max(48));
                if view
                    .update(cx, |v, cx| {
                        let changed = v.settings_search_height != height;
                        v.settings_search_height = height;
                        if let Some(text) = value
                            && v.settings_page == Some(Page::General)
                        {
                            v.settings_query = text;
                            cx.notify();
                        } else if changed {
                            cx.notify();
                        }
                    })
                    .is_err()
                    || done
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn leave_settings(&mut self, page: Page, cx: &mut Context<Self>) {
        self.settings_page = match page {
            Page::General if !self.settings_query.is_empty() => {
                self.settings_query.clear();
                Some(Page::General)
            }
            Page::General => None,
            Page::Personalization { from_agent } => {
                if !self.leave_personalization() {
                    Some(page)
                } else if from_agent {
                    Some(Page::Agent)
                } else {
                    Some(Page::General)
                }
            }
            Page::Agent if self.close_connection_overlay() => Some(Page::Agent),
            Page::Singing if self.singing_back() => Some(Page::Singing),
            Page::Singing | Page::Agent => Some(Page::General),
        };
        cx.notify();
    }

    pub(super) fn render_settings(&self, page: Page, cx: &Context<Self>) -> Div {
        let lang = ui_language();
        let header = div()
            .flex()
            .items_center()
            .flex_none()
            .gap(px(12.))
            .child(
                button("settings-back", Key::WorkshopBack.get(lang))
                    .min_h(px(super::TOUCH_TARGET))
                    .flex_none()
                    .on_click(cx.listener(move |view, _, _, cx| view.leave_settings(page, cx))),
            )
            .child(
                div().flex_1().min_w_0().text_lg().child(
                    match page {
                        Page::General => Key::Settings,
                        Page::Personalization { .. } => Key::PreferenceHeading,
                        Page::Agent => Key::AgentPanel,
                        Page::Singing => Key::TabSinging,
                    }
                    .get(lang),
                ),
            );
        let frame = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(12.))
            .child(header);
        if matches!(page, Page::Personalization { .. }) {
            return frame.child(
                div()
                    .id("settings-personalization")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.personalization_body(cx)),
            );
        }
        if page == Page::Agent {
            if let Some(results) = self.live_search_results(cx) {
                return frame.child(results);
            }
            if let Some(overlay) = self.connection_overlay(cx) {
                return frame.child(overlay);
            }
            return frame
                .children(self.agent.status_text())
                .child(self.agent_settings_rows(cx));
        }
        if page == Page::Singing {
            return frame.child(
                div()
                    .id("settings-voices")
                    .flex()
                    .flex_col()
                    .items_center()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(self.singing_settings(cx)),
            );
        }
        let query = &self.settings_query;
        let matches = |key| crate::settings_search::matches(query, key);
        let mut found = matches(Key::AppearanceHeading);
        let frame =
            frame
                .pb(px(self.settings_search_height.unwrap_or_default() as f32))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .flex_none()
                        .child(
                            button("settings-search", "")
                                .flex_1()
                                .min_w_0()
                                .min_h(px(44.))
                                .child(div().flex_1().min_w_0().truncate().child(
                                    if query.is_empty() {
                                        Key::SearchSettings.get(lang).to_owned()
                                    } else {
                                        query.clone()
                                    },
                                ))
                                .on_click(cx.listener(|view, _, _, cx| view.search_settings(cx))),
                        )
                        .children((!query.is_empty()).then(|| {
                            button("settings-search-clear", "×")
                                .min_w(px(44.))
                                .min_h(px(44.))
                                .justify_center()
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.settings_query.clear();
                                    cx.notify();
                                }))
                        })),
                );
        let current = crate::gpui_android::theme_choice();
        let mut content = div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .max_w(px(640.))
            .gap(px(8.));
        if found {
            content = content.child(
                div()
                    .text_sm()
                    .text_color(rgb(palette().muted))
                    .child(Key::AppearanceHeading.get(lang)),
            );
            for (choice, key) in [
                (0, Key::MobileThemeDark),
                (1, Key::MobileThemeLight),
                (2, Key::LanguageFollowSystem),
            ] {
                let colors = match choice {
                    0 => crate::glass_palette::GlassPalette::new(true),
                    1 => crate::glass_palette::GlassPalette::new(false),
                    _ => palette(),
                };
                content = content.child(
                    div()
                        .id(("app-theme", choice as usize))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .rounded(px(12.))
                        .px(px(12.))
                        .py(px(8.))
                        .min_h(px(48.))
                        .bg(rgb(if current == choice {
                            palette().selected
                        } else {
                            palette().surface
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_none()
                                .size(px(32.))
                                .rounded(px(8.))
                                .bg(rgb(colors.background))
                                .text_color(rgb(colors.text))
                                .text_sm()
                                .child("Aa"),
                        )
                        .child(div().flex_1().min_w_0().child(key.get(lang)))
                        .when(current == choice, |row| row.child("✓"))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            if let Err(error) = crate::gpui_android::set_theme(choice) {
                                view.message = Some(error.into());
                            }
                            cx.notify();
                        })),
                );
            }
        }
        if let Some(projects) = &self.projects {
            let enabled = projects.autosave_enabled();
            content = content.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .py(px(8.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().child(Key::Autosave.get(lang)))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(rgb(palette().muted))
                                    .child(Key::MobileAutosaveNote.get(lang)),
                            ),
                    )
                    .child(
                        button(
                            "settings-autosave",
                            if enabled { Key::ValueOn } else { Key::ValueOff }.get(lang),
                        )
                        .min_h(px(48.))
                        .when(enabled, |b| b.bg(rgb(palette().selected)))
                        .on_click(cx.listener(|view, _, _, cx| {
                            let Some(projects) = &mut view.projects else {
                                return;
                            };
                            let enabled = !projects.autosave_enabled();
                            match projects.save_autosave_preference(enabled) {
                                Ok(()) => {
                                    view.autosave.reset();
                                    if let Ok(editor) = &mut view.editor {
                                        editor.set_autosave(enabled);
                                    }
                                }
                                Err(error) => view.message = Some(error.to_string().into()),
                            }
                            cx.notify();
                        })),
                    ),
            );
        }
        let link = |id: &'static str, key: Key| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(12.))
                .bg(rgb(palette().surface))
                .px(px(12.))
                .py(px(8.))
                .min_h(px(48.))
                .child(div().flex_1().min_w_0().child(key.get(lang)))
                .child("›")
        };
        if found {
            content = content.child(div().h(px(1.)).my(px(8.)).bg(rgb(palette().border)));
        }
        if self.agent.can_switch_conversation() && matches(Key::AgentPanel) {
            found = true;
            content = content.child(
                link("settings-agent", Key::AgentPanel).on_click(cx.listener(|view, _, _, cx| {
                    if view.agent.can_switch_conversation() {
                        view.settings_page = Some(Page::Agent);
                        cx.notify();
                    }
                })),
            );
        }
        if !self.workshop.open && matches(Key::PreferenceHeading) {
            found = true;
            content = content.child(
                link("settings-personalization-link", Key::PreferenceHeading)
                    .on_click(cx.listener(|v, _, _, cx| v.open_personalization(cx))),
            );
        }
        if matches(Key::TabSinging) {
            found = true;
            content = content.child(link("settings-singing", Key::TabSinging).on_click(
                cx.listener(|v, _, _, cx| {
                    v.open_singing_settings(cx);
                }),
            ));
        }
        if self.editor.is_ok() && !self.is_recording() && !self.workshop.open {
            for (id, key, panel) in [
                ("settings-audio", Key::TabAudio, Panel::Recording),
                ("settings-midi", Key::TabMidi, Panel::Midi),
            ] {
                if !matches(key) {
                    continue;
                }
                found = true;
                content =
                    content.child(link(id, key).on_click(cx.listener(move |view, _, _, cx| {
                        view.settings_page = None;
                        if view.startup_open {
                            view.resume_editor(cx);
                        }
                        if panel == Panel::Recording {
                            view.show_recording(cx);
                        } else {
                            view.show_panel(panel, cx);
                        }
                    })));
            }
        }
        if matches(Key::CmdAbout) {
            found = true;
            content = content.child(link("settings-about", Key::CmdAbout).on_click(cx.listener(
                |view, _, _, cx| {
                    view.settings_page = None;
                    view.settings_query.clear();
                    view.show_about(cx);
                },
            )));
        }
        if !found {
            content = content.child(Key::NoSettingsMatch.get(lang));
        }
        frame.child(
            div()
                .id("settings-list")
                .flex()
                .flex_col()
                .items_center()
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(content),
        )
    }
}
