//! Track, canvas, and comment commands for the touch mixer graph.

use crate::gpui_roll::ui_language;
use auris_i18n::{Key, messages};
use auris_session::{mixer_graph::MixerNode, prelude::*};
use gpui_flow::FlowPoint;

use crate::gpui::{Context, Div, SharedString, Stateful, div, prelude::*, px, rgb};

use super::{Panel, PianoRoll, button, mixer_note_ui::note_text, shared::NewMixerTrack};

#[derive(Clone, Copy)]
pub(super) enum GraphMenu {
    Node(MixerNode),
    Canvas(Option<FlowPoint>),
    Comment(MixerNode, CommentId),
    AudioDisplay(TrackId),
}

#[derive(Clone, Copy)]
enum TrackAction {
    Analyze,
    AnalyzeDrums,
    Duplicate,
    AddLayer,
    DetachLayer,
    Rename,
    Convert,
    Delete,
    Mute(bool),
    Solo(bool),
    Effect,
    RecordInput,
    AudioDisplay,
    Routing,
    Automate(ParamTarget),
    ClearAutomation(ParamTarget),
    Freeze,
    Color,
    ColorByTimbre,
}

impl TrackAction {
    fn label(self) -> Key {
        match self {
            Self::Analyze => Key::MenuAnalyzeChords,
            Self::AnalyzeDrums => Key::MenuAnalyzeDrums,
            Self::Duplicate => Key::MenuDuplicateTrack,
            Self::AddLayer => Key::MenuAddLayer,
            Self::DetachLayer => Key::MenuDetachLayer,
            Self::Rename => Key::MenuRename,
            Self::Convert => Key::MenuConvertTrackToAudio,
            Self::Delete => Key::CmdDeleteTrack,
            Self::Mute(_) => Key::Mute,
            Self::Solo(_) => Key::Solo,
            Self::Effect => Key::MenuAddEffect,
            Self::RecordInput => Key::MenuRecordInput,
            Self::AudioDisplay => Key::MenuAudioDisplay,
            Self::Routing => Key::MenuRouteTo,
            Self::Automate(ParamTarget::TrackPan(_)) => Key::MenuAutomatePan,
            Self::Automate(_) => Key::MenuAutomateVolume,
            Self::ClearAutomation(_) => Key::MenuClearAutomation,
            Self::Freeze => Key::MenuFreezeTrack,
            Self::Color => Key::MenuTrackColor,
            Self::ColorByTimbre => Key::MenuTrackColorByTimbre,
        }
    }

    fn checked(self) -> bool {
        matches!(self, Self::Mute(true) | Self::Solo(true))
    }
}

fn panel(title: impl Into<SharedString>, body: Div, cx: &Context<PianoRoll>) -> Stateful<Div> {
    div()
        .id("signal-menu")
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(px(5.))
        .p(px(6.))
        .bg(rgb(0x202733))
        .child(
            div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().truncate().child(title.into()))
                .child(
                    button("signal-close-menu", Key::Close.get(ui_language()))
                        .on_click(cx.listener(|view, _, _, cx| view.dismiss_signal_menu(cx))),
                ),
        )
        .child(
            body.id("signal-menu-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(5.)),
        )
}

impl PianoRoll {
    pub(super) fn open_signal_menu(&mut self, menu: GraphMenu, cx: &mut Context<Self>) {
        if self.panel == Panel::SignalFlow
            && let Some(flow) = self.signal_flow.as_mut()
        {
            flow.menu = Some(menu);
            self.message = None;
            cx.notify();
        }
    }

    fn dismiss_signal_menu(&mut self, cx: &mut Context<Self>) {
        if let Some(flow) = self.signal_flow.as_mut() {
            flow.close_menu();
        }
        cx.notify();
    }

