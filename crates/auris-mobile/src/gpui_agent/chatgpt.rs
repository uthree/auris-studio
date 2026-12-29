//! Account selection and browser sign-in for ChatGPT plan usage.
use super::*;
use connection::ChatSession;

impl AgentPanel {
    pub(super) fn chat_waiting(&self) -> bool {
        self.chat_session
            .as_ref()
            .is_some_and(|session| session.status == "busy")
    }

    pub(super) fn read_chat_session(&mut self, action: &str) {
        let next = Connection::chatgpt(action).unwrap_or_else(|message| ChatSession {
            status: "error".into(),
            message,
            ..Default::default()
        });
        // Only fixed, locally generated state labels belong in the issue log.
        if self
            .chat_session
            .as_ref()
            .is_none_or(|old| old.status != next.status || old.message != next.message)
        {
            match next.status.as_str() {
                "busy" if !next.message.is_empty() => log::info!("ChatGPT: {}", next.message),
                "error" => log::warn!("ChatGPT: {}", next.message),
                "ready" => log::info!("ChatGPT: ready"),
                _ => {}
            }
        }
        if self.settings.provider == Provider::ChatGpt {
            self.context_window = next.window_for(&self.settings.profile().model);
            self.model_efforts = next.efforts_for(&self.settings.profile().model);
        }
        if let Some(picker) = &mut self.models {
            picker.accept_chat_catalog(&next);
        }
        if self.settings.provider == Provider::ChatGpt
            && let Some(check) = &mut self.provider_check
        {
            if check.loading() {
                check.accept_chat_catalog(&next);
            } else if self.chat_session.as_ref().is_some_and(|old| {
                old.account != next.account
                    || old.status != next.status
                    || old.models != next.models
            }) {
                self.provider_check = None;
            }
        }
        self.chat_session = Some(next);
        if self.pending_model_restore && !self.chat_waiting() {
            self.restore_conversation_model();
        }
    }
}

impl PianoRoll {
    // Restore the signed-in profile without forcing the account screen open.
    pub(crate) fn restore_chat_catalog(&mut self, cx: &mut Context<Self>) {
        if self.agent.settings.provider == Provider::ChatGpt && !self.agent.chat_waiting() {
            self.agent.read_chat_session("status");
            if self.agent.chat_waiting() {
                self.watch_agent_if_needed(cx);
            }
        }
    }

    pub(super) fn chat_action(&mut self, action: &str, cx: &mut Context<Self>) {
        if self.agent.settings.provider != Provider::ChatGpt
            || !self.agent.can_switch_conversation()
        {
            return;
        }
        if action.starts_with("login") || action == "logout" {
            self.agent.pause_queue_for_connection_change();
        }
        self.agent.chat_account_open = true;
        self.agent.read_chat_session(action);
        if self.agent.chat_waiting() {
            self.watch_agent_if_needed(cx);
        }
        cx.notify();
    }

