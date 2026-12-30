// Worker stdout and stderr are discarded. Route model diagnostics through Event.
#![deny(clippy::print_stderr, clippy::print_stdout)]
//! The model route of the host: a small gateway of our own that stands in for OAGW.
//!
//! Construct looks up `dyn ServiceGatewayClientV1` in its client hub for every model call and
//! posts the planner's chat-completions request to `/{upstream_alias}`. OAGW 0.7.0 needs a
//! credential store and a tenant resolver at start, which the host does not have, so the host
//! registers [`ModelGateway`] instead. With the harness set to My model it forwards the request
//! to the user's OpenAI-compatible API (`{base_url}/chat/completions`) with the user's key; with
//! Claude Code it answers with `claude -p` (see `claude_model`), on the model saved for the call's
//! [`Flow`], and no key is used.
//!
//! The address, the model name and the key come from the settings store on every call, so a
//! change made in Settings takes effect on the next call, without a restart. The model name
//! of the request body is replaced by the saved one, since Construct is configured with the
//! name it had at start. The key is in `settings.json` (user-only), in the settings in memory, and
//! in the header of a call in progress. It is in no `Debug` output, error, log line or the
//! agent's `status`.

use crate::diagnostics::Event;
use crate::vault::checkpoint::Slot;
use std::collections::BTreeSet;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use http::{HeaderName, HeaderValue, Method, Request, Response, StatusCode};
use oagw_sdk::{
    Body, CreateRouteRequest, CreateUpstreamRequest, ListQuery, Route, ServiceGatewayClientV1,
    UpdateRouteRequest, UpdateUpstreamRequest, Upstream,
};
use serde::{Deserialize, Serialize};
use toolkit_canonical_errors::CanonicalError;
use toolkit_security::SecurityContext;
use uuid::Uuid;

#[cfg(unix)]
use crate::settings::Harness;
use crate::settings::Settings;
use crate::spend::Spend;
pub use chat_core::model::ANSWER_LIMIT;
pub(crate) use chat_core::model::Target;
use chat_core::model::{Model, read_capped, refuses_tools_with_reasoning, without_reasoning};

/// The upstream alias Construct is told to call. Its own gateway is the only one that answers it.
pub const UPSTREAM_ALIAS: &str = "model";
/// The model name Construct is started with. The gateway replaces it with the saved one.
const START_MODEL: &str = "model";
/// The limit for ONE attempt, but for the flows that write long answers (see [`Flow::longer`]).
const ATTEMPT_TIMEOUT: Duration = Duration::from_secs(60);
/// Attempts for one call: the first and the retries after a failure that may pass.
const ATTEMPTS: u32 = 3;
const RETRY_PAUSE: Duration = Duration::from_millis(500);

/// The limit Construct puts on the whole model call: it wraps `proxy_request`, which makes
/// up to [`ATTEMPTS`] attempts of [`ATTEMPT_TIMEOUT`] each with the pauses between them. Giving
/// Construct the per-attempt number would cut the call off after the first attempt.
#[must_use]
pub fn call_budget_secs() -> u64 {
    let pauses: Duration = (1..ATTEMPTS).map(|n| RETRY_PAUSE * n).sum();
    // The pauses rounded up, and a second for the work around the attempts.
    ATTEMPT_TIMEOUT.as_secs() * u64::from(ATTEMPTS) + pauses.as_secs() + 2
}

/// The Construct `model` section. The host has it whenever the settings open: the model itself
/// is read from the settings on every call, so the host must be ready for one that is set later.
#[must_use]
pub fn construct_section() -> serde_json::Value {
    serde_json::json!({
        "upstream_alias": UPSTREAM_ALIAS,
        "model": START_MODEL,
        "timeout": format!("{}s", call_budget_secs()),
    })
}

/// What the agent knows of its model, shown in `status` as `model_state`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelHealth {
    /// The settings do not hold a complete model: address, name and key.
    NotConfigured,
    /// A model is set and the last call was not refused for its key.
    Configured,
    /// The API refused the key (`401` or `403`) on the last call. It clears as soon as another
    /// key or address is saved, and on the next accepted call.
    KeyRejected,
}

impl ModelHealth {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::Configured => "configured",
            Self::KeyRejected => "key_rejected",
        }
    }
}

