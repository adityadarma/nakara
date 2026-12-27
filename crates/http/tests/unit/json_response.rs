use std::collections::HashMap;

use super::*;
use crate::{
    HttpResult,
    contract::{HeaderValue, header},
};

fn body(response: &HttpResponse) -> serde_json::Value {
    serde_json::from_slice(&response.body).unwrap()
}

#[test]
fn ok_is_200_json() {
    let response = JsonResponse::ok(serde_json::json!({ "id": 1 })).into_response();
    assert_eq!(response.parts.status, StatusCode::OK);
    assert_eq!(
        response.parts.headers[header::CONTENT_TYPE],
        "application/json"
    );
    assert_eq!(body(&response), serde_json::json!({ "id": 1 }));
}

#[test]
fn created_is_201_and_new_takes_any_status() {
    let created = JsonResponse::created(["a"]).into_response();
    assert_eq!(created.parts.status, StatusCode::CREATED);
    assert_eq!(body(&created), serde_json::json!(["a"]));

    let accepted = JsonResponse::new(StatusCode::ACCEPTED, "queued").into_response();
    assert_eq!(accepted.parts.status, StatusCode::ACCEPTED);
    assert_eq!(body(&accepted), serde_json::json!("queued"));
}

#[test]
fn no_content_has_no_body() {
    let response = JsonResponse::no_content().into_response();
    assert_eq!(response.parts.status, StatusCode::NO_CONTENT);
    assert!(response.body.is_empty());
}

#[test]
fn headers_can_be_added_through_deref() {
    let mut response = JsonResponse::ok("x");
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    let response: HttpResponse = response.into();
    assert_eq!(response.parts.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        response.parts.headers[header::CONTENT_TYPE],
        "application/json"
    );
}

#[test]
fn a_body_that_cannot_be_serialized_is_a_json_server_error() {
    // JSON object keys must be strings, so a map keyed by a tuple fails.
    let data: HashMap<(i32, i32), i32> = HashMap::from([((1, 2), 3)]);
    let response = JsonResponse::ok(data).into_response();
    assert_eq!(response.parts.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        response.parts.headers[header::CONTENT_TYPE],
        "application/json"
    );
    assert_eq!(
        body(&response),
        serde_json::json!({ "error": { "message": "internal server error" } })
    );
}

struct Denied;

impl IntoResponse for Denied {
    fn into_response(self) -> HttpResponse {
        StatusCode::FORBIDDEN.into_response()
    }
}

#[test]
fn a_result_answers_with_either_side_of_any_error_type() {
    let ok: Result<JsonResponse, Denied> = Ok(JsonResponse::created("x"));
    assert_eq!(ok.into_response().parts.status, StatusCode::CREATED);

    let denied: Result<JsonResponse, Denied> = Err(Denied);
    assert_eq!(denied.into_response().parts.status, StatusCode::FORBIDDEN);

    let failed: HttpResult<JsonResponse> = Err(HttpError::not_found("missing"));
    let response = failed.into_response();
    assert_eq!(response.parts.status, StatusCode::NOT_FOUND);
    assert_eq!(
        body(&response),
        serde_json::json!({ "error": { "message": "missing" } })
    );
}
