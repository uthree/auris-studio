//! Model listing for the endpoint selected in Android's agent panel.
use super::*;
use crate::gpui_roll::palette;
use model_search::ModelOption;

#[derive(Default)]
pub(super) struct Picker {
    // Only an explicit command can select once discovery finishes.
    command_connection: Option<Connection>,
    awaiting_catalog: bool,
    pending: Option<mpsc::Receiver<Result<String, String>>>,
    models: Vec<ModelOption>,
    pub(super) query: String,
    matches: Vec<usize>,
    error: Option<String>,
}

enum Discovery {
    Open,
    Refresh,
    Check,
}

impl Picker {
    fn fetch(&mut self, agent: &mut AgentPanel, discovery: Discovery) {
        let settings = &agent.settings;
        let credential = match settings.provider {
            Provider::ChatGpt => {
                self.awaiting_catalog = true;
                agent.read_chat_session(if matches!(discovery, Discovery::Open) {
                    "status"
                } else {
                    "refresh"
                });
                if let Some(session) = &agent.chat_session {
                    self.accept_chat_catalog(session);
                }
                return;
            }
            Provider::Ollama => Ok(None),
            Provider::Relay => settings.credential(),
        };
        match credential.and_then(|token| match discovery {
            Discovery::Check => auris_agent::check_selected_provider(agent.preferences(), token),
            _ => auris_agent::list_selected_models(agent.preferences(), token),
        }) {
            Ok(receiver) => self.pending = Some(receiver),
            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn accept_chat_catalog(&mut self, session: &connection::ChatSession) {
        if !self.awaiting_catalog {
            return;
        }
        match session.catalog() {
            Ok(None) => return,
            Ok(Some(names)) => {
                self.models = names
                    .iter()
                    .map(|name| ModelOption {
                        display_name: session.model_labels.get(name).cloned(),
                        efforts: session.listed_efforts(name),
                        context_length: session
                            .model_windows
                            .get(name)
                            .copied()
                            .filter(|size| *size > 0),
                        name: name.clone(),
                        ..Default::default()
                    })
                    .collect();
                self.matches = model_search::matches(&self.query, &self.models);
            }
            Err("") => self.error = Some(Key::ChatGptRequired.get(ui_language()).into()),
            Err(message) => self.error = Some(message.to_owned()),
        }
        self.awaiting_catalog = false;
    }

    pub(super) fn loading(&self) -> bool {
        self.awaiting_catalog || self.pending.is_some()
    }

    pub(super) fn search(&mut self, query: &str) {
        self.command_connection = None;
        self.query = query.to_owned();
        self.matches = model_search::matches(query, &self.models);
    }

    pub(super) fn poll(&mut self) {
        let Some(receiver) = &self.pending else {
            return;
        };
        let result = match receiver.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                Err(Key::AgentDiscoveryStopped.get(ui_language()).into())
            }
            Ok(result) => result.and_then(|line| model_search::parse_model_list(&line)),
        };
        self.pending = None;
        match result {
            Ok(mut models) => {
                let mut seen = std::collections::HashSet::new();
                models.retain(|model| {
                    !model.name.trim().is_empty()
                        && !model.name.chars().any(char::is_control)
                        && seen.insert(model.name.clone())
                });
                self.models = models;
                self.matches = model_search::matches(&self.query, &self.models);
            }
            Err(error) => self.error = Some(error),
        }
    }
}

impl AgentPanel {
    pub(super) fn start_model_command(&mut self, query: &str) {
        self.status = None;
        let mut picker = Picker::default();
        picker.search(query);
        if !query.trim().is_empty() {
            picker.command_connection = Some(self.settings.clone());
        }
        picker.fetch(self, Discovery::Open);
        self.models = Some(picker);
    }