    pub(super) fn render_signal_menu(&self, menu: GraphMenu, cx: &Context<Self>) -> Stateful<Div> {
        let Ok(editor) = &self.editor else {
            return panel(Key::MixerGraph.get(ui_language()), div(), cx);
        };
        let session = editor.session();
        match menu {
            GraphMenu::AudioDisplay(track) => panel(
                Key::MenuAudioDisplay.get(ui_language()),
                div().children(self.audio_display_choices(track, cx).into_iter().flatten()),
                cx,
            ),
            GraphMenu::Canvas(at) => panel(
                Key::MixerGraph.get(ui_language()),
                div().children(new_tracks(at, cx)).child(
                    button("signal-menu-arrange", Key::MixerLayout.get(ui_language()))
                        .flex_shrink_0()
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.dismiss_signal_menu(cx);
                            view.arrange_signal_flow(cx);
                        })),
                ),
                cx,
            ),
            GraphMenu::Node(node) => {
                let track = node.0.and_then(|id| session.project().track(id));
                let title =
                    track.map_or(Key::Master.get(ui_language()), |track| track.name.as_str());
                let mut menu = div();
                if let Some(track) = track {
                    menu = menu.children(self.signal_track_rows(session, track, cx));
                } else {
                    menu = menu.child(
                        button(
                            "signal-menu-master-effect",
                            Key::MenuAddEffect.get(ui_language()),
                        )
                        .flex_shrink_0()
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.dismiss_signal_menu(cx);
                            view.open_signal_flow_strip(
                                MixerNode::MASTER,
                                Panel::EffectCatalog,
                                cx,
                            );
                        })),
                    );
                }
                let menu = menu
                    .child(
                        button("signal-add-comment", Key::MenuAddComment.get(ui_language()))
                            .flex_shrink_0()
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.edit_signal_comment(node, None, cx)
                            })),
                    )
                    .children(
                        session
                            .comments(CommentHost::Mixer(node))
                            .iter()
                            .map(|comment| {
                                let id = comment.id;
                                button(("signal-menu-comment", id.0), "")
                                    .flex_shrink_0()
                                    .child(
                                        div().min_w_0().truncate().child(note_text(&comment.text)),
                                    )
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.open_signal_menu(GraphMenu::Comment(node, id), cx);
                                    }))
                            }),
                    )
                    .children(track.is_some().then(|| {
                        div()
                            .flex()
                            .flex_shrink_0()
                            .flex_col()
                            .gap(px(5.))
                            .children(new_tracks(None, cx))
                    }));
                panel(title.to_owned(), menu, cx)
            }
            GraphMenu::Comment(node, id) => {
                let Some(comment) = session.comment(CommentHost::Mixer(node), id) else {
                    return panel(Key::MenuComment.get(ui_language()), div(), cx);
                };
                let menu = div()
                    .child(
                        div()
                            .min_w_0()
                            .flex_shrink_0()
                            .whitespace_normal()
                            .child(comment.text.clone()),
                    )
                    .child(
                        button(
                            "signal-edit-comment",
                            Key::MenuEditComment.get(ui_language()),
                        )
                        .flex_shrink_0()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.edit_signal_comment(node, Some(id), cx)
                        })),
                    )
                    .child(
                        button(
                            "signal-remove-comment",
                            Key::MenuRemoveComment.get(ui_language()),
                        )
                        .flex_shrink_0()
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.dismiss_signal_menu(cx);
                            view.edit(
                                |editor| {
                                    editor
                                        .mixer_session()
                                        .remove_comment(CommentHost::Mixer(node), id)?;
                                    Ok(())
                                },
                                cx,
                            );
                        })),
                    );
                panel(Key::MenuComment.get(ui_language()), menu, cx)
            }
        }
    }

    fn signal_track_rows(
        &self,
        session: &Session,
        track: &Track,
        cx: &Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let id = track.id;
        let gain = ParamTarget::TrackGain(id);
        let pan = ParamTarget::TrackPan(id);
        let active = self.arrangement.automation.opened_target(id);
        let (can_colour_by_timbre, timbre_colour) = self.timbre_colour_choice(session, id);
        let actions = [
            (track.kind.holds_notes() && !track.kind.is_drum()).then_some(TrackAction::Analyze),
            Some(TrackAction::Duplicate),
            track
                .kind
                .can_be_followed()
                .then_some(TrackAction::AddLayer),
            track
                .kind
                .layer()
                .is_some()
                .then_some(TrackAction::DetachLayer),
            Some(TrackAction::Rename),
            (track.kind.holds_notes()
                && track.end_tick(&session.project().tempo_map, session.project().sample_rate)
                    > Ticks::ZERO)
                .then_some(TrackAction::Convert),
            (session.project().tracks.len() > 1).then_some(TrackAction::Delete),
            Some(TrackAction::Mute(track.mixer.mute)),
            Some(TrackAction::Solo(track.mixer.solo)),
            Some(TrackAction::Effect),
            track
                .kind
                .as_audio()
                .is_some()
                .then_some(TrackAction::RecordInput),
            Some(TrackAction::AudioDisplay),
            track.kind.is_drum().then_some(TrackAction::AnalyzeDrums),
            Some(TrackAction::Routing),
            Some(TrackAction::Automate(gain)),
            Some(TrackAction::Automate(pan)),
            active
                .filter(|target| session.is_automated(*target))
                .map(TrackAction::ClearAutomation),
            track
                .kind
                .as_instrument()
                .is_some_and(|inner| inner.clips.iter().any(|clip| clip.is_generated()))
                .then_some(TrackAction::Freeze),
            Some(TrackAction::Color),
            can_colour_by_timbre.then_some(TrackAction::ColorByTimbre),
        ];
        actions
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(index, action)| {
                let swatch = match action {
                    TrackAction::ColorByTimbre => timbre_colour,
                    _ => None,
                };
                let selected = action.checked()
                    || swatch == Some(track.color)
                    || matches!(action, TrackAction::Automate(target) if active == Some(target));
                button(
                    ("signal-track-action", index),
                    action.label().get(ui_language()),
                )
                .flex_shrink_0()
                .when(selected, |row| row.bg(rgb(0x26635f)))
                .when_some(swatch, |row, colour| {
                    row.justify_between()
                        .child(crate::gpui_roll::colour_swatch::colour_swatch(
                            rgb(colour.0).into(),
                        ))
                })
                .on_click(
                    cx.listener(move |view, _, _, cx| view.signal_track_action(id, action, cx)),
                )
            })
            .collect()
    }

    fn signal_track_action(&mut self, track: TrackId, action: TrackAction, cx: &mut Context<Self>) {
        self.dismiss_signal_menu(cx);
        let Some((index, name)) = self.editor.as_ref().ok().and_then(|editor| {
            let project = editor.project();
            Some((
                project.track_index(track)?,
                project.track(track)?.name.clone(),
            ))
        }) else {
            return;
        };
        let node = MixerNode(Some(track));
        match action {
            TrackAction::Rename => {
                self.request_editor_text(
                    Key::MenuRenameTrack.get(ui_language()),
                    &name,
                    move |editor, value| editor.rename_track(track, value),
                    cx,
                );
            }
            TrackAction::Convert => self.convert_signal_track(track, cx),
            TrackAction::Effect => self.open_signal_flow_strip(node, Panel::EffectCatalog, cx),
            TrackAction::Routing => self.open_signal_flow_strip(node, Panel::Routing, cx),
            TrackAction::Color => self.open_signal_flow_strip(node, Panel::TrackColor, cx),
            TrackAction::ColorByTimbre => {
                let has_colour = self.editor.as_ref().ok().is_some_and(|editor| {
                    self.timbre_colour_choice(editor.session(), track)
                        .1
                        .is_some()
                });
                if !has_colour {
                    self.open_signal_flow_strip(node, Panel::TrackColor, cx);
                }
                self.colour_by_timbre(Some(track), cx);
            }
            TrackAction::AudioDisplay => self.open_signal_menu(GraphMenu::AudioDisplay(track), cx),
            TrackAction::RecordInput => {
                self.open_signal_flow_strip(node, Panel::Recording, cx);
                self.show_recording(cx);
            }
            TrackAction::Analyze => {
                self.open_signal_flow_strip(node, Panel::Analysis, cx);
                self.analyze_written_chords(true, cx);
            }
            TrackAction::AnalyzeDrums => {
                self.open_signal_flow_strip(node, Panel::Analysis, cx);
                self.begin_drum_analysis(track, cx);
            }
            TrackAction::Automate(target) => {
                self.open_signal_flow_strip(node, Panel::Arrangement, cx);
                self.show_automation_lane(target, cx);
            }
            _ => {
                self.edit(
                    |editor| {
                        let session = editor.mixer_session();
                        match action {
                            TrackAction::Duplicate => {
                                let duplicate = session.duplicate_track(track)?;
                                let index = session
                                    .project()
                                    .track_index(duplicate)
                                    .ok_or("The duplicate track is missing")?;
                                editor.select(index as i32)?;
                            }
                            TrackAction::AddLayer => {
                                let layer = session.add_default_layer_track(
                                    track,
                                    messages::layer_track_name(ui_language(), &name),
                                )?;
                                let index = session
                                    .project()
                                    .track_index(layer)
                                    .ok_or("The layer is missing")?;
                                editor.select(index as i32)?;
                            }
                            TrackAction::DetachLayer => session.detach_layer(track)?,
                            TrackAction::Delete => {
                                editor.select(index as i32)?;
                                editor.remove_track()?;
                            }
                            TrackAction::Mute(value) => session.set_track_mute(track, !value)?,
                            TrackAction::Solo(value) => session.set_track_solo(track, !value)?,
                            TrackAction::ClearAutomation(target) => {
                                session.clear_automation(target);
                            }
                            TrackAction::Freeze => {
                                session.freeze_track(track)?;
                            }
                            _ => unreachable!("view commands are handled outside the session edit"),
                        }
                        Ok(())
                    },
                    cx,
                );
            }
        }
    }

    pub(super) fn edit_signal_comment(
        &mut self,
        node: MixerNode,
        id: Option<CommentId>,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_signal_menu(cx);
        self.edit_pin(CommentHost::Mixer(node), id, Ticks::ZERO, cx);
    }

    pub(in crate::gpui_roll) fn arrangement_comments(&self, cx: &Context<Self>) -> Div {
        let Ok(editor) = &self.editor else {
            return div();
        };
        let session = editor.session();
        let cursor = editor.playhead();
        let mut list = div().flex().flex_col().gap(px(6.)).flex_shrink_0();
        let track = editor.track();
        let mut hosts = vec![(
            CommentHost::Track(track),
            Ticks::ZERO,
            cursor,
            format!("Track #{}", track.0),
        )];
        if let Some(id) = editor.roll_clip()
            && let Some((_, clip)) = editor.project().midi_clip(id)
        {
            let local = if cursor >= clip.start && cursor <= clip.start + clip.length {
                cursor - clip.start
            } else {
                Ticks::ZERO
            };
            hosts.push((
                CommentHost::Clip(id),
                clip.start,
                local,
                format!("Clip #{}", id.0),
            ));
        }
        let position = |at| {
            let (bar, beat, tick) = editor.project().signatures.bar_beat_at(at);
            format!("{bar}:{beat}.{tick:03}")
        };
        for (host, origin, at, label) in hosts {
            let kind = if matches!(host, CommentHost::Clip(_)) {
                "clip-pin"
            } else {
                "track-pin"
            };
            list = list.child(
                button(
                    kind,
                    format!(
                        "{} · {label} · {}",
                        Key::MenuAddComment.get(ui_language()),
                        position(origin + at)
                    ),
                )
                .on_click(cx.listener(move |view, _, _, cx| view.edit_pin(host, None, at, cx))),
            );
            for note in session.comments(host) {
                let id = note.id;
                let pitch = note
                    .pitch
                    .map(|p| format!(" · {}", midi_name(i32::from(p))))
                    .unwrap_or_default();
                list = list.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.))
                        .child(format!(
                            "{}{} · #{}",
                            position(origin + note.at),
                            pitch,
                            id.0
                        ))
                        .child(super::mixer_note_ui::mixer_note(
                            &note.text,
                            1.,
                            rgb(0x61c5bc).into(),
                            rgb(0x263649).into(),
                            rgb(0xe7eef6).into(),
                        ))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(6.))
                                .child(
                                    button(
                                        SharedString::from(format!(
                                            "edit-{}",
                                            super::mixer_note_ui::tag_selector(host, id)
                                        )),
                                        Key::MenuEditComment.get(ui_language()),
                                    )
                                    .on_click(cx.listener(
                                        move |view, _, _, cx| view.edit_pin(host, Some(id), at, cx),
                                    )),
                                )
                                .child(
                                    button(
                                        SharedString::from(format!(
                                            "remove-{}",
                                            super::mixer_note_ui::tag_selector(host, id)
                                        )),
                                        Key::MenuRemoveComment.get(ui_language()),
                                    )
                                    .on_click(cx.listener(
                                        move |view, _, _, cx| {
                                            view.edit(
                                                |editor| {
                                                    editor
                                                        .mixer_session()
                                                        .remove_comment(host, id)?;
                                                    Ok(())
                                                },
                                                cx,
                                            )
                                        },
                                    )),
                                ),
                        ),
                );
            }
        }
        list
    }

    fn edit_pin(
        &mut self,
        host: CommentHost,
        id: Option<CommentId>,
        at: Ticks,
        cx: &mut Context<Self>,
    ) {
        self.prompt_pin(host, id, at, None, cx);
    }

    pub(in crate::gpui_roll) fn prompt_pin(
        &mut self,
        host: CommentHost,
        id: Option<CommentId>,
        at: Ticks,
        pitch: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        let Ok(editor) = &self.editor else { return };
        let revision = editor.session().revision();
        let document = editor.document().to_owned();
        let initial = if let Some(id) = id {
            let Some(comment) = self
                .editor
                .as_ref()
                .ok()
                .and_then(|editor| editor.session().comment(host, id))
            else {
                return;
            };
            comment.text.clone()
        } else {
            String::new()
        };
        let state = if matches!(host, CommentHost::Mixer(_)) {
            let Some(flow) = &self.signal_flow else {
                return;
            };
            Some(flow.state.clone())
        } else {
            None
        };
        self.request_text_with_mode(
            Key::CommentTitle.get(ui_language()),
            &initial,
            true,
            move |view, text, cx| {
                if state.as_ref().is_some_and(|expected| {
                    !view
                        .signal_flow
                        .as_ref()
                        .is_some_and(|flow| &flow.state == expected)
                }) {
                    return;
                }
                if !view.editor.as_ref().is_ok_and(|live| {
                    live.document() == document && live.session().revision() == revision
                }) {
                    view.message = Some(Key::BackgroundCommandChanged.get(ui_language()).into());
                    cx.notify();
                    return;
                }
                view.edit(
                    |editor| {
                        let session = editor.mixer_session();
                        if let Some(id) = id {
                            session.set_comment_text(host, id, text)?;
                        } else {
                            session.add_comment(host, at, pitch, text)?;
                        }
                        Ok(())
                    },
                    cx,
                );
            },
            cx,
        );
    }

    fn add_signal_track(
        &mut self,
        kind: NewMixerTrack,
        at: Option<FlowPoint>,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_signal_menu(cx);
        self.edit_drum_source(
            |editor| {
                let session = editor.mixer_session();
                let count = session.project().tracks.len() + 1;
                let id = match kind {
                    NewMixerTrack::Instrument => session.add_default_instrument_track(
                        messages::new_track_name(ui_language(), count),
                    )?,
                    NewMixerTrack::Drum => session.add_default_drum_track(
                        messages::new_drum_track_name(ui_language(), count),
                    )?,
                    NewMixerTrack::Singer => session
                        .add_singer_track(messages::new_singer_track_name(ui_language(), count)),
                    NewMixerTrack::Audio => session
                        .add_audio_track(messages::new_audio_track_name(ui_language(), count)),
                    NewMixerTrack::Bus => {
                        session.add_bus_track(messages::new_bus_name(ui_language(), count))
                    }
                };
                if let Some(at) = at {
                    let mut view = session.project().mixer_graph_view.clone();
                    view.nodes.insert(
                        MixerNode(Some(id)).key(),
                        MixerNodePosition { x: at.x, y: at.y },
                    );
                    session.set_mixer_graph_view(view);
                }
                let index = session
                    .project()
                    .track_index(id)
                    .ok_or("The new track is missing")?;
                editor.select(index as i32)
            },
            cx,
        );
    }
}

fn new_tracks(
    at: Option<FlowPoint>,
    cx: &Context<PianoRoll>,
) -> impl Iterator<Item = Stateful<Div>> {
    NewMixerTrack::CHOICES
        .into_iter()
        .enumerate()
        .map(move |(index, kind)| {
            button(("signal-new-track", index), kind.label().get(ui_language()))
                .flex_shrink_0()
                .on_click(cx.listener(move |view, _, _, cx| view.add_signal_track(kind, at, cx)))
        })
}
