//! ChatGPT plan inference over the public Responses API.

mod diagnostics;
use super::*;
use rig::completion::PromptError;
use rig_core::driver::Model;
use rig_core::error::{EncodeError, ProviderError};
use rig_core::http_client::DynHttpClient;
use rig_core::operation::Completion;
use rig_core::providers::openai::responses_api::{
    streaming::{ResponsesDecoder, ResponsesEvent},
    wire::Responses,
};
use rig_core::wire::{
    Body, Decoder, Descriptor, Encoded, Flow, Mode, Out, Wire, WireEvent, WireFrame,
};
use serde_json::{Value, json};

const BASE: &str = "https://api.openai.com/v1";
const NAMESPACE: &str = "auris";
const INCOMPLETE: &str = "The ChatGPT response was incomplete.";

pub(super) fn options(
    prefs: &auris_session::AgentPreferences,
    access_token: String,
) -> Result<Options, String> {
    if !matches!(prefs.backend.as_str(), "" | "rig") || prefs.provider != "chatgpt" {
        return Err("Expected a ChatGPT connection.".into());
    }
    if access_token.is_empty() || !access_token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err("Sign in with ChatGPT to use this connection.".into());
    }
    let mut prefs = prefs.clone();
    // The ordinary settings parser supplies the shared tool limits. No saved URL or
    // environment key participates in this route.
    prefs.provider = "openai".into();
    prefs.url.clear();
    prefs.api_key_env.clear();
    prefs.fast_mode = false;
    let Command::Run(mut options) = parse_command(&[], &|_| None, &prefs)? else {
        return Err("Expected ChatGPT model settings.".into());
    };
    options.provider = Provider::ChatGpt;
    options.key = Some(Secret::from(access_token));
    Ok(options)
}

pub(super) fn token(options: &Options) -> Option<&str> {
    (options.provider == Provider::ChatGpt)
        .then_some(options.key.as_ref())
        .flatten()
        .map(Secret::expose)
}

pub(super) fn builder(options: &Options) -> Result<AgentBuilder, String> {
    builder_at(options, BASE)
}

fn builder_at(options: &Options, base: &str) -> Result<AgentBuilder, String> {
    let key = options
        .key
        .clone()
        .filter(|key| !key.is_empty())
        .ok_or("Sign in with ChatGPT to use this connection.")?;
    let provider = OpenAIConfig::new(key).with_base_url(base);
    // Android streams can be reset by HTTP/2 intermediaries before a response
    // arrives. Negotiate HTTP/1.1 up front, never replay a generation POST.
    let mut client = http_client_builder().redirect(reqwest::redirect::Policy::none());
    if cfg!(target_os = "android") {
        client = client.http1_only();
    }
    let client: rig::http_client::ReqwestClient = client.build().map_err(|e| e.to_string())?.into();
    let model = Model::new(
        PlanResponses(Responses::new(provider, &options.model)),
        DynHttpClient::new(PlanTransport(client)),
    );
    // Rig uses this value to serialize replayed tool calls and encrypted reasoning
    // as self-contained input items.
    let mut params = json!({"store": false});
    if options.effort != ReasoningEffort::Default {
        params["reasoning"] = json!({"effort": options.effort.as_str()});
    }
    Ok(AgentBuilder::new(model).additional_params(params))
}

// Rig flattens HTTP errors when forwarding a stream failure. Classify the
// original transport error before that boundary, including errors mid-body.
struct PlanTransport(rig::http_client::ReqwestClient);

use rig_core::http_client as http;

fn classify_transport(error: http::Error) -> http::Error {
    let http::Error::Instance(inner) = &error else {
        return error;
    };
    let mut source: &(dyn std::error::Error + 'static) = inner.as_ref();
    let mut report = rig_core::error::ErrorReport::new(rig_core::error::ErrorKind::Http, "");
    loop {
        report.source_chain.push(source.to_string());
        let Some(next) = source.source() else { break };
        source = next;
    }
    let reason = match transport_reason(&report) {
        "unknown" => match inner.downcast_ref::<reqwest::Error>() {
            Some(e) if e.is_timeout() => "timeout",
            Some(e) if e.is_connect() => "connect",
            Some(e) if e.is_body() || e.is_decode() => "response_body",
            Some(e) if e.is_builder() => "builder",
            Some(e) if e.is_request() => "send",
            _ => "unknown",
        },
        known => known,
    };
    log::warn!("ChatGPT request transport failure: {reason}");
    http::Error::instance(std::io::Error::other(format!("auris_transport={reason}")))
}

impl http::HttpClientExt for PlanTransport {
    fn send<T: Into<http::Bytes> + Send, U: From<http::Bytes> + Send + 'static>(
        &self,
        req: http::Request<T>,
    ) -> impl Future<Output = http::Result<http::Response<http::LazyBody<U>>>> + Send + 'static
    {
        self.0.send(req)
    }

    fn send_multipart<U: From<http::Bytes> + Send + 'static>(
        &self,
        req: http::Request<http::MultipartForm>,
    ) -> impl Future<Output = http::Result<http::Response<http::LazyBody<U>>>> + Send + 'static
    {
        self.0.send_multipart(req)
    }

    async fn send_streaming<T: Into<http::Bytes> + Send>(
        &self,
        req: http::Request<T>,
    ) -> http::Result<http::StreamingResponse> {
        let mut req = req;
        req.headers_mut().insert(
            reqwest::header::ACCEPT,
            "text/event-stream".parse().unwrap(),
        );
        // Foreground Responses have no cancel endpoint. Keep Android's HTTP/1.1
        // stream on a disposable connection so dropping it signals the peer.
        if cfg!(target_os = "android") {
            req.headers_mut()
                .insert(reqwest::header::CONNECTION, "close".parse().unwrap());
        }
        // Keep each concurrent request's counters with that request, never on the wire.
        let shape = req.extensions_mut().remove::<diagnostics::Shape>();
        #[cfg(test)]
        assert!(shape.is_some(), "Rig dropped local diagnostic counters");
        let response = self
            .0
            .send_streaming(req)
            .await
            .inspect_err(|error| {
                if let Some(status) = error.non_success_status()
                    && matches!(status.as_u16(), 400 | 422)
                {
                    if let Some(shape) = &shape {
                        shape.report(status.as_u16());
                    }
                    if let Some(text) = error.non_success_body()
                        && text.len() <= 65536
                        && let Ok(body) = serde_json::from_str::<Value>(text)
                    {
                        diagnostics::report(&body);
                    }
                }
            })
            .map_err(classify_transport)?;
        let mut response = response.map(|body| {
            Box::pin(body.map(|item| item.map_err(classify_transport))) as http::BoxedStream
        });
        if response.status() == 200 {
            check_stream(&mut response).await?;
        }
        Ok(response)
    }
}

