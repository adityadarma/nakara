use std::{future::Future, pin::Pin};

use nakara_core::Container;
use serde::de::DeserializeOwned;

use crate::{HttpError, contract};

/// The query string of the URL, such as a search or filter form sent with
/// `method="get"`. A missing query is an empty string, so a struct whose
/// fields are all `Option` or `#[serde(default)]` still extracts. A value that
/// does not fit `T` is a 400.
///
/// ```ignore
/// #[derive(Deserialize)]
/// struct Search {
///     q: Option<String>,
///     page: Option<u32>,
/// }
///
/// #[get("/posts")]
/// async fn index(Query(search): Query<Search>) -> HttpResult<Response> { /* ... */ }
/// ```
pub struct Query<T>(pub T);

impl<T: DeserializeOwned + Send + 'static> contract::FromRequestParts<Container> for Query<T> {
    type Rejection = HttpError;

    fn from_request_parts<'a>(
        parts: &'a mut contract::RequestParts,
        _: &'a Container,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>> {
        Box::pin(async move {
            serde_urlencoded::from_str(parts.uri.query().unwrap_or_default())
                .map(Self)
                .map_err(|_| HttpError::BadRequest("invalid query string".into()))
        })
    }
}

#[cfg(test)]
#[path = "../tests/unit/query.rs"]
mod tests;
