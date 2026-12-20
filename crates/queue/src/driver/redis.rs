use std::{sync::Arc, time::Duration};

use anyhow::{Result, anyhow};
use redis::{
    AsyncCommands, Client, Script,
    aio::{ConnectionManager, ConnectionManagerConfig},
};
use tokio::sync::OnceCell;

use crate::{
    Claim, ConnectionContext, Envelope, FailedJob, Outcome, Queue, QueueConnectionConfig,
    QueueFuture, QueueStats, failed_job, unix_millis,
};

/// Delayed jobs and expired leases moved per claim; bounds the script's run time.
const MAINTENANCE_BATCH: usize = 100;

/// Promotes due delayed jobs, returns expired leases to the ready list, then
/// pops one job and leases it under ARGV[3]. Runs atomically in Redis, so
/// concurrent workers never claim the same job.
const CLAIM: &str = r"
local now = tonumber(ARGV[1])
local batch = tonumber(ARGV[4])
for _, raw in ipairs(redis.call('ZRANGEBYSCORE', KEYS[2], '-inf', now, 'LIMIT', 0, batch)) do
  redis.call('ZREM', KEYS[2], raw)
  redis.call('LPUSH', KEYS[1], raw)
end
for _, token in ipairs(redis.call('ZRANGEBYSCORE', KEYS[3], '-inf', now, 'LIMIT', 0, batch)) do
  local raw = redis.call('HGET', KEYS[4], token)
  redis.call('ZREM', KEYS[3], token)
  redis.call('HDEL', KEYS[4], token)
  if raw then redis.call('RPUSH', KEYS[1], raw) end
end
local raw = redis.call('RPOP', KEYS[1])
if not raw then return false end
redis.call('ZADD', KEYS[3], ARGV[2], ARGV[3])
redis.call('HSET', KEYS[4], ARGV[3], raw)
return raw
";

/// Releases lease ARGV[1] and, only if this worker still holds it, stores the
/// outcome. Returns 0 when the lease expired and the job was handed out again.
const FINISH: &str = r"
if redis.call('ZREM', KEYS[1], ARGV[1]) == 0 then return 0 end
redis.call('HDEL', KEYS[2], ARGV[1])
if ARGV[2] == 'delay' then
  redis.call('ZADD', KEYS[3], ARGV[4], ARGV[3])
elseif ARGV[2] == 'fail' then
  redis.call('LPUSH', KEYS[3], ARGV[3])
end
return 1
";

/// Moves one failed entry back to the ready list; 0 if another process already moved it.
const RETRY: &str = r"
if redis.call('LREM', KEYS[1], 1, ARGV[1]) == 0 then return 0 end
redis.call('LPUSH', KEYS[2], ARGV[2])
return 1
";

/// Counts jobs the way `QueueStats` defines them, in one atomic read: due
/// delayed jobs and expired leases count as ready, as `CLAIM` would move
/// them. Only `LLEN` and `ZCOUNT`, so it stays cheap on large queues.
const STATS: &str = r"
local now = ARGV[1]
local due = redis.call('ZCOUNT', KEYS[2], '-inf', now)
local expired = redis.call('ZCOUNT', KEYS[3], '-inf', now)
return {
  redis.call('LLEN', KEYS[1]) + due + expired,
  redis.call('ZCOUNT', KEYS[2], '(' .. now, '+inf'),
  redis.call('ZCOUNT', KEYS[3], '(' .. now, '+inf'),
  redis.call('LLEN', KEYS[4])
}
";

/// Moves data left by the previous queue format: in-flight jobs back to the
/// ready list, dead-letter jobs to the failed list.
const MIGRATE_LEGACY: &str = r"
local moved = 0
if redis.call('TYPE', KEYS[1]).ok == 'list' then
  while redis.call('RPOPLPUSH', KEYS[1], KEYS[2]) do moved = moved + 1 end
end
if redis.call('TYPE', KEYS[3]).ok == 'list' then
  while redis.call('RPOPLPUSH', KEYS[3], KEYS[4]) do moved = moved + 1 end
end
return moved
";

struct Keys {
    ready: String,
    delayed: String,
    leases: String,
    leased: String,
    failed: String,
    legacy_processing: String,
    legacy_dead: String,
}

impl Keys {
    fn new(namespace: &str) -> Self {
        let key = |name: &str| format!("{namespace}:{name}");
        Self {
            ready: key("ready"),
            delayed: key("delayed"),
            leases: key("leases"),
            leased: key("leased"),
            failed: key("failed"),
            legacy_processing: key("processing"),
            legacy_dead: key("dead"),
        }
    }
}

/// The built-in `redis` driver (`RedisQueueConfig`): keys `<namespace>:*`.
/// Claims run as Lua scripts, so several worker processes never claim the
/// same job; expired leases return jobs to the queue. Uses a
/// `redis::Client` from the container, the one named by
/// `RedisQueueConfig::connection` or else the unnamed default. Needs this
/// crate's `redis` feature, which depends on the `redis` library only, not
/// on the `nakara-redis` module.
pub struct RedisQueue {
    client: Client,
    keys: Keys,
    /// Connected on first use, because driver factories are not async.
    connection: OnceCell<ConnectionManager>,
}

impl RedisQueue {
    pub fn new(client: Client, namespace: &str) -> Self {
        Self {
            client,
            keys: Keys::new(namespace),
            connection: OnceCell::new(),
        }
    }

