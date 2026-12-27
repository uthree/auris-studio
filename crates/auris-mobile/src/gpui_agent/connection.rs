//! Android agent connection profiles and endpoint-bound relay authentication.

#[cfg(target_os = "android")]
use crate::gpui_roll::ui_language;
use auris_i18n::{Key, Language};
#[cfg(target_os = "android")]
use gpui_mobile::android::jni as mobile_jni;
#[cfg(target_os = "android")]
use jni::{
    jni_sig, jni_str,
    objects::{JString, JValue},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Provider {
    #[default]
    Ollama,
    Relay,
    #[serde(rename = "chatgpt")]
    ChatGpt,
}

impl Provider {
    #[cfg(target_os = "android")]
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Ollama => "Ollama",
            Self::ChatGpt => "ChatGPT",
            Self::Relay => Key::AgentRelayProvider.get(ui_language()),
        }
    }

    pub(super) fn dialect(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::Relay => "openai",
            Self::ChatGpt => "chatgpt",
        }
    }
}

#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Profile {
    pub(super) server: String,
    pub(super) model: String,
    #[serde(default)]
    pub(super) effort: auris_session::ReasoningEffort,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Connection {
    #[serde(default)]
    pub(super) provider: Provider,
    #[serde(default)]
    pub(super) fast_mode: bool,
    #[serde(default)]
    pub(super) system_prompt: String,
    #[serde(default)]
    pub(super) max_tool_calls: Option<u32>,
    #[serde(default)]
    pub(super) max_tool_failures: Option<u8>,
    #[serde(default)]
    pub(super) auto_compact_percent: Option<u8>,
    #[serde(default)]
    pub(super) ollama_settings: auris_session::settings::OllamaSettings,
    #[serde(default)]
    pub(super) context_tokens: Option<u32>,
    #[serde(default)]
    pub(super) output_tokens: Option<u32>,
    #[serde(flatten)]
    pub(super) policy: auris_session::agent_policy::Policy,
    #[serde(flatten)]
    ollama: Profile,
    #[serde(default)]
    relay: Profile,
    #[serde(default)]
    chatgpt: Profile,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    conversation_models: Vec<ConversationModel>,
}

// Device-local choices only. A project transcript is not trusted to select
// a model, endpoint, paid tier or account.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub(super) enum ModelOwner {
    Project {
        root: std::path::PathBuf,
        id: String,
        created_at: u64,
    },
    Workshop {
        thread: String,
    },
}

impl ModelOwner {
    pub(super) fn project(
        root: &std::path::Path,
        info: &auris_session::conversations::ConversationInfo,
    ) -> Self {
        Self::Project {
            root: root.to_owned(),
            id: info.id.clone(),
            created_at: info.created_at,
        }
    }
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
struct ConversationModel {
    #[serde(flatten)]
    owner: ModelOwner,
    provider: Provider,
    account: String,
    model: String,
    effort: auris_session::ReasoningEffort,
}

impl Connection {
    pub(super) fn forget_conversation(&mut self, root: &std::path::Path, id: &str) -> bool {
        let old_len = self.conversation_models.len();
        self.conversation_models
            .retain(|entry| !matches!(&entry.owner, ModelOwner::Project { root: folder, id: key, .. } if folder == root && key == id));
        old_len != self.conversation_models.len()
    }

    pub(super) fn forget_workshop_thread(&mut self, id: &str) -> bool {
        let old_len = self.conversation_models.len();
        self.conversation_models
            .retain(|entry| !matches!(&entry.owner, ModelOwner::Workshop {thread} if thread == id));
        old_len != self.conversation_models.len()
    }

    pub(super) fn forget_provider_models(&mut self, provider: Provider) {
        self.conversation_models
            .retain(|entry| entry.provider != provider);
    }

