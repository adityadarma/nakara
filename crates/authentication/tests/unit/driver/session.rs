// Tests are compiled as a child module so they retain crate-private access.
use http::Request;
use nakara_core::Container;
use nakara_session::{SessionConfig, SessionDriverConfig};

use super::*;
use crate::{
    SessionDriverConfig as AuthSessionDriverConfig,
    testing::{TestUser, users},
};

fn manager() -> Arc<SessionManager> {
    Arc::new(
        SessionManager::builder(
            SessionConfig::new("array").driver("array", SessionDriverConfig::Memory),
        )
        .build(&Container::new())
        .unwrap(),
    )
}

fn guard(name: &str, sessions: &Arc<SessionManager>) -> SessionGuard<TestUser> {
    SessionGuard::new(
        name,
        sessions.clone(),
        &AuthSessionDriverConfig::new(),
        users(),
    )
    .unwrap()
}

/// A request with `headers` whose session was loaded as the middleware would.
async fn request(
    sessions: &SessionManager,
    method: Method,
    headers: &HeaderMap,
) -> (Parts, Session) {
    let (mut parts, ()) = Request::builder()
        .method(method)
        .body(())
        .unwrap()
        .into_parts();
    parts.headers = headers.clone();
    let session = sessions.load(sessions.cookie_value(headers)).await.unwrap();
    parts.extensions.insert(session.clone());
    (parts, session)
}

/// Request headers after saving `session`, like a browser would send next.
async fn next_headers(sessions: &SessionManager, session: &Session, csrf: &str) -> HeaderMap {
    let set_cookie = sessions.save(session).await.unwrap().unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        set_cookie.split(';').next().unwrap().parse().unwrap(),
    );
    headers.insert(CSRF_HEADER, csrf.parse().unwrap());
    headers
}

#[tokio::test]
async fn login_regenerates_and_unsafe_requests_need_csrf() {
    let sessions = manager();
    let web = guard("web", &sessions);
    assert_eq!(web.key(), "login_web");

    // A guest session planted before login, for example by an attacker.
    let (_, planted) = request(&sessions, Method::GET, &HeaderMap::new()).await;
    planted.put("theme", "dark").unwrap();
    let planted_headers = next_headers(&sessions, &planted, "none").await;
    let planted_id = planted.id();

    let (parts, session) = request(&sessions, Method::POST, &planted_headers).await;
    assert!(session.is_loaded());
    let ticket = web.login(&parts, &TestUser { id: 1 }, false).await.unwrap();
    assert!(ticket.token.is_none() && ticket.cookies.is_empty());
    let csrf = ticket.csrf.unwrap();
    assert_ne!(session.id(), planted_id, "login regenerates the id");
    let headers = next_headers(&sessions, &session, &csrf).await;

    let (parts, _) = request(&sessions, Method::GET, &planted_headers).await;
    assert_eq!(
        web.authenticate(&parts).await.unwrap(),
        None,
        "old id destroyed"
    );

    let (parts, session) = request(&sessions, Method::GET, &headers).await;
    assert_eq!(
        session.get::<String>("theme").unwrap(),
        "dark",
        "values kept"
    );
    assert_eq!(
        web.authenticate(&parts).await.unwrap(),
        Some(TestUser { id: 1 })
    );

    let (parts, _) = request(&sessions, Method::POST, &headers).await;
    assert_eq!(
        web.authenticate(&parts).await.unwrap(),
        Some(TestUser { id: 1 })
    );
    let mut without_csrf = headers.clone();
    without_csrf.remove(CSRF_HEADER);
    let (parts, _) = request(&sessions, Method::POST, &without_csrf).await;
    assert_eq!(web.authenticate(&parts).await.unwrap(), None);
}

