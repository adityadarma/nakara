// Compiled as a child module to retain access to crate-private details.
use http::{HeaderValue, Request, StatusCode, header, request::Parts};
use nakara_http::IntoResponse;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::testing::{Credentials, TestUser, Users};
use crate::{
    AuthConfig, BasicDriverConfig, ProviderConfig, SessionDriverConfig as AuthSessionDriverConfig,
    TokenDriverConfig,
};
use nakara_session::{Session, SessionConfig, SessionDriverConfig, SessionManager};

type Log = Arc<Mutex<Vec<String>>>;

fn sessions() -> Arc<SessionManager> {
    Arc::new(
        SessionManager::builder(
            SessionConfig::new("array").driver("array", SessionDriverConfig::Memory),
        )
        .build(&Container::new())
        .unwrap(),
    )
}

#[tokio::test]
async fn token_and_session_guards_support_uuid_identity() {
    use crate::testing::{UuidCredentials, UuidUser, UuidUsers};

    let config = AuthConfig::new("api")
        .provider("users", ProviderConfig::custom())
        .driver("token", TokenDriverConfig::new())
        .driver("session", AuthSessionDriverConfig::new())
        .guard("api", "token", "users")
        .guard("web", "session", "users");
    let sessions = sessions();
    let manager = Arc::new(
        AuthManager::<UuidUser>::builder(config)
            .provider("users", Arc::new(UuidUsers))
            .credentials(Arc::new(UuidCredentials::default()))
            .sessions(sessions.clone())
            .build()
            .unwrap(),
    );
    let user = UuidUser {
        id: uuid::Uuid::now_v7(),
    };

    let api = Auth::new(manager.clone(), &mut parts(HeaderMap::new()));
    let headers = api.authenticate_as_client(&user).await.unwrap();
    let client = Auth::new(manager.clone(), &mut parts(headers));
    assert_eq!(client.id().await.unwrap(), Some(user.id));

    let session = sessions.load(None).await.unwrap();
    let csrf = session.token();
    let mut headers = HeaderMap::new();
    headers.insert("x-csrf-token", csrf.parse().unwrap());
    let web = Auth::new(manager, &mut with_session(headers, &session))
        .use_guard("web")
        .unwrap();
    web.login(&user, false).await.unwrap();
    assert_eq!(session.get::<uuid::Uuid>("login_web"), Some(user.id));
}

fn setup() -> (Arc<AuthManager<TestUser>>, Arc<Users>, Log) {
    setup_with(sessions())
}

fn setup_with(sessions: Arc<SessionManager>) -> (Arc<AuthManager<TestUser>>, Arc<Users>, Log) {
    let users = Arc::new(Users::default());
    let log = Log::default();
    let events = log.clone();
    let config = AuthConfig::new("api")
        .provider("users", ProviderConfig::custom())
        .driver("token", TokenDriverConfig::new())
        .driver("mobile", TokenDriverConfig::new().ttl_seconds(3600))
        .driver("session", AuthSessionDriverConfig::new())
        .driver("basic", BasicDriverConfig::new())
        .guard("api", "token", "users")
        .guard("mobile", "mobile", "users")
        .guard("web", "session", "users")
        .guard("basic", "basic", "users")
        .events(true);
    let manager = AuthManager::<TestUser>::builder(config)
        .provider("users", users.clone())
        .credentials(Arc::new(Credentials::default()))
        .sessions(sessions)
        .on(move |event| {
            let name = match event {
                AuthEvent::Attempting { .. } => "attempting",
                AuthEvent::Failed { .. } => "failed",
                AuthEvent::Lockout { .. } => "lockout",
                AuthEvent::Login { .. } => "login",
                AuthEvent::Authenticated { .. } => "authenticated",
                AuthEvent::Logout { .. } => "logout",
            };
            events
                .lock()
                .unwrap()
                .push(format!("{name}:{}", event.guard()));
        })
        .build()
        .unwrap();
    (Arc::new(manager), users, log)
}

