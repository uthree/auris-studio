//! Shared presentation of persisted worker errors. Never modify the saved transcript.
use auris_i18n::{Key, Language, messages};

// Older conversations may include a parser diagnostic after the prefix.
fn plan_error(error: &str) -> Option<Key> {
    Some(match error {
        "No automatic singing voice is available for this workshop" => {
            Key::WorkshopVoiceUnavailable
        }
        "Empty director response" => Key::WorkshopPlanEmpty,
        "Incomplete director response" => Key::WorkshopPlanIncomplete,
        "Invalid director fields" => Key::WorkshopPlanFields,
        "Director response is too large" => Key::WorkshopPlanLarge,
        "Invalid or oversized composition assignments" => Key::WorkshopPlanAssignments,
        "Invalid director response" => Key::WorkshopPlanFormat,
        _ if error.starts_with("Invalid director response: ") => Key::WorkshopPlanFormat,
        _ if error.starts_with("Invalid director choices: ") => Key::WorkshopPlanChoices,
        _ => return None,
    })
}

// The OpenAI-compatible client appends an untrusted response body. Match
// the status line only and keep the original diagnostic in the transcript.
fn provider_status(error: &str) -> Option<Key> {
    let (status, _) = error
        .strip_prefix("ProviderResponseError: status ")?
        .split_once(": ")?;
    Some(match status {
        "401 Unauthorized" => Key::AgentHttpUnauthorized,
        "403 Forbidden" => Key::AgentHttpForbidden,
        "429 Too Many Requests" => Key::AgentHttpLimit,
        _ => return None,
    })
}

/// Localize stable worker diagnostics at display time, including restored candidates.
pub(crate) fn agent_error_text(error: &str, language: Language, workshop: bool) -> String {
    if workshop && let Some(key) = plan_error(error) {
        return key.get(language).to_owned();
    }
    // Match complete local diagnostics only. Leave quoted provider text intact.
    let local = match error {
        "Open the project's conversations first" => Some(Key::AgentConversationOpen),
        "A conversation operation is already in progress" => Some(Key::AgentConversationInProgress),
        "Conversation storage stopped" => Some(Key::AgentConversationStorageStopped),
        "That choice is closed" => Some(Key::AgentChoiceClosed),
        "That choice requires a different selection method" => Some(Key::AgentChoiceMethod),
        "Choose a valid answer first" => Some(Key::AgentChoiceValid),
        "That choice cannot be toggled" => Some(Key::AgentChoiceToggle),
        "Restore the conversation before sending messages" => Some(Key::AgentRestoreToSend),
        "Restore the conversation before summarizing it" => Some(Key::AgentRestoreToSummarize),
        "That queued reference cannot be removed" => Some(Key::AgentQueuedReferenceLocked),
        "That queued reference no longer exists" => Some(Key::AgentQueuedReferenceGone),
        "The queue is empty" => Some(Key::AgentQueueIsEmpty),
        "Model discovery stopped" => Some(Key::AgentDiscoveryStopped),
        "The operation is forbidden by the current policy." => Some(Key::AgentPolicyForbidden),
        _ => messages::agent_interruption(error).or_else(|| provider_status(error)),
    };
    if let Some(key) = local {
        return key.get(language).to_owned();
    }
    let limit = auris_agent::tool_calls::limit_from_error(error)
        .or_else(|| (workshop && error == "Candidate exceeded its tool budget").then_some(160));
    limit.map_or_else(
        || chatgpt_message(error, language).unwrap_or_else(|| error.to_owned()),
        |limit| messages::agent_tool_call_limit(language, limit, workshop),
    )
}

