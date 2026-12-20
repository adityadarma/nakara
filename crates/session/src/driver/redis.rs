use std::{sync::Arc, time::Duration};

use redis::{
    AsyncCommands, Client,
    aio::{ConnectionManager, ConnectionManagerConfig},
};
use tokio::sync::OnceCell;

use super::{SessionFuture, SessionStore, StoredSession, now};
use crate::{DriverContext, SessionDriverConfig, SessionError};

/// The built-in `redis` driver (`RedisDriverConfig`): one key per session,
/// `<prefix><hash>`, holding
/// `<expires_at>\n<payload>` with a Redis expiry, so Redis deletes old
/// sessions itself. Uses a `redis::Client` from the container, the one
/// named by `RedisDriverConfig::connection` or else the unnamed default.
/// Needs this crate's `redis` feature, which depends on the `redis`
/// library only, not on the `nakara-redis` module.
pub struct RedisSessionStore {
    client: Client,
    prefix: String,
    /// Connected on first use, because store factories are not async.
    connection: OnceCell<ConnectionManager>,
}

impl RedisSessionStore {
    pub fn new(client: Client, prefix: impl Into<String>) -> Self {
        Self {
            client,
            prefix: prefix.into(),
            connection: OnceCell::new(),
        }
    }

    /// Factory registered for the `redis` kind.
    pub fn factory(ctx: &DriverContext<'_>) -> Result<Arc<dyn SessionStore>, String> {
        let SessionDriverConfig::Redis(config) = ctx.config() else {
            return Err("expected a redis driver config".into());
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

    async fn connection(&self) -> Result<ConnectionManager, SessionError> {
        // Fail a request within seconds when Redis is down, instead of the
        // client's default retries with exponential backoff.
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
}

/// The error category only: redis errors may echo connection details.
fn failure(error: redis::RedisError) -> SessionError {
    let kind = if error.is_connection_refusal() {
        "connection refused"
    } else if error.is_timeout() {
        "timed out"
    } else if error.is_io_error() {
        "I/O error"
    } else {
        "command failed"
    };
    SessionError::new(format!("redis store: {kind}"))
}

impl SessionStore for RedisSessionStore {
    fn read<'a>(&'a self, key: &'a str) -> SessionFuture<'a, Option<StoredSession>> {
        Box::pin(async move {
            let value: Option<String> = self
                .connection()
                .await?
                .get(self.key(key))
                .await
                .map_err(failure)?;
            let Some(value) = value else {
                return Ok(None);
            };
            let (expires_at, payload) = value
                .split_once('\n')
                .and_then(|(expires, payload)| Some((expires.parse::<i64>().ok()?, payload)))
                .ok_or("redis store: corrupt session value")?;
            if expires_at <= now() {
                return Ok(None);
            }
            Ok(Some(StoredSession {
                payload: payload.to_owned(),
                expires_at,
            }))
        })
    }

    fn write<'a>(
        &'a self,
        key: &'a str,
        payload: &'a str,
        expires_at: i64,
    ) -> SessionFuture<'a, ()> {
        Box::pin(async move {
            let ttl = u64::try_from(expires_at - now()).unwrap_or(0).max(1);
            let _: () = self
                .connection()
                .await?
                .set_ex(self.key(key), format!("{expires_at}\n{payload}"), ttl)
                .await
                .map_err(failure)?;
            Ok(())
        })
    }

    fn destroy<'a>(&'a self, key: &'a str) -> SessionFuture<'a, ()> {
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

    /// Nothing to do: every session key carries a Redis expiry.
    fn prune(&self, _before: i64) -> SessionFuture<'_, u64> {
        Box::pin(async { Ok(0) })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/redis.rs"]
mod tests;