    /// Factory registered for the `redis` kind.
    pub fn factory(ctx: &ConnectionContext<'_>) -> std::result::Result<Arc<dyn Queue>, String> {
        let QueueConnectionConfig::Redis(config) = ctx.config() else {
            return Err("expected a redis queue config".into());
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
        Ok(Arc::new(Self::new(
            (*client).clone(),
            &config.namespace_name()?,
        )))
    }

    async fn connection(&self) -> Result<ConnectionManager> {
        // Fail within seconds when Redis is down; the worker logs the error
        // and tries again after its poll interval.
        let config = ConnectionManagerConfig::new()
            .set_number_of_retries(1)
            .set_connection_timeout(Duration::from_secs(2))
            .set_response_timeout(Duration::from_secs(5));
        self.connection
            .get_or_try_init(|| ConnectionManager::new_with_config(self.client.clone(), config))
            .await
            .cloned()
            .map_err(failure)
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
    anyhow!("redis queue: {kind}")
}

impl Queue for RedisQueue {
    fn push<'a>(&'a self, envelope: &'a Envelope) -> QueueFuture<'a, ()> {
        Box::pin(async move {
            let raw = serde_json::to_string(envelope)?;
            let _: () = self
                .connection()
                .await?
                .lpush(&self.keys.ready, raw)
                .await
                .map_err(failure)?;
            Ok(())
        })
    }

    fn claim<'a>(&'a self, lease: Duration) -> QueueFuture<'a, Option<Claim>> {
        Box::pin(async move {
            let token = uuid::Uuid::new_v4().to_string();
            let now = unix_millis();
            let deadline = now + lease.as_millis() as u64;
            let raw: Option<String> = Script::new(CLAIM)
                .key(&self.keys.ready)
                .key(&self.keys.delayed)
                .key(&self.keys.leases)
                .key(&self.keys.leased)
                .arg(now)
                .arg(deadline)
                .arg(&token)
                .arg(MAINTENANCE_BATCH)
                .invoke_async(&mut self.connection().await?)
                .await
                .map_err(failure)?;
            Ok(raw.map(|raw| Claim { token, raw }))
        })
    }

    fn finish<'a>(&'a self, claim: &'a Claim, outcome: Outcome) -> QueueFuture<'a, bool> {
        Box::pin(async move {
            let (mode, target, raw, score) = match outcome {
                Outcome::Ack => ("ack", &self.keys.leases, String::new(), 0),
                Outcome::Retry { raw, due_millis } => {
                    ("delay", &self.keys.delayed, raw, due_millis)
                }
                Outcome::Fail(raw) => ("fail", &self.keys.failed, raw, 0),
            };
            let released: i32 = Script::new(FINISH)
                .key(&self.keys.leases)
                .key(&self.keys.leased)
                .key(target)
                .arg(&claim.token)
                .arg(mode)
                .arg(raw)
                .arg(score)
                .invoke_async(&mut self.connection().await?)
                .await
                .map_err(failure)?;
            Ok(released == 1)
        })
    }

    fn failed<'a>(&'a self) -> QueueFuture<'a, Vec<FailedJob>> {
        Box::pin(async move {
            let entries: Vec<String> = self
                .connection()
                .await?
                .lrange(&self.keys.failed, 0, -1)
                .await
                .map_err(failure)?;
            Ok(entries.iter().map(|raw| failed_job(raw)).collect())
        })
    }

    fn retry<'a>(&'a self, id: Option<&'a str>) -> QueueFuture<'a, usize> {
        Box::pin(async move {
            let mut connection = self.connection().await?;
            let entries: Vec<String> = connection
                .lrange(&self.keys.failed, 0, -1)
                .await
                .map_err(failure)?;
            let mut retried = 0;
            for raw in entries {
                let Ok(mut job) = serde_json::from_str::<Envelope>(&raw) else {
                    continue;
                };
                if id.is_some_and(|id| id != job.id) {
                    continue;
                }
                job.attempts = 0;
                job.last_error = None;
                let moved: i32 = Script::new(RETRY)
                    .key(&self.keys.failed)
                    .key(&self.keys.ready)
                    .arg(&raw)
                    .arg(serde_json::to_string(&job)?)
                    .invoke_async(&mut connection)
                    .await
                    .map_err(failure)?;
                retried += moved as usize;
            }
            Ok(retried)
        })
    }

    fn stats(&self) -> QueueFuture<'_, QueueStats> {
        Box::pin(async move {
            let (ready, delayed, leased, failed): (u64, u64, u64, u64) = Script::new(STATS)
                .key(&self.keys.ready)
                .key(&self.keys.delayed)
                .key(&self.keys.leases)
                .key(&self.keys.failed)
                .arg(unix_millis())
                .invoke_async(&mut self.connection().await?)
                .await
                .map_err(failure)?;
            Ok(QueueStats {
                ready,
                delayed,
                leased,
                failed,
            })
        })
    }

    /// Moves data left by the previous queue format.
    fn prepare(&self) -> QueueFuture<'_, ()> {
        Box::pin(async move {
            let moved: usize = Script::new(MIGRATE_LEGACY)
                .key(&self.keys.legacy_processing)
                .key(&self.keys.ready)
                .key(&self.keys.legacy_dead)
                .key(&self.keys.failed)
                .invoke_async(&mut self.connection().await?)
                .await
                .map_err(failure)?;
            if moved > 0 {
                tracing::info!(moved, "moved jobs from the previous queue format");
            }
            Ok(())
        })
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/redis.rs"]
mod tests;
