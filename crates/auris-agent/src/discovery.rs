//! Discover installed and configured model providers without starting inference.

use crate::*;
use auris_session::AgentPreferences;
use serde::{Deserialize, Serialize};

/// Routing information for a discovered model; API key values never leave the environment.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelConnection {
    /// Worker runtime: `codex`, `claude`, `opencode`, `antigravity`, or `rig`.
    pub backend: String,
    /// API dialect for rig: `ollama` or `openai`.
    pub provider: String,
    /// API endpoint override; empty uses the provider default.
    pub url: String,
    /// Name of the environment variable containing an API key.
    pub api_key_env: String,
}

impl ModelConnection {
    /// Capture only connection settings, leaving permissions and generation settings live.
    pub fn from_preferences(prefs: &AgentPreferences) -> Self {
        Self {
            backend: match prefs.backend.as_str() {
                "codex" => "codex",
                "claude" => "claude",
                "opencode" => "opencode",
                "antigravity" => "antigravity",
                _ => "rig",
            }
            .into(),
            provider: if prefs.provider == "openai" {
                "openai"
            } else {
                "ollama"
            }
            .into(),
            url: prefs.url.clone(),
            api_key_env: prefs.api_key_env.clone(),
        }
    }

    /// Apply a model's routing without changing the document's permissions or model limits.
    pub fn apply_to(&self, prefs: &mut AgentPreferences) {
        prefs.backend.clone_from(&self.backend);
        // CLI backends keep the API configuration available for the next discovery.
        if !matches!(
            self.backend.as_str(),
            "codex" | "claude" | "opencode" | "antigravity"
        ) {
            prefs.provider.clone_from(&self.provider);
            prefs.url.clone_from(&self.url);
            prefs.api_key_env.clone_from(&self.api_key_env);
        }
    }

    /// Provider name displayed next to models in the shared picker.
    pub fn label(&self) -> String {
        let provider = match (self.backend.as_str(), self.provider.as_str()) {
            ("codex", _) => "Codex",
            ("claude", _) => "Claude Code",
            ("opencode", _) => "OpenCode",
            ("antigravity", _) => "Antigravity CLI",
            (_, "openai") => "OpenAI compatible",
            _ => "Ollama",
        };
        if !matches!(
            self.backend.as_str(),
            "codex" | "claude" | "opencode" | "antigravity"
        ) && !self.url.is_empty()
            && let Ok(url) = reqwest::Url::parse(&self.url)
            && let Some(host) = url.host_str()
        {
            let port = url
                .port()
                .map(|port| format!(":{port}"))
                .unwrap_or_default();
            return format!("{provider} · {host}{port}");
        }
        provider.to_owned()
    }

    /// Whether this route is selected, ignoring API settings for CLI backends.
    pub fn matches(&self, prefs: &AgentPreferences) -> bool {
        let current = Self::from_preferences(prefs);
        if matches!(
            self.backend.as_str(),
            "codex" | "claude" | "opencode" | "antigravity"
        ) {
            current.backend == self.backend
        } else {
            *self == current
        }
    }
}

fn candidates(prefs: &AgentPreferences, openai_key: bool) -> Vec<AgentPreferences> {
    let mut configured = prefs.clone();
    if let Some(endpoint) = &prefs.discovery_endpoint {
        configured.provider.clone_from(&endpoint.provider);
        configured.url.clone_from(&endpoint.url);
        configured.api_key_env.clone_from(&endpoint.api_key_env);
    }
    let prefs = &configured;
    let mut codex = prefs.clone();
    codex.backend = "codex".into();
    let mut ollama = prefs.clone();
    ollama.backend = "rig".into();
    ollama.provider = "ollama".into();
    ollama.url.clear();
    ollama.api_key_env.clear();
    let mut claude = prefs.clone();
    claude.backend = "claude".into();
    let mut opencode = prefs.clone();
    opencode.backend = "opencode".into();
    let mut antigravity = prefs.clone();
    antigravity.backend = "antigravity".into();
    let mut result = vec![codex, ollama, claude, opencode, antigravity];
    if prefs.provider == "openai" || !prefs.url.is_empty() || !prefs.api_key_env.is_empty() {
        let mut api = prefs.clone();
        api.backend = "rig".into();
        api.provider = if prefs.provider == "openai" {
            "openai"
        } else {
            "ollama"
        }
        .into();
        result.push(api);
    }
    if prefs.provider != "openai" && openai_key {
        let mut openai = prefs.clone();
        openai.backend = "rig".into();
        openai.provider = "openai".into();
        openai.url.clear();
        openai.api_key_env.clear();
        result.push(openai);
    }
    result
}