// Worker diagnostics use a fixed English sentence followed by technical fields.
// Match the complete sentence so unrelated errors and quoted user text pass through.
fn chatgpt_diagnostic(error: &str) -> Option<(Key, &str)> {
    let (message, fields) = error.split_once(" Stage ")?;
    let key = if message == Key::ChatGptFailureNetwork.get(Language::English) {
        match fields
            .strip_prefix("http. Transport ")
            .and_then(|s| s.split_once('.'))
            .map(|(reason, _)| reason)
        {
            Some("content_type") => Key::ChatGptFailureContentType,
            Some("connect" | "unreachable") => Key::ChatGptFailureConnect,
            Some("send") => Key::ChatGptFailureSend,
            Some("dns") => Key::ChatGptFailureDns,
            Some("certificate") => Key::ChatGptFailureCertificate,
            Some("tls") => Key::ChatGptFailureTls,
            Some("refused") => Key::ChatGptFailureRefused,
            Some("disconnected" | "http2") => Key::ChatGptFailureDisconnected,
            Some("timeout") => Key::ChatGptFailureTimeout,
            Some("response_body") => Key::ChatGptFailureDecode,
            Some("builder") => Key::ChatGptFailurePrepare,
            _ => Key::ChatGptFailureNetwork,
        }
    } else {
        [
            Key::ChatGptFailureTimeout,
            Key::ChatGptFailureInvalidModel,
            Key::ChatGptFailureParameter,
            Key::ChatGptFailureLimit,
            Key::ChatGptFailureDenied,
            Key::ChatGptFailureSignIn,
            Key::ChatGptFailureLong,
            Key::ChatGptFailureRate,
            Key::ChatGptFailureService,
            Key::ChatGptFailureUnavailable,
            Key::ChatGptFailureFormat,
            Key::ChatGptFailureSchema,
            Key::ChatGptFailureTruncated,
            Key::ChatGptFailurePrepare,
            Key::ChatGptFailureDecode,
            Key::ChatGptFailureQuota,
            Key::ChatGptFailureCredential,
            Key::ChatGptFailureRoute,
            Key::ChatGptFailureGrant,
            Key::ChatGptFailureEligibility,
            Key::ChatGptFailureCapability,
            Key::ChatGptFailureIncomplete,
            Key::ChatGptFailureNotFound,
            Key::ChatGptFailureTooLarge,
            Key::ChatGptFailureUnknownTool,
            Key::ChatGptFailureTool,
            Key::ChatGptFailureCancelled,
            Key::ChatGptFailureProvider,
            Key::ChatGptFailureTurn,
        ]
        .into_iter()
        .find(|key| key.get(Language::English) == message)?
    };
    let key = if matches!(
        key,
        Key::ChatGptFailureFormat | Key::ChatGptFailureParameter
    ) {
        rejection_hint(fields).map_or(key, |(_, hint)| hint)
    } else {
        key
    };
    Some((key, fields))
}

// A hint is a category inferred by the worker, never a raw provider message.
fn rejection_hint(fields: &str) -> Option<(&str, Key)> {
    let (_, suffix) = fields.split_once(". HTTP ")?;
    let (status, suffix) = suffix.split_once(". Hint ")?;
    if !matches!(status, "400" | "422") {
        return None;
    }
    let (hint, _) = suffix.split_once('.')?;
    let key = match hint {
        "missing_tool_output"
        | "unmatched_tool_output"
        | "call_id"
        | "tool_output"
        | "tool_call" => Key::ChatGptHintTool,
        "item_order" | "duplicate_item" | "input_item" => Key::ChatGptHintHistory,
        "encrypted_reasoning" => Key::ChatGptHintEncrypted,
        "reasoning" => Key::ChatGptHintReasoning,
        "context_limit" => Key::ChatGptFailureLong,
        "size_limit" => Key::ChatGptFailureTooLarge,
        "tool_schema" => Key::ChatGptFailureSchema,
        "unsupported" | "missing_field" => Key::ChatGptFailureParameter,
        _ => return None,
    };
    Some((hint, key))
}

