use std::time::Duration;

use auris_session::prelude::{EffectSlotId, ParamTarget, Ticks, TrackId};

use crate::{
    editor::{Editor, Result},
    gpui::{
        Context, Div, ElementId, SharedString, Stateful, Task, Window, div, prelude::*, px, rgb,
    },
};

#[path = "gpui_controls.rs"]
mod controls;
#[path = "../../auris-gpui/src/ui/meter_widget.rs"]
mod meter_widget;
#[path = "gpui_mixer.rs"]
mod mixer;
use controls::Panel;

#[path = "gpui_arrangement.rs"]
mod arrangement;
#[path = "../../auris-gpui/src/ui/arrangement_paint.rs"]
mod arrangement_paint;
#[path = "gpui_note_grid.rs"]
mod note_grid;
#[path = "../../auris-gpui/src/ui/param_widget.rs"]
mod param_widget;
#[path = "gpui_pointer_input.rs"]
mod pointer_input;
#[path = "../../auris-gpui/src/ui/roll_grid.rs"]
mod roll_grid;
#[path = "../../auris-gpui/src/ui/roll_note.rs"]
mod roll_note;
#[path = "../../auris-gpui/src/ui/selection_geometry.rs"]
mod selection_geometry;
#[allow(dead_code)]
#[path = "../../auris-gpui/src/ui/time_axis.rs"]
mod time_axis;
#[path = "gpui_timing.rs"]
mod timing;
// The desktop probe renders the timing list without opening Android text dialogs.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
#[path = "../../auris-gpui/src/ui/transport_position.rs"]
mod transport_position;

pub(super) struct PianoRoll {
    pub(super) editor: Result<Editor>,
    #[cfg(target_os = "android")]
    pub(super) agent: crate::gpui_agent::AgentPanel,
    #[cfg(target_os = "android")]
    pub(super) agent_poll: Option<Task<()>>,
    insets: fn() -> (f32, f32, f32, f32),
    message: Option<SharedString>,
    playback: Option<Task<()>>,
    playhead: Option<Ticks>,
    panel: Panel,
    lane_page: Option<(TrackId, usize)>,
    grid: note_grid::GridState,
    arrangement: arrangement::ArrangementState,
    master_mixer: bool,
    effect_in_editor: Option<(Option<TrackId>, EffectSlotId)>,
    parameter_preview: Option<(ParamTarget, f32)>,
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
            grid: note_grid::GridState::default(),
            arrangement: arrangement::ArrangementState::default(),
            master_mixer: false,
            effect_in_editor: None,
            parameter_preview: None,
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
        self.request_text(
            title,
            initial,
            move |view, value, cx| {
                view.edit(|editor| commit(editor, value), cx);
            },
            cx,
        );
    }

    #[cfg(target_os = "android")]
    fn request_text(
        &mut self,
        title: &str,
        initial: &str,
        commit: impl FnOnce(&mut Self, &str, &mut Context<Self>) + 'static,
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
                            commit(view, &value, cx);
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
            Ok(position) => {
                if self.playhead != position || self.panel == Panel::Mixer {
                    self.playhead = position;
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
        if let Err(error) = &self.editor {
            return panel.child(error.to_string());
        }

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
        if self.panel == Panel::Arrangement {
            return panel
                .child(self.render_arrangement(cx))
                .children(self.message.clone());
        }
        if self.panel != Panel::Roll {
            let panel = panel.children(self.message.clone());
            return panel.child(self.controls(cx));
        }
        panel
            .child(self.render_grid(window.viewport_size().width - px(left + right + 20.), cx))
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
