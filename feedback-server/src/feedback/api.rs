//! `POST /feedback/v1/feedback`: the route the apps send their feedback to. It is public: the apps
//! send feedback before anyone signs in.

use std::sync::Arc;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Extension, Json};
use axum::http::StatusCode;
use axum::{Router, response::IntoResponse};
use toolkit::api::canonical_prelude::{ApiResult, CanonicalError, resource_error};
use toolkit::api::{OpenApiRegistry, OperationBuilder};
use uuid::Uuid;

use super::repository::{FeedbackRepository, NewFeedback, Source};

/// The longest text kept, in characters.
const MAX_TEXT_CHARS: usize = 10_000;
/// The longest name kept, in characters.
const MAX_NAME_CHARS: usize = 200;

#[resource_error(gts_id!("cf.feedback.feedback.feedback.v1~"))]
pub struct FeedbackError;

#[derive(Debug)]
#[toolkit_macros::api_dto(request)]
pub struct SendFeedbackRequest {
    /// What the person wrote; not empty.
    pub text: String,
    /// `true` for a like, `false` for a dislike; absent or `null` for neither.
    #[serde(default)]
    pub liked: Option<bool>,
    /// Who sent it, if they said.
    #[serde(default)]
    pub name: Option<String>,
    /// `computer` or `phone`.
    pub source: String,
}

#[derive(Debug)]
#[toolkit_macros::api_dto(response)]
pub struct FeedbackSentResponse {
    #[schema(value_type = String)]
    pub id: Uuid,
}

fn invalid(field: &str, message: &str) -> CanonicalError {
    FeedbackError::invalid_argument()
        .with_field_violation(field, message, "VALIDATION_ERROR")
        .create()
}

fn has_nul(value: &str) -> bool {
    // Postgres does not store U+0000 in text.
    value.contains('\0')
}

fn validate(request: SendFeedbackRequest) -> Result<NewFeedback, CanonicalError> {
    let SendFeedbackRequest {
        text,
        liked,
        name,
        source,
    } = request;
    if text.trim().is_empty() {
        return Err(invalid("text", "the text must not be empty"));
    }
    if has_nul(&text) {
        return Err(invalid("text", "the text must not contain U+0000"));
    }
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(invalid(
            "text",
            &format!("the text must be at most {MAX_TEXT_CHARS} characters"),
        ));
    }
    let name = name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty());
    if name.as_deref().is_some_and(has_nul) {
        return Err(invalid("name", "the name must not contain U+0000"));
    }
    if name
        .as_ref()
        .is_some_and(|n| n.chars().count() > MAX_NAME_CHARS)
    {
        return Err(invalid(
            "name",
            &format!("the name must be at most {MAX_NAME_CHARS} characters"),
        ));
    }
    let source = Source::parse(&source)
        .ok_or_else(|| invalid("source", "the source must be `computer` or `phone`"))?;
    Ok(NewFeedback {
        text,
        liked,
        name,
        source,
    })
}

async fn send_feedback(
    Extension(repository): Extension<Arc<FeedbackRepository>>,
    request: Result<Json<SendFeedbackRequest>, JsonRejection>,
) -> ApiResult<impl IntoResponse> {
    // A body that is not the JSON of a request (a field missing or of the wrong type, another
    // content type) is as invalid as a field that breaks its rule: 400, not the extractor's 422.
    let Json(request) = request.map_err(|rejection| invalid("body", &rejection.body_text()))?;
    let feedback = validate(request)?;
    let id = repository.insert(feedback).await.map_err(|e| {
        tracing::error!(error = ?e, "could not keep a feedback");
        CanonicalError::internal("could not keep the feedback").create()
    })?;
    Ok((StatusCode::CREATED, Json(FeedbackSentResponse { id })))
}

pub fn register_routes(
    router: Router,
    openapi: &dyn OpenApiRegistry,
    repository: Arc<FeedbackRepository>,
) -> Router {
    OperationBuilder::post("/feedback/v1/feedback")
        .operation_id("feedback.send_feedback")
        .summary("Send a feedback")
        .description("Keeps a feedback sent from the computer app or the phone app. No sign-in.")
        .tag("Feedback")
        .anonymous()
        .exposed()
        .json_request::<SendFeedbackRequest>(openapi, "The feedback")
        .handler(send_feedback)
        .json_response_with_schema::<FeedbackSentResponse>(
            openapi,
            StatusCode::CREATED,
            "The feedback is kept",
        )
        .error_400(openapi)
        .error_500(openapi)
        .register(router, openapi)
        .layer(Extension(repository))
}
