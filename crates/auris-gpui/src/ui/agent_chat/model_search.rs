//! Ranked model-name completion, shared by keyboard candidates and command submission.

use auris_session::{AgentPreferences, ReasoningEffort};

#[cfg(target_os = "android")]
use crate::gpui;

/// Only identify explicit routes. A LAN endpoint can still forward requests to the cloud.
pub(crate) fn ollama_cloud(backend: &str, provider: &str, endpoint: &str, model: &str) -> bool {
    let model = model.trim();
    if !matches!(backend, "" | "rig")
        || !matches!(provider, "" | "ollama" | "openai")
        || model.is_empty()
    {
        return false;
    }
    if matches!(provider, "" | "ollama")
        && model.rsplit_once(':').is_some_and(|(name, tag)| {
            !name.is_empty() && (tag == "cloud" || tag.ends_with("-cloud"))
        })
    {
        return true;
    }
    url::Url::parse(endpoint.trim()).is_ok_and(|url| {
        url.scheme() == "https"
            && url.host_str() == Some("ollama.com")
            && url.username().is_empty()
            && url.password().is_none()
            && url.port().is_none()
    })
}

/// Explain the execution site before the user sends a brief or a message.
pub(crate) fn cloud_notice(
    prefs: &AgentPreferences,
    language: auris_i18n::Language,
) -> Option<gpui::Div> {
    use gpui::prelude::*;
    ollama_cloud(&prefs.backend, &prefs.provider, &prefs.url, &prefs.model).then(|| {
        gpui::div()
            .w_full()
            .flex_shrink_0()
            .text_sm()
            .child(auris_i18n::Key::AgentOllamaCloud.get(language))
    })
}

/// One model a provider reported serving.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ModelOption {
    /// The name the provider answers to.
    pub(crate) name: String,
    /// Its context window, when the provider says.
    pub(crate) context_length: Option<u64>,
    /// Human-readable model name supplied by the provider.
    pub(crate) display_name: Option<String>,
    /// Provider route when the option came from automatic discovery.
    pub(crate) connection: Option<auris_agent::ModelConnection>,
    /// Provider-reported reasoning levels, when present.
    pub(crate) efforts: Option<Vec<ReasoningEffort>>,
}

/// Picks a live fallback model when the remembered model is no longer served by its provider.
pub(crate) fn fallback_model(models: &[ModelOption], prefs: &AgentPreferences) -> Option<usize> {
    if prefs.model.trim().is_empty()
        || models.is_empty()
        || models.iter().any(|model| model.matches(prefs))
    {
        return None;
    }
    models
        .iter()
        .position(|model| {
            model
                .connection
                .as_ref()
                .is_some_and(|route| route.matches(prefs))
        })
        .or(Some(0))
}

impl ModelOption {
    pub(crate) fn label(&self) -> String {
        let name = self.display_name.as_deref().unwrap_or(&self.name);
        let name = if let Some(suffix) = name.strip_prefix("gpt-") {
            let mut words = suffix.split('-');
            let version = words.next().unwrap_or_default();
            let rest = words
                .map(|word| {
                    let mut chars = word.chars();
                    chars.next().map_or_else(String::new, |first| {
                        first.to_uppercase().chain(chars).collect::<String>()
                    })
                })
                .collect::<Vec<_>>()
                .join(" ");
            format!("GPT-{version} {rest}").trim().to_owned()
        } else {
            name.to_owned()
        };
        match &self.connection {
            Some(connection) => format!("{name} ({})", connection.label()),
            None => name,
        }
    }

    /// Discovery may mix local and remote routes for the same model name.
    pub(crate) fn picker_label(&self, fallback: &AgentPreferences) -> String {
        let cloud = if let Some(route) = &self.connection {
            ollama_cloud(&route.backend, &route.provider, &route.url, &self.name)
        } else {
            ollama_cloud(
                &fallback.backend,
                &fallback.provider,
                &fallback.url,
                &self.name,
            )
        };
        let mut label = self.label();
        if cloud {
            label.push_str(" · Ollama Cloud");
        }
        label
    }

    pub(crate) fn matches(&self, prefs: &AgentPreferences) -> bool {
        self.name == prefs.model
            && self
                .connection
                .as_ref()
                .is_none_or(|route| route.matches(prefs))
    }

    /// Makes this model the choice in `prefs`: its route, its name, and an effort it accepts.
    pub(crate) fn apply_to(&self, prefs: &mut AgentPreferences) {
        if let Some(route) = &self.connection {
            route.apply_to(prefs);
        }
        prefs.model.clone_from(&self.name);
        if self
            .efforts
            .as_ref()
            .is_some_and(|levels| !levels.contains(&prefs.effort))
        {
            prefs.effort = ReasoningEffort::Default;
        }
    }
}

