//! Correlation context and one redaction policy for framework telemetry.
//!
//! Framework crates log only values passed through these functions (or
//! values known to be non-secret, such as counts). Application telemetry
//! should follow the same rule. The policy is deliberately conservative:
//! an unparseable URL is hidden completely, fragments are dropped, and
//! values under secret-shaped field/header names become `[REDACTED]`.

use std::{borrow::Cow, fmt, future::Future, str::FromStr, sync::LazyLock};

use regex::{Captures, Regex};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use serde_json::Value;
use url::Url;

pub const REDACTED: &str = "[REDACTED]";
pub const REDACTED_URL: &str = "[REDACTED_URL]";
pub const MAX_SAFE_TEXT_CHARS: usize = 1_024;

/// A request/job correlation ID. Incoming IDs are accepted only when they
/// are 1-128 ASCII letters, digits, `.`, `_`, or `-`, so they cannot inject
/// log syntax or control characters. New IDs are UUID v4 strings drawn from a
/// per-thread CSPRNG that the OS seeds and periodically reseeds, so creating
/// one needs no system call. IDs correlate logs; they are not credentials.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CorrelationId(String);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InvalidCorrelationId;

impl CorrelationId {
    pub const MAX_LEN: usize = 128;

    pub fn new() -> Self {
        let bytes: [u8; 16] = rand::random();
        let id = uuid::Builder::from_random_bytes(bytes).into_uuid();
        let mut buffer = uuid::Uuid::encode_buffer();
        Self(id.hyphenated().encode_lower(&mut buffer).to_owned())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The correlation ID in the current async scope.
    pub fn current() -> Option<Self> {
        CURRENT.try_with(Clone::clone).ok()
    }

    /// Current ID, or a new one outside a request/job scope.
    pub fn current_or_new() -> Self {
        Self::current().unwrap_or_default()
    }

    /// Runs `future` with this ID as the current async correlation context.
    pub async fn scope<F: Future>(self, future: F) -> F::Output {
        CURRENT.scope(self, future).await
    }
}

impl Default for CorrelationId {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Display for CorrelationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Display for InvalidCorrelationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("correlation ID must be 1-128 ASCII letters, digits, ., _, or -")
    }
}

impl std::error::Error for InvalidCorrelationId {}

impl FromStr for CorrelationId {
    type Err = InvalidCorrelationId;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if value.is_empty()
            || value.len() > Self::MAX_LEN
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return Err(InvalidCorrelationId);
        }
        Ok(Self(value.to_owned()))
    }
}

impl Serialize for CorrelationId {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for CorrelationId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(de::Error::custom)
    }
}

tokio::task_local! {
    static CURRENT: CorrelationId;
}

/// Whether a field name describes secret material. Separators and case are
/// ignored, so `client-secret`, `client_secret`, and `ClientSecret` match.
pub fn is_sensitive_name(name: &str) -> bool {
    let compact: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    matches!(
        compact.as_str(),
        "password"
            | "passwd"
            | "pwd"
            | "secret"
            | "clientsecret"
            | "token"
            | "accesstoken"
            | "refreshtoken"
            | "idtoken"
            | "authorization"
            | "proxyauthorization"
            | "cookie"
            | "setcookie"
            | "credential"
            | "credentials"
            | "apikey"
            | "accesskey"
            | "secretkey"
            | "privatekey"
            | "signature"
            | "csrf"
            | "csrftoken"
            | "sessionid"
    ) || compact.contains("password")
        || compact.contains("secret")
        || compact.contains("token")
        || compact.contains("credential")
        || compact.contains("apikey")
        || compact.contains("accesskey")
        || compact.contains("privatekey")
        || compact.contains("authorization")
        || compact.contains("cookie")
}

/// Redacts a header value according to its name. Authorization, cookies,
/// CSRF, API keys, and token-like custom headers are always hidden.
pub fn redact_header(name: &str, value: &str) -> String {
    if is_sensitive_name(name) {
        REDACTED.into()
    } else {
        redact_text(value)
    }
}

/// Redacts a named value (config/log field/payload property).
pub fn redact_field(name: &str, value: &str) -> String {
    if is_sensitive_name(name) {
        REDACTED.into()
    } else {
        redact_text(value)
    }
}

/// Sanitizes an absolute URL or request target. Userinfo, fragments,
/// sensitive query values, and values following path segments such as
/// `token`, `password`, `reset`, or `invite` are hidden. An invalid URL is
/// hidden completely rather than echoed.
pub fn redact_url(value: &str) -> String {
    redact_plain_path(value).unwrap_or_else(|| redact_parsed_url(value))
}

/// Fast path for the common request target: an absolute path made only of
/// unreserved characters, with no query, fragment, escape, or dot segment.
/// The URL parser cannot change such a path, so the per-segment rules of
/// `redact_parsed_url` are applied directly. Anything else returns `None`.
fn redact_plain_path(value: &str) -> Option<String> {
    let path = value.strip_prefix('/')?;
    if !path
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~'))
        || path.starts_with('/')
        || path.contains("//")
    {
        return None;
    }
    let mut output = String::with_capacity(value.len());
    let mut hide_next = false;
    for segment in path.split('/') {
        if segment == "." || segment == ".." {
            return None;
        }
        let hidden = hide_next || is_sensitive_name(segment);
        hide_next = path_secret_cue(segment);
        output.push('/');
        output.push_str(if hidden { "redacted" } else { segment });
    }
    Some(output)
}