#[tokio::test]
async fn guards_share_the_session_and_log_out_separately() {
    let sessions = manager();
    let (web, admin) = (guard("web", &sessions), guard("admin", &sessions));
    let (parts, session) = request(&sessions, Method::POST, &HeaderMap::new()).await;
    web.login(&parts, &TestUser { id: 1 }, false).await.unwrap();
    let csrf = admin
        .login(&parts, &TestUser { id: 2 }, false)
        .await
        .unwrap()
        .csrf
        .unwrap();
    let headers = next_headers(&sessions, &session, &csrf).await;

    let (parts, session) = request(&sessions, Method::POST, &headers).await;
    assert_eq!(web.authenticate(&parts).await.unwrap().unwrap().id, 1);
    assert_eq!(admin.authenticate(&parts).await.unwrap().unwrap().id, 2);
    admin.logout(&parts).await.unwrap();
    let csrf = session.token();
    let after = next_headers(&sessions, &session, &csrf).await;

    let (parts, _) = request(&sessions, Method::GET, &after).await;
    assert_eq!(web.authenticate(&parts).await.unwrap().unwrap().id, 1);
    assert_eq!(admin.authenticate(&parts).await.unwrap(), None);
    let (parts, _) = request(&sessions, Method::GET, &headers).await;
    assert_eq!(
        web.authenticate(&parts).await.unwrap(),
        None,
        "logout destroys the old id"
    );
}

#[tokio::test]
async fn authenticate_as_client_creates_a_saved_session() {
    let sessions = manager();
    let web = guard("web", &sessions);
    let headers = web
        .authenticate_as_client(&TestUser { id: 5 })
        .await
        .unwrap();
    let (parts, _) = request(&sessions, Method::DELETE, &headers).await;
    assert_eq!(
        web.authenticate(&parts).await.unwrap(),
        Some(TestUser { id: 5 })
    );
}

#[tokio::test]
async fn requires_the_session_middleware() {
    let sessions = manager();
    let (parts, ()) = Request::new(()).into_parts();
    let error = guard("web", &sessions)
        .authenticate(&parts)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("nakara::session::start"));
}

#[derive(Clone, Debug, PartialEq)]
struct Versioned {
    id: i64,
    version: String,
}

impl Authenticatable for Versioned {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }

    fn session_version(&self) -> Option<String> {
        Some(self.version.clone())
    }
}

/// Serves user 1 with whatever version is set, like a column the
/// application changes after a password reset.
struct Directory(std::sync::Mutex<String>);

impl Directory {
    fn user(&self) -> Versioned {
        Versioned {
            id: 1,
            version: self.0.lock().unwrap().clone(),
        }
    }
}

impl UserProvider<Versioned> for Directory {
    fn find_by_id(&self, id: i64) -> AuthFuture<'_, Option<Versioned>> {
        let user = (id == 1).then(|| self.user());
        Box::pin(async move { Ok(user) })
    }

    fn verify_credentials<'a>(
        &'a self,
        _uid: &'a str,
        _password: &'a str,
    ) -> AuthFuture<'a, Option<Versioned>> {
        Box::pin(async { Ok(None) })
    }
}

#[tokio::test]
async fn changing_the_session_version_ends_every_session_of_the_user() {
    let sessions = manager();
    let directory = Arc::new(Directory(std::sync::Mutex::new("v1".into())));
    let web = SessionGuard::<Versioned>::new(
        "web",
        sessions.clone(),
        &AuthSessionDriverConfig::new(),
        directory.clone(),
    )
    .unwrap();

    let (parts, session) = request(&sessions, Method::POST, &HeaderMap::new()).await;
    let csrf = web
        .login(&parts, &directory.user(), false)
        .await
        .unwrap()
        .csrf
        .unwrap();
    let headers = next_headers(&sessions, &session, &csrf).await;

    let (parts, _) = request(&sessions, Method::GET, &headers).await;
    assert_eq!(web.authenticate(&parts).await.unwrap().unwrap().id, 1);

    *directory.0.lock().unwrap() = "v2".into();
    let (parts, _) = request(&sessions, Method::GET, &headers).await;
    assert_eq!(
        web.authenticate(&parts).await.unwrap(),
        None,
        "the session was created under version v1"
    );

    // Logging in again stores the new version.
    let (parts, session) = request(&sessions, Method::POST, &HeaderMap::new()).await;
    let csrf = web
        .login(&parts, &directory.user(), false)
        .await
        .unwrap()
        .csrf
        .unwrap();
    let headers = next_headers(&sessions, &session, &csrf).await;
    let (parts, _) = request(&sessions, Method::GET, &headers).await;
    assert_eq!(
        web.authenticate(&parts).await.unwrap().unwrap().version,
        "v2"
    );
}

