//! A project-independent settings entry shared by the chooser and editor.
use super::{Panel, PianoRoll, button, palette, ui_language};
use crate::gpui::{Context, Div, Stateful, div, prelude::*, px, rgb};
use auris_i18n::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    General,
    Agent,
    Singing,
}

const THEMES: [Key; 3] = [
    Key::MobileThemeDark,
    Key::MobileThemeLight,
    Key::LanguageFollowSystem,
];

impl PianoRoll {
    pub(super) fn open_singing_settings(&mut self, cx: &mut Context<Self>) {
        self.message = None;
        self.refresh_connections();
        self.settings_page = Some(Page::Singing);
        cx.notify();
    }

    pub(crate) fn in_agent_settings(&self) -> bool {
        self.settings_page == Some(Page::Agent)
    }

    pub(super) fn settings_button(
        &self,
        access: Option<&super::access::Frame>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        // SVG avoids missing gear glyphs on Android fonts.
        let icon: &'static [u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.8" stroke-linejoin="round"><path d="M10 2h4l.6 2.6 2.1.9 2.3-1.4 2.9 2.9-1.4 2.3.9 2.1L24 12v4l-2.6.6-.9 2.1 1.4 2.3-2.9 2.9-2.3-1.4-2.1.9L14 26h-4l-.6-2.6-2.1-.9L5 23.9 2.1 21l1.4-2.3-.9-2.1L0 16v-4l2.6-.6.9-2.1L2.1 7 5 4.1l2.3 1.4 2.1-.9Z" transform="translate(2 .33) scale(.8333)"/><circle cx="12" cy="12" r="3.5"/></svg>"#;
        super::access::control(
            access,
            button("app-settings", "")
                .size(px(44.))
                .px_0()
                .flex_none()
                .justify_center()
                .child(
                    crate::gpui::svg()
                        .data(icon)
                        .size(px(23.))
                        .text_color(rgb(palette().text)),
                ),
            Key::Settings as usize,
            Key::Settings.get(ui_language()).to_owned(),
            false,
            cx,
            |view, cx| {
                view.settings_page = Some(Page::General);
                cx.notify();
            },
        )
    }

    pub(super) fn leave_settings(&mut self, page: Page, cx: &mut Context<Self>) {
        self.settings_page = match page {
            Page::General => None,
            Page::Agent if self.close_connection_overlay() => Some(Page::Agent),
            Page::Singing if self.singing_back() => Some(Page::Singing),
            Page::Singing | Page::Agent => Some(Page::General),
        };
        cx.notify();
    }

    // Accessibility and touch use the same actions and availability checks.
    pub(super) fn settings_access_action(&mut self, page: Page, id: usize, cx: &mut Context<Self>) {
        if self.settings_page != Some(page) {
            return;
        }
        if id == Key::WorkshopBack as usize {
            self.leave_settings(page, cx);
            return;
        }
        if page != Page::General {
            return;
        }
        if let Some(choice) = THEMES.iter().position(|key| *key as usize == id) {
            if let Err(error) = crate::gpui_android::set_theme(choice as i32) {
                self.message = Some(error.into());
            }
        } else if id == Key::AgentPanel as usize && self.agent.can_switch_conversation() {
            self.settings_page = Some(Page::Agent);
        } else if id == Key::TabSinging as usize {
            self.open_singing_settings(cx);
        } else if id == Key::CmdAbout as usize {
            self.settings_page = None;
            self.show_about(cx);
        } else if self.can_open_device_settings()
            && (id == Key::TabAudio as usize || id == Key::TabMidi as usize)
        {
            self.settings_page = None;
            if self.startup_open {
                self.resume_editor(cx);
            }
            if id == Key::TabAudio as usize {
                self.show_recording(cx);
            } else {
                self.show_panel(Panel::Midi, cx);
            }
        }
        cx.notify();
    }

    fn can_open_device_settings(&self) -> bool {
        self.editor.is_ok() && !self.is_recording() && !self.workshop.open
    }

    pub(super) fn render_settings(&mut self, page: Page, cx: &Context<Self>) -> Div {
        let lang = ui_language();
        let scroll = if page == Page::General {
            self.accessibility.settings_scroll.clone()
        } else {
            Default::default()
        };
        if page == Page::Agent {
            let pane = self.agent.settings_pane();
            if pane != self.accessibility.agent_pane {
                self.accessibility.bridge.take();
                self.accessibility.agent_pane = pane;
            }
        }
        let access = self.accessibility.frame(Some(page), scroll, cx);
        let control = |button, key: Key, selected| {
            let id = key as usize;
            access
                .mark(button, id, key.get(lang).to_owned(), selected)
                .on_click(
                    cx.listener(move |view, _, _, cx| view.settings_access_action(page, id, cx)),
                )
        };
        let header = div()
            .flex()
            .items_center()
            .flex_none()
            .gap(px(12.))
            .child(control(
                button("settings-back", Key::WorkshopBack.get(lang))
                    .min_h(px(44.))
                    .flex_none(),
                Key::WorkshopBack,
                false,
            ))
            .child(
                div().flex_1().min_w_0().text_lg().child(
                    match page {
                        Page::General => Key::Settings,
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
        let finish = |frame: Div| frame.relative().child(access.publish());
        if page == Page::Agent {
            if let Some(results) = self.live_search_results(Some(&access), cx) {
                return finish(frame.child(results));
            }
            if let Some(overlay) = self.connection_overlay(Some(&access), cx) {
                return finish(frame.child(overlay));
            }
            return finish(
                frame
                    .children(self.agent.status_text().map(|text| {
                        access.message(div().id("agent-settings-status").child(text.clone()), text)
                    }))
                    .child(self.agent_settings_rows(Some(&access), cx)),
            );
        }
        if page == Page::Singing {
            return finish(
                frame.child(
                    div()
                        .id("settings-voices")
                        .flex()
                        .flex_col()
                        .items_center()
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .track_scroll(&access.scroll)
                        .child(self.singing_settings(&access, cx)),
                ),
            );
        }
        let current = crate::gpui_android::theme_choice();
        let mut content = div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .max_w(px(640.))
            .gap(px(8.))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(palette().muted))
                    .child(Key::AppearanceHeading.get(lang)),
            );
        for (index, key) in THEMES.into_iter().enumerate() {
            let choice = index as i32;
            let colors = match choice {
                0 => crate::glass_palette::GlassPalette::new(true),
                1 => crate::glass_palette::GlassPalette::new(false),
                _ => palette(),
            };
            content = content.child(control(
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
                    .when(current == choice, |row| row.child("✓")),
                key,
                current == choice,
            ));
        }
        let link = |id: &'static str, key: Key| {
            control(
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
                    .child("›"),
                key,
                false,
            )
        };
        content = content.child(div().h(px(1.)).my(px(8.)).bg(rgb(palette().border)));
        if self.agent.can_switch_conversation() {
            content = content.child(link("settings-agent", Key::AgentPanel));
        }
        content = content.child(link("settings-singing", Key::TabSinging));
        if self.can_open_device_settings() {
            content = content
                .child(link("settings-audio", Key::TabAudio))
                .child(link("settings-midi", Key::TabMidi));
        }
        content = content.child(link("settings-about", Key::CmdAbout));
        finish(
            frame.child(
                div()
                    .id("settings-list")
                    .track_scroll(&access.scroll)
                    .flex()
                    .flex_col()
                    .items_center()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(content),
            ),
        )
    }
}
