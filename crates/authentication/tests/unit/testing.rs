use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use crate::{AuthFuture, Authenticatable, CredentialStore, StoreFuture, UserProvider};

#[derive(Clone, Debug, PartialEq)]
pub struct TestUser {
    pub id: i64,
}

impl Authenticatable for TestUser {
    type Id = i64;

    fn auth_id(&self) -> i64 {
        self.id
    }
}

/// Users 1..100 exist; only `user@example.com` / `password` (user 1) logs in.
#[derive(Default)]
pub struct Users {
    pub lookups: AtomicUsize,
}

impl UserProvider<TestUser> for Users {
    fn find_by_id(&self, id: i64) -> AuthFuture<'_, Option<TestUser>> {
        self.lookups.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Ok((1..100).contains(&id).then_some(TestUser { id })) })
    }

    fn verify_credentials<'a>(
        &'a self,
        uid: &'a str,
        password: &'a str,
    ) -> AuthFuture<'a, Option<TestUser>> {
        Box::pin(async move {
            Ok((uid == "user@example.com" && password == "password").then_some(TestUser { id: 1 }))
        })
    }
}

pub fn users() -> Arc<dyn UserProvider<TestUser>> {
    Arc::new(Users::default())
}

/// In-memory `CredentialStore` without expiry.
#[derive(Default)]
pub struct Credentials(Mutex<HashMap<(String, String), i64>>);

impl CredentialStore<i64> for Credentials {
    fn create<'a>(
        &'a self,
        hash: &'a str,
        user_id: i64,
        kind: &'a str,
        _expires: Option<i64>,
    ) -> StoreFuture<'a, ()> {
        let mut entries = self.0.lock().unwrap();
        entries.insert((hash.to_owned(), kind.to_owned()), user_id);
        Box::pin(async { Ok(()) })
    }

    fn find<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, Option<i64>> {
        let entry = self
            .0
            .lock()
            .unwrap()
            .get(&(hash.to_owned(), kind.to_owned()))
            .cloned();
        Box::pin(async move { Ok(entry) })
    }

    fn revoke<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, ()> {
        self.0
            .lock()
            .unwrap()
            .remove(&(hash.to_owned(), kind.to_owned()));
        Box::pin(async { Ok(()) })
    }
}

#[cfg(feature = "session")]
#[derive(Clone, Debug, PartialEq)]
pub struct UuidUser {
    pub id: uuid::Uuid,
}

#[cfg(feature = "session")]
impl Authenticatable for UuidUser {
    type Id = uuid::Uuid;

    fn auth_id(&self) -> Self::Id {
        self.id
    }
}

#[cfg(feature = "session")]
#[derive(Default)]
pub struct UuidUsers;

#[cfg(feature = "session")]
impl UserProvider<UuidUser> for UuidUsers {
    fn find_by_id(&self, id: uuid::Uuid) -> AuthFuture<'_, Option<UuidUser>> {
        Box::pin(async move { Ok((!id.is_nil()).then_some(UuidUser { id })) })
    }

    fn verify_credentials<'a>(
        &'a self,
        _uid: &'a str,
        _password: &'a str,
    ) -> AuthFuture<'a, Option<UuidUser>> {
        Box::pin(async { Ok(None) })
    }
}

#[cfg(feature = "session")]
#[derive(Default)]
pub struct UuidCredentials(Mutex<HashMap<(String, String), uuid::Uuid>>);

#[cfg(feature = "session")]
impl CredentialStore<uuid::Uuid> for UuidCredentials {
    fn create<'a>(
        &'a self,
        hash: &'a str,
        user_id: uuid::Uuid,
        kind: &'a str,
        _expires: Option<i64>,
    ) -> StoreFuture<'a, ()> {
        self.0
            .lock()
            .unwrap()
            .insert((hash.to_owned(), kind.to_owned()), user_id);
        Box::pin(async { Ok(()) })
    }

    fn find<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, Option<uuid::Uuid>> {
        let entry = self
            .0
            .lock()
            .unwrap()
            .get(&(hash.to_owned(), kind.to_owned()))
            .copied();
        Box::pin(async move { Ok(entry) })
    }

    fn revoke<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, ()> {
        self.0
            .lock()
            .unwrap()
            .remove(&(hash.to_owned(), kind.to_owned()));
        Box::pin(async { Ok(()) })
    }
}
