use std::{collections::HashSet, time::Duration};

use auris_session::prelude::TrackId;

use crate::{
    editor::{Editor, Result},
    gpui::{
        Context, Div, ElementId, SharedString, Stateful, Task, Window, div, prelude::*, px, rgb,
    },
};

#[path = "gpui_controls.rs"]
mod controls;
use controls::Panel;

const STEPS: i32 = 16;

pub(super) struct PianoRoll {
    pub(super) editor: Result<Editor>,
    #[cfg(target_os = "android")]
    pub(super) agent: crate::gpui_agent::AgentPanel,
    #[cfg(target_os = "android")]
    pub(super) agent_poll: Option<Task<()>>,
    insets: fn() -> (f32, f32, f32, f32),
    message: Option<SharedString>,
    playback: Option<Task<()>>,
    playhead: Option<i64>,
    panel: Panel,
    lane_page: Option<(TrackId, usize)>,
}

impl PianoRoll {
    pub(super) fn new(
        editor: Result<Editor>,
        insets: fn() -> (f32, f32, f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_window_activation(window, |view, window, cx| {
            if !window.is_window_active() && view.playback.is_some() {
                view.toggle_playback(cx);
            }
        })
        .detach();
        Self {
            #[cfg(target_os = "android")]
            agent: crate::gpui_agent::AgentPanel::new(
                editor.as_ref().ok().map(Editor::agent_settings_path),
            ),
            #[cfg(target_os = "android")]
            agent_poll: None,
            editor,
            insets,
            message: None,
            playback: None,
            playhead: None,
            panel: Panel::Roll,
            lane_page: None,
        }
    }

    pub(super) fn edit(
        &mut self,
        operation: impl FnOnce(&mut Editor) -> Result<()>,
        cx: &mut Context<Self>,
    ) {
        if let Ok(editor) = &mut self.editor {
            self.message = operation(editor)
                .err()
                .map(|error| error.to_string().into());
            cx.notify();
        }
    }

    #[cfg(target_os = "android")]
    fn request_editor_text(
        &mut self,
        title: &str,
        initial: &str,
        commit: impl FnOnce(&mut Editor, &str) -> Result<()> + 'static,
        cx: &mut Context<Self>,
    ) {
        let receiver = match crate::gpui_text_input::request_text(title, initial, false) {
            Ok(receiver) => receiver,
            Err(error) => {
                self.message = Some(error.into());
                cx.notify();
                return;
            }
        };
        let executor = cx.background_executor().clone();
        cx.spawn(async move |view, cx| {
            loop {
                executor.timer(Duration::from_millis(55)).await;
                match receiver.try_recv() {
                    Ok(Some(value)) => {
                        let _ = view.update(cx, |view, cx| {
                            view.edit(|editor| commit(editor, &value), cx);
                        });
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    _ => break,
                }
            }
        })
        .detach();
    }

    fn toggle_playback(&mut self, cx: &mut Context<Self>) {
        if self.playback.take().is_some() {
            self.playhead = None;
            self.edit(Editor::stop, cx);
            return;
        }
        self.edit(Editor::play, cx);
        if self.message.is_none() {
            let executor = cx.background_executor().clone();
            self.playback = Some(cx.spawn(async move |view, cx| {
                loop {
                    executor.timer(Duration::from_millis(33)).await;
                    if view.update(cx, Self::poll_transport).ok() != Some(true) {
                        break;
                    }
                }
            }));
        }
    }

    fn poll_transport(&mut self, cx: &mut Context<Self>) -> bool {
        let Ok(editor) = &mut self.editor else {
            return false;
        };
        match editor.poll_playhead() {
            Ok(step) => {
                if self.playhead != step {
                    self.playhead = step;
                    cx.notify();
                }
                true
            }
            Err(error) => {
                if let Some(task) = self.playback.take() {
                    // Let the current poll return from its own task.
                    task.detach();
                }
                self.playhead = None;
                self.message = Some(editor.stop().err().unwrap_or(error).to_string().into());
                cx.notify();
                false
            }
        }
    }
}

impl Render for PianoRoll {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (top, bottom, left, right) = (self.insets)();
        let panel = div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x171b24))
            .text_color(rgb(0xe0e8f5))
            .pt(px(top + 12.))
            .pb(px(bottom + 12.))
            .pl(px(left + 10.))
            .pr(px(right + 10.));
        let editor = match &self.editor {
            Ok(editor) => editor,
            Err(error) => return panel.child(error.to_string()),
        };