// Some gateways label SSE as plain bytes. Inspect only a bounded prefix,
// replaying every byte to Rig. Never log arbitrary headers or body data.
async fn check_stream(response: &mut http::StreamingResponse) -> http::Result<()> {
    use reqwest::header::CONTENT_TYPE;
    let mime = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .map(str::trim);
    let kind = match mime {
        Some(v) if v.eq_ignore_ascii_case("text/event-stream") => "sse",
        Some(v) if v.eq_ignore_ascii_case("application/json") => "json",
        Some(v) if v.eq_ignore_ascii_case("text/html") => "html",
        Some(v) if v.eq_ignore_ascii_case("application/octet-stream") => "binary",
        Some(v) if v.eq_ignore_ascii_case("text/plain") => "plain",
        Some(_) => "other",
        None => "missing",
    };
    if kind != "sse" {
        let probe = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            probe_stream(response.body_mut()),
        )
        .await;
        let accepted = match probe {
            Ok(result) => result?,
            Err(_) => false,
        };
        log::warn!("ChatGPT HTTP 200 type={kind} recognized_sse={accepted}");
        if !accepted {
            return Err(http::Error::instance(std::io::Error::other(
                "auris_transport=content_type",
            )));
        }
    }
    response
        .headers_mut()
        .insert(CONTENT_TYPE, "text/event-stream".parse().unwrap());
    Ok(())
}

async fn probe_stream(body: &mut http::BoxedStream) -> http::Result<bool> {
    const LIMIT: usize = 4096;
    let mut prefix = Vec::new();
    while let Some(item) = body.next().await {
        let chunk = item?;
        let n = chunk.len().min(LIMIT - prefix.len());
        prefix.extend_from_slice(&chunk[..n]);
        let start = prefix.trim_ascii_start();
        let fields: &[&[u8]] = &[b"data:", b"event:", b":"];
        if fields.iter().any(|f| start.starts_with(f)) {
            let tail = (n < chunk.len()).then(|| Ok(chunk.slice(n..)));
            let rest = std::mem::replace(body, Box::pin(futures::stream::empty()));
            *body = Box::pin(
                futures::stream::iter([Ok(http::Bytes::from(prefix))])
                    .chain(futures::stream::iter(tail))
                    .chain(rest),
            );
            return Ok(true);
        }
        if prefix.len() == LIMIT || !fields.iter().any(|f| f.starts_with(start)) {
            break;
        }
    }
    Ok(false)
}

#[derive(Clone)]
struct PlanResponses(Responses);

impl Wire for PlanResponses {
    type Op = Completion;
    type Payload = Encoded;
    type Frame = WireFrame;
    type Event = ResponsesEvent;
    type Decoder<'id> = PlanDecoder;
    type Reassembler = <Responses as Wire>::Reassembler;

    fn describe(&self) -> Descriptor<'_> {
        self.0.describe()
    }

    fn encode(
        &self,
        request: rig_core::completion::CompletionRequest,
        mode: Mode,
    ) -> Result<Encoded, EncodeError> {
        if !matches!(mode, Mode::Streaming) {
            return Err(EncodeError::request(
                "ChatGPT inference requires streaming.",
            ));
        }
        let mut encoded = self.0.encode(request, mode)?;
        if let Some(auth) = encoded
            .request
            .headers_mut()
            .get_mut(reqwest::header::AUTHORIZATION)
        {
            auth.set_sensitive(true);
        }
        let Body::Bytes(bytes) = encoded.request.body_mut() else {
            return Err(EncodeError::request("Expected a ChatGPT JSON request."));
        };
        let mut body = serde_json::from_slice(bytes)?;
        shape_request(&mut body)?;
        *bytes = serde_json::to_vec(&body)?;
        let shape = diagnostics::Shape::new(&body, bytes.len());
        encoded.request.extensions_mut().insert(shape);
        Ok(encoded)
    }

    fn decoder<'id>(&self) -> Self::Decoder<'id> {
        PlanDecoder(self.0.decoder())
    }
}