fn parts(headers: HeaderMap) -> Parts {
    let (mut parts, ()) = Request::new(()).into_parts();
    parts.headers = headers;
    parts
}

#[tokio::test]
async fn attempt_caches_user_per_request_and_logout_revokes() {
    let (manager, users, log) = setup();
    let auth = Auth::new(manager.clone(), &mut parts(HeaderMap::new()));
    assert!(auth.guest().await.unwrap());
    assert!(matches!(
        auth.attempt("user@example.com", "wrong", false).await,
        Err(AuthError::InvalidCredentials)
    ));
    let (user, ticket) = auth
        .attempt("user@example.com", "password", false)
        .await
        .unwrap();
    assert_eq!(user.id, 1);
    assert!(auth.check().await.unwrap(), "logged in for this request");

    let mut request = parts(ticket.client_headers());
    let auth = Auth::new(manager.clone(), &mut request);
    let before = users.lookups.load(Ordering::SeqCst);
    assert!(!auth.authentication_attempted());
    assert_eq!(auth.id().await.unwrap(), Some(1));
    // Another `Auth` for the same request (e.g. middleware, then handler) reuses the lookup.
    let handler = Auth::new(manager.clone(), &mut request);
    assert!(handler.authentication_attempted());
    assert_eq!(handler.user().await.unwrap(), Some(user));
    assert_eq!(users.lookups.load(Ordering::SeqCst) - before, 1);

    auth.logout().await.unwrap();
    assert!(!handler.check().await.unwrap());
    let later = Auth::new(manager, &mut parts(ticket.client_headers()));
    match later.authenticate().await {
        Err(AuthError::Unauthorized {
            challenge: Some(challenge),
            ..
        }) => assert_eq!(challenge, "Bearer realm=\"app\", error=\"invalid_token\""),
        _ => panic!("a revoked token must give a 401 with a Bearer challenge"),
    }
    assert_eq!(
        *log.lock().unwrap(),
        [
            "attempting:api",
            "failed:api",
            "attempting:api",
            "login:api",
            "authenticated:api",
            "logout:api"
        ]
    );
}

/// Parts carrying `session`, as the session middleware leaves them.
fn with_session(headers: HeaderMap, session: &Session) -> Parts {
    let mut parts = parts(headers);
    parts.extensions.insert(session.clone());
    parts
}

#[tokio::test]
async fn session_guard_logs_in_through_the_request_session() {
    let sessions = sessions();
    let (manager, _, log) = setup_with(sessions.clone());
    let session = sessions.load(None).await.unwrap();
    let without_csrf = Auth::new(
        manager.clone(),
        &mut with_session(HeaderMap::new(), &session),
    )
    .use_guard("web")
    .unwrap();
    assert!(matches!(
        without_csrf.login(&TestUser { id: 1 }, false).await,
        Err(AuthError::CsrfMismatch)
    ));
    assert!(matches!(
        without_csrf
            .attempt("user@example.com", "password", false)
            .await,
        Err(AuthError::CsrfMismatch)
    ));
    assert!(
        log.lock().unwrap().is_empty(),
        "credentials/events not reached"
    );

    let csrf = session.token();
    let mut headers = HeaderMap::new();
    headers.insert("x-csrf-token", csrf.parse().unwrap());
    let auth = Auth::new(manager.clone(), &mut with_session(headers, &session));
    let web = auth.use_guard("web").unwrap();
    let ticket = web.login(&TestUser { id: 1 }, false).await.unwrap();
    assert!(ticket.token.is_none() && ticket.csrf.is_some());
    assert!(web.check().await.unwrap(), "logged in for this request");
    assert_eq!(session.get::<i64>("login_web"), Some(1));

    let set_cookie = sessions.save(&session).await.unwrap().unwrap();
    let mut headers = HeaderMap::new();
    headers.insert(
        header::COOKIE,
        set_cookie.split(';').next().unwrap().parse().unwrap(),
    );
    let next = sessions
        .load(sessions.cookie_value(&headers))
        .await
        .unwrap();
    let browser = Auth::new(manager.clone(), &mut with_session(headers, &next));
    let browser = browser.use_guard("web").unwrap();
    assert_eq!(browser.id().await.unwrap(), Some(1));
    browser.logout().await.unwrap();
    assert!(!browser.check().await.unwrap());
    assert_eq!(next.get::<i64>("login_web"), None);
    assert_eq!(
        *log.lock().unwrap(),
        ["login:web", "authenticated:web", "logout:web"]
    );
}

