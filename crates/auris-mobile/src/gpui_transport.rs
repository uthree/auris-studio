use crate::gpui_roll::palette;
use crate::gpui_roll::ui_language;
use auris_i18n::Key;
use auris_session::prelude::{Session, SignatureMap, Ticks};

use crate::gpui::{Context, Div, Pixels, Stateful, div, prelude::*, px, rgb};

use super::{PianoRoll, button, pointer_input::Pointer, transport_position::format_position};

pub(super) fn grid_button(id: &'static str, grid: Ticks, cx: &Context<PianoRoll>) -> Stateful<Div> {
    use super::roll_grid::{grid_label_for, next_grid};

    let language = ui_language();
    let value = grid_label_for(grid.raw(), Key::GridFree.get(language));
    button(id, format!("{} {value}", Key::Grid.get(language)))
        .px(px(7.))
        .on_click(cx.listener(|view, _, _, cx| {
            view.edit(
                |editor| {
                    let current = editor.project().grid;
                    editor.set_project_grid(Ticks(next_grid(current.raw())));
                    Ok(())
                },
                cx,
            );
        }))
}

#[derive(Clone, Copy)]
struct RulerDrag {
    x: Pixels,
    start: Ticks,
    end: Ticks,
    moved: bool,
}

#[derive(Default)]
pub(super) struct RulerGesture(Option<RulerDrag>);

pub(super) enum RulerAction {
    Preview,
    Seek(Ticks),
    Cycle(Ticks, Ticks),
}

impl RulerGesture {
    pub(super) fn preview(
        &self,
        limit: Ticks,
        signatures: &SignatureMap,
    ) -> Option<(Ticks, Ticks)> {
        self.0
            .filter(|drag| drag.moved)
            .map(|drag| drag.span(limit, signatures))
    }

    pub(super) fn update(
        &mut self,
        phase: Pointer,
        x: Pixels,
        tick: Ticks,
        limit: Ticks,
        signatures: &SignatureMap,
    ) -> Option<RulerAction> {
        let bar = signatures.bar_floor(tick);
        let beat = bar + (tick - bar).snap_floor(signatures.signature_at(bar).ticks_per_beat());
        match phase {
            Pointer::Start => {
                self.0 = (tick <= limit).then_some(RulerDrag {
                    x,
                    start: beat,
                    end: beat,
                    moved: false,
                });
            }
            Pointer::Cancel => {
                return self
                    .0
                    .take()
                    .filter(|drag| drag.moved)
                    .map(|_| RulerAction::Preview);
            }
            Pointer::Move | Pointer::End => {
                let drag = self.0.as_mut()?;
                let moved = drag.moved || (x - drag.x).abs() >= px(3.);
                let preview_changed = moved && (!drag.moved || drag.end != beat);
                drag.moved = moved;
                drag.end = beat;
                if matches!(phase, Pointer::End) {
                    let drag = self.0.take()?;
                    return Some(if drag.moved {
                        let (start, end) = drag.span(limit, signatures);
                        RulerAction::Cycle(start, end)
                    } else {
                        RulerAction::Seek(tick.min(limit))
                    });
                }
                return preview_changed.then_some(RulerAction::Preview);
            }
        }
        None
    }
}

impl RulerDrag {
    fn span(self, limit: Ticks, signatures: &SignatureMap) -> (Ticks, Ticks) {
        let last = self.start.max(self.end);
        (
            self.start.min(self.end),
            (last + signatures.signature_at(last).ticks_per_beat()).min(limit),
        )
    }
}

impl PianoRoll {
    pub(super) fn timeline_action(
        &mut self,
        action: RulerAction,
        visible: (Ticks, Ticks),
        width: Pixels,
        cx: &mut Context<Self>,
    ) {
        let RulerAction::Seek(at) = action else {
            return self.apply_ruler_action(action, cx);
        };
        let Ok(editor) = &self.editor else {
            return;
        };
        let snapped =
            super::ruler_labels::tap_tick(editor.signatures(), at, visible, f32::from(width));
        if self
            .editor
            .as_mut()
            .is_ok_and(|editor| editor.clear_single_beat(at))
        {
            cx.notify();
        } else {
            self.seek_to(snapped, cx);
        }
    }