/// Reads the one line `auris-agent models` prints into the picker's options.
///
/// A free function because it is a decision — what counts as a model, what counts as the
/// provider having failed — and the worker thread should carry none.
pub(crate) fn parse_model_list(line: &str) -> Result<Vec<ModelOption>, String> {
    let parsed: serde_json::Value =
        serde_json::from_str(line).map_err(|error| format!("not JSON: {error}"))?;
    if let Some(error) = parsed.get("error").and_then(|value| value.as_str()) {
        return Err(error.to_string());
    }
    let models = parsed
        .get("models")
        .and_then(|value| value.as_array())
        .ok_or("no models in the answer")?;
    Ok(models
        .iter()
        .filter_map(|model| {
            Some(ModelOption {
                name: model.get("name")?.as_str()?.to_string(),
                context_length: model.get("context_length").and_then(|value| value.as_u64()),
                display_name: model
                    .get("display_name")
                    .and_then(|value| value.as_str())
                    .map(str::to_owned),
                connection: model
                    .get("connection")
                    .and_then(|value| serde_json::from_value(value.clone()).ok()),
                efforts: model
                    .get("efforts")
                    .and_then(|value| value.as_array())
                    .map(|values| {
                        values
                            .iter()
                            .filter_map(|value| value.as_str().and_then(ReasoningEffort::named))
                            .collect()
                    }),
            })
        })
        .collect())
}

/// Qualify duplicate names so completing a row preserves its provider route.
pub(crate) fn command_name(index: usize, models: &[ModelOption]) -> String {
    let model = &models[index];
    if models
        .iter()
        .filter(|other| other.name == model.name)
        .count()
        > 1
        && let Some(connection) = &model.connection
    {
        format!("{}::{}", connection.label(), model.name)
    } else {
        model.name.clone()
    }
}

