use super::*;
use crate::gpui_roll::palette;
use crate::{
    agent_midi::{Action, Draft, STEP},
    gpui::Div,
};
use auris_session::midi_reference::MidiReference;

impl PianoRoll {
    pub(super) fn begin_melody(&mut self, file: Option<StagedAttachment>, cx: &mut Context<Self>) {
        if !self.agent.can_compose() || self.agent.busy {
            return;
        }
        let Some(active) = &self.agent.history.active else {
            return;
        };
        let conversation = active.info.id.clone();
        self.close_agent_file_preview();
        self.agent.status = None;
        if let Some(file) = file {
            self.agent.midi_pending = true;
            cx.spawn(async move |view, cx| {
                let path = file.path.clone();
                let result = cx
                    .background_executor()
                    .spawn(async move { MidiReference::read(&file.path) })
                    .await;
                let _ = view.update(cx, |view, cx| {
                    let panel = &mut view.agent;
                    panel.midi_pending = false;
                    if panel
                        .history
                        .active
                        .as_ref()
                        .is_some_and(|a| a.info.id == conversation)
                        && panel.draft_attachments().iter().any(|f| f.path == path)
                    {
                        match result {
                            Ok(score) => {
                                panel.midi = Some(Draft::new(score, conversation, Some(path)))
                            }
                            Err(error) => panel.status = Some(error),
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        } else if let Ok(editor) = &self.editor {
            let project = editor.project();
            let score = MidiReference::new(
                Key::AgentMidiMelody.get(ui_language()).to_owned(),
                project.tempo_map.clone(),
                project.signatures.clone(),
            );
            self.agent.midi = Some(Draft::new(score, conversation, None));
        }
        cx.notify();
    }

    fn toggle_melody_preview(&mut self, cx: &mut Context<Self>) {
        if self.agent.midi_render.is_some() || self.reference_audio().is_some() {
            self.stop_reference_audio();
            cx.notify();
            return;
        }
        let Some(draft) = &self.agent.midi else {
            return;
        };
        let Ok(editor) = &self.editor else { return };
        if editor.session().is_playing() || editor.session().is_recording() {
            return;
        }
        let rate = editor.session().sample_rate();
        let from = auris_session::prelude::Ticks(draft.start);
        let mut score = MidiReference::new(
            String::new(),
            draft.score.tempo_map.clone(),
            draft.score.signatures.clone(),
        );
        score.source_origin_ticks = draft.score.source_origin_ticks;
        score.tracks[0] = draft.score.tracks[draft.track].clone();
        self.agent.status = None;
        self.agent.midi_render = Some(cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    score
                        .audition_part(0, from, rate)
                        .map(std::sync::Arc::new)
                        .map_err(|e| e.to_string())
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                view.agent.midi_render = None;
                if view.agent.midi.is_some()
                    && view
                        .editor
                        .as_ref()
                        .is_ok_and(|e| !e.session().is_playing() && !e.session().is_recording())
                {
                    match result {
                        Ok(audio) => {
                            view.toggle_reference_audio(audio, Default::default(), cx);
                        }
                        Err(error) => view.agent.status = Some(error),
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn finish_melody(&mut self, cx: &mut Context<Self>) {
        self.stop_reference_audio();
        let Some(draft) = self.agent.midi.take() else {
            return;
        };
        self.agent.midi_pending = true;
        cx.spawn(async move |view, cx| {
            let (draft, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = StagedAttachment::melody(&draft.score);
                    (draft, result)
                })
                .await;
            let _ = view.update(cx, |view, cx| {
                let panel = &mut view.agent;
                panel.midi_pending = false;
                if panel
                    .history
                    .active
                    .as_ref()
                    .is_some_and(|a| a.info.id == draft.conversation && !a.info.archived)
                {
                    let result = result.and_then(|file| {
                        if let Some(path) = &draft.replacing {
                            let original = panel
                                .attachments
                                .get_mut(&draft.conversation)
                                .and_then(|files| files.iter_mut().find(|f| f.path == *path))
                                .ok_or_else(|| {
                                    Key::AgentMusicUnavailable.get(ui_language()).to_owned()
                                })?;
                            *original = file;
                            Ok(())
                        } else {
                            panel.add_music_attachment(file)
                        }
                    });
                    panel.status = result.err();
                    if panel.status.is_some() {
                        panel.midi = Some(draft);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn melody_editor(&self, d: &Draft, cx: &Context<Self>) -> Div {
        use Action::*;
        let lang = ui_language();
        let act = |action| {
            cx.listener(move |view, _, _, cx| {
                view.stop_reference_audio();
                if let Some(draft) = &mut view.agent.midi {
                    draft.apply(action);
                }
                cx.notify();
            })
        };
        let row = || div().flex().flex_wrap().items_center().gap(px(4.));
        let grid = self.reference_grid(d, cx);
        let previewing = self.agent.midi_render.is_some() || self.reference_audio().is_some();
        let can_preview = d.notes().iter().any(|n| n.start.0 >= d.start)
            && self
                .editor
                .as_ref()
                .is_ok_and(|e| !e.session().is_recording() && !e.session().is_playing());
        let mut body = div()
            .id("melody-editor")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(Key::AgentMidiHint.get(lang))
            .child(
                row()
                    .child(
                        button("record-melody", Key::AgentMidiRecord.get(lang)).on_click(
                            cx.listener(|view, _, _, cx| view.start_reference_take(false, cx)),
                        ),
                    )
                    .child(
                        button("voice-melody", Key::AgentMidiVoice.get(lang))
                            .on_click(cx.listener(|view, _, _, cx| view.request_melody_voice(cx))),
                    ),
            )
            .child(
                row()
                    .child(button("part-back", "‹").on_click(act(Part(-1))))
                    .child(format!(
                        "{}/{} {}",
                        d.track + 1,
                        d.score.tracks.len(),
                        d.score.tracks[d.track].name
                    ))
                    .child(button("part-next", "›").on_click(act(Part(1)))),
            )
            .child(
                row()
                    .child(button("oct-down", "−12").on_click(act(Octave(-1))))
                    .child(button("oct-up", "+12").on_click(act(Octave(1))))
                    .child(button("page-back", "◀").on_click(act(Page(-1))))
                    .child(format!(
                        "{} {}–{}",
                        Key::AgentMidiBeats.get(lang),
                        d.start / (STEP * 4) + 1,
                        (d.start + d.span - 1) / (STEP * 4) + 1
                    ))
                    .child(button("page-next", "▶").on_click(act(Page(1)))),
            )
            .child(
                row()
                    .child(
                        button("melody-select", Key::AgentSelectNotes.get(lang))
                            .bg(rgb(if d.selecting {
                                palette().selected
                            } else {
                                palette().raised
                            }))
                            .on_click(cx.listener(|view, _, _, cx| {
                                if let Some(d) = &mut view.agent.midi {
                                    d.drag = None;
                                    d.selecting = !d.selecting;
                                    d.velocity = false;
                                    d.pasting = false;
                                }
                                cx.notify();
                            })),
                    )
                    .when(d.selecting, |row| {
                        row.child(
                            button("melody-all", Key::MenuSelectAllNotes.get(lang))
                                .on_click(act(SelectAll)),
                        )
                    })
                    .when(!d.clipboard.is_empty(), |row| {
                        row.child(
                            button(
                                "melody-paste",
                                if d.pasting {
                                    Key::MobileCancelPaste
                                } else {
                                    Key::MenuPaste
                                }
                                .get(lang),
                            )
                            .on_click(act(TogglePaste)),
                        )
                    })
                    .children(d.pasting.then(|| Key::MobilePasteHint.get(lang))),
            )
            .child(grid);
        if let Some(n) = d.current() {
            body = body
                .child(
                    row()
                        .child(button("melody-copy", Key::MenuCopy.get(lang)).on_click(act(Copy)))
                        .child(button("melody-cut", Key::MenuCut.get(lang)).on_click(act(Cut)))
                        .children((!d.group.is_empty()).then(|| format!("× {}", d.group.len()))),
                )
                .child(format!(
                    "{} · {} {:.2} · {} {:.2} · {}",
                    midi_name(n.pitch.into()),
                    Key::AgentMidiBeats.get(lang),
                    1. + n.start.0 as f64 / (STEP * 4) as f64,
                    Key::AgentMidiLength.get(lang),
                    n.length.0 as f64 / (STEP * 4) as f64,
                    n.lyric
                ))
                .child(
                    row()
                        .children(
                            [
                                (Key::AgentMidiPitchDown, Pitch(-1)),
                                (Key::AgentMidiPitchUp, Pitch(1)),
                                (Key::AgentMidiEarlier, Move(-1)),
                                (Key::AgentMidiLater, Move(1)),
                                (Key::AgentMidiShorter, Length(-1)),
                                (Key::AgentMidiLonger, Length(1)),
                                (Key::AgentMidiDelete, Delete),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (key, action))| {
                                button(("melody-edit", i), key.get(lang)).on_click(act(action))
                            }),
                        )
                        .when(d.group.is_empty(), |row| {
                            row.child(
                                button("melody-lyric", Key::AgentMidiLyric.get(lang)).on_click(
                                    cx.listener(|view, _, _, cx| {
                                        view.stop_reference_audio();
                                        view.agent_input(Input::MidiLyric, cx)
                                    }),
                                ),
                            )
                        }),
                );
        }
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap(px(6.))
            .child(body)
            .children(self.agent.status_text())
            .child(
                row()
                    .child(
                        button("melody-cancel", Key::Cancel.get(lang)).on_click(cx.listener(
                            |view, _, _, cx| {
                                view.stop_reference_audio();
                                view.agent.midi = None;
                                view.agent.status = None;
                                cx.notify();
                            },
                        )),
                    )
                    .when(previewing || can_preview, |row| {
                        row.child(
                            button(
                                "melody-preview",
                                if previewing {
                                    Key::AgentMidiStop
                                } else {
                                    Key::PreviewPlay
                                }
                                .get(lang),
                            )
                            .on_click(cx.listener(|view, _, _, cx| view.toggle_melody_preview(cx))),
                        )
                    })
                    .child(button("melody-undo", Key::CmdUndo.get(lang)).on_click(act(Undo)))
                    .when(d.score.tracks.iter().any(|t| !t.notes.is_empty()), |row| {
                        row.child(
                            button("melody-save", Key::AgentMidiApply.get(lang))
                                .on_click(cx.listener(|view, _, _, cx| view.finish_melody(cx))),
                        )
                    }),
            )
    }
}
