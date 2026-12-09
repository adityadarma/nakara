//! Backend-specific locks that prevent concurrent migration runners.

use std::{
    fs::{File, OpenOptions, TryLockError},
    path::PathBuf,
    time::{Duration, Instant},
};

#[cfg(any(feature = "postgres", feature = "mysql"))]
use sqlx::Connection;
use sqlx::Row;
#[cfg(feature = "mysql")]
use sqlx::mysql::MySqlConnection;
#[cfg(feature = "postgres")]
use sqlx::postgres::PgConnection;

use crate::{Database, DatabaseDriver, DatabaseError, DatabaseResult};

#[cfg(feature = "postgres")]
const POSTGRES_KEY: i64 = 0x6f69_6b6f_735f_6d69;
const POLL: Duration = Duration::from_millis(200);

pub(crate) struct MigrationLock {
    held: Held,
}

enum Held {
    #[cfg(feature = "postgres")]
    Postgres(PgConnection),
    #[cfg(feature = "mysql")]
    MySql {
        connection: MySqlConnection,
        name: String,
    },
    File(File),
    Unshared,
}

impl MigrationLock {
    pub(crate) async fn acquire(db: &Database, timeout: Duration) -> DatabaseResult<Self> {
        let deadline = Instant::now() + timeout;
        let held = match db.driver() {
            #[cfg(feature = "postgres")]
            DatabaseDriver::Postgres => {
                postgres(db.pool().connection_url(), deadline, timeout).await?
            }
            #[cfg(feature = "mysql")]
            DatabaseDriver::Mysql | DatabaseDriver::Mariadb => {
                mysql(db.pool().connection_url(), deadline, timeout).await?
            }
            DatabaseDriver::Sqlite => sqlite(db, deadline, timeout).await?,
            #[allow(unreachable_patterns)]
            _ => {
                return Err(DatabaseError::Configuration(
                    "the database driver is not compiled in".into(),
                ));
            }
        };
        Ok(Self { held })
    }

    pub(crate) async fn release(self) {
        match self.held {
            #[cfg(feature = "postgres")]
            Held::Postgres(mut connection) => {
                let _ = sqlx::query("SELECT pg_advisory_unlock($1)")
                    .bind(POSTGRES_KEY)
                    .execute(&mut connection)
                    .await;
                let _ = connection.close().await;
            }
            #[cfg(feature = "mysql")]
            Held::MySql {
                mut connection,
                name,
            } => {
                let _ = sqlx::query("SELECT RELEASE_LOCK(?)")
                    .bind(&name)
                    .execute(&mut connection)
                    .await;
                let _ = connection.close().await;
            }
            Held::File(file) => drop(file),
            Held::Unshared => {}
        }
    }
}

#[cfg(feature = "postgres")]
async fn postgres(url: &str, deadline: Instant, timeout: Duration) -> DatabaseResult<Held> {
    let mut connection = PgConnection::connect(url).await.map_err(|_| {
        DatabaseError::Configuration("could not open PostgreSQL migration lock connection".into())
    })?;
    loop {
        let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
            .bind(POSTGRES_KEY)
            .fetch_one(&mut connection)
            .await?;
        if locked {
            return Ok(Held::Postgres(connection));
        }
        if !wait(deadline).await {
            let _ = connection.close().await;
            return Err(busy(
                timeout,
                "another migration runner holds the PostgreSQL advisory lock",
            ));
        }
    }
}

#[cfg(feature = "mysql")]
async fn mysql(url: &str, deadline: Instant, timeout: Duration) -> DatabaseResult<Held> {
    let mut connection = MySqlConnection::connect(url).await.map_err(|_| {
        DatabaseError::Configuration("could not open MySQL migration lock connection".into())
    })?;
    let name = lock_name(url);
    loop {
        let locked: Option<i64> = sqlx::query_scalar("SELECT CAST(GET_LOCK(?, 0) AS SIGNED)")
            .bind(&name)
            .fetch_one(&mut connection)
            .await?;
        if locked == Some(1) {
            return Ok(Held::MySql { connection, name });
        }
        if !wait(deadline).await {
            let _ = connection.close().await;
            return Err(busy(
                timeout,
                "another migration runner holds the MySQL named lock",
            ));
        }
    }
}

async fn sqlite(db: &Database, deadline: Instant, timeout: Duration) -> DatabaseResult<Held> {
    let row = sqlx::query("SELECT file FROM pragma_database_list WHERE name = 'main'")
        .fetch_optional(db.pool().inner())
        .await?;
    let file = row
        .map(|row| row.try_get::<String, _>("file"))
        .transpose()?
        .unwrap_or_default();
    if file.is_empty() {
        return Ok(Held::Unshared);
    }
    let path = PathBuf::from(format!("{file}.migrate.lock"));
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|error| {
            DatabaseError::Configuration(format!(
                "could not open migration lock file {}: {error}",
                path.display()
            ))
        })?;
    loop {
        match lock.try_lock() {
            Ok(()) => return Ok(Held::File(lock)),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(error)) => {
                return Err(DatabaseError::Configuration(format!(
                    "could not lock migration lock file {}: {error}",
                    path.display()
                )));
            }
        }
        if !wait(deadline).await {
            return Err(busy(
                timeout,
                &format!(
                    "the lock on {} is released when its process exits",
                    path.display()
                ),
            ));
        }
    }
}

async fn wait(deadline: Instant) -> bool {
    let now = Instant::now();
    if now >= deadline {
        return false;
    }
    tokio::time::sleep(POLL.min(deadline - now)).await;
    true
}

fn busy(timeout: Duration, hint: &str) -> DatabaseError {
    DatabaseError::Configuration(format!(
        "another process is migrating this database; gave up after {}s (raise it with --lock-timeout <seconds>). {hint}",
        timeout.as_secs()
    ))
}

#[cfg(feature = "mysql")]
fn lock_name(url: &str) -> String {
    let database = url::Url::parse(url)
        .ok()
        .map(|url| url.path().trim_start_matches('/').to_owned())
        .unwrap_or_default();
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in database.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("nakara_migrations:{hash:016x}")
}