    // Bound the history stored with the private connection settings. Endpoint
    // edits invalidate all entries for that provider before persistence.
    pub(super) fn conversation_model(
        &mut self,
        owner: ModelOwner,
        chat: Option<&ChatSession>,
        restore: bool,
    ) -> bool {
        let account = if self.provider == Provider::ChatGpt {
            let Some(session) = chat.filter(|s| s.status == "ready" && !s.account.is_empty())
            else {
                return false;
            };
            session.account.as_str()
        } else {
            ""
        };
        let index = self.conversation_models.iter().position(|entry| {
            entry.owner == owner && entry.provider == self.provider && entry.account == account
        });
        if restore && let Some(index) = index {
            let saved = &self.conversation_models[index];
            let mut profile = self.profile().clone();
            profile.model.clone_from(&saved.model);
            profile.effort = saved.effort;
            if self.provider == Provider::ChatGpt
                && let Some(chat) = chat
            {
                if !chat.models.contains(&profile.model) {
                    return false;
                }
                if !chat.supports_profile(&profile) {
                    profile.effort = Default::default();
                }
            }
            if self.profile() == &profile {
                return false;
            }
            if self.profile().model != profile.model {
                self.fast_mode = false;
            }
            *self.profile_mut() = profile;
            return true;
        }
        let profile = self.profile();
        if profile.model.is_empty() {
            if let Some(index) = index {
                self.conversation_models.remove(index);
                return true;
            }
            return false;
        }
        if self.provider == Provider::ChatGpt
            && chat.is_none_or(|s| !s.models.contains(&profile.model))
        {
            return false;
        }
        let entry = ConversationModel {
            owner,
            provider: self.provider,
            account: account.to_owned(),
            model: profile.model.clone(),
            effort: profile.effort,
        };
        if let Some(index) = index {
            if self.conversation_models[index] == entry {
                return false;
            }
            self.conversation_models.remove(index);
        }
        self.conversation_models.push(entry);
        if self.conversation_models.len() > 256 {
            self.conversation_models
                .drain(..self.conversation_models.len() - 256);
        }
        true
    }
}

impl Connection {
    pub(super) fn persist(&self, path: &std::path::Path) -> Result<(), String> {
        let mut file =
            tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing settings directory")?)
                .map_err(|error| error.to_string())?;
        serde_json::to_writer(file.as_file_mut(), self).map_err(|error| error.to_string())?;
        file.persist(path).map_err(|error| error.to_string())?;
        Ok(())
    }

    /// Apply an exact grant only after the complete settings file was saved.
    pub(super) fn grant(
        &mut self,
        operation: &auris_session::agent_policy::Operation,
        language: Language,
        path: &std::path::Path,
    ) -> Result<(), String> {
        if matches!(
            self.policy.decide(operation),
            auris_session::agent_policy::Decision::Deny(_)
        ) {
            return Err(Key::AgentPolicyForbidden.get(language).into());
        }
        let mut next = self.clone();
        next.policy.set_rule(&operation.name, Some(true))?;
        next.persist(path)?;
        *self = next;
        Ok(())
    }
}

impl Default for Connection {
    fn default() -> Self {
        Self {
            provider: Provider::Ollama,
            fast_mode: false,
            system_prompt: String::new(),
            max_tool_calls: None,
            max_tool_failures: None,
            auto_compact_percent: None,
            ollama_settings: Default::default(),
            context_tokens: None,
            output_tokens: None,
            policy: Default::default(),
            ollama: Profile {
                server: "http://127.0.0.1:11434".into(),
                model: String::new(),
                effort: Default::default(),
            },
            relay: Profile::default(),
            chatgpt: Profile::default(),
            conversation_models: Vec::new(),
        }
    }
}

impl Connection {
    pub(super) fn preferences(&self) -> auris_session::AgentPreferences {
        let profile = self.profile();
        auris_session::AgentPreferences {
            provider: self.provider.dialect().into(),
            url: if self.provider == Provider::ChatGpt {
                "https://api.openai.com/v1".into()
            } else {
                profile.server.clone()
            },
            model: profile.model.clone(),
            effort: profile.effort,
            max_tool_calls: self.max_tool_calls,
            max_tool_failures: self.max_tool_failures,
            auto_compact_percent: self.auto_compact_percent,
            ollama: if self.provider == Provider::Ollama {
                self.ollama_settings.bounded()
            } else {
                Default::default()
            },
            context_tokens: if self.provider == Provider::Ollama {
                self.context_tokens
            } else {
                None
            },
            output_tokens: if self.provider == Provider::Ollama {
                self.output_tokens
            } else {
                None
            },
            ..Default::default()
        }
    }

    // The desktop also accepts an empty URL for its default endpoint. Android
    // always requires an explicit relay URL and model before offering fast mode.
    pub(super) fn supports_fast_mode(&self) -> bool {
        self.provider == Provider::Relay
            && !self.profile().server.trim().is_empty()
            && !self.profile().model.trim().is_empty()
            && self.preferences().supports_fast_mode()
    }

    pub(super) fn chat_preferences(&self) -> auris_session::AgentPreferences {
        let mut prefs = self.preferences();
        prefs.fast_mode = self.fast_mode && self.supports_fast_mode();
        prefs
    }

    pub(super) fn check_fast_mode_change(&mut self, previous: &Self) {
        if self.fast_mode
            && (self.provider != previous.provider
                || self.profile().server != previous.profile().server
                || self.profile().model != previous.profile().model
                || !self.supports_fast_mode())
        {
            self.fast_mode = false;
        }
    }