fn shape_request(body: &mut Value) -> Result<(), EncodeError> {
    let fields = body
        .as_object_mut()
        .ok_or_else(|| EncodeError::request("Expected a ChatGPT request object."))?;
    for field in [
        "background",
        "conversation",
        "max_output_tokens",
        "max_tool_calls",
        "metadata",
        "moderation",
        "multi_agent",
        "previous_response_id",
        "prompt",
        "prompt_cache_retention",
        "safety_identifier",
        "temperature",
        "top_logprobs",
        "top_p",
        "truncation",
        "user",
    ] {
        fields.remove(field);
    }
    fields.insert("store".into(), Value::Bool(false));
    fields.insert("stream".into(), Value::Bool(true));
    let input = fields
        .get_mut("input")
        .and_then(Value::as_array_mut)
        .ok_or_else(|| EncodeError::request("Expected an array of ChatGPT input items."))?;
    let mut calls = std::collections::HashMap::new();
    for item in input {
        if item["role"] == "system" {
            item["role"] = json!("developer");
        }
        if item["type"] == "function_call" {
            item["namespace"] = json!(NAMESPACE);
            if let (Some(id), Some(name)) = (item["call_id"].as_str(), item["name"].as_str()) {
                calls.insert(id.to_owned(), name.to_owned());
            }
        } else if item["type"] == "function_call_output"
            && let Some(name) = item["call_id"].as_str().and_then(|id| calls.get(id))
        {
            item["namespace"] = json!(NAMESPACE);
            item["name"] = json!(name);
        }
    }
    if let Some(Value::Array(tools)) = fields.get_mut("tools") {
        if tools.iter().any(|tool| tool["type"] != "function") {
            return Err(EncodeError::request("Expected only Auris function tools."));
        }
        if !tools.is_empty() {
            *tools = vec![json!({
                "type": "namespace",
                "name": NAMESPACE,
                "description": "Auris Studio project and music production tools.",
                "tools": std::mem::take(tools),
            })];
        }
    }
    Ok(())
}

struct PlanDecoder(ResponsesDecoder);

impl<'id> Decoder<'id, Completion> for PlanDecoder {
    type Event = ResponsesEvent;

    fn classify(&self, frame: WireFrame) -> WireEvent<Self::Event> {
        self.0.classify(frame)
    }

    fn decode(
        &mut self,
        event: Self::Event,
        out: Out<'id, Completion>,
    ) -> Result<Flow, ProviderError> {
        // Rig also supports gateway-style unary bodies and incomplete responses. For
        // ChatGPT, only a real completed event can commit a turn or dispatch its tools.
        match &event {
            ResponsesEvent::Frame { kind, frame, .. }
                if matches!(kind.as_str(), "response.failed" | "error") =>
            {
                diagnostics::report(frame);
            }
            ResponsesEvent::Whole(_) => return Err(ProviderError::Truncated),
            ResponsesEvent::Frame { kind, .. } if kind == "response.incomplete" => {
                return Err(ProviderError::Response(INCOMPLETE.into()));
            }
            ResponsesEvent::Frame { kind, frame, .. }
                if kind == "response.completed" && frame["response"]["status"] != "completed" =>
            {
                return Err(ProviderError::Truncated);
            }
            ResponsesEvent::Frame { kind, frame, .. } if kind == "response.completed" => {
                for item in frame["response"]["output"].as_array().into_iter().flatten() {
                    check_namespace(item)?;
                }
            }
            ResponsesEvent::Frame { kind, frame, .. }
                if matches!(
                    kind.as_str(),
                    "response.output_item.added" | "response.output_item.done"
                ) =>
            {
                check_namespace(&frame["item"])?;
            }
            _ => {}
        }
        // Responses returns the leaf function name in name and its namespace separately.
        // Rig dispatches by name and carries the call id through to the result.
        self.0.decode(event, out)
    }
}

fn check_namespace(item: &Value) -> Result<(), ProviderError> {
    if item["type"] == "function_call"
        && item["namespace"]
            .as_str()
            .is_some_and(|namespace| namespace != NAMESPACE)
    {
        return Err(ProviderError::Response(
            "Unexpected ChatGPT tool namespace.".into(),
        ));
    }
    Ok(())
}

pub(super) async fn complete_text(
    agent: &Agent,
    input: &str,
    token: &str,
) -> Result<String, String> {
    let mut stream = agent.prompt(input).stream();
    while let Some(item) = stream.next().await {
        if let MultiTurnStreamItem::FinalResponse(response) =
            item.map_err(|error| prompt_error(error, token))?
        {
            return Ok(response.output());
        }
    }
    Err("The ChatGPT stream ended before the response completed.".into())
}

fn prompt_error(error: PromptError, token: &str) -> String {
    turn_failure(error, token).message
}

// Only static categories go to shareable logs. A stream can reject a request
// after HTTP 200, so classify permanent failures independently of HTTP status.
fn rejection_reason(code: &str) -> Option<&'static str> {
    Some(match code {
        "subscription_sharing_usage_limit_exceeded" | "insufficient_quota" => "quota",
        "subscription_sharing_user_not_eligible" => "eligibility",
        "subscription_sharing_unsupported_capability" => "capability",
        "subscription_sharing_invalid_user" | "invalid_api_key" => "sign_in",
        "subscription_sharing_route_not_supported" => "route",
        "chatpass_v2_scope_not_authorized" | "chatpass_v2_invalid_authorization_context" => "grant",
        "context_length_exceeded" => "context",
        "invalid_function_parameters" => "tool_schema",
        "model_not_found" => "model",
        "unsupported_parameter"
        | "unsupported_value"
        | "missing_required_parameter"
        | "invalid_value"
        | "invalid_type" => "parameter",
        "invalid_request_error" => "request_format",
        _ => return None,
    })
}

