use std::ops::Deref;
use std::sync::Arc;

use nakara_core::Container;

use crate::{HttpError, contract};

/// Extractor that takes a service from the container in a handler:
/// `async fn index(Inject(todos): Inject<TodoService>)`.
pub struct Inject<T>(pub Arc<T>);

impl<T> Deref for Inject<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: Send + Sync + 'static> contract::FromRequestParts<Container> for Inject<T> {
    type Rejection = HttpError;

    fn from_request_parts<'a>(
        _parts: &'a mut contract::RequestParts,
        container: &'a Container,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            container
                .resolve::<T>()
                .map(Inject)
                .map_err(HttpError::from)
        })
    }
}