#[tokio::test]
async fn guard_capabilities_follow_the_driver() {
    let (manager, _, _) = setup();
    let auth = Auth::new(manager.clone(), &mut parts(HeaderMap::new()));
    let user = TestUser { id: 1 };
    assert!(matches!(
        auth.use_guard("nope"),
        Err(AuthError::UnknownGuard(_))
    ));
    // Without the session middleware the session guard cannot work.
    assert!(matches!(
        auth.use_guard("web").unwrap().login(&user, false).await,
        Err(AuthError::Internal(_))
    ));

    let mobile = auth.use_guard("mobile").unwrap();
    let headers = mobile.authenticate_as_client(&user).await.unwrap();
    let client = Auth::new(manager.clone(), &mut parts(headers.clone()));
    // Tokens are stored with their guard name, so `api` rejects a `mobile` token.
    let (via, found) = client.authenticate_using(&["api", "mobile"]).await.unwrap();
    assert_eq!((via.guard_name(), found.id), ("mobile", 1));

    let mut basic_headers = HeaderMap::new();
    basic_headers.insert(
        header::AUTHORIZATION,
        // user@example.com:password
        HeaderValue::from_static("Basic dXNlckBleGFtcGxlLmNvbTpwYXNzd29yZA=="),
    );
    let basic = Auth::new(manager.clone(), &mut parts(basic_headers));
    let basic = basic.use_guard("basic").unwrap();
    assert_eq!(basic.authenticate().await.unwrap().id, 1);
    assert!(matches!(
        basic.login(&user, false).await,
        Err(AuthError::Unsupported {
            action: "login",
            ..
        })
    ));
    assert!(matches!(
        basic.logout().await,
        Err(AuthError::Unsupported {
            action: "logout",
            ..
        })
    ));
    let anonymous = auth.use_guard("basic").unwrap();
    let error = anonymous.authenticate().await.unwrap_err();
    let response = error.into_response();
    assert_eq!(response.parts.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        response.headers()[header::WWW_AUTHENTICATE],
        "Basic realm=\"app\", charset=\"UTF-8\""
    );
}

#[tokio::test]
async fn lockout_event_replaces_failed_once_throttling_refuses_the_attempt() {
    let users = Arc::new(Users::default());
    let log = Log::default();
    let events = log.clone();
    let config = AuthConfig::new("api")
        .provider("users", ProviderConfig::custom())
        .driver("token", TokenDriverConfig::new())
        .guard("api", "token", "users")
        .throttle(crate::ThrottleConfig::new().account_max_attempts(2))
        .events(true);
    let manager = Arc::new(
        AuthManager::<TestUser>::builder(config)
            .provider("users", users)
            .credentials(Arc::new(Credentials::default()))
            .on(move |event| {
                let line = match event {
                    AuthEvent::Failed { uid, .. } => format!("failed:{uid}"),
                    AuthEvent::Lockout {
                        uid, retry_after, ..
                    } => {
                        assert!(*retry_after > 0);
                        format!("lockout:{uid}")
                    }
                    _ => return,
                };
                events.lock().unwrap().push(line);
            })
            .build()
            .unwrap(),
    );
    let auth = Auth::new(manager, &mut parts(HeaderMap::new()));
    for _ in 0..2 {
        assert!(matches!(
            auth.attempt("user@example.com", "wrong", false).await,
            Err(AuthError::InvalidCredentials)
        ));
    }
    assert!(matches!(
        auth.attempt("user@example.com", "password", false).await,
        Err(AuthError::TooManyAttempts { .. })
    ));
    assert_eq!(
        *log.lock().unwrap(),
        [
            "failed:user@example.com",
            "failed:user@example.com",
            "lockout:user@example.com"
        ]
    );
}

