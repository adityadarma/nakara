// Tests are compiled as a child module so they retain crate-private access.
use std::sync::Mutex;

use http::Request;

use super::*;
use crate::{
    AuthConfig, AuthManager, DriverConfig, ProviderConfig, StoreFuture,
    testing::{Credentials, TestUser, users},
};

/// Keeps everything the trait can: names, abilities, last use, ids.
#[derive(Default)]
struct Tokens {
    rows: Mutex<Vec<(String, String, AccessToken<i64>)>>,
    touches: Mutex<Vec<(String, i64)>>,
}

impl CredentialStore<i64> for Tokens {
    fn create<'a>(
        &'a self,
        hash: &'a str,
        user_id: i64,
        kind: &'a str,
        expires: Option<i64>,
    ) -> StoreFuture<'a, ()> {
        let token = NewAccessToken {
            hash,
            user_id,
            kind,
            name: "login",
            abilities: &["*".to_owned()],
            expires_at: expires,
        };
        self.insert(token);
        Box::pin(async { Ok(()) })
    }

    fn find<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, Option<i64>> {
        let found = self.get(hash, kind).map(|token| token.user_id);
        Box::pin(async move { Ok(found) })
    }

    fn revoke<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, ()> {
        self.rows
            .lock()
            .unwrap()
            .retain(|(stored, guard, _)| !(stored == hash && guard == kind));
        Box::pin(async { Ok(()) })
    }

    fn create_token<'a>(&'a self, token: NewAccessToken<'a, i64>) -> StoreFuture<'a, String> {
        let id = self.insert(token);
        Box::pin(async move { Ok(id) })
    }

    fn find_token<'a>(
        &'a self,
        hash: &'a str,
        kind: &'a str,
    ) -> StoreFuture<'a, Option<AccessToken<i64>>> {
        let found = self.get(hash, kind);
        Box::pin(async move { Ok(found) })
    }

    fn touch<'a>(&'a self, id: &'a str, at: i64) -> StoreFuture<'a, ()> {
        self.touches.lock().unwrap().push((id.to_owned(), at));
        for (_, _, token) in self.rows.lock().unwrap().iter_mut() {
            if token.id == id {
                token.last_used_at = Some(at);
            }
        }
        Box::pin(async { Ok(()) })
    }

    fn list<'a>(&'a self, user_id: i64, kind: &'a str) -> StoreFuture<'a, Vec<AccessToken<i64>>> {
        let mut found: Vec<_> = self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, guard, token)| guard == kind && token.user_id == user_id)
            .map(|(_, _, token)| token.clone())
            .collect();
        found.reverse();
        Box::pin(async move { Ok(found) })
    }

    fn revoke_by_id<'a>(
        &'a self,
        user_id: i64,
        kind: &'a str,
        id: &'a str,
    ) -> StoreFuture<'a, bool> {
        let mut rows = self.rows.lock().unwrap();
        let before = rows.len();
        rows.retain(|(_, guard, token)| {
            !(guard == kind && token.id == id && token.user_id == user_id)
        });
        let removed = rows.len() < before;
        Box::pin(async move { Ok(removed) })
    }
}

impl Tokens {
    fn insert(&self, token: NewAccessToken<'_, i64>) -> String {
        let mut rows = self.rows.lock().unwrap();
        let id = (rows.len() + 1).to_string();
        rows.push((
            token.hash.to_owned(),
            token.kind.to_owned(),
            AccessToken {
                id: id.clone(),
                user_id: token.user_id,
                name: token.name.to_owned(),
                abilities: token.abilities.to_vec(),
                last_used_at: None,
                expires_at: token.expires_at,
            },
        ));
        id
    }

    fn get(&self, hash: &str, kind: &str) -> Option<AccessToken<i64>> {
        self.rows
            .lock()
            .unwrap()
            .iter()
            .find(|(stored, guard, _)| stored == hash && guard == kind)
            .map(|(_, _, token)| token.clone())
    }
}

fn manager_with(store: Arc<dyn CredentialStore<i64>>) -> AuthManager<TestUser> {
    let config = AuthConfig::new("api")
        .provider("users", ProviderConfig::custom())
        .driver("token", DriverConfig::Token(TokenDriverConfig::new()))
        .guard("api", "token", "users");
    AuthManager::builder(config)
        .provider("users", users())
        .credentials(store)
        .build()
        .unwrap()
}

fn bearer_parts(token: &str) -> Parts {
    Request::builder()
        .header("authorization", format!("Bearer {token}"))
        .body(())
        .unwrap()
        .into_parts()
        .0
}