/// Keeps one remember-me hash for user 1 and serves a settable version.
struct Remembering {
    version: std::sync::Mutex<String>,
    stored: std::sync::Mutex<Option<String>>,
}

impl Remembering {
    fn new(version: &str) -> Arc<Self> {
        Arc::new(Self {
            version: std::sync::Mutex::new(version.into()),
            stored: std::sync::Mutex::new(None),
        })
    }

    fn user(&self) -> Versioned {
        Versioned {
            id: 1,
            version: self.version.lock().unwrap().clone(),
        }
    }

    fn stored(&self) -> Option<String> {
        self.stored.lock().unwrap().clone()
    }
}

impl UserProvider<Versioned> for Remembering {
    fn find_by_id(&self, id: i64) -> AuthFuture<'_, Option<Versioned>> {
        let user = (id == 1).then(|| self.user());
        Box::pin(async move { Ok(user) })
    }

    fn verify_credentials<'a>(
        &'a self,
        _uid: &'a str,
        _password: &'a str,
    ) -> AuthFuture<'a, Option<Versioned>> {
        Box::pin(async { Ok(None) })
    }

    fn supports_remember(&self) -> bool {
        true
    }

    fn remember_token(&self, _id: i64) -> AuthFuture<'_, Option<String>> {
        let stored = self.stored();
        Box::pin(async move { Ok(stored) })
    }

    fn set_remember_token(&self, _id: i64, hash: Option<String>) -> AuthFuture<'_, ()> {
        *self.stored.lock().unwrap() = hash;
        Box::pin(async { Ok(()) })
    }
}

fn remembering_guard(
    sessions: &Arc<SessionManager>,
    provider: &Arc<Remembering>,
) -> SessionGuard<Versioned> {
    SessionGuard::new(
        "web",
        sessions.clone(),
        &AuthSessionDriverConfig::new(),
        provider.clone(),
    )
    .unwrap()
}

/// Logs user 1 in with `remember` on a fresh browser; the ticket carries the cookie.
async fn remembered_login(
    sessions: &Arc<SessionManager>,
    web: &SessionGuard<Versioned>,
    provider: &Arc<Remembering>,
) -> AuthTicket {
    let (parts, _) = request(sessions, Method::POST, &HeaderMap::new()).await;
    web.login(&parts, &provider.user(), true).await.unwrap()
}

fn cookie_header(value: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(header::COOKIE, value.parse().unwrap());
    headers
}

/// The `remember_web=...` pair of a ticket's cookie.
fn remember_pair(ticket: &AuthTicket) -> String {
    ticket.cookies[0].split(';').next().unwrap().to_owned()
}

#[tokio::test]
async fn remember_cookie_restores_the_login_on_a_new_browser() {
    let sessions = manager();
    let provider = Remembering::new("v1");
    let web = remembering_guard(&sessions, &provider);
    let ticket = remembered_login(&sessions, &web, &provider).await;

    let cookie = &ticket.cookies[0];
    assert!(cookie.starts_with("remember_web="), "{cookie}");
    assert!(cookie.contains("HttpOnly") && cookie.contains("Max-Age=2592000"));
    let stored = provider.stored().expect("the provider kept a hash");
    assert!(!cookie.contains(&stored), "only a hash is stored");

    let browser = cookie_header(&remember_pair(&ticket));
    let (parts, session) = request(&sessions, Method::GET, &browser).await;
    assert_eq!(web.authenticate(&parts).await.unwrap().unwrap().id, 1);

    // The restored login lives in a new session from then on.
    let headers = next_headers(&sessions, &session, &session.token()).await;
    let (parts, _) = request(&sessions, Method::POST, &headers).await;
    assert_eq!(web.authenticate(&parts).await.unwrap().unwrap().id, 1);
}

#[tokio::test]
async fn remember_cookie_does_not_pass_an_unsafe_request_without_csrf() {
    let sessions = manager();
    let provider = Remembering::new("v1");
    let web = remembering_guard(&sessions, &provider);
    let ticket = remembered_login(&sessions, &web, &provider).await;

    let browser = cookie_header(&remember_pair(&ticket));
    let (parts, _) = request(&sessions, Method::POST, &browser).await;
    assert_eq!(web.authenticate(&parts).await.unwrap(), None);
}