    pub(super) fn profile(&self) -> &Profile {
        match self.provider {
            Provider::Ollama => &self.ollama,
            Provider::Relay => &self.relay,
            Provider::ChatGpt => &self.chatgpt,
        }
    }

    pub(super) fn profile_mut(&mut self) -> &mut Profile {
        match self.provider {
            Provider::Ollama => &mut self.ollama,
            Provider::Relay => &mut self.relay,
            Provider::ChatGpt => &mut self.chatgpt,
        }
    }
}

fn ollama_server(value: &str) -> Result<&str, Key> {
    let url = url::Url::parse(value).map_err(|_| Key::AgentOllamaUrlInvalid)?;
    if url.scheme() != "http"
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(Key::AgentOllamaUrlInvalid);
    }
    Ok(value)
}

#[cfg(target_os = "android")]
pub(super) fn relay_server(value: &str, authenticated: bool) -> Result<url::Url, String> {
    auris_agent::relay_url(value, authenticated)
        .map_err(|_| Key::AgentRelayUrlInvalid.get(ui_language()).into())
}

#[cfg(target_os = "android")]
impl Connection {
    pub(super) fn check_ready(&self) -> Result<(), String> {
        let profile = self.profile();
        if profile.model.is_empty()
            || (self.provider != Provider::ChatGpt && profile.server.is_empty())
        {
            return Err(Key::AgentConnectionIncomplete.get(ui_language()).into());
        }
        if self.provider == Provider::ChatGpt {
            self.chatgpt_session("status")?;
        }
        if self.provider == Provider::Relay {
            relay_server(&profile.server, false)?;
        }
        Ok(())
    }

    pub(super) fn set_server(&mut self, value: &str) -> Result<(), String> {
        let server = match self.provider {
            Provider::ChatGpt => return Err(Key::ChatGptFixedEndpoint.get(ui_language()).into()),
            Provider::Relay => relay_server(value, false)?.to_string(),
            Provider::Ollama => ollama_server(value)
                .map_err(|key| key.get(ui_language()))?
                .to_owned(),
        };
        self.profile_mut().server = server;
        Ok(())
    }

    fn bridge(chatgpt: bool, endpoint: &str) -> Result<Option<String>, String> {
        mobile_jni::with_env(|env| {
            let activity = mobile_jni::activity(env)?;
            let result = (|| -> jni::errors::Result<_> {
                let endpoint = env.new_string(endpoint)?;
                let returned = env
                    .call_method(
                        &activity,
                        if chatgpt {
                            jni_str!("chatGpt")
                        } else {
                            jni_str!("readAgentCredential")
                        },
                        jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
                        &[JValue::Object(&endpoint)],
                    )?
                    .l()?;
                if returned.is_null() {
                    return Ok(None);
                }
                Ok(Some(
                    JString::cast_local(env, returned)?.try_to_string(env)?,
                ))
            })();
            result.map_err(|_| {
                env.exception_clear();
                if chatgpt {
                    Key::ChatGptRequired
                } else {
                    Key::AgentRelayTokenReadFailed
                }
                .get(ui_language())
                .into()
            })
        })
    }

    pub(super) fn chatgpt(action: &str) -> Result<ChatSession, String> {
        let json = Self::bridge(true, action)?
            .ok_or_else(|| Key::ChatGptSessionUnavailable.get(ui_language()))?;
        serde_json::from_str(&json)
            .map_err(|_| Key::ChatGptSessionInvalid.get(ui_language()).into())
    }

    fn chatgpt_session(&self, action: &str) -> Result<ChatSession, String> {
        let session = Self::chatgpt(action)?;
        if session.status == "ready" && session.models.contains(&self.profile().model) {
            if !session.supports_profile(self.profile()) {
                return Err(Key::ChatGptUnsupportedEffort.get(ui_language()).into());
            }
            return Ok(session);
        }
        Err(if session.status == "busy" {
            Key::ChatGptWaiting.get(ui_language()).into()
        } else if session.message.is_empty() {
            Key::ChatGptRequired.get(ui_language()).into()
        } else {
            session.message
        })
    }

    pub(super) fn chatgpt_token(&self) -> Result<String, String> {
        self.chatgpt_session("token")?
            .token
            .filter(|token| !token.is_empty())
            .ok_or_else(|| Key::ChatGptRequired.get(ui_language()).into())
    }

    pub(super) fn credential(&self) -> Result<Option<String>, String> {
        match self.provider {
            Provider::ChatGpt => self.chatgpt_token().map(Some),
            Provider::Relay => Self::bridge(false, &self.profile().server),
            Provider::Ollama => Ok(None),
        }
    }