    pub(super) fn apply_ruler_action(&mut self, action: RulerAction, cx: &mut Context<Self>) {
        match action {
            RulerAction::Preview => cx.notify(),
            RulerAction::Seek(at) => self.seek_to(at, cx),
            RulerAction::Cycle(start, end) if start < end => {
                self.edit(|editor| editor.set_roll_loop(start, end), cx);
            }
            RulerAction::Cycle(_, _) => cx.notify(),
        }
    }

    fn seek_to(&mut self, at: Ticks, cx: &mut Context<Self>) {
        self.edit(
            |editor| {
                editor.seek(at);
                Ok(())
            },
            cx,
        );
        self.playhead = Some(at);
        self.count_in_beats = 0;
    }

    fn position_label(&self) -> String {
        self.editor.as_ref().map_or_else(
            |_| String::new(),
            |editor| {
                let at = self.playhead.unwrap_or_else(|| editor.initial_cue());
                format_position(at, editor.signatures())
            },
        )
    }

    fn input_clipped(&self) -> bool {
        #[cfg(target_os = "android")]
        {
            self.recording.meters.clipped
        }
        #[cfg(not(target_os = "android"))]
        {
            false
        }
    }

    pub(super) fn transport_readout(&self, cx: &Context<Self>) -> Stateful<Div> {
        let label = if self.count_in_beats > 0 {
            Key::MobileCountBeat
                .get(ui_language())
                .replace("{beat}", &self.count_in_beats.to_string())
        } else {
            self.position_label()
        };
        let clipped = self.input_clipped()
            || self
                .editor
                .as_ref()
                .is_ok_and(|editor| editor.output_clipped());
        button("transport-position", label)
            .relative()
            .when(clipped, |button| {
                button.child(
                    div()
                        .absolute()
                        .right(px(2.))
                        .top(px(2.))
                        .size(px(8.))
                        .rounded_full()
                        .bg(rgb(palette().danger)),
                )
            })
            .min_w(px(84.))
            .justify_center()
            .bg(rgb(toggle_color(
                self.transport_open || self.count_in_beats > 0,
            )))
            .on_click(cx.listener(|view, _, _, cx| {
                view.transport_open = !view.transport_open;
                cx.notify();
            }))
    }

