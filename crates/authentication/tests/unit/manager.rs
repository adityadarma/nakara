// Tests are compiled as a child module so they retain crate-private access.
use http::{Request, request::Parts};

use super::*;
use crate::{Auth, AuthFuture, AuthTicket, BasicDriverConfig, TokenDriverConfig};
use crate::{
    ProviderConfig,
    testing::{TestUser, users},
};

/// Custom driver: trusts `X-User-Id` from a gateway. For tests only.
struct HeaderGuard;
impl Guard<TestUser> for HeaderGuard {
    fn driver(&self) -> &'static str {
        "header"
    }
    fn authenticate<'a>(&'a self, parts: &'a Parts) -> AuthFuture<'a, Option<TestUser>> {
        Box::pin(async move {
            Ok(parts
                .headers
                .get("x-user-id")
                .and_then(|v| v.to_str().ok()?.parse().ok())
                .map(|id| TestUser { id }))
        })
    }
    fn supports_login(&self) -> bool {
        false
    }
    fn login<'a>(
        &'a self,
        _parts: &'a Parts,
        _user: &'a TestUser,
        _: bool,
    ) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async { Err("login happens at the gateway".into()) })
    }
    fn supports_logout(&self) -> bool {
        false
    }
    fn logout<'a>(&'a self, _parts: &'a Parts) -> AuthFuture<'a, AuthTicket> {
        Box::pin(async { Ok(AuthTicket::default()) })
    }
}

/// An application "macro": helpers added through an extension trait.
trait AuthExt {
    fn is_stateless(&self, guard: &str) -> bool;
}
impl<U: Authenticatable> AuthExt for AuthManager<U> {
    fn is_stateless(&self, guard: &str) -> bool {
        self.guard(guard)
            .is_some_and(|guard| !guard.supports_logout())
    }
}

fn config() -> AuthConfig {
    AuthConfig::new("gateway")
        .provider("users", ProviderConfig::custom())
        .driver("header", DriverConfig::Custom("header".into()))
        .driver("basic", BasicDriverConfig::new())
        .guard("gateway", "header", "users")
        .guard("basic", "basic", "users")
}

fn builder() -> AuthManagerBuilder<TestUser> {
    AuthManager::builder(config()).provider("users", users())
}

#[tokio::test]
async fn extend_builds_custom_guards_by_name() {
    let manager = Arc::new(
        builder()
            .extend("header", |ctx| {
                assert_eq!((ctx.name(), ctx.driver()), ("gateway", "header"));
                Ok(HeaderGuard)
            })
            .build()
            .unwrap(),
    );
    assert_eq!(manager.default_guard(), "gateway");
    let mut names: Vec<_> = manager.guard_names().collect();
    names.sort();
    assert_eq!(names, ["basic", "gateway"]);
    assert_eq!(manager.guard("gateway").unwrap().driver(), "header");

    let (mut parts, ()) = Request::builder()
        .header("x-user-id", "7")
        .body(())
        .unwrap()
        .into_parts();
    let auth = Auth::new(manager.clone(), &mut parts);
    assert_eq!(auth.authenticate().await.unwrap(), TestUser { id: 7 });
    assert!(!auth.use_guard("basic").unwrap().check().await.unwrap());
    assert!(manager.is_stateless("gateway"));
    assert!(manager.is_stateless("basic"));
}

#[test]
fn build_rejects_unknown_duplicate_and_unsatisfied_drivers() {
    let error = |builder: AuthManagerBuilder<TestUser>| builder.build().err().unwrap();
    assert!(error(builder()).contains("unknown driver kind `header`"));
    assert!(error(builder().extend("basic", |_| Ok(HeaderGuard))).contains("registered twice"));
    let tokens = AuthConfig::new("api")
        .provider("users", ProviderConfig::custom())
        .driver("token", TokenDriverConfig::new())
        .guard("api", "token", "users");
    assert!(
        error(AuthManager::builder(tokens.clone()).provider("users", users()))
            .contains("requires a CredentialStore")
    );
    assert!(
        AuthManager::builder(tokens)
            .provider("users", users())
            .credentials(Arc::new(crate::testing::Credentials::default()))
            .build()
            .is_ok()
    );
    #[cfg(feature = "session")]
    let web = AuthConfig::new("web")
        .provider("users", ProviderConfig::custom())
        .driver("session", crate::SessionDriverConfig::new())
        .guard("web", "session", "users");
    #[cfg(feature = "session")]
    assert!(
        error(AuthManager::builder(web).provider("users", users()))
            .contains("requires a SessionManager")
    );
    // The config is validated again, in case it did not come from `Config`.
    assert!(
        error(AuthManager::builder(AuthConfig::new("web")))
            .contains("default guard `web` is not defined")
    );
}