/// The outcome of the calls, shared between the gateway and the socket threads. What `status`
/// shows is [`ModelState::health`], which also looks at the settings.
#[derive(Clone, Debug, Default)]
pub struct ModelState {
    inner: Arc<Mutex<StateInner>>,
    fallback: Arc<Mutex<Fallback>>,
    /// What the calls on Claude Code cost in the last hour, for the cap on the background work.
    spend: Spend,
    /// The last check of Claude Code, for `status` (see `claude_code`).
    #[cfg(unix)]
    claude: crate::claude_code::Cache,
}

#[derive(Debug, Default)]
struct StateInner {
    /// The address and the key (a sensitive header value, which `Debug` hides) the API refused
    /// last; `None` after a call that was accepted.
    rejected: Option<(String, HeaderName, HeaderValue)>,
}

/// Each flow learns independently whether its selected model needs a fallback.
#[derive(Debug, Default)]
pub(crate) struct Fallback {
    pub generation: u64,
    pub unavailable: BTreeSet<(Flow, ClaudeModelName)>,
}

#[derive(Serialize, Deserialize)]
struct ModelStatus {
    // File identity ties the refusal to the exact saved settings without copying
    // the address, API key, authorization header or a hash of the key.
    rejected: Option<(u64, std::time::SystemTime)>,
    unavailable: BTreeSet<(Flow, ClaudeModelName)>,
}

impl ModelState {
    /// Restore model status only in a mounted memory worker. A later successful
    /// response still clears a refusal, even if the API key did not change.
    #[must_use]
    pub fn for_agent(settings: Option<&Settings>) -> Self {
        let state = Self::default().with_spend(crate::vault::worker::spend());
        if let Some(settings) = settings {
            state.checkpoint(settings, Slot::for_model("model-status"));
        }
        state
    }

    fn checkpoint(&self, settings: &Settings, slot: Slot) {
        if let Some(saved) = slot.take::<ModelStatus>() {
            crate::sync::lock(&self.fallback).unavailable = saved.unavailable;
            if saved.rejected.is_some()
                && saved.rejected == settings.file_identity()
                && let Some(target) = Target::from_settings(&settings.model())
            {
                self.reject(&target);
            }
        }
        let state = self.clone();
        slot.on_erase(move || {
            state.accept();
            let mut fallback = crate::sync::lock(&state.fallback);
            fallback.unavailable.clear();
            fallback.generation += 1;
        });
        let state = self.clone();
        let settings = settings.clone();
        slot.on_lock(move || {
            let rejected = if state.health(&settings.model()) == ModelHealth::KeyRejected {
                settings.file_identity()
            } else {
                None
            };
            let unavailable = crate::sync::lock(&state.fallback).unavailable.clone();
            (rejected.is_some() || !unavailable.is_empty()).then_some(ModelStatus {
                rejected,
                unavailable,
            })
        });
    }

    /// The state with Claude Code looked for in `search` instead of the agent's own `PATH` and
    /// home; for the tests.
    #[cfg(unix)]
    #[must_use]
    pub fn with_claude_search(search: crate::claude_code::Search) -> Self {
        Self {
            inner: Arc::default(),
            fallback: Arc::default(),
            spend: Spend::default(),
            claude: crate::claude_code::Cache::new(search),
        }
    }

    /// The state with `spend` as the record of the cost of the calls; for the tests, which move
    /// its clock.
    #[must_use]
    pub fn with_spend(self, spend: Spend) -> Self {
        Self { spend, ..self }
    }

    /// What the calls on Claude Code cost in the last hour.
    #[must_use]
    pub fn spend(&self) -> &Spend {
        &self.spend
    }

    /// The last check of Claude Code, kept so `status` does not start it on every call.
    #[cfg(unix)]
    #[must_use]
    pub fn claude_code(&self) -> &crate::claude_code::Cache {
        &self.claude
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, StateInner> {
        crate::sync::lock(&self.inner)
    }

    /// The state for `status`, from the saved model and the last refusal. A refusal counts
    /// only while the saved key, its header and the address are the ones that were refused.
    #[must_use]
    pub fn health(&self, model: &Model) -> ModelHealth {
        let Some(target) = Target::from_settings(model) else {
            return ModelHealth::NotConfigured;
        };
        match &self.lock().rejected {
            Some((url, header, key))
                if *url == target.base_url()
                    && *header == target.key_header
                    && *key == target.authorization =>
            {
                ModelHealth::KeyRejected
            }
            _ => ModelHealth::Configured,
        }
    }

    fn reject(&self, target: &Target) {
        self.lock().rejected = Some((
            target.base_url().to_owned(),
            target.key_header.clone(),
            target.authorization.clone(),
        ));
    }

    fn accept(&self) {
        self.lock().rejected = None;
    }
}

/// What a model call is for: the log of its usage names it, and on Claude Code it runs on the
/// model chosen for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Flow {
    /// The memory planner of the Construct host, its only model call.
    Planner,
    Suggestions,
    Labeller,
    Recommendations,
    /// The read of the sessions for the dashboard setup: the notes, the guesses and the patterns.
    SessionNotes,
    /// The one call of the setup that writes the person's profile from the notes.
    Profile,
    MemoryMatch,
}