    pub(super) fn transport_controls(&self, cx: &Context<Self>) -> Div {
        let Ok(editor) = &self.editor else {
            return div();
        };
        let count_in = editor.count_in_bars();
        let actions = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .child(
                button("transport-cycle", Key::MenuCycleTitle.get(ui_language()))
                    .bg(rgb(toggle_color(editor.cycle_enabled())))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.edit(
                            |editor| {
                                editor.toggle_cycle();
                                Ok(())
                            },
                            cx,
                        );
                    })),
            )
            .child(
                button(
                    "transport-click",
                    Key::CmdToggleMetronome.get(ui_language()),
                )
                .bg(rgb(toggle_color(editor.click_enabled())))
                .on_click(cx.listener(|view, _, _, cx| {
                    view.edit(
                        |editor| {
                            editor.toggle_click();
                            Ok(())
                        },
                        cx,
                    );
                })),
            )
            .child(
                button("transport-rewind", Key::MobileRewind.get(ui_language()))
                    .on_click(cx.listener(|view, _, _, cx| view.seek_to(Ticks::ZERO, cx))),
            );
        #[cfg(target_os = "android")]
        let actions = actions.child(
            button("transport-go", Key::CmdGoToPosition.get(ui_language()))
                .on_click(cx.listener(|view, _, _, cx| view.request_seek(cx))),
        );

        let panel = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .py(px(6.))
            .when(self.input_clipped() || editor.output_clipped(), |panel| {
                let lang = ui_language();
                panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_shrink_0()
                        .gap(px(4.))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.))
                                .child(Key::LintNameClipping.get(lang))
                                .child(super::mixer::clear_clips_button(
                                    "transport-clear-clips",
                                    cx,
                                )),
                        )
                        .children(
                            self.input_clipped()
                                .then(|| Key::MobileInputLevel.get(lang)),
                        )
                        .children(editor.master_clipped().then(|| Key::Master.get(lang)))
                        .children(
                            editor
                                .clipped_tracks()
                                .map(|(number, name)| format!("{number}   {name}")),
                        ),
                )
            })
            .child(super::timing::transport_timing(
                editor,
                self.playhead.unwrap_or_else(|| editor.initial_cue()),
                cx,
            ))
            .child(actions.child(grid_button("transport-grid", editor.project().grid, cx)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .gap(px(4.))
                    .child(Key::CountIn.get(ui_language()))
                    .children((0..=Session::MAX_COUNT_IN_BARS).map(|bars| {
                        let label = if bars == 0 {
                            Key::ValueOff.get(ui_language()).into()
                        } else {
                            auris_i18n::messages::count_in_label(ui_language(), bars)
                        };
                        button(("transport-count", bars as usize), label)
                            .bg(rgb(toggle_color(count_in == bars)))
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit(
                                    |editor| {
                                        editor.set_count_in_bars(bars);
                                        Ok(())
                                    },
                                    cx,
                                );
                            }))
                    })),
            );
        #[cfg(target_os = "android")]
        let panel = panel
            .children((self.panel != super::Panel::Recording).then(|| self.punch_controls(cx)));
        panel
    }

    #[cfg(target_os = "android")]
    pub(super) fn punch_toggle(&self, id: &'static str, cx: &Context<Self>) -> Stateful<Div> {
        let enabled = self
            .editor
            .as_ref()
            .is_ok_and(|editor| editor.session().punch_enabled());
        button(id, Key::MenuPunchTitle.get(ui_language()))
            .when(enabled, |b| b.text_color(rgb(0xffffff)))
            .bg(rgb(if enabled {
                super::arrangement::RECORD_COLOR
            } else {
                toggle_color(false)
            }))
            .on_click(cx.listener(move |view, _, _, cx| {
                view.edit(
                    |editor| editor.edit_punch(|session| session.set_punch_enabled(!enabled)),
                    cx,
                );
            }))
    }

    #[cfg(target_os = "android")]
    pub(super) fn punch_controls(&self, cx: &Context<Self>) -> Div {
        let Ok(editor) = &self.editor else {
            return div();
        };
        let session = editor.session();
        let here = self.playhead.unwrap_or_else(|| editor.initial_cue());
        let language = ui_language();
        let actions = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child(self.punch_toggle("punch-toggle", cx));
        if !session.punch_enabled() {
            return actions;
        }
        let range = session.punch_region().map(|(start, end)| {
            format!(
                "{} – {}",
                format_position(start, editor.signatures()),
                format_position(end, editor.signatures())
            )
        });
        actions
            .children(range.map(|label| div().text_sm().child(label)))
            .child(
                button("punch-start", Key::MenuPunchStartHere.get(language)).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.edit(|editor| editor.edit_punch(|s| s.set_punch_start(here)), cx);
                    },
                )),
            )
            .child(
                button("punch-end", Key::MenuPunchEndHere.get(language)).on_click(cx.listener(
                    move |view, _, _, cx| {
                        view.edit(|editor| editor.edit_punch(|s| s.set_punch_end(here)), cx);
                    },
                )),
            )
            .children(editor.loop_region().map(|_| {
                button("punch-from-cycle", Key::MenuPunchFromCycle.get(language)).on_click(
                    cx.listener(|view, _, _, cx| {
                        view.edit(|editor| editor.edit_punch(Session::punch_from_cycle), cx);
                    }),
                )
            }))
            .child(
                button("punch-clear", Key::MenuClearPunch.get(language)).on_click(cx.listener(
                    |view, _, _, cx| {
                        view.edit(|editor| editor.edit_punch(Session::clear_punch), cx);
                    },
                )),
            )
    }

    #[cfg(target_os = "android")]
    fn request_seek(&mut self, cx: &mut Context<Self>) {
        use super::transport_position::parse_position;

        self.request_text(
            Key::SetPositionTitle,
            &self.position_label(),
            |view, value, cx| {
                if let Ok(editor) = &view.editor {
                    if let Some(at) = parse_position(value, editor.signatures()) {
                        view.seek_to(at, cx);
                    } else {
                        view.message = Some(Key::MobileSeekExample.get(ui_language()).into());
                        cx.notify();
                    }
                }
            },
            cx,
        );
    }
}

fn toggle_color(active: bool) -> u32 {
    if active {
        palette().selected
    } else {
        palette().raised
    }
}