        let toggle_playback = cx.listener(|view, _, _, cx| view.toggle_playback(cx));
        #[cfg(target_os = "android")]
        let title = button("agent-panel", "Agent")
            .bg(rgb(if self.panel == Panel::Agent {
                0x26635f
            } else {
                0x354760
            }))
            .on_click(cx.listener(|view, _, _, cx| view.show_panel(Panel::Agent, cx)));
        #[cfg(not(target_os = "android"))]
        let title = "Piano Roll";
        let toolbar = div()
            .flex()
            .items_center()
            .justify_between()
            .h(px(44.))
            .child(title)
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(
                        button(
                            "transport",
                            if self.playback.is_some() {
                                "Stop"
                            } else {
                                "Play"
                            },
                        )
                        .on_click(toggle_playback),
                    )
                    .child(
                        button("save", "Save")
                            .on_click(cx.listener(|view, _, _, cx| view.edit(Editor::save, cx))),
                    ),
            );
        let tabs = div()
            .flex()
            .gap(px(4.))
            .pb(px(6.))
            .children(Panel::ALL.map(|tab| {
                button(("panel", tab as usize), tab.label())
                    .bg(rgb(if self.panel == tab {
                        0x26635f
                    } else {
                        0x354760
                    }))
                    .on_click(cx.listener(move |view, _, _, cx| {
                        view.show_panel(tab, cx);
                    }))
            }));
        let panel = panel.child(toolbar).child(tabs);
        #[cfg(target_os = "android")]
        if self.panel == Panel::Agent {
            return panel.child(self.render_agent(cx));
        }
        if self.panel != Panel::Roll {
            let panel = panel.children(self.message.clone());
            return panel.child(self.controls(cx));
        }
        let key_width = px(if editor.is_drum() { 93. } else { 39. });
        let ruler = div()
            .flex()
            .text_size(px(10.))
            .h(px(18.))
            .child(div().w(key_width).flex_shrink_0())
            .children((1..=4).map(|beat| div().flex_1().pl(px(3.)).child(beat.to_string())));
        let notes: HashSet<_> = editor.notes().collect();
        let playhead = self.playhead;
        let rows = editor.rows();
        let (page, pages) = drum_page(editor.track(), self.lane_page, rows.len(), 12);
        let page_controls =
            (pages > 1).then(|| drum_page_controls(editor.track(), page, pages, cx));
        let page_height = if pages > 1 { 42. } else { 0. };
        let available_height =
            f32::from(window.viewport_size().height) - top - bottom - 142. - page_height;
        let row_height = (available_height / rows.len().clamp(1, 12) as f32).clamp(16., 30.);
        let rows = rows.into_iter().skip(page * 12).take(12).map(|row| {
            let pitch = row.pitch;
            let keys = div()
                .w(key_width)
                .flex_shrink_0()
                .h_full()
                .pl(px(4.))
                .flex()
                .items_center()
                .bg(rgb(if row.dark { 0x20242c } else { 0xd0d8e5 }))
                .text_color(rgb(if row.dark { 0xe0e8f5 } else { 0x20242c }))
                .text_size(px(10.))
                .child(div().min_w_0().truncate().child(row.label));
            div()
                .flex()
                .h(px(row_height))
                .border_b_1()
                .border_color(rgb(0x161922))
                .child(keys)
                .children((0..STEPS).map(|step| {
                    let playing = playhead == Some(i64::from(step));
                    let fill = if notes.contains(&(i64::from(step), pitch)) {
                        0x52c9bc
                    } else if playing {
                        0x54473a
                    } else if row.dark {
                        0x292e39
                    } else {
                        0x343b49
                    };
                    div()
                        .id(("step", usize::from(pitch) * STEPS as usize + step as usize))
                        .flex_1()
                        .h_full()
                        .bg(rgb(fill))
                        .border_l_1()
                        .border_color(rgb(if playing {
                            0xffbe63
                        } else if step % 4 == 0 {
                            0x75859c
                        } else {
                            0x1c2029
                        }))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit(|editor| editor.toggle(step, i32::from(pitch)), cx);
                        }))
                }))
        });

        panel
            .children(page_controls)
            .child(ruler)
            .children(rows)
            .children(self.message.clone())
    }
}

fn drum_page(
    track: TrackId,
    page: Option<(TrackId, usize)>,
    count: usize,
    size: usize,
) -> (usize, usize) {
    let pages = count.div_ceil(size).max(1);
    let current = page
        .filter(|(current, _)| *current == track)
        .map_or(0, |(_, page)| page);
    (current.min(pages - 1), pages)
}

fn drum_page_controls(track: TrackId, page: usize, pages: usize, cx: &Context<PianoRoll>) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .flex_shrink_0()
        .children(page.checked_sub(1).map(|previous| {
            button("previous-lanes", "Previous").on_click(cx.listener(move |view, _, _, cx| {
                view.lane_page = Some((track, previous));
                cx.notify();
            }))
        }))
        .child(format!("Lanes {} / {pages}", page + 1))
        .children((page + 1 < pages).then(|| {
            button("next-lanes", "Next").on_click(cx.listener(move |view, _, _, cx| {
                view.lane_page = Some((track, page + 1));
                cx.notify();
            }))
        }))
}

pub(super) fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    div()
        .id(id)
        .px(px(12.))
        .h(px(36.))
        .flex()
        .items_center()
        .rounded(px(5.))
        .bg(rgb(0x354760))
        .child(label.into())
}
