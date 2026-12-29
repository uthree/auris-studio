//! Edit the local Workshop history without opening a conversation.
use super::*;
use auris_session::workshop::{self as store, Preferences, Selection};

#[derive(Default)]
pub(super) struct Personalization {
    data: Option<Preferences>,
    pub(super) error: Option<String>,
    deleting: Option<Deletion>,
    saved: bool,
}

enum Deletion {
    All,
    One(Selection),
}

impl PianoRoll {
    pub(in super::super) fn load_personalization(&mut self, cx: &mut Context<Self>) {
        self.preference_operation(false, store::load_preferences, cx);
    }

    pub(in super::super) fn leave_personalization(&mut self) -> bool {
        let state = &mut self.workshop;
        if state.updating_preferences || state.personalization.deleting.take().is_some() {
            return false;
        }
        if state.correction.take().is_some() {
            state.personalization.error = None;
            return false;
        }
        state.personalization = Default::default();
        true
    }

    // Settings must not restore a Workshop thread or start a provider just to read local choices.
    pub(super) fn preference_operation(
        &mut self,
        save: bool,
        operation: impl FnOnce() -> Result<Preferences, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.workshop;
        if state.updating_preferences || state.open {
            return;
        }
        state.updating_preferences = true;
        state.personalization.error = None;
        state.personalization.saved = false;
        cx.notify();
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { operation() })
                .await;
            let _ = view.update(cx, |v, cx| {
                let state = &mut v.workshop;
                state.updating_preferences = false;
                match result {
                    Ok(data) => {
                        state.personalization.data = Some(data);
                        state.personalization.saved = save;
                        state.correction = None;
                        if save && let Some(worker) = &state.worker {
                            worker.send(Command::ReloadPreferences);
                        }
                    }
                    Err(error) => state.personalization.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in super::super) fn personalization_body(&self, cx: &Context<Self>) -> Div {
        let state = &self.workshop;
        let page = &state.personalization;
        let mut body = div()
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .max_w(px(640.))
            .gap(px(10.))
            .child(t(Key::PreferenceHelp))
            .children(
                page.error
                    .clone()
                    .map(|message| div().text_color(rgb(palette().danger)).child(message)),
            );
        if state.updating_preferences {
            return body.child(t(if page.data.is_some() {
                Key::PreferenceSaving
            } else {
                Key::PreferenceLoading
            }));
        }
        if let Some(edit) = &state.correction {
            return body.child(self.correction_form(edit, cx));
        }
        if let Some(deletion) = &page.deleting {
            let (title, detail) = super::super::preference_form::deletion_prompt(
                match deletion {
                    Deletion::One(choice) => Some(choice),
                    Deletion::All => None,
                },
                ui_language(),
            );
            return body
                .child(title)
                .child(detail)
                .child(super::super::preference_form::actions(
                    px(6.),
                    button("cancel-preference-delete", t(Key::Cancel))
                        .min_h(px(44.))
                        .on_click(cx.listener(|v, _, _, cx| {
                            v.workshop.personalization.deleting = None;
                            cx.notify();
                        })),
                    button("confirm-preference-delete", t(Key::MenuDelete))
                        .min_h(px(44.))
                        .bg(rgb(palette().danger_soft()))
                        .on_click(cx.listener(|v, _, _, cx| {
                            let Some(target) = v.workshop.personalization.deleting.take() else {
                                return;
                            };
                            v.preference_operation(
                                true,
                                move || match target {
                                    Deletion::One(original) => {
                                        store::revise_preference(&original, None)
                                    }
                                    Deletion::All => store::forget_preferences(),
                                },
                                cx,
                            );
                        })),
                ));
        }
        body = body
            .child(
                button("preferences-refresh", t(Key::PreferenceRefresh))
                    .min_h(px(44.))
                    .on_click(cx.listener(|v, _, _, cx| v.load_personalization(cx))),
            )
            .children(page.saved.then(|| t(Key::PreferenceSaved)));
        let Some(data) = &page.data else { return body };
        let enabled = data.enabled;
        body = body.child(
            button(
                "preferences-enabled",
                format!(
                    "{} {}",
                    if enabled { "[x]" } else { "[ ]" },
                    t(Key::WorkshopMemory)
                ),
            )
            .h_auto()
            .min_h(px(44.))
            .on_click(cx.listener(move |v, _, _, cx| {
                v.preference_operation(
                    true,
                    move || store::update_preferences(|p| p.enabled = !enabled),
                    cx,
                );
            })),
        );
        if data.selections.is_empty() && data.digest.is_empty() {
            return body.child(t(Key::PreferenceEmpty));
        }
        body.children((!data.digest.is_empty()).then(|| t(Key::PreferenceDigestHelp)))
            .child(self.preference_list(data, true, true, cx))
            .child(
                button("preferences-reset", t(Key::WorkshopForget))
                    .min_h(px(44.))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.workshop.personalization.deleting = Some(Deletion::All);
                        cx.notify();
                    })),
            )
    }

    pub(super) fn preference_list(
        &self,
        data: &Preferences,
        idle: bool,
        settings: bool,
        cx: &Context<Self>,
    ) -> Div {
        super::super::workshop_ui::memory_list(
            data,
            px(7.),
            |digest| {
                div()
                    .text_sm()
                    .child(t(Key::PreferenceDigest))
                    .child(div().child(digest.clone()))
                    .when(data.digest_edited, |d| {
                        d.child(div().child(t(Key::PreferenceDigestEdited)))
                    })
                    .when(idle, |d| {
                        d.child(
                            button("edit-digest", t(Key::PreferenceDigestEdit))
                                .min_h(px(44.))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.workshop.confirm_forget = false;
                                    v.workshop.correction = Some(Correction {
                                        target: Target::Digest(digest.clone()),
                                        text: digest.clone(),
                                    });
                                    cx.notify();
                                })),
                        )
                    })
            },
            |index, title, selection| {
                let choice = selection.clone();

                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .text_sm()
                    .child(title)
                    .child(selection.context.clone())
                    .when(idle, |d| {
                        let original = selection.clone();
                        d.child(
                            button(("edit-choice", index), t(Key::PreferenceEdit))
                                .min_h(px(44.))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.workshop.confirm_forget = false;
                                    v.workshop.correction = Some(Correction {
                                        target: Target::Choice(original.clone(), original.chosen),
                                        text: original.context.clone(),
                                    });
                                    cx.notify();
                                })),
                        )
                        .child(
                            button(("forget-choice", index), t(Key::WorkshopForgetChoice))
                                .min_h(px(44.))
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.workshop.confirm_forget = false;
                                    if settings {
                                        v.workshop.personalization.deleting =
                                            Some(Deletion::One(choice.clone()));
                                    } else {
                                        v.workshop.send(Ok(Command::ForgetChoice(
                                            choice.conversation.clone(),
                                            choice.candidate,
                                        )));
                                    }
                                    cx.notify();
                                })),
                        )
                    })
            },
        )
    }
}