    pub(super) fn chat_account(
        &self,
        access: Option<&Frame>,
        session: &ChatSession,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let lang = ui_language();
        let mut panel = div()
            .id("chatgpt-accounts")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .when_some(access, |p, a| p.track_scroll(&a.scroll))
            .gap(px(10.))
            .children((!self.in_agent_settings()).then(|| {
                button(
                    "chatgpt-back",
                    if self.agent.showing_rules {
                        Key::WorkshopBack
                    } else {
                        Key::AgentBackToConversation
                    }
                    .get(lang),
                )
                .on_click(cx.listener(|view, _, _, cx| {
                    view.agent.chat_account_open = false;
                    cx.notify();
                }))
            }))
            .child(match access {
                Some(frame) => frame.status(Key::ChatGptAccount),
                None => div()
                    .id("account-title")
                    .child(Key::ChatGptAccount.get(lang)),
            })
            .child(
                match access {
                    Some(frame) => frame.status(Key::ChatGptUsage),
                    None => div().id("account-help").child(Key::ChatGptUsage.get(lang)),
                }
                .text_sm(),
            );
        // Only the localized display message crosses the accessibility bridge.
        // Never serialize the session or use its credentials as peer identifiers.
        let message = match (session.status.as_str(), session.message.is_empty()) {
            ("busy", true) => Key::ChatGptWaiting.get(lang).to_owned(),
            ("ready", true) => Key::AgentProviderConnected.get(lang).to_owned(),
            ("signed_out", true) => Key::ChatGptRequired.get(lang).to_owned(),
            _ => session.message.clone(),
        };
        if !message.is_empty() {
            let status = div().id("account-status").child(message.clone());
            panel = panel.child(match access {
                Some(frame) => frame.message(status, message),
                None => status,
            });
        }
        if session.status == "busy" {
            return panel.child(control(
                access,
                button("chatgpt-cancel", Key::Cancel.get(lang))
                    .min_h(px(44.))
                    .flex_shrink_0(),
                Key::Cancel as usize,
                Key::Cancel.get(lang).to_owned(),
                false,
                cx,
                |view, cx| view.chat_action("cancel", cx),
            ));
        }
        if session.status == "ready" {
            panel = panel.child(control(
                access,
                button("chatgpt-usage", Key::ChatGptManageUsage.get(lang))
                    .min_h(px(44.))
                    .flex_shrink_0(),
                Key::ChatGptManageUsage as usize,
                Key::ChatGptManageUsage.get(lang).to_owned(),
                false,
                cx,
                |view, cx| {
                    if crate::gpui_android::show_chatgpt_plan().is_err() {
                        view.agent.status =
                            Some(Key::AgentActionFailed.get(ui_language()).to_owned());
                        cx.notify();
                    }
                },
            ));
            panel = panel.child(control(
                access,
                button("chatgpt-model", Key::AgentChooseModel.get(lang))
                    .min_h(px(44.))
                    .flex_shrink_0(),
                Key::AgentChooseModel as usize,
                Key::AgentChooseModel.get(lang).to_owned(),
                false,
                cx,
                |view, cx| {
                    view.agent.chat_account_open = false;
                    view.fetch_models(cx);
                },
            ));
        }
        if !session.account.is_empty() {
            panel = panel.child(control(
                access,
                button("chatgpt-refresh", Key::ChatGptRefresh.get(lang))
                    .min_h(px(44.))
                    .flex_shrink_0(),
                Key::ChatGptRefresh as usize,
                Key::ChatGptRefresh.get(lang).to_owned(),
                false,
                cx,
                |view, cx| view.chat_action("refresh", cx),
            ));
            panel = panel.child(control(
                access,
                button("chatgpt-logout", Key::ChatGptLogout.get(lang))
                    .min_h(px(44.))
                    .flex_shrink_0(),
                Key::ChatGptLogout as usize,
                Key::ChatGptLogout.get(lang).to_owned(),
                false,
                cx,
                |view, cx| view.chat_action("logout", cx),
            ));
        }
        for (index, account) in session.accounts.iter().enumerate() {
            let action = format!("login:{}", account.id);
            let label = if account.id == session.account {
                format!("* {}", account.label)
            } else {
                account.label.clone()
            };
            panel = panel.child(control(
                access,
                button(("chatgpt-account", index), label)
                    .min_h(px(44.))
                    .flex_shrink_0(),
                (5 << 28) + index,
                account.label.clone(),
                account.id == session.account,
                cx,
                move |view, cx| view.chat_action(&action, cx),
            ));
        }
        panel.child(control(
            access,
            button("chatgpt-login", Key::ChatGptContinue.get(lang))
                .min_h(px(44.))
                .flex_shrink_0()
                .bg(rgb(0xffffff))
                .text_color(rgb(0x111111)),
            Key::ChatGptContinue as usize,
            Key::ChatGptContinue.get(lang).to_owned(),
            false,
            cx,
            |view, cx| view.chat_action("login_new", cx),
        ))
    }
}
