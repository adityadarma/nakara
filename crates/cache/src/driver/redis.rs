use std::{sync::Arc, time::Duration};

use anyhow::anyhow;
use redis::{
    AsyncCommands, Client,
    aio::{ConnectionManager, ConnectionManagerConfig},
};
use tokio::sync::OnceCell;

use crate::{Cache, CacheFuture, CacheStoreConfig, Operation, StoreContext, unsupported};

/// Keys requested per `SCAN` and deleted per `UNLINK` by `clear`.
const CLEAR_BATCH: usize = 500;

/// The built-in `redis` store (`RedisStoreConfig`): keys `<prefix><key>`
/// with a Redis expiry. Uses a `redis::Client` from the container, the one
/// named by `RedisStoreConfig::connection` or else the unnamed default.
/// Needs this crate's `redis` feature, which depends on the `redis`
/// library only, not on the `nakara-redis` module.
pub struct RedisCache {
    client: Client,
    prefix: String,
    /// Connected on first use, because store factories are not async.
    connection: OnceCell<ConnectionManager>,
}

impl RedisCache {
    pub fn new(client: Client, prefix: impl Into<String>) -> Self {
        Self {
            client,
            prefix: prefix.into(),
            connection: OnceCell::new(),
        }
    }

    /// Factory registered for the `redis` kind.
    pub fn factory(ctx: &StoreContext<'_>) -> Result<Arc<dyn Cache>, String> {
        let CacheStoreConfig::Redis(config) = ctx.config() else {
            return Err("expected a redis store config".into());
        };
        let client = match config.connection_name()? {
            Some(name) => ctx.container().get_named::<Client>(name).ok_or_else(|| {
                format!("needs the redis connection `{name}`; add it to the redis config")
            })?,
            None => ctx
                .container()
                .get::<Client>()
                .ok_or("needs a redis::Client in the container; add RedisProvider")?,
        };
        Ok(Arc::new(Self::new((*client).clone(), config.key_prefix()?)))
    }

    async fn connection(&self) -> anyhow::Result<ConnectionManager> {
        // Fail within seconds when Redis is down, instead of the client's
        // default retries with exponential backoff.
        let config = ConnectionManagerConfig::new()
            .set_number_of_retries(1)
            .set_connection_timeout(Duration::from_secs(2))
            .set_response_timeout(Duration::from_secs(2));
        self.connection
            .get_or_try_init(|| ConnectionManager::new_with_config(self.client.clone(), config))
            .await
            .cloned()
            .map_err(failure)
    }

    fn key(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    /// `SCAN MATCH` pattern for exactly this store's keys: the prefix with
    /// glob characters escaped, then `*`.
    fn pattern(&self) -> String {
        let mut pattern = String::with_capacity(self.prefix.len() + 1);
        for c in self.prefix.chars() {
            if matches!(c, '*' | '?' | '[' | ']' | '\\') {
                pattern.push('\\');
            }
            pattern.push(c);
        }
        pattern.push('*');
        pattern
    }
}

/// The error category only: redis errors may echo connection details.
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
    anyhow!("redis cache: {kind}")
}

impl Cache for RedisCache {
    fn get<'a>(&'a self, key: &'a str) -> CacheFuture<'a, Option<Vec<u8>>> {
        Box::pin(async move {
            self.connection()
                .await?
                .get(self.key(key))
                .await
                .map_err(failure)
        })
    }

    fn set<'a>(&'a self, key: &'a str, value: Vec<u8>, ttl: Duration) -> CacheFuture<'a, ()> {
        Box::pin(async move {
            let millis = u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX).max(1);
            let _: () = self
                .connection()
                .await?
                .pset_ex(self.key(key), value, millis)
                .await
                .map_err(failure)?;
            Ok(())
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> CacheFuture<'a, ()> {
        Box::pin(async move {
            let _: () = self
                .connection()
                .await?
                .del(self.key(key))
                .await
                .map_err(failure)?;
            Ok(())
        })
    }

    /// Deletes the keys under this store's prefix in its connection's
    /// database with `SCAN` and `UNLINK`, never `FLUSHDB`, so other
    /// prefixes and databases are untouched. Keys written while it runs may
    /// survive.
    fn clear(&self) -> CacheFuture<'_, u64> {
        Box::pin(async move {
            let mut connection = self.connection().await?;
            let pattern = self.pattern();
            let mut cursor: u64 = 0;
            let mut removed = 0;
            loop {
                let (next, keys): (u64, Vec<Vec<u8>>) = redis::cmd("SCAN")
                    .arg(cursor)
                    .arg("MATCH")
                    .arg(&pattern)
                    .arg("COUNT")
                    .arg(CLEAR_BATCH)
                    .query_async(&mut connection)
                    .await
                    .map_err(failure)?;
                for batch in keys.chunks(CLEAR_BATCH) {
                    let deleted: u64 = redis::cmd("UNLINK")
                        .arg(batch)
                        .query_async(&mut connection)
                        .await
                        .map_err(failure)?;
                    removed += deleted;
                }
                if next == 0 {
                    return Ok(removed);
                }
                cursor = next;
            }
        })
    }

    fn prune(&self) -> CacheFuture<'_, u64> {
        unsupported(Operation::Prune, "Redis removes expired keys itself")
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/redis.rs"]
mod tests;