    pub(super) fn write_credential(&self, value: &str) -> Result<(), String> {
        if self.provider != Provider::Relay {
            return Err(Key::AgentRelayRequired.get(ui_language()).into());
        }
        let endpoint = &self.profile().server;
        relay_server(endpoint, !value.is_empty())?;
        if value.len() > 4096 || !value.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(Key::AgentRelayTokenInvalid.get(ui_language()).into());
        }
        mobile_jni::with_env(|env| {
            let activity = mobile_jni::activity(env)?;
            let result = (|| -> jni::errors::Result<()> {
                let endpoint = env.new_string(endpoint)?;
                let value = env.new_string(value)?;
                env.call_method(
                    &activity,
                    jni_str!("writeAgentCredential"),
                    jni_sig!("(Ljava/lang/String;Ljava/lang/String;)V"),
                    &[JValue::Object(&endpoint), JValue::Object(&value)],
                )?;
                Ok(())
            })();
            result.map_err(|_| {
                env.exception_clear();
                Key::AgentRelayTokenSaveFailed.get(ui_language()).into()
            })
        })
    }
}

#[cfg(any(target_os = "android", test))]
#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct ChatSession {
    pub(super) status: String,
    pub(super) message: String,
    pub(super) account: String,
    pub(super) accounts: Vec<ChatAccount>,
    pub(super) models: Vec<String>,
    pub(super) model_labels: std::collections::HashMap<String, String>,
    pub(super) model_windows: std::collections::HashMap<String, u64>,
    pub(super) model_efforts: std::collections::HashMap<String, Vec<String>>,
    pub(super) token: Option<String>,
}
#[cfg(any(target_os = "android", test))]
impl ChatSession {
    // During account changes Java keeps the previous catalog in its snapshot.
    // Never offer those entries before the new account finishes restoring.
    pub(super) fn catalog(&self) -> Result<Option<&[String]>, &str> {
        match self.status.as_str() {
            "busy" => Ok(None),
            "ready" => Ok(Some(&self.models)),
            _ => Err(&self.message),
        }
    }

    pub(super) fn selected_label(&self, model: &str) -> Option<&str> {
        self.catalog()
            .ok()
            .flatten()?
            .iter()
            .find(|name| name.as_str() == model)
            .and_then(|name| self.model_labels.get(name))
            .map(String::as_str)
    }

    fn supports_profile(&self, profile: &Profile) -> bool {
        profile.effort == auris_session::ReasoningEffort::Default
            || self
                .efforts_for(&profile.model)
                .is_none_or(|levels| levels.contains(&profile.effort))
    }

    pub(super) fn window_for(&self, model: &str) -> Option<u64> {
        self.catalog()
            .ok()
            .flatten()?
            .iter()
            .find(|name| *name == model)?;
        self.model_windows
            .get(model)
            .copied()
            .filter(|size| *size > 0)
    }

    pub(super) fn efforts_for(&self, model: &str) -> Option<Vec<auris_session::ReasoningEffort>> {
        if !self
            .catalog()
            .ok()
            .flatten()?
            .iter()
            .any(|name| name == model)
        {
            return None;
        }
        self.listed_efforts(model)
    }

    // Callers iterating a ready catalog already checked membership.
    pub(super) fn listed_efforts(
        &self,
        model: &str,
    ) -> Option<Vec<auris_session::ReasoningEffort>> {
        self.model_efforts.get(model).map(|levels| {
            levels
                .iter()
                .filter_map(|level| auris_session::ReasoningEffort::named(level))
                .collect()
        })
    }
}
#[cfg(any(target_os = "android", test))]
#[derive(Deserialize)]
pub(super) struct ChatAccount {
    pub(super) id: String,
    pub(super) label: String,
}

#[cfg(test)]
mod tests {
    #[test]
    fn workshop_models_survive_reopening_without_replacing_the_project_choice() {
        use super::{Connection, ModelOwner};
        use auris_session::{ReasoningEffort, conversations::ConversationStore};
        let dir = tempfile::tempdir().unwrap();
        let store = ConversationStore::at(dir.path().join("history"));
        let info = store.create().unwrap().info;
        let project = ModelOwner::project(store.root(), &info);
        let first = ModelOwner::Workshop {
            thread: info.id.clone(),
        };
        let second = ModelOwner::Workshop {
            thread: "second".into(),
        };
        let mut settings = Connection::default();
        for (owner, model, effort) in [
            (project.clone(), "agent", ReasoningEffort::Default),
            (first.clone(), "director-a", ReasoningEffort::High),
            (second.clone(), "director-b", ReasoningEffort::Low),
        ] {
            settings.profile_mut().model = model.into();
            settings.profile_mut().effort = effort;
            assert!(settings.conversation_model(owner, None, false));
        }
        let mut saved: Connection =
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        assert!(saved.conversation_model(first, None, true));
        assert_eq!(saved.profile().model, "director-a");
        assert_eq!(saved.profile().effort, ReasoningEffort::High);
        assert!(saved.forget_workshop_thread(&info.id));
        assert!(saved.conversation_model(project, None, true));
        assert_eq!(saved.profile().model, "agent");
        assert!(saved.conversation_model(second, None, true));
        assert_eq!(saved.profile().model, "director-b");
        assert_eq!(saved.profile().effort, ReasoningEffort::Low);
    }