fn redact_parsed_url(value: &str) -> String {
    let (mut url, relative) = match Url::parse(value) {
        Ok(url) => (url, false),
        Err(_) if value.starts_with('/') => {
            match Url::parse("http://redaction.invalid").and_then(|base| base.join(value)) {
                Ok(url) => (url, true),
                Err(_) => return REDACTED_URL.into(),
            }
        }
        Err(_) => return REDACTED_URL.into(),
    };

    if !url.username().is_empty() {
        let _ = url.set_username("redacted");
    }
    if url.password().is_some() {
        let _ = url.set_password(Some("redacted"));
    }
    url.set_fragment(None);

    let query: Vec<(String, String)> = url
        .query_pairs()
        .map(|(name, value)| {
            let value = if is_sensitive_name(&name) {
                "redacted".into()
            } else {
                normalize(&value)
            };
            (name.into_owned(), value)
        })
        .collect();
    if !query.is_empty() {
        url.query_pairs_mut().clear().extend_pairs(&query);
    }

    let segments: Vec<String> = url
        .path_segments()
        .map(|segments| segments.map(str::to_owned).collect())
        .unwrap_or_default();
    if !segments.is_empty() {
        let mut hide_next = false;
        let safe: Vec<Cow<'_, str>> = segments
            .iter()
            .map(|segment| {
                let hidden = hide_next || is_sensitive_name(segment);
                hide_next = path_secret_cue(segment);
                if hidden {
                    Cow::Borrowed("redacted")
                } else {
                    Cow::Owned(normalize(segment))
                }
            })
            .collect();
        if let Ok(mut path) = url.path_segments_mut() {
            path.clear().extend(safe.iter().map(Cow::as_ref));
        }
    }

    if relative {
        let mut result = url.path().to_owned();
        if let Some(query) = url.query() {
            result.push('?');
            result.push_str(query);
        }
        result
    } else {
        url.to_string()
    }
}

fn path_secret_cue(segment: &str) -> bool {
    let name = segment.to_ascii_lowercase();
    is_sensitive_name(&name)
        || matches!(
            name.as_str(),
            "reset" | "verify" | "verification" | "invite" | "signed"
        )
}

static URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\b[a-z][a-z0-9+.-]*://[^\s<>'\"]+"#).expect("valid URL redaction regex")
});
static CREDENTIAL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?ix)\b(
            password|passwd|pwd|secret|client[_-]?secret|
            token|access[_-]?token|refresh[_-]?token|id[_-]?token|
            authorization|proxy[_-]?authorization|cookie|set[_-]?cookie|
            credential|credentials|api[_-]?key|access[_-]?key|secret[_-]?key|
            private[_-]?key|signature|csrf(?:[_-]?token)?|session[_-]?id
        )\s*[:=]\s*(?:"[^"]*"|'[^']*'|[^\s,;]+)"#,
    )
    .expect("valid credential redaction regex")
});
static AUTH_SCHEME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(Bearer|Basic)\s+[A-Za-z0-9._~+/=-]+")
        .expect("valid auth scheme redaction regex")
});

/// Redacts known secret shapes in free text, normalizes control characters,
/// collapses whitespace, and limits output to `MAX_SAFE_TEXT_CHARS`.
/// Prefer structured fields and `redact_field`; this is the safe fallback
/// for third-party error strings.
pub fn redact_text(value: &str) -> String {
    if let Ok(json) = serde_json::from_str::<Value>(value) {
        return limit(serde_json::to_string(&redact_json(&json)).unwrap_or_default());
    }
    let value = URL.replace_all(value, |captures: &Captures<'_>| {
        let matched = captures.get(0).expect("whole URL match").as_str();
        let trimmed = matched.trim_end_matches(['.', ',', ';', ')', ']', '}']);
        let suffix = &matched[trimmed.len()..];
        format!("{}{suffix}", redact_url(trimmed))
    });
    // Schemes first: otherwise `Authorization: Bearer value` would redact
    // only the word `Bearer` as the authorization value and leave `value`.
    let value = AUTH_SCHEME.replace_all(&value, |captures: &Captures<'_>| {
        format!("{} {REDACTED}", &captures[1])
    });
    let value = CREDENTIAL.replace_all(&value, |captures: &Captures<'_>| {
        format!("{}={REDACTED}", &captures[1])
    });
    limit(normalize(&value))
}

/// Returns a cloned JSON value with sensitive properties recursively hidden
/// and strings passed through `redact_text`.
pub fn redact_json(value: &Value) -> Value {
    match value {
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(name, value)| {
                    let value = if is_sensitive_name(name) {
                        Value::String(REDACTED.into())
                    } else {
                        redact_json(value)
                    };
                    (name.clone(), value)
                })
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.iter().map(redact_json).collect()),
        Value::String(value) => Value::String(redact_text(value)),
        value => value.clone(),
    }
}

/// Safe description for telemetry about a parameterized SQL statement.
/// Parameter values are never formatted.
pub fn redact_sql_parameters(count: usize) -> String {
    format!("[{count} SQL parameters redacted]")
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn limit(value: String) -> String {
    let mut output: String = value.chars().take(MAX_SAFE_TEXT_CHARS).collect();
    if value.chars().count() > MAX_SAFE_TEXT_CHARS {
        output.push('…');
    }
    output
}
#[cfg(test)]
#[path = "../tests/unit/telemetry.rs"]
mod tests;
