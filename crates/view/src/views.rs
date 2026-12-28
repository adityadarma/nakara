use std::{future::Future, pin::Pin, sync::Arc};

use nakara_core::Container;
use nakara_http::{
    HttpError, HttpResult, IntoResponse, Response,
    contract::{FromRequestParts, RequestParts},
};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::{Html, ViewManager};

/// What a composer returns: a JSON object of shared data.
pub type ComposerFuture<'a> = Pin<Box<dyn Future<Output = HttpResult<Value>> + Send + 'a>>;

/// Computes the data `ViewProvider::share` adds to every page of a request.
pub type ViewComposer =
    Arc<dyn for<'a> Fn(&'a mut RequestParts, &'a Container) -> ComposerFuture<'a> + Send + Sync>;

pub(crate) struct ViewComposers(pub(crate) Vec<ViewComposer>);

/// The view renderer for a handler. It holds the data that the composers of
/// `ViewProvider::share` computed for this request. With the `session`
/// feature it also holds `csrf`, `status`, `error` and `errors`, and
/// `ViewProvider::share_user` adds `auth.user`.
///
/// ```ignore
/// #[get("/")]
/// async fn home(views: Views) -> HttpResult<Response> {
///     views.response("home", json!({ "posts": posts }))
/// }
/// ```
///
/// For a status other than `200`, wrap the response:
/// `(StatusCode::UNPROCESSABLE_ENTITY, views.response("form", data)?)`.
pub struct Views {
    manager: Arc<ViewManager>,
    shared: Map<String, Value>,
}

impl Views {
    /// Renders `name` with the shared data and `data`, a serializable object
    /// or `()`. A key in `data` replaces the shared key of the same name.
    pub fn html<S: Serialize>(&self, name: &str, data: S) -> HttpResult<Html> {
        let mut context = self.shared.clone();
        merge(
            &mut context,
            serde_json::to_value(data).map_err(HttpError::internal)?,
        )?;
        self.manager.html(name, context)
    }

    /// `html` as a `200` response.
    pub fn response<S: Serialize>(&self, name: &str, data: S) -> HttpResult<Response> {
        Ok(self.html(name, data)?.into_response())
    }
}

/// What the session adds to every page: the CSRF token and the flash values
/// `status`, `error` and `errors`. Nothing is added for a request without a
/// session.
#[cfg(feature = "session")]
fn session_data(parts: &RequestParts) -> Value {
    let Some(session) = parts.extensions.get::<nakara_session::Session>() else {
        return Value::Null;
    };
    serde_json::json!({
        "csrf": session.token(),
        "status": session.get::<String>("status"),
        "error": session.get::<String>("error"),
        "errors": session.get::<Value>("errors"),
    })
}

fn merge(context: &mut Map<String, Value>, value: Value) -> HttpResult<()> {
    match value {
        Value::Object(values) => context.extend(values),
        Value::Null => {}
        _ => return Err(HttpError::internal("view data must be a JSON object")),
    }
    Ok(())
}

/// Like `merge`, for the data of composers: when a key holds an object on
/// both sides, the two objects are merged, so two composers can each add a key
/// to `auth`. Any other value replaces the earlier one.
fn merge_shared(context: &mut Map<String, Value>, value: Value) -> HttpResult<()> {
    match value {
        Value::Object(values) => {
            for (key, value) in values {
                match (context.get_mut(&key), value) {
                    (Some(Value::Object(current)), Value::Object(added)) => {
                        merge_shared(current, Value::Object(added))?;
                    }
                    (_, value) => {
                        context.insert(key, value);
                    }
                }
            }
            Ok(())
        }
        Value::Null => Ok(()),
        _ => Err(HttpError::internal("view data must be a JSON object")),
    }
}

impl FromRequestParts<Container> for Views {
    type Rejection = HttpError;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        container: &'a Container,
    ) -> Pin<Box<dyn Future<Output = Result<Self, Self::Rejection>> + Send + 'a>> {
        Box::pin(async move {
            let manager = container
                .get::<ViewManager>()
                .ok_or_else(|| HttpError::internal("ViewManager is not bound; add ViewProvider"))?;
            let mut shared = Map::new();
            #[cfg(feature = "session")]
            merge_shared(&mut shared, session_data(parts))?;
            if let Some(composers) = container.get::<ViewComposers>() {
                for composer in &composers.0 {
                    merge_shared(&mut shared, composer(parts, container).await?)?;
                }
            }
            Ok(Self { manager, shared })
        })
    }
}

#[cfg(test)]
#[path = "../tests/unit/views.rs"]
mod tests;