    #[test]
    fn conversation_models_round_trip_by_store_thread_and_provider() {
        use super::{Connection, Provider};
        use auris_session::{ReasoningEffort, conversations::ConversationStore};
        let dir = tempfile::tempdir().unwrap();
        let store = ConversationStore::at(dir.path().join("history"));
        let a = store.create().unwrap().info;
        let b = store.create().unwrap().info;
        let mut settings = Connection::default();
        settings.profile_mut().model = "first".into();
        settings.profile_mut().effort = ReasoningEffort::High;
        assert!(settings.conversation_model(
            super::ModelOwner::project(store.root(), &a),
            None,
            true
        ));
        settings.profile_mut().model = "second".into();
        settings.profile_mut().effort = ReasoningEffort::Low;
        settings.conversation_model(super::ModelOwner::project(store.root(), &b), None, false);
        let file = dir.path().join("settings.json");
        settings.persist(&file).unwrap();
        let mut saved: Connection = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        saved.conversation_model(super::ModelOwner::project(dir.path(), &a), None, true);
        assert_eq!(saved.profile().model, "second");
        saved.provider = Provider::Relay;
        saved.conversation_model(super::ModelOwner::project(store.root(), &a), None, true);
        assert!(saved.profile().model.is_empty());
        saved.provider = Provider::Ollama;
        assert!(saved.conversation_model(super::ModelOwner::project(store.root(), &a), None, true));
        assert_eq!(saved.profile().model, "first");
        assert_eq!(saved.profile().effort, ReasoningEffort::High);
        assert!(saved.conversation_model(super::ModelOwner::project(store.root(), &b), None, true));
        assert_eq!(saved.profile().model, "second");
        assert_eq!(saved.profile().effort, ReasoningEffort::Low);
        assert!(saved.forget_conversation(store.root(), &b.id));
        assert!(!saved.forget_conversation(store.root(), &b.id));
        assert!(!saved.forget_conversation(dir.path(), &b.id));
        assert_eq!(saved.conversation_models.len(), 2);
        saved.forget_provider_models(Provider::Ollama);
        saved.conversation_model(super::ModelOwner::project(store.root(), &a), None, true);
        assert_eq!(saved.profile().model, "second");
    }

    #[test]
    fn conversation_models_require_the_ready_chat_account_and_current_catalog() {
        use super::{ChatSession, Connection, Provider};
        use auris_session::{ReasoningEffort, conversations::ConversationStore};
        let dir = tempfile::tempdir().unwrap();
        let store = ConversationStore::at(dir.path().join("history"));
        let a = store.create().unwrap().info;
        let mut settings = Connection {
            provider: Provider::ChatGpt,
            ..Default::default()
        };
        let mut chat: ChatSession = serde_json::from_value(serde_json::json!({
            "account":"one","status":"ready","token":"secret","models":["first","second"]
        }))
        .unwrap();
        settings.profile_mut().model = "first".into();
        settings.profile_mut().effort = ReasoningEffort::High;
        settings.conversation_model(
            super::ModelOwner::project(store.root(), &a),
            Some(&chat),
            false,
        );
        settings.profile_mut().model = "second".into();
        chat.status = "busy".into();
        assert!(!settings.conversation_model(
            super::ModelOwner::project(store.root(), &a),
            Some(&chat),
            true
        ));
        chat.status = "ready".into();
        chat.account = "two".into();
        settings.conversation_model(
            super::ModelOwner::project(store.root(), &a),
            Some(&chat),
            true,
        );
        assert_eq!(settings.profile().model, "second");
        chat.account = "one".into();
        chat.models.remove(0);
        assert!(!settings.conversation_model(
            super::ModelOwner::project(store.root(), &a),
            Some(&chat),
            true
        ));
        chat.models.push("first".into());
        chat.model_efforts
            .insert("first".into(), vec!["low".into()]);
        assert!(settings.conversation_model(
            super::ModelOwner::project(store.root(), &a),
            Some(&chat),
            true
        ));
        assert_eq!(settings.profile().model, "first");
        assert_eq!(settings.profile().effort, ReasoningEffort::Default);
        assert!(!serde_json::to_string(&settings).unwrap().contains("secret"));
    }

