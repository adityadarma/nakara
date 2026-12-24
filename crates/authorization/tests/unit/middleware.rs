// Compiled as a child module to retain access to crate-private details.
use nakara_authentication::{
    AuthConfig, AuthFuture, AuthManager, AuthTicket, Authenticatable, DriverConfig, Guard,
    ProviderConfig, UserProvider, auth, guest,
};
use nakara_core::{Application, Container};
use nakara_http::{
    AppRouter, HttpApplication, HttpError, HttpKernel, Routes,
    contract::{Body, Request, RequestParts as Parts, StatusCode},
};

use super::*;
use crate::{Authz, Decision};

#[derive(Clone, Debug, PartialEq)]
struct User {
    id: i64,
}

impl Authenticatable for User {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }
}

struct Users;

impl UserProvider<User> for Users {
    fn find_by_id(&self, id: i64) -> AuthFuture<'_, Option<User>> {
        Box::pin(async move { Ok(Some(User { id })) })
    }

    fn verify_credentials<'a>(
        &'a self,
        _uid: &'a str,
        _password: &'a str,
    ) -> AuthFuture<'a, Option<User>> {
        Box::pin(async { Ok(None) })
    }
}

/// Trusts `x-user-id`. `x-abilities` lists what the credential may do; when
/// it is missing the credential is unlimited, like a session login.
struct HeaderGuard;

impl Guard<User> for HeaderGuard {
    fn driver(&self) -> &'static str {
        "header"
    }

    fn authenticate<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, Option<User>> {
        Box::pin(async move {
            Ok(parts
                .headers
                .get("x-user-id")
                .and_then(|value| value.to_str().ok()?.parse().ok())
                .map(|id| User { id }))
        })
    }

    fn login<'a>(
        &'a self,
        _parts: &'a Parts,
        _user: &'a User,
        _remember: bool,
    ) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async { Err("not supported".into()) })
    }

    fn logout<'a>(&'a self, _parts: &'a Parts) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async { Ok(AuthTicket::default()) })
    }

    fn abilities<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, Option<Vec<String>>> {
        Box::pin(async move {
            Ok(parts
                .headers
                .get("x-abilities")
                .and_then(|value| value.to_str().ok())
                .map(|list| list.split(',').map(str::to_owned).collect()))
        })
    }

    fn insufficient_scope_challenge(&self, scope: &[String]) -> Option<String> {
        Some(format!(
            "Bearer error=\"insufficient_scope\", scope=\"{}\"",
            scope.join(" ")
        ))
    }
}

struct Post {
    owner: i64,
}

fn gate() -> Gate<User> {
    Gate::new()
        .define("view-dashboard", |user: &User| user.id == 1)
        .define("edit-post", |user: &User, post: &Post| {
            if post.owner == user.id {
                Decision::allow()
            } else {
                Decision::deny_with("not your post")
            }
        })
}

async fn own_post(authz: Authz<User>) -> Result<&'static str, HttpError> {
    authz.authorize_for("edit-post", &Post { owner: 1 }).await?;
    Ok("ok")
}

async fn other_post(authz: Authz<User>) -> Result<&'static str, HttpError> {
    authz.authorize_for("edit-post", &Post { owner: 2 }).await?;
    Ok("ok")
}

struct Fixture;

impl Routes for Fixture {
    fn routes(&self, router: &mut AppRouter) {
        router
            .get("/all", || async { "ok" })
            .middleware_group("api")
            .middleware(abilities::<User>(["orders:read", "orders:pay"]));
        router
            .get("/any", || async { "ok" })
            .middleware_group("api")
            .middleware(ability::<User>(["orders:read", "orders:pay"]));
        router
            .get("/skip-abilities", || async { "ok" })
            .middleware_group("api")
            .middleware(abilities::<User>(["orders:read"]))
            .skip_middleware("abilities");
        router
            .get("/skip-ability", || async { "ok" })
            .middleware_group("api")
            .middleware(ability::<User>(["orders:read"]))
            .skip_middleware("ability");
        router
            .get("/dashboard", || async { "ok" })
            .middleware_group("api")
            .middleware(can::<User>("view-dashboard"));
        router
            .get("/dashboard-without-auth", || async { "ok" })
            .middleware(can::<User>("view-dashboard"));
        router.get("/own-post", own_post);
        router.get("/other-post", other_post);
        router
            .get("/guest-blocks", || async { "ok" })
            .middleware(guest::<User>(["gateway"]));
        router
            .get("/guest", || async { "ok" })
            .middleware(guest::<User>(["gateway"]))
            .skip_middleware("guest");
        router
            .get("/skip-auth", || async { "ok" })
            .middleware_group("api")
            .skip_middleware("auth");
    }
}