async fn discover(prefs: AgentPreferences) -> Result<String, String> {
    discover_candidates(candidates(
        &prefs,
        std::env::var_os("OPENAI_API_KEY").is_some(),
    ))
    .await
}

async fn discover_candidates(candidates: Vec<AgentPreferences>) -> Result<String, String> {
    let mut pending = tokio::task::JoinSet::new();
    for candidate in candidates {
        pending.spawn(async move {
            let connection = ModelConnection::from_preferences(&candidate);
            let answer = tokio::time::timeout(MODEL_LIST_PATIENCE, async {
                match candidate.backend.as_str() {
                    "codex" => backends::codex::list_models(&candidate).await,
                    "claude" => backends::claude::list_models(&candidate).await,
                    "opencode" => backends::opencode::list_models(&candidate).await,
                    "antigravity" => backends::antigravity::list_models(&candidate).await,
                    _ => {
                        let Command::Models(options) = parse_command(
                            &["models".into()],
                            &|name| std::env::var(name).ok(),
                            &candidate,
                        )?
                        else {
                            return Err("Expected model listing settings".into());
                        };
                        list_models(&options).await
                    }
                }
            })
            .await
            .map_err(|_| "Model discovery timed out".to_string())
            .and_then(|answer| answer);
            (connection, answer)
        });
    }
    let mut models = Vec::new();
    let mut errors = Vec::new();
    while let Some(result) = pending.join_next().await {
        let (connection, answer) = result.map_err(|error| error.to_string())?;
        match answer.and_then(|line| {
            serde_json::from_str::<serde_json::Value>(&line).map_err(|error| error.to_string())
        }) {
            Ok(listing) => {
                if let Some(entries) = listing["models"].as_array() {
                    for entry in entries {
                        if !entry["name"]
                            .as_str()
                            .is_some_and(|name| !name.trim().is_empty())
                        {
                            continue;
                        }
                        let mut entry = entry.clone();
                        entry["connection"] =
                            serde_json::to_value(&connection).map_err(|error| error.to_string())?;
                        models.push(entry);
                    }
                }
            }
            Err(error) => errors.push(format!("{}: {error}", connection.label())),
        }
    }
    models.sort_by(|a, b| {
        a["connection"]["backend"]
            .as_str()
            .cmp(&b["connection"]["backend"].as_str())
            .then_with(|| {
                a["connection"]["provider"]
                    .as_str()
                    .cmp(&b["connection"]["provider"].as_str())
            })
    });
    if models.is_empty() && !errors.is_empty() {
        return Err(errors.join("\n"));
    }
    Ok(serde_json::json!({"models":models}).to_string())
}

/// List models from only the explicitly selected endpoint. No environment keys,
/// fallback providers, local CLI probes or inference requests are used.
pub fn list_selected_models(
    prefs: AgentPreferences,
    credential: Option<String>,
) -> Result<std::sync::mpsc::Receiver<Result<String, String>>, String> {
    selected_catalog(prefs, credential, true)
}

/// Check the selected endpoint with only the catalog request. No per-model
/// inspection is needed to count entries in the settings panel.
pub fn check_selected_provider(
    prefs: AgentPreferences,
    credential: Option<String>,
) -> Result<std::sync::mpsc::Receiver<Result<String, String>>, String> {
    selected_catalog(prefs, credential, false)
}