// Error chains can contain URLs, request text and credentials. Inspect them
// locally and return only fixed labels, even for unknown platform errors.
fn transport_reason(report: &rig_core::error::ErrorReport) -> &'static str {
    for cause in report
        .source_chain
        .iter()
        .rev()
        .chain(std::iter::once(&report.message))
    {
        if let Some((_, label)) = cause.rsplit_once("auris_transport=")
            && let Some(reason) = [
                "timeout",
                "connect",
                "response_body",
                "builder",
                "send",
                "unknown",
                "certificate",
                "content_type",
                "dns",
                "refused",
                "unreachable",
                "tls",
                "http2",
                "disconnected",
            ]
            .into_iter()
            .find(|name| *name == label)
        {
            return reason;
        }
        let cause = cause.to_ascii_lowercase();
        let has = |patterns: &[&str]| patterns.iter().any(|pattern| cause.contains(pattern));
        if has(&[
            "certificate",
            "unknownissuer",
            "invalidcert",
            "notvalidforname",
        ]) {
            return "certificate";
        }
        if has(&[
            "dns",
            "lookup address",
            "name resolution",
            "name or service not known",
            "no address associated",
        ]) {
            return "dns";
        }
        if has(&["timed out", "timeout", "deadline has elapsed"]) {
            return "timeout";
        }
        if has(&["connection refused", "os error 10061)", "os error 111)"]) {
            return "refused";
        }
        if has(&[
            "network is unreachable",
            "os error 10051)",
            "os error 101)",
            "no route to host",
            "network unreachable",
        ]) {
            return "unreachable";
        }
        if has(&["tls", "handshake", "ssl error"]) {
            return "tls";
        }
        if has(&["http2", "http/2", "goaway", "stream error"]) {
            return "http2";
        }
        if has(&[
            "reset by peer",
            "os error 10054)",
            "os error 104)",
            "broken pipe",
            "connection closed",
            "unexpected eof",
            "incomplete message",
            "before message completed",
        ]) {
            return "disconnected";
        }
        if has(&["stream ended"]) {
            return "stream_ended";
        }
        if has(&["invalid content type was returned"]) {
            return "content_type";
        }
        if has(&["error decoding response body", "error reading a body"]) {
            return "response_body";
        }
        if has(&[
            "tcp connect",
            "error trying to connect",
            "client error (connect)",
        ]) {
            return "connect";
        }
    }
    "unknown"
}

