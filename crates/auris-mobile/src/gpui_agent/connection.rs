//! Android agent connection profiles and endpoint-bound relay authentication.

#[cfg(target_os = "android")]
use crate::gpui_roll::ui_language;
#[cfg(target_os = "android")]
use auris_i18n::Key;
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
}

#[cfg(target_os = "android")]
impl Provider {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Ollama => "Ollama",
            Self::Relay => Key::AgentRelayProvider.get(ui_language()),
        }
    }

    pub(super) fn dialect(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::Relay => "openai",
        }
    }
}

#[derive(Clone, Default, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Profile {
    pub(super) server: String,
    pub(super) model: String,
}

#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct Connection {
    #[serde(default)]
    pub(super) provider: Provider,
    #[serde(flatten)]
    pub(super) policy: auris_session::agent_policy::Policy,
    #[serde(flatten)]
    ollama: Profile,
    #[serde(default)]
    relay: Profile,
}

impl Default for Connection {
    fn default() -> Self {
        Self {
            provider: Provider::Ollama,
            policy: Default::default(),
            ollama: Profile {
                server: "http://127.0.0.1:11434".into(),
                model: String::new(),
            },
            relay: Profile::default(),
        }
    }
}

#[cfg(target_os = "android")]
impl Connection {
    pub(super) fn profile(&self) -> &Profile {
        match self.provider {
            Provider::Ollama => &self.ollama,
            Provider::Relay => &self.relay,
        }
    }

    pub(super) fn profile_mut(&mut self) -> &mut Profile {
        match self.provider {
            Provider::Ollama => &mut self.ollama,
            Provider::Relay => &mut self.relay,
        }
    }

    pub(super) fn check_ready(&self) -> Result<(), String> {
        let profile = self.profile();
        if profile.model.is_empty() || profile.server.is_empty() {
            return Err(Key::AgentConnectionIncomplete.get(ui_language()).into());
        }
        if self.provider == Provider::Relay {
            auris_agent::relay_url(&profile.server, false)?;
        }
        Ok(())
    }

    pub(super) fn set_server(&mut self, value: &str) -> Result<(), String> {
        let server = match self.provider {
            Provider::Relay => auris_agent::relay_url(value, false)?.to_string(),
            Provider::Ollama => {
                let url = url::Url::parse(value).map_err(|_| "Enter a valid Ollama server URL.")?;
                if url.scheme() != "http"
                    || url.host().is_none()
                    || !url.username().is_empty()
                    || url.password().is_some()
                    || url.query().is_some()
                    || url.fragment().is_some()
                {
                    return Err(
                        "Enter an HTTP Ollama URL without credentials or query parameters.".into(),
                    );
                }
                value.to_owned()
            }
        };
        self.profile_mut().server = server;
        Ok(())
    }

    pub(super) fn credential(&self) -> Result<Option<String>, String> {
        let endpoint = &self.profile().server;
        mobile_jni::with_env(|env| {
            let activity = mobile_jni::activity(env)?;
            let result = (|| -> jni::errors::Result<_> {
                let endpoint = env.new_string(endpoint)?;
                let returned = env
                    .call_method(
                        &activity,
                        jni_str!("readAgentCredential"),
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
                Key::AgentRelayTokenReadFailed.get(ui_language()).into()
            })
        })
    }

    pub(super) fn write_credential(&self, value: &str) -> Result<(), String> {
        let endpoint = &self.profile().server;
        auris_agent::relay_url(endpoint, !value.is_empty())?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use auris_session::agent_policy::Mode;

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