impl Flow {
    /// Every flow, in the order Settings shows them.
    pub const ALL: [Self; 7] = [
        Self::Planner,
        Self::Suggestions,
        Self::Labeller,
        Self::Recommendations,
        Self::SessionNotes,
        Self::Profile,
        Self::MemoryMatch,
    ];

    /// Whether each call of the flow is long text that no later call begins with.
    pub(crate) fn sends_once(self) -> bool {
        matches!(self, Self::SessionNotes | Self::Profile)
    }

    /// How many times the limit of an attempt a call of the flow may take. One answer of the read of
    /// the sessions has the notes and the guesses of up to 100 KB of text: on Sonnet it took up to
    /// 58 seconds, and an attempt that is cut off is paid for and asked again.
    fn longer(self) -> u32 {
        match self {
            Self::SessionNotes => 4,
            _ => 1,
        }
    }

    /// The name in the log and in the settings.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Planner => "planner",
            Self::Suggestions => "suggestions",
            Self::Labeller => "labeller",
            Self::Recommendations => "recommendations",
            Self::SessionNotes => "session_notes",
            Self::Profile => "profile",
            Self::MemoryMatch => "memory_match",
        }
    }

    /// The Claude Code model of the flow when the person has chosen none. A flow moves off Opus
    /// only once its eval gives results no worse than on Opus. The read of the sessions is the
    /// exception: it is most of what a setup costs. On ten sessions Sonnet kept 46 facts where Opus
    /// kept 54, for 8.82 dollars against 12.66; the profile, one call, stays on Opus.
    #[must_use]
    pub fn default_model(self) -> ClaudeModelName {
        match self {
            Self::Planner | Self::Suggestions | Self::SessionNotes => ClaudeModelName::Sonnet,
            Self::Labeller => ClaudeModelName::Haiku,
            Self::Recommendations | Self::Profile | Self::MemoryMatch => ClaudeModelName::Opus,
        }
    }
}

/// A model of Claude Code, by the alias `claude --model` takes for the latest model of the kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClaudeModelName {
    Opus,
    Sonnet,
    Haiku,
}

impl ClaudeModelName {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Opus => "opus",
            Self::Sonnet => "sonnet",
            Self::Haiku => "haiku",
        }
    }
}

/// The gateway Construct calls for its model. Only `proxy_request` does anything.
pub struct ModelGateway {
    settings: Settings,
    client: reqwest::Client,
    state: ModelState,
    /// How Claude Code is started when the harness is Claude Code.
    #[cfg(unix)]
    claude: Option<crate::claude_model::ClaudeModel>,
    attempt_timeout: Duration,
    flow: Flow,
}

impl fmt::Debug for ModelGateway {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelGateway").finish_non_exhaustive()
    }
}

impl ModelGateway {
    /// # Errors
    /// Fails when the HTTP client cannot be built.
    pub fn new(settings: Settings, state: ModelState) -> Result<Self, reqwest::Error> {
        Self::with_attempt_timeout(settings, state, ATTEMPT_TIMEOUT)
    }