/// Rebuild a short device report from known categories only. Do not include
/// provider identifiers, tool parameters, free text or any part of the request.
#[cfg(any(target_os = "android", test))]
pub(crate) fn chatgpt_report(error: &str) -> Option<String> {
    let (_, fields) = chatgpt_diagnostic(error)?;
    let (stage, tail) = fields.split_once('.')?;
    if !matches!(
        stage,
        "http"
            | "timeout"
            | "request"
            | "url"
            | "response"
            | "json"
            | "unknown_tool"
            | "tool"
            | "cancelled"
            | "provider"
            | "provider_response"
            | "memory"
            | "agent"
    ) {
        return None;
    }
    let mut report = format!("ChatGPT stage={stage}");
    if let Some((cause, _)) = tail
        .strip_prefix(" Transport ")
        .and_then(|s| s.split_once('.'))
        && matches!(
            cause,
            "content_type"
                | "connect"
                | "unreachable"
                | "send"
                | "dns"
                | "certificate"
                | "tls"
                | "refused"
                | "disconnected"
                | "http2"
                | "timeout"
                | "response_body"
                | "builder"
                | "unknown"
        )
    {
        report.push_str(&format!(" transport={cause}"));
    }
    if let Some((status, _)) = tail.strip_prefix(" HTTP ").and_then(|s| s.split_once('.'))
        && status.len() == 3
        && status.bytes().all(|b| b.is_ascii_digit())
        && matches!(status.as_bytes()[0], b'1'..=b'5')
    {
        report.push_str(&format!(" http={status}"));
        if let Some((hint, _)) = rejection_hint(fields) {
            report.push_str(&format!(" hint={hint}"));
        }
    }
    Some(report)
}

fn chatgpt_message(error: &str, language: Language) -> Option<String> {
    let (key, fields) = chatgpt_diagnostic(error)?;
    Some(format!("{}\nStage {fields}", key.get(language)))
}