pub(super) fn turn_failure(error: PromptError, token: &str) -> TurnFailure {
    // Stream hooks can relay only the structured report, without the HTTP body.
    let report = match &error {
        PromptError::Report(report) => Some(report),
        PromptError::Provider(ProviderError::Relayed(report)) => Some(report.as_ref()),
        _ => None,
    };
    let status = error
        .provider_response_status()
        .map(|status| status.as_u16())
        .or_else(|| report.and_then(|r| r.http_status));
    let body = error
        .provider_response_json()
        .ok()
        .flatten()
        .unwrap_or_default();
    let detail = body
        .pointer("/response/error")
        .or_else(|| body.get("error"))
        .unwrap_or(&body);
    let code = detail
        .get("code")
        .and_then(Value::as_str)
        .or_else(|| report.and_then(|r| r.code.as_deref()));
    let stage = match &error {
        PromptError::Report(r) => r.kind.code(),
        PromptError::Provider(e) => e.kind().code(),
        PromptError::UnknownToolCall { .. } => "unknown_tool",
        PromptError::Cancelled { .. } => "cancelled",
        PromptError::Memory { .. } => "memory",
        _ => "agent",
    };
    let rejection = code.and_then(rejection_reason).or_else(|| {
        (code.is_none() && detail["type"] == "invalid_request_error").then_some("request_format")
    });
    let transport = if stage == "http" && status.is_none() && code.is_none() {
        match &error {
            PromptError::Provider(e) => {
                Some(transport_reason(&rig_core::error::ErrorReport::from(e)))
            }
            PromptError::Report(r) => Some(transport_reason(r)),
            _ => None,
        }
    } else {
        None
    };
    let retryable = rejection.is_none()
        && !matches!(transport, Some("certificate" | "content_type"))
        && !matches!(status, Some(400..=499) if !matches!(status, Some(408 | 409 | 425 | 429)))
        && !matches!(stage, "request" | "url" | "cancelled")
        && !matches!(error, PromptError::MaxTurns { .. });
    let reason = rejection.or(transport).unwrap_or(match (code, status) {
        (Some("rate_limit_exceeded"), _) | (_, Some(429)) => "rate_limit",
        (
            Some(
                "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable",
            ),
            _,
        )
        | (_, Some(500..=599)) => "service",
        (_, Some(401)) => "sign_in",
        (_, Some(403)) => "permission",
        (_, Some(400 | 422)) => "request_format",
        _ => "other",
    });
    log::warn!(
        "ChatGPT generation failed (stage={stage}, http={status:?}, reason={reason}, retryable={retryable})"
    );
    let message = match (code, status, &error) {
        (Some("model_not_found"), _, _) => {
            "ChatGPT could not access the selected model. Refresh the model list and select an available model."
        }
        (Some("insufficient_quota"), _, _) => {
            "ChatGPT reported insufficient quota. Check usage for the selected account."
        }
        (Some("invalid_api_key"), _, _) => "ChatGPT rejected the credential. Sign in again.",
        (_, _, _) if rejection == Some("parameter") => {
            "ChatGPT rejected a request parameter. Check the selected model and its settings."
        }
        (_, _, _) if rejection == Some("request_format") => "ChatGPT rejected the request format.",
        (Some("subscription_sharing_route_not_supported"), _, _) => {
            "The ChatGPT plan does not support this request route."
        }
        (
            Some("chatpass_v2_scope_not_authorized" | "chatpass_v2_invalid_authorization_context"),
            _,
            _,
        ) => {
            "This ChatGPT authorization does not grant the requested operation. Check the app registration and grant."
        }
        (Some("context_length_exceeded"), _, _) => {
            "The conversation exceeds this model's context. Compact it or start a new conversation."
        }
        (Some("invalid_function_parameters"), _, _) => "ChatGPT rejected an Auris tool schema.",
        (Some("subscription_sharing_usage_limit_exceeded"), _, _) => {
            "This ChatGPT plan usage limit has been reached. Check Usage in ChatGPT settings."
        }
        (Some("subscription_sharing_user_not_eligible"), _, _) => {
            "ChatGPT plan usage is unavailable for this account or workspace."
        }
        (
            Some(
                "subscription_sharing_usage_unavailable" | "subscription_sharing_user_unavailable",
            ),
            _,
            _,
        )
        | (_, Some(503), _) => "ChatGPT plan usage is temporarily unavailable. Try again later.",
        (Some("subscription_sharing_unsupported_capability"), _, _) => {
            "This ChatGPT connection does not support a requested capability."
        }
        (_, Some(401), _) | (Some("subscription_sharing_invalid_user"), _, _) => {
            "ChatGPT rejected this sign-in. Check the selected account and its plan permission."
        }
        (_, Some(403), _) => {
            "ChatGPT plan usage was denied for this connection. Check its permissions and availability."
        }
        (_, _, PromptError::Provider(ProviderError::Truncated)) => {
            "The ChatGPT stream ended before the response completed."
        }
        (_, _, PromptError::Provider(ProviderError::Response(reason))) if reason == INCOMPLETE => {
            INCOMPLETE
        }
        (_, _, PromptError::Report(report)) if report.message.ends_with(INCOMPLETE) => INCOMPLETE,
        (_, _, PromptError::Report(report))
            if report
                .message
                .ends_with("the reply ended before the provider ended it") =>
        {
            "The ChatGPT stream ended before the response completed."
        }
        (_, _, PromptError::MaxTurns { max_turns, .. }) => {
            return TurnFailure {
                message: format!("The ChatGPT request reached the {max_turns}-turn limit."),
                retryable: false,
            };
        }
        (_, Some(400 | 422), _) => "ChatGPT rejected the request format.",
        (_, Some(404), _) => "ChatGPT could not find the requested model or endpoint.",
        (_, Some(413), _) => "The ChatGPT request was too large. Try a shorter conversation.",
        (_, Some(429), _) => "ChatGPT rate or usage limit reached. Try again later.",
        (_, Some(500..=599), _) => "ChatGPT service error. Try again later.",
        _ => match stage {
            "http" => "The ChatGPT connection failed while sending or receiving data.",
            "timeout" => "The ChatGPT connection timed out.",
            "request" | "url" => "Auris could not prepare the ChatGPT request.",
            "response" | "json" => "Auris could not decode the ChatGPT response.",
            "unknown_tool" => "ChatGPT requested an unavailable Auris tool.",
            "tool" => "An Auris tool failed during the ChatGPT turn.",
            "cancelled" => "The ChatGPT request was cancelled.",
            "provider" | "provider_response" => "ChatGPT reported an error during generation.",
            _ => "Auris could not complete the ChatGPT turn.",
        },
    };
    let mut diagnostic = format!("{message} Stage {stage}.");
    if let Some(cause) = transport {
        diagnostic.push_str(&format!(" Transport {cause}."));
    }
    if let Some(status) = status {
        diagnostic.push_str(&format!(" HTTP {status}."));
    }
    if matches!(status, Some(400 | 422))
        && let Some(text) = detail.get("message").and_then(Value::as_str)
    {
        let hint = diagnostics::hint(text);
        if hint != "unknown" {
            diagnostic.push_str(&format!(" Hint {hint}."));
        }
    }
    // Provider replies can echo credentials. Only surface bounded diagnostic identifiers.
    for (label, value) in [
        ("Code", code),
        ("Parameter", detail.get("param").and_then(Value::as_str)),
        ("Request ID", error.provider_request_id()),
    ] {
        if let Some(value) = value.filter(|value| {
            !value.is_empty()
                && value.len() <= 128
                && !value.contains(token)
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_.-[]".contains(&byte))
        }) {
            diagnostic.push_str(&format!(" {label} {value}."));
        }
    }
    TurnFailure {
        message: diagnostic,
        retryable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        body::Bytes,
        http::{HeaderMap, StatusCode, Uri, header},
        response::Response,
    };
    use std::{collections::VecDeque, sync::Mutex};

    const TOKEN: &str = "mock-chatgpt-access-token";

    #[derive(Debug)]
    struct Captured {
        uri: Uri,
        headers: HeaderMap,
        body: Value,
    }

    async fn mock(
        responses: Vec<Response<String>>,
    ) -> (String, std::sync::Arc<Mutex<Vec<Captured>>>) {
        let captured = std::sync::Arc::new(Mutex::new(Vec::new()));
        let replies = std::sync::Arc::new(Mutex::new(VecDeque::from(responses)));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let log = captured.clone();
        let app = Router::new().fallback(move |uri: Uri, headers: HeaderMap, body: Bytes| {
            let log = log.clone();
            let replies = replies.clone();
            async move {
                log.lock().unwrap().push(Captured {
                    uri,
                    headers,
                    body: serde_json::from_slice(&body).unwrap_or_default(),
                });
                replies.lock().unwrap().pop_front().unwrap()
            }
        });
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (base, captured)
    }

    fn prefs() -> auris_session::AgentPreferences {
        auris_session::AgentPreferences {
            backend: "rig".into(),
            provider: "chatgpt".into(),
            model: "mock-chatgpt".into(),
            url: "https://example.invalid/custom".into(),
            api_key_env: "SAFETY_DO_NOT_READ".into(),
            ..Default::default()
        }
    }

    fn sse(events: &[Value]) -> Response<String> {
        let body = events
            .iter()
            .map(|event| format!("data: {event}\n\n"))
            .collect();
        Response::builder()
            .header(header::CONTENT_TYPE, "text/event-stream")
            .body(body)
            .unwrap()
    }

    fn completed(items: Vec<Value>) -> Value {
        json!({
            "type": "response.completed",
            "response": {"id": "resp_mock", "status": "completed", "output": items}
        })
    }

    fn answer(text: &str) -> Value {
        json!({
            "type": "message", "id": "msg_mock", "status": "completed", "role": "assistant",
            "content": [{"type": "output_text", "text": text, "annotations": []}],
        })
    }

    #[test]
    fn options_keep_oauth_credentials_off_configured_routes() {
        let prefs = prefs();
        let options = options(&prefs, TOKEN.into()).unwrap();
        assert_eq!(options.provider, Provider::ChatGpt);
        assert_eq!(options.url, None);
        assert_eq!(options.model, "mock-chatgpt");
        assert!(!format!("{options:?}").contains(TOKEN));
        assert!(parse_command(&[], &|_| panic!("ambient key"), &prefs).is_err());
        let retry = || workshop::Command::Retry(1, Box::new(prefs.clone()));
        assert!(retry().via_relay(Some(TOKEN.into())).is_err());
        assert!(retry().via_chatgpt(TOKEN.into()).is_ok());
        let mut prefs = prefs;
        prefs.provider = "openai".into();
        assert!(
            workshop::Command::Retry(1, Box::new(prefs))
                .via_chatgpt(TOKEN.into())
                .is_err()
        );
    }

    #[tokio::test]
    async fn missing_type_preserves_split_fields_and_large_chunks() {
        let large = format!("ta: {}\n\n", "x".repeat(5000));
        let chunks = ["da", &large, "data: end"].map(|s| Ok(Bytes::copy_from_slice(s.as_bytes())));
        let body: http::BoxedStream = Box::pin(futures::stream::iter(chunks));
        let mut response = Response::new(body);
        check_stream(&mut response).await.unwrap();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.body_mut().next().await {
            bytes.extend_from_slice(&chunk.unwrap());
        }
        assert_eq!(bytes, format!("da{large}data: end").as_bytes());
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/event-stream"
        );
    }

    #[tokio::test]
    async fn mislabeled_events_are_consumed_without_reposting() {
        let mut reply = sse(&[completed(vec![answer("OK")])]);
        reply.headers_mut().insert(
            header::CONTENT_TYPE,
            "application/octet-stream".parse().unwrap(),
        );
        let (base, captured) = mock(vec![reply]).await;
        let options = options(&prefs(), TOKEN.into()).unwrap();
        let agent = builder_at(&options, &base).unwrap().build();
        assert_eq!(complete_text(&agent, "Hello", TOKEN).await.unwrap(), "OK");
        let requests = captured.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].headers[header::ACCEPT], "text/event-stream");
        assert!(requests[0].body.get("background").is_none());
    }

    #[tokio::test]
    async fn bad_reply_closes_unfinished_socket_without_waiting_for_eof() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let peer = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(socket.read_u8().await.unwrap());
            }
            let size: usize = String::from_utf8(request)
                .unwrap()
                .lines()
                .find_map(|l| {
                    l.to_ascii_lowercase()
                        .strip_prefix("content-length: ")?
                        .parse()
                        .ok()
                })
                .unwrap();
            socket.read_exact(&mut vec![0; size]).await.unwrap();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 99999\r\n\r\n<html>").await.unwrap();
            let result = socket.read(&mut [0; 1]).await;
            assert!(
                matches!(result, Ok(0))
                    || result.is_err_and(|e| e.kind() == std::io::ErrorKind::ConnectionReset)
            );
        });
        let options = options(&prefs(), TOKEN.into()).unwrap();
        let agent = builder_at(&options, &base).unwrap().build();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            let error = complete_text(&agent, "Hello", TOKEN).await.unwrap_err();
            assert!(error.contains("Transport content_type"), "{error}");
            peer.await.unwrap();
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn plan_requests_use_nested_effort_and_keep_auto_unspecified() {
        let choices = [
            ReasoningEffort::Default,
            ReasoningEffort::None,
            ReasoningEffort::Minimal,
            ReasoningEffort::Low,
            ReasoningEffort::Medium,
            ReasoningEffort::High,
            ReasoningEffort::Xhigh,
            ReasoningEffort::Max,
        ];
        let (base, captured) = mock(
            choices
                .iter()
                .map(|_| sse(&[completed(vec![answer("OK")])]))
                .collect(),
        )
        .await;
        for effort in choices {
            let mut prefs = prefs();
            prefs.effort = effort;
            let options = options(&prefs, TOKEN.into()).unwrap();
            let agent = builder_at(&options, &base).unwrap().build();
            complete_text(&agent, "Hello", TOKEN).await.unwrap();
        }
        let requests = captured.lock().unwrap();
        assert_eq!(requests.len(), choices.len());
        for (request, effort) in requests.iter().zip(choices) {
            let body = &request.body;
            assert!(body.get("reasoning_effort").is_none());
            assert_eq!(body["store"], false);
            assert_eq!(body["stream"], true);
            if effort == ReasoningEffort::Default {
                assert!(body.pointer("/reasoning/effort").is_none());
            } else {
                assert_eq!(body["reasoning"]["effort"], effort.as_str());
            }
        }
    }

    #[tokio::test]
    async fn streams_namespaced_calls_and_replays_the_result_without_storage() {
        let (base, captured) = mock(vec![
            sse(&[completed(vec![json!({
                "type": "function_call", "id": "fc_mock", "call_id": "call_mock",
                "namespace": "auris", "name": "capabilities", "arguments": "{}",
                "status": "completed",
            })])]),
            sse(&[completed(vec![answer("Ready")])]),
        ])
        .await;
        let options = options(&prefs(), TOKEN.into()).unwrap();
        let agent = armed(
            builder_at(&options, &base).unwrap(),
            None,
            "Guide",
            false,
            false,
        );

        let result = converse_with_bridge(
            &agent,
            Message::user("Inspect capabilities."),
            Vec::new(),
            (&options).into(),
            None,
        )
        .await
        .unwrap();
        assert_eq!(result.0, "Ready");

        let requests = captured.lock().unwrap();
        assert_eq!(requests.len(), 2);
        for request in &*requests {
            assert_eq!(request.uri.path(), "/v1/responses");
            assert_eq!(
                request.headers[header::AUTHORIZATION],
                format!("Bearer {TOKEN}")
            );
            let body = &request.body;
            assert!(!body.to_string().contains(TOKEN));
            assert_eq!(body["store"], false);
            assert_eq!(body["stream"], true);
            assert!(body.get("max_output_tokens").is_none());
            assert!(body.get("previous_response_id").is_none());
            assert_eq!(body["tools"][0]["type"], "namespace");
            assert_eq!(body["tools"][0]["name"], "auris");
            assert!(
                body["tools"][0]["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|tool| tool["name"] == "capabilities")
            );
            assert!(
                body["input"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|item| item["role"] != "system")
            );
        }
        let input = requests[1].body["input"].as_array().unwrap();
        let call = input
            .iter()
            .find(|item| item["type"] == "function_call")
            .unwrap();
        let output = input
            .iter()
            .find(|item| item["type"] == "function_call_output")
            .unwrap();
        assert_eq!(call["namespace"], "auris");
        assert_eq!(output["namespace"], "auris");
        assert_eq!(call["call_id"], "call_mock");
        assert_eq!(output["call_id"], call["call_id"]);
        assert_eq!(output["name"], "capabilities");
    }

    #[tokio::test]
    async fn text_jobs_require_a_completed_event_and_conceal_echoed_credentials() {
        let (base, captured) = mock(vec![
            sse(&[completed(vec![answer("Done")])]),
            sse(&[json!({"type":"response.output_text.delta","delta":"partial"})]),
            sse(&[json!({"type":"response.incomplete","response":{"status":"incomplete"}})]),
            sse(&[json!({
                "type":"response.failed",
                "response":{"status":"failed","error":{
                    "code":"subscription_sharing_usage_limit_exceeded","message":TOKEN,"param":TOKEN
                }}
            })]),
            sse(&[json!({"object":"response","id":"r","status":"completed","output":[answer("Done")]})]),
        ])
        .await;
        let options = options(&prefs(), TOKEN.into()).unwrap();
        let agent = builder_at(&options, &base).unwrap().max_tokens(128).build();

        assert_eq!(complete_text(&agent, "one", TOKEN).await.unwrap(), "Done");
        for input in ["truncated", "incomplete"] {
            let message = complete_text(&agent, input, TOKEN).await.unwrap_err();
            assert!(message.contains("complet"), "{message}");
        }
        let failure = complete_text(&agent, "limited", TOKEN).await.unwrap_err();
        assert!(
            failure.contains("subscription_sharing_usage_limit_exceeded"),
            "{failure}"
        );
        assert!(!failure.contains(TOKEN), "{failure}");
        assert!(complete_text(&agent, "unary", TOKEN).await.is_err());
        let requests = captured.lock().unwrap();
        assert_eq!(requests.len(), 5);
        for request in &*requests {
            assert!(
                !request.body["tools"]
                    .as_array()
                    .is_some_and(|tools| !tools.is_empty())
            );
            assert!(request.body.get("max_output_tokens").is_none());
        }
    }

    #[tokio::test]
    async fn bad_request_without_code_or_param_shows_only_a_safe_hint() {
        let reply = Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .header(header::CONTENT_TYPE, "application/json")
            .body(
                json!({"error":{"type":"invalid_request_error",
                "message":format!("Duplicate item found {TOKEN}")}})
                .to_string(),
            )
            .unwrap();
        let (base, captured) = mock(vec![reply]).await;
        let options = options(&prefs(), TOKEN.into()).unwrap();
        let agent = builder_at(&options, &base).unwrap().build();
        let message = complete_text(&agent, "Hello", TOKEN).await.unwrap_err();
        assert!(message.contains("Hint duplicate."), "{message}");
        assert!(!message.contains(TOKEN));
        assert_eq!(captured.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn http_rejection_identifies_the_unsupported_field_without_echoing_messages() {
        let response = Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-request-id", "req_mock")
            .body(
                json!({"error":{
                    "message":format!("private prompt {TOKEN}"),
                    "type":"invalid_request_error",
                    "code":"subscription_sharing_unsupported_capability",
                    "param":"tools[0].tools[3].parameters"
                }})
                .to_string(),
            )
            .unwrap();
        let (base, captured) = mock(vec![response]).await;
        let options = options(&prefs(), TOKEN.into()).unwrap();
        let agent = armed(
            builder_at(&options, &base).unwrap(),
            None,
            "Guide",
            false,
            false,
        );
        let failure = converse_with_bridge(
            &agent,
            Message::user("Inspect."),
            Vec::new(),
            (&options).into(),
            None,
        )
        .await
        .err()
        .unwrap();
        assert!(!failure.retryable);
        let message = failure.message;
        assert!(!message.contains(TOKEN) && !message.contains("private prompt"));
        assert_eq!(captured.lock().unwrap().len(), 1);
        for part in [
            "HTTP 400",
            "subscription_sharing_unsupported_capability",
            "tools[0].tools[3].parameters",
            "req_mock",
        ] {
            assert!(message.contains(part), "{message}");
        }
    }

    #[tokio::test]
    async fn streamed_rejection_stops_workshop_retries_without_an_http_error() {
        assert_eq!(rejection_reason(TOKEN), None);
        let (base, captured) = mock(vec![sse(&[json!({
            "type":"response.failed",
            "response":{"status":"failed","error":{
                "code":"unsupported_parameter","message":TOKEN,"param":"reasoning.effort"
            }}
        })])])
        .await;
        let options = options(&prefs(), TOKEN.into()).unwrap();
        let agent = armed(
            builder_at(&options, &base).unwrap(),
            None,
            "Guide",
            false,
            false,
        );
        let failure = converse_with_bridge(
            &agent,
            Message::user("Inspect."),
            Vec::new(),
            (&options).into(),
            None,
        )
        .await
        .err()
        .unwrap();
        assert!(!failure.retryable, "{}", failure.message);
        assert!(
            failure.message.contains("request parameter"),
            "{}",
            failure.message
        );
        assert!(!failure.message.contains(TOKEN));
        assert_eq!(captured.lock().unwrap().len(), 1);
    }

    #[test]
    fn plan_limits_and_transient_outages_have_different_recovery_policies() {
        use rig_core::error::{ErrorKind, ErrorReport};
        for (code, status, expected) in [
            ("subscription_sharing_usage_limit_exceeded", None, false),
            (
                "subscription_sharing_usage_limit_exceeded",
                Some(429),
                false,
            ),
            ("subscription_sharing_user_not_eligible", Some(403), false),
            ("chatpass_v2_scope_not_authorized", None, false),
            ("invalid_function_parameters", None, false),
            ("model_not_found", None, false),
            ("unsupported_parameter", Some(200), false),
            ("invalid_value", None, false),
            ("insufficient_quota", Some(429), false),
            ("invalid_request_error", None, false),
            ("rate_limit_exceeded", Some(429), true),
            ("subscription_sharing_usage_unavailable", Some(503), true),
        ] {
            let mut report = ErrorReport::new(ErrorKind::Http, TOKEN).with_code(code);
            report.http_status = status;
            let failure = turn_failure(PromptError::Report(report), TOKEN);
            assert_eq!(failure.retryable, expected, "{code}");
            assert!(!failure.message.contains(TOKEN));
        }
    }

    #[test]
    fn relayed_errors_keep_the_stage_and_status_without_exposing_private_details() {
        use rig_core::error::{ErrorKind, ErrorReport};
        let report = ErrorReport::new(ErrorKind::Http, format!("private prompt {TOKEN}"))
            .with_http_status(429)
            .with_code("rate_limit_exceeded");
        let msg = prompt_error(PromptError::Report(report), TOKEN);
        assert!(
            msg.contains("Stage http.")
                && msg.contains("HTTP 429.")
                && msg.contains("rate_limit_exceeded"),
            "{msg}"
        );
        assert!(!msg.contains(TOKEN) && !msg.contains("private prompt"));
        let msg = prompt_error(
            PromptError::Provider(ProviderError::Response(TOKEN.into())),
            TOKEN,
        );
        assert!(msg.contains("Stage response.") && !msg.contains(TOKEN));
    }

    #[tokio::test]
    async fn closed_port_reports_connection_refusal_through_the_stream() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        drop(listener);
        let options = options(&prefs(), TOKEN.into()).unwrap();
        let agent = builder_at(&options, &base).unwrap().build();
        let message = complete_text(&agent, "private prompt", TOKEN)
            .await
            .unwrap_err();
        assert!(message.contains("Transport refused."), "{message}");
        assert!(
            !message.contains(TOKEN)
                && !message.contains("private prompt")
                && !message.contains("127.0.0.1")
        );
    }

    #[test]
    fn unrecognized_request_errors_use_the_reqwest_category() {
        let error = reqwest::Client::new()
            .get("://invalid")
            .build()
            .unwrap_err();
        let classified = classify_transport(http::Error::instance(error));
        assert!(classified.to_string().contains("auris_transport=builder"));
    }

    #[test]
    fn transport_causes_are_classified_without_exporting_source_text() {
        use rig_core::error::{ErrorKind, ErrorReport};
        for (source, expected) in [
            ("invalid peer certificate: UnknownIssuer", "certificate"),
            ("dns error", "dns"),
            ("connection reset by peer", "disconnected"),
            ("network is unreachable", "unreachable"),
            ("operation timed out", "timeout"),
            ("HTTP/2 stream error", "http2"),
            ("Stream ended", "stream_ended"),
            ("Invalid content type was returned", "content_type"),
            ("unexpected internal issue", "unknown"),
        ] {
            let mut report = ErrorReport::new(ErrorKind::Http, TOKEN);
            report.source_chain =
                vec!["client error (Connect)".into(), format!("{source} {TOKEN}")];
            if expected == "unknown" {
                report.source_chain.remove(0);
            }
            let failure = turn_failure(PromptError::Report(report), TOKEN);
            assert!(
                failure.message.contains(&format!("Transport {expected}.")),
                "{}",
                failure.message
            );
            assert_eq!(
                failure.retryable,
                !matches!(expected, "certificate" | "content_type")
            );
            assert!(!failure.message.contains(TOKEN));
        }
    }

    #[tokio::test]
    async fn rejects_redirects_without_sending_the_bearer_again() {
        let redirect = Response::builder()
            .status(StatusCode::TEMPORARY_REDIRECT)
            .header(header::LOCATION, "/alternate")
            .body(String::new())
            .unwrap();
        let (base, captured) = mock(vec![
            redirect,
            sse(&[completed(vec![answer("unexpected")])]),
        ])
        .await;
        let options = options(&prefs(), TOKEN.into()).unwrap();
        let agent = builder_at(&options, &base).unwrap().build();
        assert!(complete_text(&agent, "hello", TOKEN).await.is_err());
        assert_eq!(captured.lock().unwrap().len(), 1);
    }
}