#[tokio::test]
async fn issued_tokens_authenticate_with_their_abilities_and_are_listed_and_revoked() {
    let manager = manager_with(Arc::new(Tokens::default()));
    let tokens = manager.tokens("api").unwrap();
    let issued = tokens
        .issue(1, "deploy", &["read", "write"], Expires::Default)
        .await
        .unwrap();
    let guard = manager.guard("api").unwrap();
    let parts = bearer_parts(&issued.token);
    assert_eq!(
        guard.authenticate(&parts).await.unwrap(),
        Some(TestUser { id: 1 })
    );
    let current = tokens.current(&parts).await.unwrap().unwrap();
    assert_eq!(
        (current.id.as_str(), current.name.as_str()),
        (issued.id.as_str(), "deploy")
    );
    assert!(current.can("read") && !current.can("admin"));

    tokens
        .issue(1, "all", &["*"], Expires::Default)
        .await
        .unwrap();
    let listed = tokens.list(1).await.unwrap();
    assert_eq!(
        listed.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        ["all", "deploy"]
    );
    assert!(listed[0].can("anything"));
    assert!(!tokens.revoke(2, &issued.id).await.unwrap());
    assert!(tokens.revoke(1, &issued.id).await.unwrap());
    assert_eq!(guard.authenticate(&parts).await.unwrap(), None);
}

fn manager_expiring(store: Arc<dyn CredentialStore<i64>>, ttl: u64) -> AuthManager<TestUser> {
    let config = AuthConfig::new("api")
        .provider("users", ProviderConfig::custom())
        .driver(
            "token",
            DriverConfig::Token(TokenDriverConfig::new().ttl_seconds(ttl)),
        )
        .guard("api", "token", "users");
    AuthManager::builder(config)
        .provider("users", users())
        .credentials(store)
        .build()
        .unwrap()
}

#[tokio::test]
async fn tokens_never_expire_unless_the_driver_sets_a_ttl() {
    let store = Arc::new(Tokens::default());
    let manager = manager_with(store.clone());
    let tokens = manager.tokens("api").unwrap();
    let issued = tokens
        .issue(1, "default", &["*"], Expires::Default)
        .await
        .unwrap();
    tokens
        .issue(1, "short", &["*"], Expires::At(42))
        .await
        .unwrap();
    assert!(!issued.token.starts_with("nkt_"));
    assert_eq!(issued.expires_in(), None);
    let rows = store.rows.lock().unwrap();
    assert_eq!(rows[0].2.expires_at, None);
    assert_eq!(rows[1].2.expires_at, Some(42));
}

#[tokio::test]
async fn a_driver_ttl_applies_to_tokens_issued_without_an_expiry() {
    let store = Arc::new(Tokens::default());
    let manager = manager_expiring(store.clone(), 3600);
    let tokens = manager.tokens("api").unwrap();
    tokens
        .issue(1, "default", &["*"], Expires::Default)
        .await
        .unwrap();
    let rows = store.rows.lock().unwrap();
    let default = rows[0].2.expires_at.unwrap();
    assert!((default - now() - 3600).abs() <= 2);
}

#[tokio::test]
async fn expired_tokens_are_rejected_even_when_the_store_returns_them() {
    let manager = manager_with(Arc::new(Tokens::default()));
    let tokens = manager.tokens("api").unwrap();
    let guard = manager.guard("api").unwrap();
    let expired = tokens
        .issue(1, "expired", &["*"], Expires::At(now() - 10))
        .await
        .unwrap();
    let boundary = tokens
        .issue(1, "boundary", &["*"], Expires::At(now()))
        .await
        .unwrap();
    let live = tokens
        .issue(1, "live", &["*"], Expires::At(now() + 60))
        .await
        .unwrap();
    let never = tokens
        .issue(1, "never", &["*"], Expires::Never)
        .await
        .unwrap();

    for rejected in [&expired, &boundary] {
        assert!(tokens.find(&rejected.token).await.unwrap().is_none());
        assert_eq!(
            guard
                .authenticate(&bearer_parts(&rejected.token))
                .await
                .unwrap(),
            None
        );
    }
    for accepted in [&live, &never] {
        assert!(tokens.find(&accepted.token).await.unwrap().is_some());
        assert!(
            guard
                .authenticate(&bearer_parts(&accepted.token))
                .await
                .unwrap()
                .is_some()
        );
    }
}