fn selected_catalog(
    prefs: AgentPreferences,
    credential: Option<String>,
    fetch_details: bool,
) -> Result<std::sync::mpsc::Receiver<Result<String, String>>, String> {
    if prefs.url.trim().is_empty() {
        return Err("Choose a server before listing models.".into());
    }
    let options = match prefs.provider.as_str() {
        "openai" => backends::Backend::relay_options(&prefs, credential, true)?,
        "ollama" if credential.is_none() => {
            let Command::Models(options) = parse_command(&["models".into()], &|_| None, &prefs)?
            else {
                return Err("Expected model listing settings".into());
            };
            options
        }
        _ => return Err("Invalid provider or credential for model listing.".into()),
    };
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("auris-selected-models".into())
        .spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|e| e.to_string())
                .and_then(|runtime| {
                    runtime.block_on(async {
                        tokio::time::timeout(
                            std::time::Duration::from_secs(15),
                            list_models_with_client(
                                &options,
                                reqwest::Client::builder()
                                    .redirect(reqwest::redirect::Policy::none())
                                    .build()
                                    .map_err(|error| error.to_string())?,
                                fetch_details,
                            ),
                        )
                        .await
                        .map_err(|_| "Model listing timed out".to_owned())?
                    })
                });
            let _ = sender.send(result);
        })
        .map_err(|e| e.to_string())?;
    Ok(receiver)
}