#[tokio::test]
async fn damaged_or_foreign_remember_cookies_are_guests() {
    let sessions = manager();
    let provider = Remembering::new("v1");
    let web = remembering_guard(&sessions, &provider);
    let ticket = remembered_login(&sessions, &web, &provider).await;
    let pair = remember_pair(&ticket);

    let (id, token) = pair.split_once('=').unwrap().1.split_once('.').unwrap();
    let mut flipped = token.to_owned();
    let last = flipped.pop().unwrap();
    flipped.push(if last == '0' { '1' } else { '0' });
    for value in [
        format!("remember_web={id}.{flipped}"),
        format!("remember_web={id}."),
        format!("remember_web={token}"),
        "remember_web=not-a-cookie".to_owned(),
        format!("remember_web=Mg.{token}"),
        format!("remember_admin={id}.{token}"),
    ] {
        let (parts, _) = request(&sessions, Method::GET, &cookie_header(&value)).await;
        assert_eq!(web.authenticate(&parts).await.unwrap(), None, "{value}");
    }
}

#[tokio::test]
async fn logout_deletes_the_token_and_clears_the_cookie() {
    let sessions = manager();
    let provider = Remembering::new("v1");
    let web = remembering_guard(&sessions, &provider);

    let (parts, session) = request(&sessions, Method::POST, &HeaderMap::new()).await;
    let ticket = web.login(&parts, &provider.user(), true).await.unwrap();
    let headers = next_headers(&sessions, &session, &ticket.csrf.clone().unwrap()).await;
    let pair = remember_pair(&ticket);
    let mut browser = headers.clone();
    browser.insert(
        header::COOKIE,
        format!("{}; {pair}", headers[header::COOKIE].to_str().unwrap())
            .parse()
            .unwrap(),
    );

    let (parts, _) = request(&sessions, Method::GET, &browser).await;
    let out = web.logout(&parts).await.unwrap();
    assert!(provider.stored().is_none());
    assert!(
        out.cookies.len() == 1
            && out.cookies[0].starts_with("remember_web=;")
            && out.cookies[0].contains("Max-Age=0"),
        "{:?}",
        out.cookies
    );

    let (parts, _) = request(&sessions, Method::GET, &cookie_header(&pair)).await;
    assert_eq!(web.authenticate(&parts).await.unwrap(), None);
}

#[tokio::test]
async fn a_new_remembered_login_replaces_the_old_token() {
    let sessions = manager();
    let provider = Remembering::new("v1");
    let web = remembering_guard(&sessions, &provider);
    let first = remembered_login(&sessions, &web, &provider).await;
    let second = remembered_login(&sessions, &web, &provider).await;
    assert_ne!(remember_pair(&first), remember_pair(&second));

    let (parts, _) = request(
        &sessions,
        Method::GET,
        &cookie_header(&remember_pair(&first)),
    )
    .await;
    assert_eq!(web.authenticate(&parts).await.unwrap(), None);
    let (parts, _) = request(
        &sessions,
        Method::GET,
        &cookie_header(&remember_pair(&second)),
    )
    .await;
    assert_eq!(web.authenticate(&parts).await.unwrap().unwrap().id, 1);
}

#[tokio::test]
async fn changing_the_session_version_ends_remembered_logins() {
    let sessions = manager();
    let provider = Remembering::new("v1");
    let web = remembering_guard(&sessions, &provider);
    let ticket = remembered_login(&sessions, &web, &provider).await;
    let browser = cookie_header(&remember_pair(&ticket));

    *provider.version.lock().unwrap() = "v2".into();
    let (parts, _) = request(&sessions, Method::GET, &browser).await;
    assert_eq!(web.authenticate(&parts).await.unwrap(), None);
}

#[tokio::test]
async fn remember_needs_a_provider_that_stores_tokens() {
    let sessions = manager();
    let web = guard("web", &sessions);
    let (parts, _) = request(&sessions, Method::POST, &HeaderMap::new()).await;
    let error = web
        .login(&parts, &TestUser { id: 1 }, true)
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("does not support remember"),
        "{error}"
    );
    assert!(web.login(&parts, &TestUser { id: 1 }, false).await.is_ok());
}
