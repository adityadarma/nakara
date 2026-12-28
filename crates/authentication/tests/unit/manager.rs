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

fn two_providers() -> AuthConfig {
    AuthConfig::new("web")
        .provider("users", ProviderConfig::custom())
        .provider("admins", ProviderConfig::custom())
        .driver("basic", BasicDriverConfig::new())
        .guard("web", "basic", "users")
        .guard("admin", "basic", "admins")
}

fn guard_names(manager: &AuthManager<TestUser>) -> Vec<&str> {
    let mut names: Vec<_> = manager.guard_names().collect();
    names.sort();
    names
}

#[test]
fn only_provider_builds_the_guards_of_one_provider() {
    let users_manager = AuthManager::<TestUser>::builder(two_providers())
        .provider("users", users())
        .only_provider("users")
        .build()
        .unwrap();
    assert_eq!(guard_names(&users_manager), ["web"]);
    assert_eq!(users_manager.default_guard(), "web");
    assert!(users_manager.provider("admins").is_none());

    let admins_manager = AuthManager::<TestUser>::builder(two_providers())
        .provider("admins", users())
        .only_provider("admins")
        .build()
        .unwrap();
    assert_eq!(guard_names(&admins_manager), ["admin"]);
    assert_eq!(
        admins_manager.default_guard(),
        "admin",
        "the only guard is the default when the configured one belongs to another provider"
    );
}

#[test]
fn without_only_provider_every_provider_must_be_registered() {
    let error = AuthManager::<TestUser>::builder(two_providers())
        .provider("users", users())
        .build()
        .err()
        .unwrap();
    assert!(
        error.contains("`admins` is declared but not registered"),
        "{error}"
    );
}

#[test]
fn only_provider_rejects_an_unknown_provider_and_one_without_guards() {
    let unknown = AuthManager::<TestUser>::builder(two_providers())
        .provider("users", users())
        .only_provider("ghosts")
        .build()
        .err()
        .unwrap();
    assert!(unknown.contains("`ghosts` is not declared"), "{unknown}");

    let config = two_providers().provider("staff", ProviderConfig::custom());
    let none = AuthManager::<TestUser>::builder(config)
        .provider("staff", users())
        .only_provider("staff")
        .build()
        .err()
        .unwrap();
    assert!(
        none.contains("no guard uses the provider `staff`"),
        "{none}"
    );
}

#[test]
fn several_guards_of_one_provider_need_a_default() {
    let config = two_providers().guard("root", "basic", "admins");
    let build = |default: Option<&str>| {
        let mut builder = AuthManager::<TestUser>::builder(config.clone())
            .provider("admins", users())
            .only_provider("admins");
        if let Some(default) = default {
            builder = builder.default_guard(default);
        }
        builder.build()
    };
    let error = build(None).err().unwrap();
    assert!(error.contains("choose one with `default_guard`"), "{error}");
    assert_eq!(build(Some("root")).unwrap().default_guard(), "root");
    let outside = build(Some("web")).err().unwrap();
    assert!(outside.contains("not a guard of this manager"), "{outside}");
}