/// Probe signed-in CLIs, local Ollama and the configured API on a background thread.
/// A failed provider does not hide models returned by another provider.
pub fn discover_models_background(
    prefs: AgentPreferences,
) -> std::sync::mpsc::Receiver<Result<String, String>> {
    let (sender, receiver) = std::sync::mpsc::channel();
    let failed = sender.clone();
    if let Err(error) = std::thread::Builder::new()
        .name("auris-model-discovery".into())
        .spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?
                    .block_on(discover(prefs))
            }))
            .unwrap_or_else(|_| Err("Model discovery worker panicked".into()));
            let _ = sender.send(result);
        })
    {
        let _ = failed.send(Err(error.to_string()));
    }
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_model_checks_reject_error_catalogs() {
        use std::io::{Read, Write};
        for (provider, status) in [("ollama", 503), ("openai", 302)] {
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let prefs = AgentPreferences {
                provider: provider.into(),
                url: format!("http://{}", server.local_addr().unwrap()),
                ..Default::default()
            };
            let result = check_selected_provider(prefs, None).unwrap();
            let responder = std::thread::spawn(move || {
                let (mut client, _) = server.accept().unwrap();
                let mut buf = [0; 2048];
                let n = client.read(&mut buf).unwrap();
                assert!(buf[..n].starts_with(b"GET "));
                let body = r#"{"models":[],"data":[]}"#;
                write!(client,"HTTP/1.1 {status} Error\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).unwrap();
            });
            let error = result
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap_err();
            responder.join().unwrap();
            assert!(error.contains(&format!("HTTP {status}")));
        }
    }

    #[test]
    fn selected_model_lists_need_no_model_or_inference() {
        for (provider, response) in [
            (
                "openai",
                r#"{"data":[{"id":"voice-test","context_length":8192}]}"#,
            ),
            (
                "ollama",
                r#"{"models":[{"name":"voice-test","details":{"context_length":8192}}]}"#,
            ),
        ] {
            let (url, seen) = crate::tests::mock_server(vec![response.into()]);
            let prefs = AgentPreferences {
                provider: provider.into(),
                url,
                ..Default::default()
            };
            assert!(list_selected_models(prefs.clone(), Some("secret".into())).is_err());
            let response = list_selected_models(prefs, None)
                .unwrap()
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .unwrap();
            let list: serde_json::Value = serde_json::from_str(&response).unwrap();
            assert_eq!(list["models"][0]["name"], "voice-test");
            assert_eq!(seen.lock().unwrap().len(), 1);
        }
    }

    #[test]
    fn antigravity_route_preserves_api_settings_and_executable() {
        let prefs = AgentPreferences {
            backend: "antigravity".into(),
            antigravity_path: "C:/Tools/agy.exe".into(),
            provider: "openai".into(),
            url: "https://example.invalid/v1".into(),
            api_key_env: "PRIVATE_KEY".into(),
            ..Default::default()
        };
        let connection = ModelConnection::from_preferences(&prefs);
        assert_eq!(connection.label(), "Antigravity CLI");
        assert!(connection.matches(&prefs));
        let mut selected = prefs.clone();
        connection.apply_to(&mut selected);
        assert_eq!(selected, prefs);
        assert!(
            candidates(&prefs, false)
                .iter()
                .any(|route| route.backend == "antigravity"
                    && route.antigravity_path == prefs.antigravity_path)
        );
    }

    #[test]
    fn claude_route_retains_its_runtime_and_api_configuration() {
        let prefs = AgentPreferences {
            backend: "claude".into(),
            claude_path: "C:/Tools/claude.exe".into(),
            provider: "openai".into(),
            url: "https://example.invalid/v1".into(),
            api_key_env: "PRIVATE_KEY".into(),
            ..Default::default()
        };
        let route = ModelConnection::from_preferences(&prefs);
        assert_eq!(route.backend, "claude");
        assert_eq!(route.label(), "Claude Code");
        let mut selected = prefs.clone();
        selected.url = "https://other.invalid/v1".into();
        assert!(route.matches(&selected));
        let before = selected.clone();
        route.apply_to(&mut selected);
        assert_eq!(selected, before);
        let routes = candidates(&prefs, false);
        assert!(
            routes.iter().any(|candidate| candidate.backend == "claude"
                && candidate.claude_path == prefs.claude_path)
        );
    }

    #[test]
    fn opencode_route_preserves_the_api_connection_and_executable() {
        let prefs = AgentPreferences {
            backend: "opencode".into(),
            opencode_path: "C:/Tools/opencode.exe".into(),
            provider: "openai".into(),
            url: "https://example.invalid/v1".into(),
            api_key_env: "PRIVATE_KEY".into(),
            ..Default::default()
        };
        let route = ModelConnection::from_preferences(&prefs);
        assert_eq!(route.backend, "opencode");
        assert_eq!(route.label(), "OpenCode");
        let mut selected = prefs.clone();
        selected.backend = "rig".into();
        selected.url = "https://other.invalid/v1".into();
        route.apply_to(&mut selected);
        assert!(route.matches(&selected));
        assert_eq!(selected.url, "https://other.invalid/v1");
        assert_eq!(selected.opencode_path, prefs.opencode_path);
        assert!(
            candidates(&prefs, false)
                .iter()
                .any(|candidate| candidate.backend == "opencode"
                    && candidate.opencode_path == prefs.opencode_path)
        );
    }

    #[tokio::test]
    async fn an_unavailable_backend_does_not_hide_a_working_provider() {
        let (url, _seen) = crate::tests::mock_server(vec![
            r#"{"models":[{"name":"fixture","details":{"context_length":32768}}]}"#.into(),
        ]);
        let prefs = AgentPreferences {
            provider: "ollama".into(),
            url: url.clone(),
            ..Default::default()
        };
        let unavailable = AgentPreferences {
            backend: "codex".into(),
            codex_path: "/does-not-exist/codex.exe".into(),
            ..Default::default()
        };
        let unavailable_claude = AgentPreferences {
            backend: "claude".into(),
            claude_path: "/does-not-exist/claude.exe".into(),
            ..Default::default()
        };
        let unavailable_opencode = AgentPreferences {
            backend: "opencode".into(),
            opencode_path: "/does-not-exist/opencode.exe".into(),
            ..Default::default()
        };
        let unavailable_antigravity = AgentPreferences {
            backend: "antigravity".into(),
            antigravity_path: "/does-not-exist/agy.exe".into(),
            ..Default::default()
        };
        let listed = discover_candidates(vec![
            unavailable,
            unavailable_claude,
            unavailable_opencode,
            unavailable_antigravity,
            prefs,
        ])
        .await
        .unwrap();
        let listed: serde_json::Value = serde_json::from_str(&listed).unwrap();
        assert_eq!(listed["models"][0]["name"], "fixture");
        assert_eq!(listed["models"][0]["connection"]["url"], url);
    }

    #[test]
    fn discovery_separates_custom_api_credentials_from_local_ollama() {
        let prefs = AgentPreferences {
            backend: "codex".into(),
            provider: "openai".into(),
            url: "https://example.invalid/v1".into(),
            api_key_env: "PRIVATE_KEY".into(),
            ..Default::default()
        };
        let routes = candidates(&prefs, false);
        assert_eq!(routes.len(), 6);
        assert!(routes[1].url.is_empty() && routes[1].api_key_env.is_empty());
        let api = routes
            .iter()
            .find(|route| route.backend == "rig" && route.provider == "openai")
            .unwrap();
        assert_eq!(api.url, prefs.url);
        assert_eq!(api.api_key_env, prefs.api_key_env);
        let mut selected = prefs.clone();
        ModelConnection::from_preferences(&routes[0]).apply_to(&mut selected);
        assert_eq!(selected, prefs);
    }
}