    /// As [`ModelGateway::new`], with `timeout` as the limit for one attempt; for the tests,
    /// since the host's limit is [`ATTEMPT_TIMEOUT`].
    ///
    /// # Errors
    /// Fails when the HTTP client cannot be built.
    pub fn with_attempt_timeout(
        settings: Settings,
        state: ModelState,
        timeout: Duration,
    ) -> Result<Self, reqwest::Error> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            settings,
            client,
            state,
            #[cfg(unix)]
            claude: None,
            attempt_timeout: timeout,
            flow: Flow::Planner,
        })
    }

    /// Make the calls as `flow`: Claude Code answers them on the model chosen for it, and the
    /// usage log names it.
    #[must_use]
    pub fn with_flow(mut self, flow: Flow) -> Self {
        self.flow = flow;
        self
    }

    /// Answer the calls with Claude Code, through `claude`, while the harness is Claude Code.
    /// Without it such a call is refused.
    #[cfg(unix)]
    #[must_use]
    pub fn with_claude(mut self, claude: crate::claude_model::ClaudeModel) -> Self {
        self.claude = Some(claude.with_spend(self.state.spend().clone()));
        self
    }

    /// Answer the calls with Claude Code too, in a folder of the data directory that its reader
    /// skips. Without a data directory such a call is refused.
    #[cfg(unix)]
    #[must_use]
    pub fn with_data_claude(self) -> Self {
        if let Ok(data) = crate::records::data_dir() {
            let mut claude = crate::claude_model::ClaudeModel::new(
                data.join(crate::workspace::GATEWAY_DIR_NAME),
            );
            claude.fallback = self.state.fallback.clone();
            self.with_claude(claude)
        } else {
            Event::NoFolder.emit();
            self
        }
    }

    /// The limit for one attempt of a call.
    fn limit(&self) -> Duration {
        self.attempt_timeout * self.flow.longer()
    }

    /// One attempt: the answer's status and body, or why there is none.
    async fn attempt(
        &self,
        target: &Target,
        body: &Bytes,
    ) -> Result<(StatusCode, Bytes), reqwest::Error> {
        let response = target
            .request(&self.client, "application/json", body.clone())
            .timeout(self.limit())
            .send()
            .await?;
        let status = response.status();
        let answer = Bytes::from(read_capped(response, ANSWER_LIMIT).await?);
        Ok((status, answer))
    }
}

/// The longest answer a call may ask the model for, in tokens. The planner asks for what is left
/// of its budget for a whole prompt, which a model with a smaller limit for one answer refuses;
/// this is the gear's default budget, the most a call asked for before it was raised.
pub const MAX_ANSWER_TOKENS: u64 = 32_000;

/// The fields in which a request asks for the length of the answer.
const ANSWER_LENGTH: [&str; 2] = ["max_tokens", "max_completion_tokens"];

/// `body` with its `model` set to `model` and an answer length over [`MAX_ANSWER_TOKENS`] cut to
/// it. A body that is not a JSON object goes on as it is.
fn with_model(body: Bytes, model: &str) -> Bytes {
    match serde_json::from_slice::<serde_json::Value>(&body) {
        Ok(serde_json::Value::Object(mut map)) => {
            map.insert("model".into(), model.into());
            for field in ANSWER_LENGTH {
                if let Some(length) = map.get_mut(field)
                    && length
                        .as_u64()
                        .is_some_and(|asked| asked > MAX_ANSWER_TOKENS)
                {
                    *length = MAX_ANSWER_TOKENS.into();
                }
            }
            serde_json::to_vec(&map).map_or(body, Bytes::from)
        }
        _ => body,
    }
}

/// A failure that may pass on its own: the next attempt can work.
fn is_transient(status: StatusCode) -> bool {
    status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error()
}

fn unimplemented_call() -> CanonicalError {
    CanonicalError::internal("the host's model gateway only forwards model calls").create()
}

#[async_trait]
impl ServiceGatewayClientV1 for ModelGateway {
    async fn create_upstream(
        &self,
        _: SecurityContext,
        _: CreateUpstreamRequest,
    ) -> Result<Upstream, CanonicalError> {
        Err(unimplemented_call())
    }

    async fn get_upstream(&self, _: SecurityContext, _: Uuid) -> Result<Upstream, CanonicalError> {
        Err(unimplemented_call())
    }

    async fn list_upstreams(
        &self,
        _: SecurityContext,
        _: &ListQuery,
    ) -> Result<Vec<Upstream>, CanonicalError> {
        Err(unimplemented_call())
    }

    async fn update_upstream(
        &self,
        _: SecurityContext,
        _: Uuid,
        _: UpdateUpstreamRequest,
    ) -> Result<Upstream, CanonicalError> {
        Err(unimplemented_call())
    }

    async fn delete_upstream(
        &self,
        _: SecurityContext,
        _: Uuid,
        _: Option<oagw_sdk::Revision>,
    ) -> Result<(), CanonicalError> {
        Err(unimplemented_call())
    }

    async fn create_route(
        &self,
        _: SecurityContext,
        _: CreateRouteRequest,
    ) -> Result<Route, CanonicalError> {
        Err(unimplemented_call())
    }

    async fn get_route(&self, _: SecurityContext, _: Uuid) -> Result<Route, CanonicalError> {
        Err(unimplemented_call())
    }

