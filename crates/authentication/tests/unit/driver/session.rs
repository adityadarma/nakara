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