async fn application() -> HttpApplication {
    let config = AuthConfig::new("gateway")
        .provider("users", ProviderConfig::custom())
        .driver("header", DriverConfig::Custom("header".into()))
        .guard("gateway", "header", "users");
    let manager = AuthManager::builder(config)
        .provider("users", std::sync::Arc::new(Users))
        .extend("header", |_| Ok(HeaderGuard))
        .build()
        .unwrap();
    let mut container = Container::new();
    container.bind(manager);
    container.bind(gate());
    let app = Application::builder().build().await.unwrap();
    // `auth` is in a group, not global: global middleware cannot be skipped.
    HttpKernel::new(app)
        .base_container(container)
        .middleware_group("api", [auth::<User>(["gateway"])])
        .route(Fixture)
        .into_application()
        .await
        .unwrap()
}

async fn get(
    application: &HttpApplication,
    uri: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, Option<String>) {
    let mut request = http::Request::builder().uri(uri);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let (parts, ()) = request.body(()).unwrap().into_parts();
    let response = application.handle(Request::new(parts, Body::new())).await;
    let challenge = response
        .parts
        .headers
        .get("www-authenticate")
        .map(|value| value.to_str().unwrap().to_owned());
    (response.parts.status, challenge)
}

#[tokio::test]
async fn abilities_needs_every_ability_and_ability_needs_one() {
    let application = application().await;
    let user = ("x-user-id", "1");

    let both = ("x-abilities", "orders:read,orders:pay");
    assert_eq!(
        get(&application, "/all", &[user, both]).await.0,
        StatusCode::OK
    );

    let one = ("x-abilities", "orders:read");
    let (status, challenge) = get(&application, "/all", &[user, one]).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(
        challenge.unwrap().contains("insufficient_scope"),
        "a missing ability names the scope"
    );
    assert_eq!(
        get(&application, "/any", &[user, one]).await.0,
        StatusCode::OK
    );

    let other = ("x-abilities", "todos:read");
    assert_eq!(
        get(&application, "/any", &[user, other]).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        get(&application, "/all", &[user, ("x-abilities", "*")])
            .await
            .0,
        StatusCode::OK,
        "`*` holds every ability"
    );
}

#[tokio::test]
async fn an_unlimited_credential_holds_every_ability() {
    let application = application().await;
    let (status, _) = get(&application, "/all", &[("x-user-id", "1")]).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn without_auth_the_request_is_unauthorized() {
    let application = application().await;
    let (status, _) = get(&application, "/all", &[]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn built_in_middleware_carry_their_names() {
    // Startup fails when a route skips a name its stack does not hold, so a
    // successful `application()` shows `abilities`, `ability`, `guest`, and
    // `auth` are named.
    let application = application().await;
    let user = ("x-user-id", "1");
    let limited = ("x-abilities", "todos:read");
    for uri in ["/skip-abilities", "/skip-ability"] {
        assert_eq!(
            get(&application, uri, &[user, limited]).await.0,
            StatusCode::OK,
            "{uri} skips its ability check"
        );
    }
    // `guest` rejects an authenticated request unless it is skipped.
    assert_eq!(
        get(&application, "/guest-blocks", &[user]).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(get(&application, "/guest", &[user]).await.0, StatusCode::OK);
    // Without the skip, `auth` in the group would answer 401.
    assert_eq!(get(&application, "/skip-auth", &[]).await.0, StatusCode::OK);
    assert_eq!(
        get(&application, "/all", &[]).await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn can_asks_the_gate_for_the_authenticated_user() {
    let application = application().await;
    assert_eq!(
        get(&application, "/dashboard", &[("x-user-id", "1")])
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        get(&application, "/dashboard", &[("x-user-id", "2")])
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        get(&application, "/dashboard", &[]).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(
            &application,
            "/dashboard-without-auth",
            &[("x-user-id", "1")]
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED,
        "`can` needs the user that `auth` accepted"
    );
}

#[tokio::test]
async fn authz_authorizes_a_resource_in_the_handler() {
    let application = application().await;
    let user = ("x-user-id", "1");
    assert_eq!(
        get(&application, "/own-post", &[user]).await.0,
        StatusCode::OK
    );
    assert_eq!(
        get(&application, "/other-post", &[user]).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        get(&application, "/own-post", &[]).await.0,
        StatusCode::UNAUTHORIZED,
        "without a user the extractor answers 401"
    );
}