    #[test]
    fn ollama_server_preserves_paths_and_rejects_private_url_parts() {
        let valid = "http://[::1]:11434/proxy";
        assert_eq!(super::ollama_server(valid).ok(), Some(valid));
        for invalid in [
            "not a URL",
            "file:///tmp",
            "https://example.org",
            "http://user:password@example.org",
            "http://example.org/?token=test",
            "http://example.org/#fragment",
        ] {
            assert!(matches!(
                super::ollama_server(invalid),
                Err(super::Key::AgentOllamaUrlInvalid)
            ));
        }
    }

    #[test]
    fn restoring_chatgpt_hides_stale_account_choices_until_ready() {
        let mut session: ChatSession = serde_json::from_str(
            r#"{
            "status":"busy", "models":["a"], "model_labels":{"a":"Lead","b":"Stale"},
            "model_windows":{"a":128000,"b":64000},
            "model_efforts":{"a":["high"],"b":["low"]}
        }"#,
        )
        .unwrap();
        assert_eq!(session.catalog(), Ok(None));
        assert_eq!(session.selected_label("a"), None);
        assert_eq!(session.efforts_for("a"), None);
        assert_eq!(session.window_for("a"), None);
        session.status = "ready".into();
        assert_eq!(session.catalog().unwrap().unwrap(), ["a"]);
        assert_eq!(session.selected_label("a"), Some("Lead"));
        assert!(session.efforts_for("a").is_some());
        assert_eq!(session.selected_label("b"), None);
        assert_eq!(session.efforts_for("b"), None);
        assert_eq!(session.window_for("a"), Some(128000));
        assert_eq!(session.window_for("b"), None);
        session.status = "error".into();
        assert_eq!(session.window_for("a"), None);
        session.message = "Network unavailable".into();
        assert_eq!(session.catalog(), Err("Network unavailable"));
        assert_eq!(session.selected_label("a"), None);
        session.status = "signed_out".into();
        session.message.clear();
        assert_eq!(session.catalog(), Err(""));
    }

    #[test]
    fn chatgpt_catalog_distinguishes_unknown_levels_from_default_only() {
        use auris_session::ReasoningEffort::*;
        let session: super::ChatSession = serde_json::from_str(
            r#"{"status":"ready","models":["a","b"],"account":"qa","accounts":[{"id":"qa","label":"Test account"}],"model_efforts":{
            "a":["low","high","future"], "b":[]
        }}"#,
        )
        .unwrap();
        assert_eq!(session.accounts[0].id, session.account);
        assert_eq!(session.accounts[0].label, "Test account");
        let mut profile = super::Profile {
            model: "a".into(),
            effort: High,
            ..super::Profile::default()
        };
        assert_eq!(session.efforts_for("a"), Some(vec![Low, High]));
        assert!(session.supports_profile(&profile));
        profile.effort = Minimal;
        assert!(!session.supports_profile(&profile));
        profile.model = "unlisted".into();
        assert!(session.supports_profile(&profile));
        profile.model = "b".into();
        assert!(!session.supports_profile(&profile));
        profile.effort = Default;
        assert!(session.supports_profile(&profile));
    }

    #[test]
    fn chatgpt_profile_is_isolated_and_cannot_redirect_credentials() {
        let mut settings: Connection =
            serde_json::from_str(r#"{"server":"http://localhost","model":"local"}"#).unwrap();
        settings.provider = Provider::ChatGpt;
        assert!(settings.profile().model.is_empty());
        settings.profile_mut().model = "example".into();
        settings.profile_mut().server = "https://example.org".into();
        let prefs = settings.preferences();
        assert_eq!(prefs.url, "https://api.openai.com/v1");
        assert_eq!(prefs.provider, "chatgpt");
        let mut restored: Connection =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored.profile().model, "example");
        restored.provider = Provider::Ollama;
        assert_eq!(restored.profile().model, "local");
    }

    use super::*;
    use auris_session::agent_policy::Mode;

    #[test]
    fn fast_mode_is_opt_in_for_the_current_chat_endpoint_and_model() {
        let mut value = serde_json::to_value(Connection::default()).unwrap();
        value.as_object_mut().unwrap().remove("fast_mode");
        let mut settings: Connection = serde_json::from_value(value).unwrap();
        settings.provider = Provider::Relay;
        settings.profile_mut().model = "demo".into();
        assert!(!settings.supports_fast_mode());
        settings.profile_mut().server = "https://api.openai.com/v1".into();
        assert!(settings.supports_fast_mode());
        assert!(!settings.chat_preferences().fast_mode);
        let old = settings.clone();
        settings.fast_mode = true;
        settings.check_fast_mode_change(&old);
        settings.profile_mut().effort = auris_session::ReasoningEffort::High;
        let saved: Connection =
            serde_json::from_value(serde_json::to_value(settings).unwrap()).unwrap();
        assert!(saved.chat_preferences().fast_mode);
        assert_eq!(
            saved.chat_preferences().effort,
            auris_session::ReasoningEffort::High
        );
        assert!(!saved.preferences().fast_mode);
        let mut next = saved.clone();
        next.profile_mut().model = "different".into();
        next.check_fast_mode_change(&saved);
        assert!(!next.fast_mode);
        for url in [
            "http://127.0.0.1:1234",
            "https://api.openai.com.example.org/v1",
            "https://relay.example.org",
        ] {
            let mut next = saved.clone();
            next.profile_mut().server = url.into();
            assert!(!next.chat_preferences().fast_mode);
            next.check_fast_mode_change(&saved);
            assert!(!next.fast_mode);
        }
        let mut next = saved.clone();
        next.provider = Provider::Ollama;
        next.check_fast_mode_change(&saved);
        assert!(!next.fast_mode);
    }

    #[test]
    fn ollama_controls_restore_legacy_defaults_and_only_reach_ollama() {
        use crate::agent_limits::OllamaField;
        let mut old = serde_json::to_value(Connection::default()).unwrap();
        old.as_object_mut().unwrap().remove("ollama_settings");
        let mut settings: Connection = serde_json::from_value(old).unwrap();
        assert_eq!(settings.preferences().ollama, Default::default());
        for (field, value) in OllamaField::ALL.into_iter().zip([-1, 10, 240, 2]) {
            assert!(!field.id().is_empty());
            assert!(!field.title().get(auris_i18n::Language::Japanese).is_empty());
            let choices = field.choices(field.current(settings.ollama_settings), |key| {
                key.get(auris_i18n::Language::Japanese).to_owned()
            });
            assert!(
                choices
                    .iter()
                    .any(|(n, label)| *n == value && !label.is_empty())
            );
            field.apply(&mut settings.ollama_settings, value);
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent.json");
        settings.persist(&path).unwrap();
        let mut saved: Connection = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for provider in [Provider::Relay, Provider::ChatGpt] {
            saved.provider = provider;
            assert_eq!(saved.preferences().ollama, Default::default());
        }
        saved.provider = Provider::Ollama;
        let o = saved.preferences().ollama;
        assert_eq!(
            (
                o.keep_alive,
                o.idle_minutes,
                o.candidate_minutes,
                o.parallel
            ),
            (-1, 10, 240, 2)
        );
        saved.ollama_settings.parallel = 99;
        assert_eq!(saved.preferences().ollama.parallel, 3);
    }

    #[test]
    fn tool_limits_survive_provider_changes_and_legacy_settings() {
        let mut old = serde_json::to_value(Connection::default()).unwrap();
        old.as_object_mut().unwrap().remove("system_prompt");
        old.as_object_mut().unwrap().remove("max_tool_calls");
        old.as_object_mut().unwrap().remove("max_tool_failures");
        let mut settings: Connection = serde_json::from_value(old).unwrap();
        assert_eq!(settings.preferences().tool_call_limit(), 1000);
        assert_eq!(settings.preferences().tool_failure_limit(), 5);
        assert!(settings.system_prompt.is_empty());
        settings.system_prompt = "  First line\n  Second line  ".into();
        settings.max_tool_calls = Some(250);
        settings.max_tool_failures = Some(2);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent.json");
        settings.persist(&path).unwrap();
        let mut saved: Connection = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        for provider in [Provider::Relay, Provider::Ollama] {
            saved.provider = provider;
            assert_eq!(saved.system_prompt, settings.system_prompt);
            assert_eq!(saved.preferences().tool_call_limit(), 250);
            assert_eq!(saved.preferences().tool_failure_limit(), 2);
        }
    }

    #[test]
    fn search_grant_can_be_denied_and_reset_after_reopening_settings() {
        use crate::agent_modes::{decision, search_permission, visible_rule};
        use auris_session::agent_policy::{Decision, OPERATIONS};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent.json");
        let reload =
            || serde_json::from_slice::<Connection>(&std::fs::read(&path).unwrap()).unwrap();
        let (op, _) = search_permission(&serde_json::json!({"query":"music"})).unwrap();
        assert!(
            OPERATIONS
                .iter()
                .filter(|name| visible_rule(name))
                .any(|name| *name == op.name)
        );
        assert!(visible_rule("edit_project.mixer_graph.read"));
        assert!(visible_rule("edit_project.*"));
        assert!(!visible_rule("cli_command"));
        assert!(!visible_rule("script_tools"));
        Connection::default()
            .grant(&op, Language::English, &path)
            .unwrap();
        let mut settings = reload();
        assert_eq!(decision(&settings.policy, &op, true), Decision::Allow);
        settings.policy.set_rule(&op.name, Some(false)).unwrap();
        settings.persist(&path).unwrap();
        let mut settings = reload();
        assert!(matches!(
            decision(&settings.policy, &op, true),
            Decision::Deny(_)
        ));
        settings.policy.set_rule(&op.name, None).unwrap();
        settings.persist(&path).unwrap();
        assert_eq!(decision(&reload().policy, &op, true), Decision::Ask);
    }

    #[test]
    fn persistent_grants_fail_closed_and_only_apply_to_the_requested_operation() {
        use auris_session::agent_policy::Operation;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("agent.json");
        let mut settings = Connection::default();
        let sing = Operation::parse(
            "edit_project",
            &serde_json::json!({"command":{"action":"sing","track":1}}),
        )
        .unwrap();
        assert!(
            settings
                .grant(
                    &sing,
                    Language::English,
                    &dir.path().join("missing/agent.json")
                )
                .is_err()
        );
        assert!(settings.policy.allow.is_empty());
        settings
            .policy
            .set_rule("edit_project.*", Some(false))
            .unwrap();
        assert_eq!(
            settings
                .grant(&sing, Language::Japanese, &path)
                .unwrap_err(),
            Key::AgentPolicyForbidden.get(Language::Japanese)
        );
        assert!(!path.exists());
        settings.policy.set_rule("edit_project.*", None).unwrap();
        settings.grant(&sing, Language::English, &path).unwrap();
        let saved: Connection = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(saved.policy.allow, ["edit_project.sing"]);
        assert!(saved == settings);
    }

    #[test]
    fn effort_is_saved_per_provider_and_forwarded_to_worker_settings() {
        use auris_session::ReasoningEffort;
        let mut settings: Connection =
            serde_json::from_str(r#"{"server":"http://localhost:11434","model":"old"}"#).unwrap();
        assert_eq!(settings.preferences().effort, ReasoningEffort::Default);
        assert_eq!(settings.preferences().auto_compact_percent, None);
        settings.auto_compact_percent = Some(0);
        settings.context_tokens = Some(65536);
        settings.output_tokens = Some(8192);
        settings.profile_mut().effort = ReasoningEffort::High;
        settings.provider = Provider::Relay;
        assert_eq!(settings.preferences().effort, ReasoningEffort::Default);
        settings.profile_mut().effort = ReasoningEffort::Minimal;
        let mut restored: Connection =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert_eq!(restored.preferences().effort, ReasoningEffort::Minimal);
        assert_eq!(restored.preferences().provider, "openai");
        assert_eq!(restored.preferences().context_tokens, None);
        assert_eq!(restored.preferences().output_tokens, None);
        assert_eq!(restored.preferences().auto_compact_percent, Some(0));
        restored.provider = Provider::Ollama;
        assert_eq!(restored.preferences().effort, ReasoningEffort::High);
        assert_eq!(restored.preferences().provider, "ollama");
        assert_eq!(restored.preferences().context_tokens, Some(65536));
        assert_eq!(restored.preferences().output_tokens, Some(8192));
        assert_eq!(restored.preferences().model, "old");
    }

    #[test]
    fn saved_agent_rules_keep_existing_profiles_and_legacy_modes() {
        let mut settings: Connection = serde_json::from_str(
            r#"{"mode":"plan","server":"http://localhost:11434","model":"old","relay":{"server":"https://example.org","model":"another"}}"#
        ).unwrap();
        assert_eq!(settings.policy.mode, Mode::Plan);
        assert_eq!(settings.ollama.model, "old");
        assert_eq!(settings.relay.model, "another");
        settings
            .policy
            .set_rule("edit_project.list_voices", Some(true))
            .unwrap();
        settings
            .policy
            .set_rule("edit_project.sing", Some(false))
            .unwrap();
        let restored: Connection =
            serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
        assert!(restored == settings);
        let legacy: Connection =
            serde_json::from_str(r#"{"server":"http://localhost:11434","model":"old"}"#).unwrap();
        assert_eq!(legacy.policy.mode, Mode::Edit);
        assert!(legacy.policy.allow.is_empty());
    }
}