/// Only static translations may leave the app. Never forward provider text,
/// tool parameters, diagnostic suffixes or conversation content to Android.
#[cfg(any(target_os = "android", test))]
pub(crate) fn notification_failure(
    count: u64,
    error: Option<&str>,
    language: Language,
    workshop: bool,
) -> String {
    if count > 1 {
        return Key::MobileGenerationMultipleFailures
            .get(language)
            .replace("{count}", &count.to_string());
    }
    error
        .and_then(|text| {
            plan_error(text)
                .filter(|_| workshop)
                .or_else(|| messages::agent_interruption(text))
                .or_else(|| provider_status(text))
                .or_else(|| chatgpt_diagnostic(text).map(|(key, _)| key))
        })
        .unwrap_or(Key::MobileGenerationFailureDetails)
        .get(language)
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chatgpt_reports_exclude_ids_and_unknown_fields_and_localize_rejections() {
        let en = Language::English;
        let ja = Language::Japanese;
        let fail = Key::ChatGptFailureFormat.get(en);
        for (hint, key) in [
            ("missing_tool_output", Key::ChatGptHintTool),
            ("duplicate_item", Key::ChatGptHintHistory),
            ("encrypted_reasoning", Key::ChatGptHintEncrypted),
            ("reasoning", Key::ChatGptHintReasoning),
            ("context_limit", Key::ChatGptFailureLong),
            ("size_limit", Key::ChatGptFailureTooLarge),
            ("tool_schema", Key::ChatGptFailureSchema),
        ] {
            let error = format!(
                "{fail} Stage http. HTTP 400. Hint {hint}. Parameter secret. Request ID private."
            );
            assert_eq!(
                chatgpt_report(&error).unwrap(),
                format!("ChatGPT stage=http http=400 hint={hint}")
            );
            for workshop in [true, false] {
                assert!(agent_error_text(&error, ja, workshop).starts_with(key.get(ja)));
                assert_eq!(
                    notification_failure(1, Some(&error), ja, workshop),
                    key.get(ja)
                );
            }
        }
        let network = Key::ChatGptFailureNetwork.get(en);
        for (fields, report) in [
            ("http. Transport dns. token", "http transport=dns"),
            ("http. Transport arbitrary. Code hidden.", "http"),
            ("http. HTTP 422. Hint secret.", "http http=422"),
            ("http. HTTP 401. Hint reasoning.", "http http=401"),
            ("http. HTTP 400secret.", "http"),
        ] {
            assert_eq!(
                chatgpt_report(&format!("{network} Stage {fields}")).unwrap(),
                format!("ChatGPT stage={report}")
            );
        }
        assert!(chatgpt_report(&format!("{network} Stage secret.")).is_none());
        assert!(chatgpt_report("user text Stage http.").is_none());
    }

    #[test]
    fn plan_errors_are_localized_without_repeating_model_output() {
        for (raw, key) in [
            (
                "Invalid director response: unknown field secret",
                Key::WorkshopPlanFormat,
            ),
            ("Invalid director response", Key::WorkshopPlanFormat),
            ("Incomplete director response", Key::WorkshopPlanIncomplete),
            ("Empty director response", Key::WorkshopPlanEmpty),
            ("Director response is too large", Key::WorkshopPlanLarge),
            ("Invalid director fields", Key::WorkshopPlanFields),
            ("Invalid director choices: secret", Key::WorkshopPlanChoices),
            (
                "Invalid or oversized composition assignments",
                Key::WorkshopPlanAssignments,
            ),
        ] {
            for lang in [Language::English, Language::Japanese] {
                assert_eq!(agent_error_text(raw, lang, true), key.get(lang));
                assert_eq!(
                    notification_failure(1, Some(raw), lang, true),
                    key.get(lang)
                );
                assert_eq!(agent_error_text(raw, lang, false), raw);
                let quote = format!("Provider said {raw}");
                assert_eq!(agent_error_text(&quote, lang, true), quote);
            }
        }
    }

    #[test]
    fn notification_never_includes_diagnostics_or_unrecognized_text() {
        let raw = format!(
            "{} Stage http. Transport refused. secret",
            Key::ChatGptFailureNetwork.get(Language::English)
        );
        for lang in [Language::English, Language::Japanese] {
            assert_eq!(
                notification_failure(1, Some(&raw), lang, false),
                Key::ChatGptFailureRefused.get(lang)
            );
            assert_eq!(
                notification_failure(1, Some("The agent disconnected"), lang, false),
                Key::AgentWorkerDisconnected.get(lang)
            );
            for error in [None, Some("secret"), Some("The agent disconnected: secret")] {
                assert_eq!(
                    notification_failure(1, error, lang, false),
                    Key::MobileGenerationFailureDetails.get(lang)
                );
            }
            let multiple = notification_failure(3, Some(&raw), lang, false);
            assert!(
                multiple.contains('3') && !multiple.contains("secret") && !multiple.contains('{')
            );
        }
    }

    #[test]
    fn provider_http_errors_use_only_the_status_in_chat_and_notifications() {
        for (status, key) in [
            ("401 Unauthorized", Key::AgentHttpUnauthorized),
            ("403 Forbidden", Key::AgentHttpForbidden),
            ("429 Too Many Requests", Key::AgentHttpLimit),
        ] {
            let error = format!("ProviderResponseError: status {status}: private response");
            for lang in [Language::Japanese, Language::English] {
                for workshop in [false, true] {
                    assert_eq!(agent_error_text(&error, lang, workshop), key.get(lang));
                    assert_eq!(
                        notification_failure(1, Some(&error), lang, workshop),
                        key.get(lang)
                    );
                    let quote = format!("Other error: {error}");
                    assert_eq!(agent_error_text(&quote, lang, workshop), quote);
                }
            }
        }
        assert!(
            provider_status("ProviderResponseError: status 500 Error: 429 Too Many Requests")
                .is_none()
        );
    }

    #[test]
    fn conversation_errors_follow_the_display_language() {
        for key in [
            Key::AgentConversationOpen,
            Key::AgentConversationInProgress,
            Key::AgentConversationStorageStopped,
            Key::AgentChoiceClosed,
            Key::AgentChoiceMethod,
            Key::AgentChoiceValid,
            Key::AgentChoiceToggle,
            Key::AgentRestoreToSend,
            Key::AgentRestoreToSummarize,
            Key::AgentQueuedReferenceLocked,
            Key::AgentQueuedReferenceGone,
            Key::AgentQueueIsEmpty,
            Key::AgentDiscoveryStopped,
            Key::AgentPolicyForbidden,
        ] {
            let raw = key.get(Language::English);
            let translated = agent_error_text(raw, Language::Japanese, false);
            assert_eq!(translated, key.get(Language::Japanese));
            assert_ne!(translated, raw);
            assert_eq!(agent_error_text(raw, Language::English, false), raw);
            let quoted = format!("Provider said {raw}");
            assert_eq!(agent_error_text(&quoted, Language::Japanese, false), quoted);
        }
    }

    #[test]
    fn interrupted_turns_keep_the_reason_when_reopened_in_another_language() {
        for (raw, key) in [
            ("The agent disconnected", Key::AgentWorkerDisconnected),
            ("The agent is disconnected", Key::AgentWorkerDisconnected),
            (
                "The document changed during the agent operation; retry it",
                Key::AgentDocumentChanged,
            ),
            (
                "Agent operation interrupted by recording.",
                Key::AgentRecordingInterrupted,
            ),
            (
                "Agent operation interrupted",
                Key::AgentConversationInterrupted,
            ),
        ] {
            for workshop in [true, false] {
                for lang in [Language::Japanese, Language::English] {
                    assert_eq!(agent_error_text(raw, lang, workshop), key.get(lang));
                    let quoted = format!("Provider said {raw}");
                    assert_eq!(agent_error_text(&quoted, lang, workshop), quoted);
                }
            }
        }
    }

    #[test]
    fn connection_guidance_changes_language_without_losing_the_diagnostic() {
        let fields = "Stage http. Transport refused.";
        let raw =
            format!("The ChatGPT connection failed while sending or receiving data. {fields}");
        for workshop in [true, false] {
            for lang in [Language::Japanese, Language::English] {
                let shown = agent_error_text(&raw, lang, workshop);
                assert!(shown.starts_with(Key::ChatGptFailureRefused.get(lang)));
                assert!(shown.ends_with(fields));
            }
        }
        let unrelated = format!("Other failure. {fields}");
        assert_eq!(
            agent_error_text(&unrelated, Language::Japanese, false),
            unrelated
        );
    }

    #[test]
    fn transport_and_tool_failures_keep_their_diagnostics_in_both_views() {
        for (message, fields, key) in [
            (
                Key::ChatGptFailureNetwork,
                "Stage http. Transport content_type.",
                Key::ChatGptFailureContentType,
            ),
            (
                Key::ChatGptFailureNetwork,
                "Stage http. Transport unreachable.",
                Key::ChatGptFailureConnect,
            ),
            (
                Key::ChatGptFailureNetwork,
                "Stage http. Transport send.",
                Key::ChatGptFailureSend,
            ),
            (
                Key::ChatGptFailureNetwork,
                "Stage http. Transport unknown.",
                Key::ChatGptFailureNetwork,
            ),
            (
                Key::ChatGptFailureTool,
                "Stage tool.",
                Key::ChatGptFailureTool,
            ),
            (
                Key::ChatGptFailureTooLarge,
                "Stage http. HTTP 413.",
                Key::ChatGptFailureTooLarge,
            ),
        ] {
            let raw = format!("{} {fields}", message.get(Language::English));
            for workshop in [true, false] {
                let shown = agent_error_text(&raw, Language::Japanese, workshop);
                assert_eq!(shown, format!("{}\n{fields}", key.get(Language::Japanese)));
                let quoted = format!("Provider said {raw}");
                assert_eq!(
                    agent_error_text(&quoted, Language::Japanese, workshop),
                    quoted
                );
            }
        }
    }

    #[test]
    fn plan_limit_keeps_status_and_does_not_suggest_network_retries() {
        let fields = "Stage http. HTTP 429. Code subscription_sharing_usage_limit_exceeded.";
        let raw = format!(
            "This ChatGPT plan usage limit has been reached. Check Usage in ChatGPT settings. {fields}"
        );
        let shown = agent_error_text(&raw, Language::Japanese, true);
        assert!(shown.starts_with(Key::ChatGptFailureLimit.get(Language::Japanese)));
        assert!(shown.ends_with(fields));
    }
}