    async fn list_routes(
        &self,
        _: SecurityContext,
        _: Option<Uuid>,
        _: &ListQuery,
    ) -> Result<Vec<Route>, CanonicalError> {
        Err(unimplemented_call())
    }

    async fn update_route(
        &self,
        _: SecurityContext,
        _: Uuid,
        _: UpdateRouteRequest,
    ) -> Result<Route, CanonicalError> {
        Err(unimplemented_call())
    }

    async fn delete_route(
        &self,
        _: SecurityContext,
        _: Uuid,
        _: Option<oagw_sdk::Revision>,
    ) -> Result<(), CanonicalError> {
        Err(unimplemented_call())
    }

    async fn resolve_proxy_target(
        &self,
        _: SecurityContext,
        _: &str,
        _: &str,
        _: &str,
    ) -> Result<(Upstream, Route), CanonicalError> {
        Err(unimplemented_call())
    }

    async fn proxy_request(
        &self,
        _: SecurityContext,
        req: Request<Body>,
    ) -> Result<Response<Body>, CanonicalError> {
        let (parts, body) = req.into_parts();
        if parts.method != Method::POST || parts.uri.path() != format!("/{UPSTREAM_ALIAS}") {
            return Err(CanonicalError::internal(
                "the host's model gateway answers POST /model only",
            )
            .create());
        }
        let body = body
            .into_bytes()
            .await
            .map_err(|_| CanonicalError::internal("the request body could not be read").create())?;
        // The settings are read for every call: a change in Settings is used by the next one.
        #[cfg(unix)]
        if self.settings.harness() == Harness::ClaudeCode {
            let Some(claude) = &self.claude else {
                Event::NoFolder.emit();
                return Err(CanonicalError::service_unavailable().create());
            };
            return match claude
                .complete(
                    &body,
                    self.flow,
                    self.settings.claude_model(self.flow),
                    ATTEMPTS,
                    self.limit(),
                    RETRY_PAUSE,
                )
                .await
            {
                Some((status, answer)) => Ok(answer_response(status, answer)),
                None => Err(CanonicalError::service_unavailable().create()),
            };
        }
        let Some(target) = Target::from_settings(&self.settings.model()) else {
            Event::NotConfigured.emit();
            return Err(CanonicalError::service_unavailable().create());
        };
        let mut body = with_model(body, &target.model);
        if let Some(plain) = target.prepared(&body) {
            body = Bytes::from(plain);
        }

        let mut last = None;
        let mut retried_without_reasoning = false;
        for attempt in 1..=ATTEMPTS {
            match self.attempt(&target, &body).await {
                Ok((status, answer)) if !is_transient(status) => {
                    // The body is only searched here, and the request goes again without it.
                    if !retried_without_reasoning
                        && refuses_tools_with_reasoning(status.as_u16(), &answer)
                        && let Some(plain) = without_reasoning(&body)
                    {
                        target.refused_tools_with_reasoning();
                        body = Bytes::from(plain);
                        retried_without_reasoning = true;
                        continue;
                    }
                    // The status only: the body of an error may quote the request.
                    if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                        // Not retried: the key stays as wrong as it was. The user is told in
                        // `status` and in the log, and saves another key in Settings.
                        self.state.reject(&target);
                        Event::RejectedKey(status).emit();
                    } else if status.is_success() {
                        self.state.accept();
                        log_tokens(&answer);
                        self.state.spend().add_used(self.flow, api_usage(&answer));
                    } else {
                        Event::ApiStatus(status, None).emit();
                    }
                    return Ok(answer_response(status, answer));
                }
                Ok((status, _)) => {
                    Event::ApiStatus(status, Some((attempt, ATTEMPTS))).emit();
                    last = Some(Some(status));
                }
                Err(e) => {
                    // A transport error can quote the URL; the key is never in the URL.
                    Event::ApiFailure(failure_kind(&e), attempt, ATTEMPTS).emit();
                    last = Some(None);
                }
            }
            if attempt < ATTEMPTS {
                tokio::time::sleep(RETRY_PAUSE * attempt).await;
            }
        }
        match last {
            // The upstream's own refusal after the retries: pass it on as it is.
            Some(Some(status)) => Ok(answer_response(status, Bytes::new())),
            _ => Err(CanonicalError::service_unavailable().create()),
        }
    }
}

