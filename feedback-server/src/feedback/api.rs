//! The routes of the feedback: `POST /feedback/v1/feedback`, which the apps send their feedback to
//! (public: the apps send feedback before anyone signs in), and, for admins only,
//! `GET /feedback/v1/feedback`, which lists the feedback, and
//! `GET /feedback/v1/feedback/{id}/screenshot`, which gives back the screenshot kept with one.

use std::sync::Arc;

use axum::extract::rejection::JsonRejection;
use axum::extract::{Extension, Json, Path};
use axum::http::{StatusCode, header};
use axum::{Router, response::IntoResponse};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use time::OffsetDateTime;
use toolkit::api::canonical_prelude::{ApiResult, CanonicalError, resource_error};
use toolkit::api::odata::OData;
use toolkit::api::operation_builder::{
    CORE_GLOBAL_BASE_LICENSE_FEATURE, LicenseFeature, OperationBuilderODataExt,
};
use toolkit::api::{OpenApiRegistry, OperationBuilder};
use toolkit_odata::{ODataOrderBy, OrderKey, Page, SortDir};
use uuid::Uuid;

use super::odata::FeedbackFilterField;
use super::repository::{FeedbackRepository, ListedFeedback, NewFeedback, Source};

/// The longest text kept, in characters.
const MAX_TEXT_CHARS: usize = 10_000;
/// The longest name kept, in characters.
const MAX_NAME_CHARS: usize = 200;
/// The longest email address kept, in characters.
const MAX_EMAIL_CHARS: usize = 254;
/// The longest app version, system or page kept, in characters.
const MAX_CONTEXT_CHARS: usize = 64;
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
    /// What the person wrote; may be empty or absent only when `liked` is set.
    #[serde(default)]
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
    /// Where the person may be reached about it, sent only when they agreed to it; absent, `null`
    /// or blank for none.
    #[serde(default)]
    pub email: Option<String>,
    /// The version of the app that sent it, e.g. `Construct 0.1.1 (261217.1)`.
    #[serde(default)]
    pub app_version: Option<String>,
    /// The system the app ran on, e.g. `macOS 15.2`.
    #[serde(default)]
    pub system: Option<String>,
    /// The page of the app the person was on, e.g. `Settings`.
    #[serde(default)]
    pub page: Option<String>,
}

#[derive(Debug)]
#[toolkit_macros::api_dto(response)]
pub struct FeedbackSentResponse {
    #[schema(value_type = String)]
    pub id: Uuid,
}

/// A feedback in a list.
#[derive(Debug)]
#[toolkit_macros::api_dto(response)]
pub struct FeedbackDto {
    #[schema(value_type = String)]
    pub id: Uuid,
    pub text: String,
    pub liked: Option<bool>,
    pub name: Option<String>,
    /// `computer` or `phone`.
    pub source: String,
    /// When it was sent, as RFC 3339 in UTC.
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String)]
    pub created_at: OffsetDateTime,
    /// Where the person may be reached about it, if they agreed to it.
    pub email: Option<String>,
    pub app_version: Option<String>,
    pub system: Option<String>,
    pub page: Option<String>,
}

