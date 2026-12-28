use serde::Deserialize;

use super::*;
use crate::contract::FromRequestParts;

#[derive(Deserialize)]
struct Search {
    q: Option<String>,
    page: Option<u32>,
}

#[derive(Deserialize)]
struct Required {
    #[allow(dead_code)]
    page: u32,
}

async fn extract<T: DeserializeOwned + Send + 'static>(uri: &str) -> Result<T, HttpError> {
    let (mut parts, ()) = ::http::Request::builder()
        .uri(uri)
        .body(())
        .unwrap()
        .into_parts();
    Query::<T>::from_request_parts(&mut parts, &Container::new())
        .await
        .map(|query| query.0)
}

#[tokio::test]
async fn reads_the_query_string_with_percent_escapes() {
    let search: Search = extract("/posts?q=rust%20web&page=2").await.unwrap();
    assert_eq!(search.q.as_deref(), Some("rust web"));
    assert_eq!(search.page, Some(2));
}

#[tokio::test]
async fn a_missing_query_is_empty() {
    let search: Search = extract("/posts").await.unwrap();
    assert!(search.q.is_none() && search.page.is_none());
}

#[tokio::test]
async fn a_value_that_does_not_fit_is_a_400() {
    assert!(matches!(
        extract::<Search>("/posts?page=abc").await,
        Err(HttpError::BadRequest(_))
    ));
    assert!(matches!(
        extract::<Required>("/posts").await,
        Err(HttpError::BadRequest(_))
    ));
}