#[tokio::test]
async fn events_are_off_unless_the_config_enables_them() {
    let log = Log::default();
    let events = log.clone();
    let config = AuthConfig::new("api")
        .provider("users", ProviderConfig::custom())
        .driver("token", TokenDriverConfig::new())
        .guard("api", "token", "users");
    assert!(!config.events_enabled().unwrap());
    let manager = Arc::new(
        AuthManager::<TestUser>::builder(config)
            .provider("users", Arc::new(Users::default()))
            .credentials(Arc::new(Credentials::default()))
            .on(move |event| events.lock().unwrap().push(event.guard().to_owned()))
            .build()
            .unwrap(),
    );
    let auth = Auth::new(manager, &mut parts(HeaderMap::new()));
    auth.attempt("user@example.com", "password", false)
        .await
        .unwrap();
    assert!(log.lock().unwrap().is_empty());
}

fn event_manager(events: bool, listeners: Vec<Log>, panics: bool) -> Arc<AuthManager<TestUser>> {
    let config = AuthConfig::new("api")
        .provider("users", ProviderConfig::custom())
        .driver("token", TokenDriverConfig::new())
        .guard("api", "token", "users")
        .events(events);
    let mut builder = AuthManager::<TestUser>::builder(config)
        .provider("users", Arc::new(Users::default()))
        .credentials(Arc::new(Credentials::default()));
    if panics {
        builder = builder.on(|_| panic!("listener bug"));
    }
    for log in listeners {
        builder = builder.on(move |event| log.lock().unwrap().push(event.guard().to_owned()));
    }
    Arc::new(builder.build().unwrap())
}

#[tokio::test]
async fn a_panicking_listener_neither_fails_the_login_nor_stops_the_others() {
    let log = Log::default();
    let manager = event_manager(true, vec![log.clone()], true);
    let auth = Auth::new(manager, &mut parts(HeaderMap::new()));
    auth.attempt("user@example.com", "password", false)
        .await
        .unwrap();
    assert!(!log.lock().unwrap().is_empty());
}

#[test]
fn an_event_is_built_only_when_events_are_on_and_a_listener_exists() {
    let built = AtomicUsize::new(0);
    let build = || {
        built.fetch_add(1, Ordering::SeqCst);
        AuthEvent::Failed {
            guard: "api",
            uid: "user@example.com",
        }
    };
    event_manager(false, vec![Log::default()], false).emit(build);
    event_manager(true, Vec::new(), false).emit(build);
    assert_eq!(built.load(Ordering::SeqCst), 0);
    event_manager(true, vec![Log::default()], false).emit(build);
    assert_eq!(built.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn user_or_redirect_sends_guests_to_the_login_page() {
    let (manager, _, _) = setup();
    let guest = Auth::new(manager.clone(), &mut parts(HeaderMap::new()));
    let response = guest.user_or_redirect("/login").await.unwrap_err();
    assert_eq!(response.parts.status, StatusCode::SEE_OTHER);
    assert_eq!(response.parts.headers[header::LOCATION], "/login");

    let (_, ticket) = guest
        .attempt("user@example.com", "password", false)
        .await
        .unwrap();
    let member = Auth::new(manager, &mut parts(ticket.client_headers()));
    assert_eq!(member.user_or_redirect("/login").await.unwrap().id, 1);
}