impl From<ListedFeedback> for FeedbackDto {
    fn from(row: ListedFeedback) -> Self {
        Self {
            id: row.id,
            text: row.text,
            liked: row.liked,
            name: row.name,
            source: row.source,
            created_at: row.created_at,
            email: row.email,
            app_version: row.app_version,
            system: row.system,
            page: row.page,
        }
    }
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

/// An optional text field: trimmed, blank as none, no U+0000, at most `max` characters.
fn optional_text(
    field: &str,
    value: Option<String>,
    max: usize,
) -> Result<Option<String>, CanonicalError> {
    let value = value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
    if value.as_deref().is_some_and(has_nul) {
        return Err(invalid(
            field,
            &format!("the {field} must not contain U+0000"),
        ));
    }
    if value.as_ref().is_some_and(|v| v.chars().count() > max) {
        return Err(invalid(
            field,
            &format!("the {field} must be at most {max} characters"),
        ));
    }
    Ok(value)
}

/// An address with one `@`, something before it, a dot inside the domain, and no white space.
fn looks_like_email(value: &str) -> bool {
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && !value.chars().any(char::is_whitespace)
        && domain.split_once('.').is_some_and(|(host, rest)| {
            !host.is_empty() && !rest.is_empty() && !rest.ends_with('.')
        })
}

fn validate(request: SendFeedbackRequest) -> Result<NewFeedback, CanonicalError> {
    let SendFeedbackRequest {
        text,
        liked,
        name,
        source,
        screenshot,
        email,
        app_version,
        system,
        page,
    } = request;
    // A like or a dislike is feedback on its own; without one, the text is all there is.
    let text = if text.trim().is_empty() {
        if liked.is_none() {
            return Err(invalid(
                "text",
                "the text must not be empty without a like or a dislike",
            ));
        }
        String::new()
    } else {
        text
    };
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
    let email = optional_text("email", email, MAX_EMAIL_CHARS)?;
    if email.as_deref().is_some_and(|e| !looks_like_email(e)) {
        return Err(invalid(
            "email",
            "the email must be an address like name@example.com",
        ));
    }
    let app_version = optional_text("app_version", app_version, MAX_CONTEXT_CHARS)?;
    let system = optional_text("system", system, MAX_CONTEXT_CHARS)?;
    let page = optional_text("page", page, MAX_CONTEXT_CHARS)?;
    Ok(NewFeedback {
        text,
        liked,
        name,
        source,
        screenshot,
        email,
        app_version,
        system,
        page,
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

async fn list_feedback(
    Extension(repository): Extension<Arc<FeedbackRepository>>,
    OData(mut query): OData,
) -> ApiResult<Json<Page<FeedbackDto>>> {
    // Newest first, the id breaking a tie, unless the request orders it.
    if query.order.is_empty() {
        query = query.with_order(ODataOrderBy(vec![
            OrderKey {
                field: "created_at".to_owned(),
                dir: SortDir::Desc,
            },
            OrderKey {
                field: "id".to_owned(),
                dir: SortDir::Desc,
            },
        ]));
    }
    // A bad filter, order or cursor is the caller's (400); the rest is ours (500).
    let page = repository.list(&query).await.map_err(|e| {
        if let toolkit_odata::Error::Db(_) = e {
            tracing::error!(error = ?e, "could not list the feedback");
            CanonicalError::internal("could not list the feedback").create()
        } else {
            CanonicalError::from(e)
        }
    })?;
    Ok(Json(page.map_items(FeedbackDto::from)))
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

    let router = OperationBuilder::get("/feedback/v1/feedback")
        .operation_id("feedback.list_feedback")
        .summary("List the feedback")
        .description(
            "Lists the feedback, newest first, in pages. For admins: the request needs an admin token.",
        )
        .tag("Feedback")
        .authenticated()
        .require_license_features::<License>([])
        .query_param_typed("limit", false, "Feedback per page, 25 by default, 200 at most", "integer")
        .query_param("cursor", false, "The cursor of a page, from the page before")
        .handler(list_feedback)
        .json_response_with_schema::<Page<FeedbackDto>>(openapi, StatusCode::OK, "A page of feedback")
        .with_odata_filter::<FeedbackFilterField>()
        .with_odata_orderby::<FeedbackFilterField>()
        .error_400(openapi)
        .error_401(openapi)
        .error_500(openapi)
        .register(router, openapi);

    OperationBuilder::get("/feedback/v1/feedback/{id}/screenshot")
        .operation_id("feedback.get_screenshot")
        .summary("Get the screenshot of a feedback")
        .description("Gives back the PNG kept with a feedback. For admins: the request needs an admin token.")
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
