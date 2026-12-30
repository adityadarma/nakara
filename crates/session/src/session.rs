use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use nakara_http::contract::{FromRequestParts as ContractFromRequestParts, RequestParts};
use nakara_http::{HttpError, HttpResult, Response, redirect};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::SessionError;

/// Session key holding the CSRF token.
pub const TOKEN_KEY: &str = "_token";

/// Request header carrying the CSRF token.
pub const CSRF_HEADER: &str = "x-csrf-token";
/// Form field that carries the CSRF token in a urlencoded HTML form.
pub const FORM_FIELD: &str = "_token";

/// What is stored for a session: its values plus flash bookkeeping.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Payload {
    #[serde(default)]
    pub data: Map<String, Value>,
    /// Keys flashed during this request, kept for the next one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flash_new: Vec<String>,
    /// Keys flashed during the previous request, removed after this one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flash_old: Vec<String>,
    /// Unix seconds when the absolute lifetime started: set on the first
    /// write and again by `Session::restart_lifetime`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<i64>,
}

impl Payload {
    /// Ends the request for flash data: drops last request's flashed keys
    /// and keeps this request's for the next one. Whether anything changed.
    pub fn age_flash(&mut self) -> bool {
        if self.flash_old.is_empty() && self.flash_new.is_empty() {
            return false;
        }
        for key in self.flash_old.drain(..) {
            self.data.remove(&key);
        }
        self.flash_old = std::mem::take(&mut self.flash_new);
        true
    }
}

#[derive(Debug)]
pub(crate) struct State {
    /// Current id. For the cookie driver it is never sent or stored.
    pub id: String,
    /// The id was read from a valid, unexpired session.
    pub loaded: bool,
    /// The request presented a session cookie, valid or not.
    pub presented: bool,
    /// Expiry of the loaded session, for refreshing it before it runs out.
    pub expires_at: Option<i64>,
    /// Ids replaced by `regenerate` or `invalidate`, destroyed on save.
    pub replaced: Vec<String>,
    pub payload: Payload,
    pub dirty: bool,
}

/// The current request's session. Extract it in a handler; the `start`
/// middleware loads it before the handler and saves it afterwards. Clones
/// share one state, so changes made in middleware, guards, and handlers of
/// the same request all reach the response.
///
/// Values are JSON. A session with no values sends no cookie and writes
/// nothing, so requests that never touch it (API calls with bearer tokens)
/// cost no storage.
#[derive(Clone, Debug)]
pub struct Session(Arc<Mutex<State>>);

impl Session {
    pub(crate) fn new(state: State) -> Self {
        Self(Arc::new(Mutex::new(state)))
    }

    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Session id. Changes after `regenerate` and `invalidate`.
    pub fn id(&self) -> String {
        self.state().id.clone()
    }

    /// Whether the request came with a valid session.
    pub fn is_loaded(&self) -> bool {
        self.state().loaded
    }

    /// `None` when missing or stored with another type.
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let value = self.state().payload.data.get(key).cloned()?;
        serde_json::from_value(value).ok()
    }

    pub fn has(&self, key: &str) -> bool {
        self.state().payload.data.contains_key(key)
    }

    /// Every value, including `_token`.
    pub fn all(&self) -> Map<String, Value> {
        self.state().payload.data.clone()
    }

    /// Stores `value` under `key`, replacing any previous value (flashed or not).
    pub fn put(&self, key: impl Into<String>, value: impl Serialize) -> Result<(), SessionError> {
        let key = key.into();
        let value = serde_json::to_value(value).map_err(|error| error.to_string())?;
        let mut state = self.state();
        state.payload.flash_old.retain(|old| *old != key);
        state.payload.data.insert(key, value);
        state.dirty = true;
        Ok(())
    }

    /// Removes `key` and returns its value.
    pub fn forget(&self, key: &str) -> Option<Value> {
        let mut state = self.state();
        let value = state.payload.data.remove(key);
        if value.is_some() {
            state.dirty = true;
        }
        value
    }

    /// Removes `key` and returns its value as `T`.
    pub fn pull<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        serde_json::from_value(self.forget(key)?).ok()
    }

    /// Stores `value` for this request and the next one only, for example a
    /// status message shown after a redirect.
    pub fn flash(&self, key: impl Into<String>, value: impl Serialize) -> Result<(), SessionError> {
        let key = key.into();
        self.put(key.clone(), value)?;
        let mut state = self.state();
        if !state.payload.flash_new.contains(&key) {
            state.payload.flash_new.push(key);
        }
        Ok(())
    }

    /// Flashes `value` under `key` and answers a `303 See Other` to `to`, the
    /// answer to a form post.
    pub fn flash_redirect(
        &self,
        to: &str,
        key: impl Into<String>,
        value: impl Serialize,
    ) -> HttpResult<Response> {
        self.flash(key, value)?;
        Ok(redirect(to))
    }

    /// Flashes `message` as `status`, the key that `nakara-view` shows as the
    /// success message, and redirects to `to`.
    pub fn redirect_with_status(&self, to: &str, message: &str) -> HttpResult<Response> {
        self.flash_redirect(to, "status", message)
    }

    /// Flashes `message` as `error`, the key that `nakara-view` shows as the
    /// error message, and redirects to `to`.
    pub fn redirect_with_error(&self, to: &str, message: &str) -> HttpResult<Response> {
        self.flash_redirect(to, "error", message)
    }

    /// Keeps the values flashed by the previous request for one more request.
    pub fn reflash(&self) {
        let mut state = self.state();
        let old = std::mem::take(&mut state.payload.flash_old);
        for key in old {
            if !state.payload.flash_new.contains(&key) {
                state.payload.flash_new.push(key);
            }
        }
        state.dirty = true;
    }

    /// Removes every value, including the CSRF token. Keeps the id.
    pub fn clear(&self) {
        let mut state = self.state();
        state.payload = Payload {
            created_at: state.payload.created_at,
            ..Payload::default()
        };
        state.dirty = true;
    }

    /// Moves the values to a new id and destroys the old one on save. Call
    /// it when the user's privileges change, for example at login, so an id
    /// planted before login is worthless afterwards (session fixation).
    pub fn regenerate(&self) {
        let mut state = self.state();
        let old = std::mem::replace(&mut state.id, new_id());
        if state.loaded {
            state.replaced.push(old);
        }
        state.loaded = false;
        state.dirty = true;
    }

    /// `clear` plus `regenerate`: a fresh, empty session.
    pub fn invalidate(&self) {
        self.clear();
        self.regenerate();
        self.state().payload.created_at = None;
    }

    /// Starts the absolute lifetime (`SessionConfig::absolute_lifetime_seconds`)
    /// over from now. Authentication calls it at login, so time spent as a
    /// guest does not shorten a login. `regenerate` leaves the lifetime alone,
    /// otherwise code that renews the id on a timer would keep a stolen
    /// cookie alive forever.
    pub fn restart_lifetime(&self) {
        let mut state = self.state();
        state.payload.created_at = Some(crate::driver::now());
        state.dirty = true;
    }

    /// The CSRF token, created on first use. Clients send it back in the
    /// `X-CSRF-Token` header with unsafe requests.
    pub fn token(&self) -> String {
        if let Some(Value::String(token)) = self.state().payload.data.get(TOKEN_KEY) {
            return token.clone();
        }
        self.regenerate_token()
    }

    /// Replaces the CSRF token, for example at login and logout.
    pub fn regenerate_token(&self) -> String {
        let token = new_id();
        let mut state = self.state();
        state
            .payload
            .data
            .insert(TOKEN_KEY.into(), Value::String(token.clone()));
        state.dirty = true;
        token
    }

    /// Whether `supplied` matches the CSRF token. `false` when the session
    /// has no token. Compares SHA-256 digests, so timing does not reveal
    /// how much of the token matched.
    pub fn verify_token(&self, supplied: Option<&str>) -> bool {
        let Some(supplied) = supplied.filter(|value| !value.is_empty()) else {
            return false;
        };
        match self.state().payload.data.get(TOKEN_KEY) {
            Some(Value::String(token)) => digest(token) == digest(supplied),
            _ => false,
        }
    }
}