fn normalized(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Small rolling edit-distance table; adjacent transpositions count as one typo.
fn distance(left: &str, right: &str) -> usize {
    let left: Vec<_> = left.chars().collect();
    let right: Vec<_> = right.chars().collect();
    let mut previous: Vec<_> = (0..=right.len()).collect();
    let mut older = previous.clone();
    for (i, a) in left.iter().enumerate() {
        let mut row = vec![i + 1; right.len() + 1];
        for (j, b) in right.iter().enumerate() {
            row[j + 1] = (row[j] + 1)
                .min(previous[j + 1] + 1)
                .min(previous[j] + usize::from(a != b));
            if i > 0 && j > 0 && *a == right[j - 1] && left[i - 1] == *b {
                row[j + 1] = row[j + 1].min(older[j - 1] + 1);
            }
        }
        older = previous;
        previous = row;
    }
    previous[right.len()]
}

fn score(query: &str, name: &str) -> Option<(usize, usize)> {
    let name = normalized(name);
    if name == query {
        return Some((1, 0));
    }
    if name.starts_with(query) {
        return Some((2, name.len()));
    }
    if name.contains(query) {
        return Some((3, name.len()));
    }
    // Bound both work and tolerance: unrelated text must never select an arbitrary model.
    if query.chars().count() >= 3 && query.len() <= 256 && name.len() <= 512 {
        let edits = distance(query, &name);
        if edits <= (query.chars().count() / 4).clamp(1, 3) {
            return Some((4, edits));
        }
    }
    let mut characters = name.chars();
    if query.chars().count() >= 3 && query.chars().all(|c| characters.by_ref().any(|n| n == c)) {
        return Some((5, name.len()));
    }
    None
}

pub(crate) fn matches(query: &str, models: &[ModelOption]) -> Vec<usize> {
    let query = query.trim();
    if query.is_empty() {
        return (0..models.len()).collect();
    }
    let normalized_query = normalized(query);
    if normalized_query.is_empty() {
        return Vec::new();
    }
    let mut matches: Vec<_> = models
        .iter()
        .enumerate()
        .filter_map(|(index, model)| {
            let command = command_name(index, models);
            let rank =
                if command.eq_ignore_ascii_case(query) || model.name.eq_ignore_ascii_case(query) {
                    Some((0, 0))
                } else {
                    let short = model.name.rsplit('/').next().unwrap_or(&model.name);
                    [
                        Some(command.as_str()),
                        Some(model.name.as_str()),
                        Some(short),
                        Some(short.split(':').next().unwrap_or(short)),
                        model.display_name.as_deref(),
                    ]
                    .into_iter()
                    .flatten()
                    .filter_map(|name| score(&normalized_query, name))
                    .min()
                }?;
            Some((rank, command, index))
        })
        .collect();
    matches.sort();
    matches.into_iter().map(|(_, _, index)| index).collect()
}

/// A bare /model opens the picker. Only an argument can select a ranked result.
pub(crate) fn command_match(query: &str, models: &[ModelOption]) -> Option<usize> {
    if query.trim().is_empty() {
        return None;
    }
    matches(query, models).into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ollama_cloud_routes_do_not_confuse_other_providers_or_relay_hosts() {
        for model in ["gemma4:cloud", "gpt-oss:120b-cloud"] {
            assert!(ollama_cloud(
                "rig",
                "ollama",
                "http://localhost:11434",
                model
            ));
            assert!(!ollama_cloud("codex", "ollama", "", model));
            assert!(!ollama_cloud(
                "rig",
                "openai",
                "https://relay.example/v1",
                model
            ));
        }
        assert!(ollama_cloud(
            "",
            "openai",
            "https://OLLAMA.com/v1",
            "gemma4:31b"
        ));
        assert!(!ollama_cloud("rig", "ollama", "", "cloud-model:latest"));
        assert!(!ollama_cloud("rig", "ollama", "https://ollama.com", ""));
        for url in [
            "https://ollama.com.example/v1",
            "https://ollama.com@relay.example/v1",
            "https://relay.example/ollama.com",
            "http://localhost:11434",
        ] {
            assert!(!ollama_cloud("rig", "openai", url, "gemma4:31b"));
        }
    }

    #[test]
    fn fallback_requires_a_missing_selection_and_a_nonempty_listing() {
        let options = models();
        let mut prefs = AgentPreferences {
            model: String::new(),
            ..Default::default()
        };
        assert_eq!(fallback_model(&options, &prefs), None);
        prefs.model = "removed".into();
        assert_eq!(fallback_model(&[], &prefs), None);
        assert_eq!(fallback_model(&options, &prefs), Some(0));
        prefs.model = options[2].name.clone();
        assert_eq!(fallback_model(&options, &prefs), None);
    }

    #[test]
    fn fallback_prefers_the_saved_route_over_an_unrelated_first_result() {
        let mut options = models();
        let prefs = AgentPreferences {
            model: "removed".into(),
            ..Default::default()
        };
        options[2].connection = Some(auris_agent::ModelConnection::from_preferences(&prefs));
        assert_eq!(fallback_model(&options, &prefs), Some(2));
    }

    fn models() -> Vec<ModelOption> {
        [
            "lfm3:latest",
            "lfm3-audio:latest",
            "gemma4:26b",
            "org/lfm3-omni:latest",
        ]
        .into_iter()
        .map(|name| ModelOption {
            name: name.into(),
            ..Default::default()
        })
        .collect()
    }

    #[test]
    fn model_command_requires_an_argument_and_a_ranked_result() {
        let list = models();
        for query in ["", "  ", "???", "nonexistent-model"] {
            assert_eq!(command_match(query, &list), None);
        }
        assert_eq!(command_match("gemma4:26b", &list), Some(2));
        assert_eq!(command_match("lfm3-auido", &list), Some(1));
        assert_eq!(command_match("lfm3", &list), Some(0));
        assert_eq!(command_match("lfm3", &[]), None);
    }

    #[test]
    fn ranks_exact_partial_normalized_and_mistyped_names() {
        for query in [
            "lfm3-audio:latest",
            "LFM 3 Audio",
            "lfm3-auido",
            "lfm3-audi",
            "lfm3-aduiо",
        ] {
            assert_eq!(matches(query, &models()).first(), Some(&1), "{query}");
        }
        assert_eq!(matches("lfm3", &models()).first(), Some(&0));
        assert_eq!(matches("lfm3 omni", &models()).first(), Some(&3));
    }

    #[test]
    fn unrelated_and_punctuation_only_queries_have_no_match() {
        assert!(matches("nonexistent-model", &models()).is_empty());
        assert!(matches("???", &models()).is_empty());
        assert!(matches("モデル不存在", &models()).is_empty());
        assert_eq!(matches("", &models()), vec![0, 1, 2, 3]);
    }

    #[test]
    fn qualified_completion_keeps_duplicate_names_on_their_provider() {
        let models: Vec<_> = ["codex", "rig"]
            .into_iter()
            .map(|backend| ModelOption {
                name: "same-model".into(),
                connection: Some(auris_agent::ModelConnection {
                    backend: backend.into(),
                    provider: "ollama".into(),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .collect();
        assert_eq!(
            matches(&command_name(1, &models), &models).first(),
            Some(&1)
        );
    }
}