    pub(super) fn finish_model_command(&mut self) {
        if self.pending_model_restore && !self.busy && !self.chat_waiting() {
            self.restore_conversation_model();
        }
        let Some(picker) = &mut self.models else {
            return;
        };
        if picker.loading() {
            return;
        }
        let Some(original) = picker.command_connection.take() else {
            return;
        };
        if original != self.settings || picker.error.is_some() {
            return;
        }
        let Some(index) = model_search::command_match(&picker.query, &picker.models) else {
            return;
        };
        let name = picker.models[index].name.clone();
        self.choose_listed_model(index, &name);
    }

    fn choose_listed_model(&mut self, index: usize, name: &str) {
        if !self.can_switch_conversation() {
            return;
        }
        let Some(model) = self
            .models
            .as_ref()
            .and_then(|picker| picker.models.get(index))
            .filter(|model| model.name == name)
        else {
            return;
        };
        let mut prefs = self.preferences();
        model.apply_to(&mut prefs);
        let window = model.context_length;
        // A listing cannot switch the endpoint bound to the Android credential.
        let levels = model.efforts.clone();
        let mut settings = self.settings.clone();
        settings.profile_mut().model = prefs.model;
        settings.profile_mut().effort = prefs.effort;
        match self.save_connection(settings) {
            Ok(()) => {
                self.context_window = window;
                self.model_efforts = levels;
                self.models = None;
                self.status = None;
            }
            Err(error) => self.status = Some(error),
        }
    }
}

