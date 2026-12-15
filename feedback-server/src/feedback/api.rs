//! The routes of the feedback: `POST /feedback/v1/feedback`, which the apps send their feedback to
//! (public: the apps send feedback before anyone signs in), and
//! `GET /feedback/v1/feedback/{id}/screenshot`, which gives back the screenshot kept with one (for
//! a signed-in request).

use std::sync::Arc;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Extension, Json, Path};
use axum::http::{StatusCode, header};
use axum::{Router, response::IntoResponse};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use toolkit::api::canonical_prelude::{ApiResult, CanonicalError, resource_error};
use toolkit::api::operation_builder::{CORE_GLOBAL_BASE_LICENSE_FEATURE, LicenseFeature};
use toolkit::api::{OpenApiRegistry, OperationBuilder};
use uuid::Uuid;

use super::repository::{FeedbackRepository, NewFeedback, Source};

/// The longest text kept, in characters.
const MAX_TEXT_CHARS: usize = 10_000;
/// The longest name kept, in characters.
const MAX_NAME_CHARS: usize = 200;
/// The largest screenshot kept, in bytes once decoded.
const MAX_SCREENSHOT_BYTES: usize = 10 * 1024 * 1024;
/// What every PNG starts with.
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// The route needs no license feature beyond the base one.
struct License;

impl AsRef<str> for License {
    fn as_ref(&self) -> &'static str {
        CORE_GLOBAL_BASE_LICENSE_FEATURE
    }
}

impl LicenseFeature for License {}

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
    /// A PNG of the screen, in standard padded base64 (no `data:` prefix), at most 10 MiB decoded;
    /// absent, `null` or blank for none.
    #[serde(default)]
    pub screenshot: Option<String>,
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

/// Decodes a screenshot and checks that it is a PNG of an allowed size.
fn decode_screenshot(encoded: &str) -> Result<Vec<u8>, CanonicalError> {
    let encoded = encoded.trim();
    // The size of what the text would decode to, before decoding any of it.
    if encoded.len() > MAX_SCREENSHOT_BYTES.div_ceil(3) * 4 {
        return Err(invalid(
            "screenshot",
            "the screenshot must be at most 10 MiB",
        ));
    }
    let bytes = STANDARD
        .decode(encoded)
        .map_err(|_| invalid("screenshot", "the screenshot must be base64"))?;
    if bytes.len() > MAX_SCREENSHOT_BYTES {
        return Err(invalid(
            "screenshot",
            "the screenshot must be at most 10 MiB",
        ));
    }
    if !bytes.starts_with(PNG_SIGNATURE) {
        return Err(invalid("screenshot", "the screenshot must be a PNG"));
    }
    Ok(bytes)
}

fn validate(request: SendFeedbackRequest) -> Result<NewFeedback, CanonicalError> {
    let SendFeedbackRequest {
        text,
        liked,
        name,
        source,
        screenshot,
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
    let screenshot = screenshot
        .filter(|s| !s.trim().is_empty())
        .map(|s| decode_screenshot(&s))
        .transpose()?;
    Ok(NewFeedback {
        text,
        liked,
        name,
        source,
        screenshot,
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

async fn get_screenshot(
    Extension(repository): Extension<Arc<FeedbackRepository>>,
    Path(id): Path<Uuid>,
) -> ApiResult<impl IntoResponse> {
    let screenshot = repository.screenshot(id).await.map_err(|e| {
        tracing::error!(error = ?e, "could not read a screenshot");
        CanonicalError::internal("could not read the screenshot").create()
    })?;
    match screenshot {
        Some(bytes) => Ok((
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            ],
            bytes,
        )),
        None => Err(FeedbackError::not_found("the feedback has no screenshot")
            .with_resource(id.to_string())
            .create()),
    }
}

pub fn register_routes(
    router: Router,
    openapi: &dyn OpenApiRegistry,
    repository: Arc<FeedbackRepository>,
) -> Router {
    let router = OperationBuilder::post("/feedback/v1/feedback")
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
        .register(router, openapi);

    OperationBuilder::get("/feedback/v1/feedback/{id}/screenshot")
        .operation_id("feedback.get_screenshot")
        .summary("Get the screenshot of a feedback")
        .description("Gives back the PNG kept with a feedback.")
        .tag("Feedback")
        .authenticated()
        .require_license_features::<License>([])
        .path_param("id", "The id of the feedback")
        .handler(get_screenshot)
        .text_response(StatusCode::OK, "The screenshot", "image/png")
        .error_400(openapi)
        .error_401(openapi)
        .error_404(openapi)
        .error_500(openapi)
        .register(router, openapi)
        .layer(Extension(repository))
}