/// Extractor that creates/returns the current session's CSRF token. A GET
/// endpoint can return it to a browser; the session middleware then sends
/// the guest session cookie.
pub struct CsrfToken(pub String);

/// Extractor for unsafe browser routes that require CSRF even for a guest's
/// first request. Unlike the global `verify_csrf` middleware, this does not
/// let a request without a loaded cookie pass.
pub struct VerifiedCsrf;

impl<S: Send + Sync> ContractFromRequestParts<S> for Session {
    type Rejection = HttpError;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        _state: &'a S,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            parts.extensions.get::<Session>().cloned().ok_or_else(|| {
                HttpError::from(SessionError::new(
                    "no session on this request; add the nakara::session::start middleware",
                ))
            })
        })
    }
}

impl<S: Send + Sync> ContractFromRequestParts<S> for CsrfToken {
    type Rejection = HttpError;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        state: &'a S,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            let session =
                <Session as ContractFromRequestParts<S>>::from_request_parts(parts, state).await?;
            Ok(Self(session.token()))
        })
    }
}

impl<S: Send + Sync> ContractFromRequestParts<S> for VerifiedCsrf {
    type Rejection = HttpError;

    fn from_request_parts<'a>(
        parts: &'a mut RequestParts,
        state: &'a S,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self, Self::Rejection>> + Send + 'a>,
    > {
        Box::pin(async move {
            let session =
                <Session as ContractFromRequestParts<S>>::from_request_parts(parts, state).await?;
            let body = parts.extensions.get::<nakara_http::contract::Body>();
            let supplied = supplied_csrf_token(&parts.headers, body.map(|body| &body[..]));
            if !session.verify_token(supplied.as_deref()) {
                return Err(HttpError::Forbidden("CSRF token mismatch".into()));
            }
            Ok(Self)
        })
    }
}

/// The CSRF token a request supplies: the `X-CSRF-Token` header, else the
/// `_token` field of a urlencoded or multipart form body. The header wins.
pub fn supplied_csrf_token(
    headers: &nakara_http::contract::HeaderMap,
    body: Option<&[u8]>,
) -> Option<String> {
    if let Some(value) = headers
        .get(CSRF_HEADER)
        .and_then(|value| value.to_str().ok())
    {
        return Some(value.to_owned());
    }
    if nakara_http::is_form_content_type(headers) {
        return nakara_http::form_field(body?, FORM_FIELD);
    }
    if nakara_http::is_multipart_content_type(headers) {
        return nakara_http::multipart_field(headers, body?, FORM_FIELD);
    }
    None
}

/// 64 hex characters (two random UUIDs, 244 random bits).
pub(crate) fn new_id() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

pub(crate) fn is_id(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub(crate) fn digest(value: &str) -> String {
    format!("{:x}", Sha256::digest(value.as_bytes()))
}
#[cfg(test)]
#[path = "../tests/unit/session.rs"]
mod tests;