/// Record only the token counts from a successful API response.
pub(crate) fn log_tokens(answer: &[u8]) {
    if let Ok(reply) = serde_json::from_slice::<serde_json::Value>(answer)
        && let Some(usage) = reply.get("usage")
    {
        Event::Tokens {
            input: usage["prompt_tokens"].as_u64().unwrap_or(0),
            output: usage["completion_tokens"].as_u64().unwrap_or(0),
        }
        .emit();
    }
}

/// The usage of an API answer: its tokens, and no price.
fn api_usage(answer: &[u8]) -> crate::spend::Used {
    let usage = serde_json::from_slice::<serde_json::Value>(answer)
        .map(|reply| reply["usage"].clone())
        .unwrap_or_default();
    crate::spend::Used {
        calls: 1,
        prompt: usage["prompt_tokens"].as_u64().unwrap_or(0),
        answer: usage["completion_tokens"].as_u64().unwrap_or(0),
        usd: 0.0,
        unpriced: 1,
    }
}

fn failure_kind(e: &reqwest::Error) -> &'static str {
    if e.is_timeout() {
        "timeout"
    } else if e.is_connect() {
        "connect"
    } else {
        "transport"
    }
}

fn answer_response(status: StatusCode, body: Bytes) -> Response<Body> {
    let mut response = Response::new(Body::Bytes(body));
    *response.status_mut() = status;
    response
}

#[cfg(test)]
// A failed `unwrap` in a test is a failed test.
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_long_answer_length_is_cut_and_a_short_one_kept() {
        let body = |text: &str| {
            let sent = with_model(Bytes::from(text.to_owned()), "m");
            serde_json::from_slice::<serde_json::Value>(&sent).unwrap()
        };
        let long = body(r#"{"model":"x","max_tokens":128000,"max_completion_tokens":127000}"#);
        assert_eq!(long["model"], "m");
        assert_eq!(long["max_tokens"], MAX_ANSWER_TOKENS);
        assert_eq!(long["max_completion_tokens"], MAX_ANSWER_TOKENS);
        let short = body(r#"{"max_tokens":500}"#);
        assert_eq!(short["max_tokens"], 500);
        assert!(body("{}").get("max_tokens").is_none());
    }

    #[test]
    fn lock_preserves_refusals_without_copying_credentials_or_poisoning_a_new_key() {
        use crate::settings::Update;
        use crate::vault::checkpoint::flush_for_test;
        let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let settings = Settings::open(&root).unwrap();
        settings.apply(Update::parse(r#"{"model":{"api_key":"private-key","model":"m","base_url":"https://private.example/v1"}}"#).unwrap()).unwrap();
        let open = || {
            let state = ModelState::default();
            state.checkpoint(&settings, Slot::test(&root, "model-status"));
            state
        };
        let state = open();
        state.reject(&Target::from_settings(&settings.model()).unwrap());
        let selected = (Flow::Labeller, ClaudeModelName::Haiku);
        crate::sync::lock(&state.fallback)
            .unavailable
            .insert(selected);
        flush_for_test(&root);
        let saved = Slot::test(&root, "model-status")
            .take::<serde_json::Value>()
            .unwrap();
        assert!(!saved.to_string().contains("private"));
        Slot::test(&root, "model-status").on_lock(move || Some(saved));
        flush_for_test(&root);
        let restored = open();
        assert_eq!(restored.health(&settings.model()), ModelHealth::KeyRejected);
        assert!(
            crate::sync::lock(&restored.fallback)
                .unavailable
                .contains(&selected)
        );
        flush_for_test(&root);
        settings
            .apply(Update::parse(r#"{"model":{"api_key":"replacement"}}"#).unwrap())
            .unwrap();
        let changed = open();
        assert_eq!(changed.health(&settings.model()), ModelHealth::Configured);
        changed.reject(&Target::from_settings(&settings.model()).unwrap());
        changed.accept();
        flush_for_test(&root);
        assert_eq!(open().health(&settings.model()), ModelHealth::Configured);
        flush_for_test(&root);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_key_is_in_no_debug_output() {
        let model = Model {
            base_url: "https://x.example/v1".into(),
            model: "m".into(),
            api_key: Some("sk-top-secret".into()),
            key_header: String::new(),
        };
        let target = Target::from_settings(&model).unwrap();
        let state = ModelState::default();
        state.reject(&target);
        assert_eq!(state.health(&model), ModelHealth::KeyRejected);
        assert!(!format!("{state:?}").contains("sk-top-secret"));
        assert!(!format!("{:?}", state.lock()).contains("sk-top-secret"));
    }
}