impl PianoRoll {
    pub(super) fn provider_check_row(
        &self,
        access: Option<&super::Frame>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        use crate::agent_provider_ui::{connected, model_count};
        let lang = ui_language();
        let provider = self.agent.settings.provider;
        let check = self.agent.provider_check.as_ref();
        let mut row = div().flex().flex_col().flex_shrink_0().gap(px(4.)).child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .child(super::control(
                    access,
                    button("agent-check-provider", Key::AgentProviderCheck.get(lang))
                        .min_h(px(44.)),
                    Key::AgentProviderCheck as usize,
                    Key::AgentProviderCheck.get(lang).to_owned(),
                    false,
                    cx,
                    move |view, cx| {
                        let agent = &mut view.agent;
                        if agent.settings.provider != provider
                            || agent.busy
                            || agent.chat_waiting()
                            || agent.provider_check.as_ref().is_some_and(Picker::loading)
                        {
                            return;
                        }
                        let mut check = Picker::default();
                        check.fetch(agent, Discovery::Check);
                        agent.provider_check = Some(check);
                        view.watch_agent_if_needed(cx);
                        cx.notify();
                    },
                )),
        );
        if let Some(check) = check {
            let message = if check.loading() {
                Key::AgentProviderChecking.get(lang).to_owned()
            } else if check.error.is_some() {
                Key::AgentProviderUnavailable.get(lang).to_owned()
            } else {
                let n = check.models.len();
                if n == 0 {
                    connected(n).get(lang).to_owned()
                } else {
                    format!("{} · {}", connected(n).get(lang), model_count(n, lang))
                }
            };
            let status = div()
                .id("provider-check-status")
                .text_sm()
                .child(message.clone());
            row = row.child(match access {
                Some(a) => a.check_result(status, message),
                None => status,
            });
        }
        row
    }

    pub(super) fn fetch_models(&mut self, cx: &mut Context<Self>) {
        if !self.agent.can_switch_conversation() {
            return;
        }
        let mut picker = Picker::default();
        let refresh = self.agent.models.is_some();
        if let Some(old) = self.agent.models.take() {
            picker.query = old.query;
        }
        picker.fetch(
            &mut self.agent,
            if refresh {
                Discovery::Refresh
            } else {
                Discovery::Open
            },
        );
        self.agent.models = Some(picker);
        self.agent.choosing_provider = false;
        self.agent.choosing_mode = false;
        self.agent.choosing_effort = false;
        self.watch_agent_if_needed(cx);
        cx.notify();
    }

    pub(super) fn model_results(
        &self,
        access: Option<&super::Frame>,
        picker: &Picker,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let lang = ui_language();
        let mut list = div()
            .id("agent-model-list")
            .flex()
            .flex_col()
            .gap(px(6.))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .when_some(access, |list, a| list.track_scroll(&a.scroll));
        if let Some(error) = &picker.error {
            let status = div().id("model-error").child(error.clone());
            list = list.child(match access {
                Some(a) => a.message(status, error.clone()),
                None => status,
            });
        } else if picker.loading() {
            list = list.child(Key::AgentModelsFetching.get(lang));
        } else if picker.matches.is_empty() {
            list = list.child(
                if picker.models.is_empty() {
                    Key::AgentModelsEmpty
                } else {
                    Key::MobileModelEmpty
                }
                .get(lang),
            );
        }
        let selected = self.agent.preferences();
        // Keep the saved choice until the user explicitly accepts another model.
        let suggested =
            if picker.error.is_none() && !picker.loading() && picker.query.trim().is_empty() {
                model_search::fallback_model(&picker.models, &selected)
            } else {
                None
            };
        if suggested.is_some() {
            list = list.child(
                div()
                    .flex_shrink_0()
                    .text_color(rgb(palette().warning))
                    .child(format!(
                        "{} · {}",
                        Key::AgentModelNotListed.get(lang),
                        selected.model
                    )),
            );
        }
        for &index in &picker.matches {
            let model = &picker.models[index];
            let name = model.name.clone();
            let active = model.matches(&selected);
            let mut label = model.picker_label(&selected);
            if model.label() != name {
                label = format!("{label} · {name}");
            }
            if suggested == Some(index) {
                label = format!("{} · {label}", Key::AgentModelSuggested.get(lang));
            }
            if let Some(tokens) = model.context_length {
                label.push_str(&format!(" · {tokens}"));
            }
            list = list.child(super::control(
                access,
                model_row(("agent-model-choice", index), label.clone())
                    .when(active, |b| b.bg(rgb(palette().selected))),
                (4 << 28) + index,
                label,
                active,
                cx,
                move |view, cx| {
                    view.agent.choose_listed_model(index, &name);
                    cx.notify();
                },
            ));
        }
        list
    }

    pub(super) fn model_picker(
        &self,
        access: Option<&super::Frame>,
        picker: &Picker,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let lang = ui_language();
        let settings = &self.agent.settings;
        let controls = div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(px(6.))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .children((!self.in_agent_settings()).then(|| {
                        button(
                            "model-back",
                            if self.agent.showing_rules {
                                Key::WorkshopBack
                            } else {
                                Key::AgentBackToConversation
                            }
                            .get(lang),
                        )
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.agent.models = None;
                            cx.notify();
                        }))
                    }))
                    .child(super::control(
                        access,
                        button("model-refresh", Key::AgentModelsFetch.get(lang)),
                        Key::AgentModelsFetch as usize,
                        Key::AgentModelsFetch.get(lang).to_owned(),
                        false,
                        cx,
                        |view, cx| {
                            if !view.agent.models.as_ref().is_some_and(Picker::loading) {
                                view.fetch_models(cx);
                            }
                        },
                    ))
                    .children((settings.provider != Provider::ChatGpt).then(|| {
                        super::control(
                            access,
                            button("model-manual", Key::MobileModelManual.get(lang)),
                            Key::MobileModelManual as usize,
                            Key::MobileModelManual.get(lang).to_owned(),
                            false,
                            cx,
                            |view, cx| {
                                view.agent.models = None;
                                view.agent_input(Input::Model, cx);
                            },
                        )
                    })),
            )
            .child(div().text_sm().child(settings.profile().server.clone()))
            .child(super::search_field(
                access,
                "model-search",
                Key::MobileModelSearch,
                &picker.query,
                Input::ModelSearch,
                cx,
            ))
            .children(self.agent.status_text());

        // Wrapped actions and connection messages must leave room for the catalog
        // in landscape and split windows, including at large system font sizes.
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .flex_1()
            .gap(px(6.))
            .child(
                div()
                    .id("model-controls")
                    .max_h(crate::gpui::relative(0.55))
                    .flex_shrink_0()
                    .overflow_y_scroll()
                    .child(controls),
            )
            .child(self.model_results(access, picker, cx))
    }
}