#[tokio::test]
async fn unknown_tokens_and_other_guards_are_rejected() {
    let store = Arc::new(Tokens::default());
    let manager = manager_with(store.clone());
    let issued = manager
        .tokens("api")
        .unwrap()
        .issue(1, "one", &["*"], Expires::Default)
        .await
        .unwrap();
    let guard = manager.guard("api").unwrap();
    assert_eq!(
        guard.authenticate(&bearer_parts("nope")).await.unwrap(),
        None
    );
    let (empty, ()) = Request::new(()).into_parts();
    assert_eq!(guard.authenticate(&empty).await.unwrap(), None);
    let other = AccessTokens::new("web", store, &TokenDriverConfig::new()).unwrap();
    assert!(
        other
            .current(&bearer_parts(&issued.token))
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn last_use_is_recorded_at_most_once_a_minute() {
    let store = Arc::new(Tokens::default());
    let manager = manager_with(store.clone());
    let issued = manager
        .tokens("api")
        .unwrap()
        .issue(1, "one", &["*"], Expires::Default)
        .await
        .unwrap();
    let guard = manager.guard("api").unwrap();
    let parts = bearer_parts(&issued.token);
    guard.authenticate(&parts).await.unwrap();
    guard.authenticate(&parts).await.unwrap();
    assert_eq!(store.touches.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn login_issues_a_full_access_token_and_logout_revokes_it() {
    let store = Arc::new(Tokens::default());
    let manager = manager_with(store.clone());
    let guard = manager.guard("api").unwrap();
    let (empty, ()) = Request::new(()).into_parts();
    let ticket = guard
        .login(&empty, &TestUser { id: 1 }, false)
        .await
        .unwrap();
    let token = ticket.token.unwrap();
    {
        let rows = store.rows.lock().unwrap();
        assert_eq!(rows.len(), 1);
        let stored = &rows[0].2;
        assert_eq!(stored.name, "login");
        assert!(stored.can("anything"));
        assert_ne!(rows[0].0, token, "only the hash is stored");
    }
    let parts = bearer_parts(&token);
    assert!(guard.authenticate(&parts).await.unwrap().is_some());
    guard.logout(&parts).await.unwrap();
    assert_eq!(guard.authenticate(&parts).await.unwrap(), None);
}

#[tokio::test]
async fn a_store_with_only_the_required_methods_still_logs_in_and_out() {
    let manager = manager_with(Arc::new(Credentials::default()));
    let guard = manager.guard("api").unwrap();
    let (empty, ()) = Request::new(()).into_parts();
    let token = guard
        .login(&empty, &TestUser { id: 1 }, false)
        .await
        .unwrap()
        .token
        .unwrap();
    let parts = bearer_parts(&token);
    assert_eq!(
        guard.authenticate(&parts).await.unwrap(),
        Some(TestUser { id: 1 })
    );
    let current = manager
        .tokens("api")
        .unwrap()
        .current(&parts)
        .await
        .unwrap()
        .unwrap();
    assert!(current.can("anything"));
    guard.logout(&parts).await.unwrap();
    assert_eq!(guard.authenticate(&parts).await.unwrap(), None);
}

#[tokio::test]
async fn a_basic_store_refuses_what_it_cannot_keep() {
    let manager = manager_with(Arc::new(Credentials::default()));
    let tokens = manager.tokens("api").unwrap();
    let narrow = tokens
        .issue(1, "read only", &["read"], Expires::Default)
        .await;
    assert!(narrow.unwrap_err().to_string().contains("does not keep"));
    let listed = tokens.list(1).await;
    assert!(listed.unwrap_err().to_string().contains("does not list"));
    let revoked = tokens.revoke(1, "1").await;
    assert!(revoked.unwrap_err().to_string().contains("by id"));
    assert!(
        tokens
            .issue(1, "full", &["*"], Expires::Default)
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn names_are_checked_and_only_token_guards_have_tokens() {
    let manager = manager_with(Arc::new(Tokens::default()));
    let tokens = manager.tokens("api").unwrap();
    assert!(tokens.issue(1, "", &[], Expires::Default).await.is_err());
    assert!(
        tokens
            .issue(1, &"x".repeat(256), &[], Expires::Default)
            .await
            .is_err()
    );
    assert!(manager.tokens("missing").is_none());

    let config = AuthConfig::new("gate")
        .provider("users", ProviderConfig::custom())
        .driver("basic", crate::BasicDriverConfig::new())
        .guard("gate", "basic", "users");
    let basic = AuthManager::<TestUser>::builder(config)
        .provider("users", users())
        .build()
        .unwrap();
    assert!(basic.tokens("gate").is_none());
}
