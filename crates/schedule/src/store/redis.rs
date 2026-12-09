use std::{sync::Arc, time::Duration};

use anyhow::anyhow;
use redis::{
    Client, Script,
    aio::{ConnectionManager, ConnectionManagerConfig},
};
use tokio::sync::OnceCell;

use super::{ScheduleStore, StoreFuture};
use crate::{ScheduleStoreConfig, ScheduleStoreContext};

const RENEW: &str = r"
if redis.call('GET', KEYS[1]) ~= ARGV[1] then return 0 end
return redis.call('PEXPIRE', KEYS[1], ARGV[2])
";

const RELEASE: &str = r"
if redis.call('GET', KEYS[1]) ~= ARGV[1] then return 0 end
return redis.call('DEL', KEYS[1])
";

/// Distributed scheduler coordination over an externally supplied
/// `redis::Client`. This crate does not depend on `nakara-redis`.
pub struct RedisScheduleStore {
    client: Client,
    namespace: String,
    connection: OnceCell<ConnectionManager>,
}

impl RedisScheduleStore {
    pub fn new(client: Client, namespace: impl Into<String>) -> Self {
        Self {
            client,
            namespace: namespace.into(),
            connection: OnceCell::new(),
        }
    }

    pub fn factory(context: &ScheduleStoreContext<'_>) -> Result<Arc<dyn ScheduleStore>, String> {
        let ScheduleStoreConfig::Redis(config) = context.config() else {
            return Err("expected a redis schedule store config".into());
        };
        let client = match config.connection_name()? {
            Some(name) => context
                .container()
                .get_named::<Client>(name)
                .ok_or_else(|| {
                    format!("needs the redis connection `{name}`; bind a redis::Client")
                })?,
            None => context
                .container()
                .get::<Client>()
                .ok_or("needs a redis::Client in the container")?,
        };
        Ok(Arc::new(Self::new(
            (*client).clone(),
            config.namespace_name()?,
        )))
    }

    fn key(&self, key: &str) -> String {
        format!("{}:{key}", self.namespace)
    }

    async fn connection(&self) -> anyhow::Result<ConnectionManager> {
        let config = ConnectionManagerConfig::new()
            .set_number_of_retries(1)
            .set_connection_timeout(Duration::from_secs(2))
            .set_response_timeout(Duration::from_secs(3));
        self.connection
            .get_or_try_init(|| ConnectionManager::new_with_config(self.client.clone(), config))
            .await
            .cloned()
            .map_err(failure)
    }

    fn millis(ttl: Duration) -> u64 {
        u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX).max(1)
    }

    fn set<'a>(&'a self, key: &'a str, owner: &'a str, ttl: Duration) -> StoreFuture<'a, bool> {
        Box::pin(async move {
            let result: Option<String> = redis::cmd("SET")
                .arg(self.key(key))
                .arg(owner)
                .arg("NX")
                .arg("PX")
                .arg(Self::millis(ttl))
                .query_async(&mut self.connection().await?)
                .await
                .map_err(failure)?;
            Ok(result.as_deref() == Some("OK"))
        })
    }
}

fn failure(error: redis::RedisError) -> anyhow::Error {
    let kind = if error.is_connection_refusal() {
        "connection refused"
    } else if error.is_timeout() {
        "timed out"
    } else if error.is_io_error() {
        "I/O error"
    } else {
        "command failed"
    };
    anyhow!("redis schedule store: {kind}")
}

impl ScheduleStore for RedisScheduleStore {
    fn distributed(&self) -> bool {
        true
    }

    fn claim_occurrence<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        self.set(key, owner, ttl)
    }

    fn acquire_lease<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        self.set(key, owner, ttl)
    }

    fn renew_lease<'a>(
        &'a self,
        key: &'a str,
        owner: &'a str,
        ttl: Duration,
    ) -> StoreFuture<'a, bool> {
        Box::pin(async move {
            let renewed: i32 = Script::new(RENEW)
                .key(self.key(key))
                .arg(owner)
                .arg(Self::millis(ttl))
                .invoke_async(&mut self.connection().await?)
                .await
                .map_err(failure)?;
            Ok(renewed == 1)
        })
    }

    fn release_lease<'a>(&'a self, key: &'a str, owner: &'a str) -> StoreFuture<'a, bool> {
        Box::pin(async move {
            let released: i32 = Script::new(RELEASE)
                .key(self.key(key))
                .arg(owner)
                .invoke_async(&mut self.connection().await?)
                .await
                .map_err(failure)?;
            Ok(released == 1)
        })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/store/redis.rs"]
mod tests;
