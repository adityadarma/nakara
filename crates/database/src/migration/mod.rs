use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use sea_query::{
    IndexCreateStatement, TableAlterStatement, TableCreateStatement, TableDropStatement,
};
use sqlx::Row;

mod lock;
pub mod schema;
use lock::MigrationLock;
pub use schema::{ColumnBlueprint, SchemaBlueprint};

use crate::{
    Database, DatabaseDriver, DatabaseError, DatabaseEvent, DatabaseResult, MigrationDirection,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatabaseBackend {
    Sqlite,
    Postgres,
    MySql,
}

/// Schema blueprint built with SeaQuery, not literal SQL.
pub enum SchemaOperation {
    CreateTable(TableCreateStatement),
    DropTable(TableDropStatement),
    CreateIndex(IndexCreateStatement),
    AlterTable(TableAlterStatement),
    /// SQLite cannot modify a column in place; reject before running any DDL.
    ChangeColumn(TableAlterStatement),
}

impl SchemaOperation {
    fn sql(&self, driver: DatabaseDriver) -> DatabaseResult<String> {
        let sql = match self {
            Self::CreateTable(table) => match driver {
                DatabaseDriver::Postgres => table.to_string(sea_query::PostgresQueryBuilder),
                DatabaseDriver::Mysql | DatabaseDriver::Mariadb => {
                    table.to_string(sea_query::MysqlQueryBuilder)
                }
                DatabaseDriver::Sqlite => table.to_string(sea_query::SqliteQueryBuilder),
            },
            Self::DropTable(table) => match driver {
                DatabaseDriver::Postgres => table.to_string(sea_query::PostgresQueryBuilder),
                DatabaseDriver::Mysql | DatabaseDriver::Mariadb => {
                    table.to_string(sea_query::MysqlQueryBuilder)
                }
                DatabaseDriver::Sqlite => table.to_string(sea_query::SqliteQueryBuilder),
            },
            Self::CreateIndex(index) => match driver {
                DatabaseDriver::Postgres => index.to_string(sea_query::PostgresQueryBuilder),
                DatabaseDriver::Mysql | DatabaseDriver::Mariadb => {
                    index.to_string(sea_query::MysqlQueryBuilder)
                }
                DatabaseDriver::Sqlite => index.to_string(sea_query::SqliteQueryBuilder),
            },
            Self::AlterTable(table) => match driver {
                DatabaseDriver::Postgres => table.to_string(sea_query::PostgresQueryBuilder),
                DatabaseDriver::Mysql | DatabaseDriver::Mariadb => {
                    table.to_string(sea_query::MysqlQueryBuilder)
                }
                DatabaseDriver::Sqlite => table.to_string(sea_query::SqliteQueryBuilder),
            },
            Self::ChangeColumn(table) if !matches!(driver, DatabaseDriver::Sqlite) => {
                match driver {
                    DatabaseDriver::Postgres => table.to_string(sea_query::PostgresQueryBuilder),
                    DatabaseDriver::Mysql | DatabaseDriver::Mariadb => {
                        table.to_string(sea_query::MysqlQueryBuilder)
                    }
                    DatabaseDriver::Sqlite => unreachable!(),
                }
            }
            Self::ChangeColumn(_) => {
                return Err(DatabaseError::Unsupported(
                    "SQLite cannot change column types in place; create an explicit table-rebuild migration with data copy instead".into(),
                ));
            }
        };
        Ok(sql)
    }
}

/// Migrations run in ascending order. Never rename a migration file or name after release.
pub trait Migration: Send + Sync {
    fn name(&self) -> &'static str;
    fn up(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation>;
    fn down(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation>;
}

/// Declares a migration registry: one `module::Type` per migration. It
/// expands to `mod module;` for each entry and to
/// `pub fn all() -> Vec<Box<dyn Migration>>`, so the list is written once.
///
/// ```ignore
/// nakara::database::migrations![
///     m20261124_000001_create_users::CreateUsers,
///     m20261124_000002_create_todos::CreateTodos,
///     // nakara:items:end
/// ];
/// ```
///
/// `make:migration` adds entries above the `nakara:items:end` marker.
#[macro_export]
macro_rules! migrations {
    ($($module:ident :: $migration:ident),* $(,)?) => {
        $(mod $module;)*

        /// Every migration of this registry, in the order listed.
        pub fn all() -> ::std::vec::Vec<::std::boxed::Box<dyn $crate::migration::Migration>> {
            ::std::vec![$(::std::boxed::Box::new($module::$migration)),*]
        }
    };
}

#[derive(Debug)]
pub struct MigrationStatus {
    pub name: &'static str,
    pub batch: Option<i64>,
}

/// Runs migrations and records them in `schema_migrations`.
///
/// `up` and `rollback` hold the database's migration lock while they read
/// the history and change the schema, so concurrent runners (for example
/// several servers running `migrate` during a deploy) apply each migration
/// once: the others wait, then find nothing pending. See `lock` for the
/// lock each backend uses.
pub struct Migrator {
    migrations: Vec<Box<dyn Migration>>,
    lock_timeout: Duration,
}

impl Migrator {
    pub fn new(migrations: Vec<Box<dyn Migration>>) -> DatabaseResult<Self> {
        let mut names = HashSet::new();
        let mut previous = "";
        for migration in &migrations {
            if migration.name().is_empty()
                || migration.name() <= previous
                || !names.insert(migration.name())
            {
                return Err(DatabaseError::Configuration(
                    "migration names must be unique and sorted ascending".into(),
                ));
            }
            previous = migration.name();
        }
        Ok(Self {
            migrations,
            lock_timeout: Self::DEFAULT_LOCK_TIMEOUT,
        })
    }

    /// How long `up` and `rollback` wait for another runner by default.
    pub const DEFAULT_LOCK_TIMEOUT: Duration = Duration::from_secs(300);

    /// How long `up` and `rollback` wait for the migration lock before
    /// failing. Zero tries once.
    pub fn lock_timeout(mut self, timeout: Duration) -> Self {
        self.lock_timeout = timeout;
        self
    }

    pub async fn status(&self, db: &Database) -> DatabaseResult<Vec<MigrationStatus>> {
        let history = self.applied_database(db).await?;
        self.verify_database(&history)?;
        Ok(self.status_from_history(&history))
    }

    /// Applies pending migrations through the SQLx pool while holding the
    /// backend-appropriate migration lock.
    pub async fn up(&self, db: &Database) -> DatabaseResult<Vec<&'static str>> {
        let lock = MigrationLock::acquire(db, self.lock_timeout).await?;
        let result = self.up_locked(db).await;
        lock.release().await;
        result
    }

    /// Applies pending migrations through and including `target`.
    pub async fn up_to(&self, db: &Database, target: &str) -> DatabaseResult<Vec<&'static str>> {
        if !self
            .migrations
            .iter()
            .any(|migration| migration.name() == target)
        {
            return Err(DatabaseError::Configuration(format!(
                "migration `{target}` is not registered"
            )));
        }
        let lock = MigrationLock::acquire(db, self.lock_timeout).await?;
        let result = self.up_to_locked(db, target).await;
        lock.release().await;
        result
    }

    /// Rolls back the latest batch through the SQLx pool while holding the
    /// backend-appropriate migration lock.
    pub async fn rollback(&self, db: &Database) -> DatabaseResult<Vec<&'static str>> {
        let lock = MigrationLock::acquire(db, self.lock_timeout).await?;
        let result = self.rollback_locked(db).await;
        lock.release().await;
        result
    }

    pub fn sorted(mut migrations: Vec<Box<dyn Migration>>) -> DatabaseResult<Self> {
        migrations.sort_by_key(|migration| migration.name());
        Self::new(migrations)
    }

    fn status_from_history(&self, history: &[(String, i64)]) -> Vec<MigrationStatus> {
        self.migrations
            .iter()
            .map(|migration| MigrationStatus {
                name: migration.name(),
                batch: history
                    .iter()
                    .find(|(name, _)| name == migration.name())
                    .map(|(_, batch)| *batch),
            })
            .collect()
    }

    async fn ensure_history_database(&self, db: &Database) -> DatabaseResult<()> {
        let sql = match db.driver() {
            DatabaseDriver::Postgres => {
                "CREATE TABLE IF NOT EXISTS schema_migrations (name VARCHAR(255) PRIMARY KEY, batch BIGINT NOT NULL, applied_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP)"
            }
            DatabaseDriver::Mysql | DatabaseDriver::Mariadb => {
                "CREATE TABLE IF NOT EXISTS schema_migrations (name VARCHAR(255) PRIMARY KEY, batch BIGINT NOT NULL, applied_at TIMESTAMP NOT NULL DEFAULT CURRENT_TIMESTAMP) ENGINE=InnoDB"
            }
            DatabaseDriver::Sqlite => {
                "CREATE TABLE IF NOT EXISTS schema_migrations (name TEXT PRIMARY KEY, batch INTEGER NOT NULL, applied_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP)"
            }
        };
        db.execute_trusted(sql).await?;
        Ok(())
    }

    async fn applied_database(&self, db: &Database) -> DatabaseResult<Vec<(String, i64)>> {
        self.ensure_history_database(db).await?;
        let rows = sqlx::query("SELECT name, batch FROM schema_migrations ORDER BY batch, name")
            .fetch_all(db.pool().inner())
            .await?;
        rows.into_iter()
            .map(|row| Ok((row.try_get("name")?, row.try_get("batch")?)))
            .collect()
    }

    fn verify_database(&self, history: &[(String, i64)]) -> DatabaseResult<()> {
        self.verify(history)
    }

    async fn up_locked(&self, db: &Database) -> DatabaseResult<Vec<&'static str>> {
        self.up_to_locked(
            db,
            self.migrations
                .last()
                .map(|migration| migration.name())
                .unwrap_or(""),
        )
        .await
    }

    async fn up_to_locked(&self, db: &Database, target: &str) -> DatabaseResult<Vec<&'static str>> {
        let history = self.applied_database(db).await?;
        self.verify_database(&history)?;
        let next_batch = history.iter().map(|(_, batch)| *batch).max().unwrap_or(0) + 1;
        let mut ran = Vec::new();
        for migration in &self.migrations {
            if history.iter().any(|(name, _)| name == migration.name()) {
                continue;
            }
            let statements = {
                let operations = migration.up(&schema_for(db.driver()));
                if operations.is_empty() {
                    return Err(DatabaseError::Configuration(format!(
                        "migration {} has no up statements",
                        migration.name()
                    )));
                }
                operations
                    .iter()
                    .map(|operation| operation.sql(db.driver()))
                    .collect::<DatabaseResult<Vec<_>>>()?
            };
            report_started(db, migration.name(), MigrationDirection::Up);
            let began = Instant::now();
            let applied = async {
                if matches!(db.driver(), DatabaseDriver::Mysql | DatabaseDriver::Mariadb) {
                    for statement in &statements {
                        db.execute_trusted(statement).await?;
                    }
                    db.execute(
                        &db.placeholders(
                            "INSERT INTO schema_migrations (name, batch) VALUES (?, ? )",
                        ),
                        [migration.name().into(), next_batch.into()],
                    )
                    .await?;
                } else {
                    let mut transaction = db.pool().inner().begin().await?;
                    for statement in &statements {
                        sqlx::query(statement).execute(&mut *transaction).await?;
                    }
                    let record = db
                        .placeholders("INSERT INTO schema_migrations (name, batch) VALUES (?, ?)");
                    sqlx::query(&record)
                        .bind(migration.name())
                        .bind(next_batch)
                        .execute(&mut *transaction)
                        .await?;
                    transaction.commit().await?;
                }
                Ok::<(), DatabaseError>(())
            }
            .await;
            report_finished(
                db,
                migration.name(),
                MigrationDirection::Up,
                next_batch,
                began,
                &applied,
            );
            applied?;
            ran.push(migration.name());
            if migration.name() == target {
                break;
            }
        }
        Ok(ran)
    }

    async fn rollback_locked(&self, db: &Database) -> DatabaseResult<Vec<&'static str>> {
        let history = self.applied_database(db).await?;
        self.verify_database(&history)?;
        let Some(batch) = history.iter().map(|(_, batch)| *batch).max() else {
            return Ok(Vec::new());
        };
        let mut rolled_back = Vec::new();
        for migration in self.migrations.iter().rev() {
            if !history
                .iter()
                .any(|(name, current)| name == migration.name() && *current == batch)
            {
                continue;
            }
            let statements = {
                let operations = migration.down(&schema_for(db.driver()));
                if operations.is_empty() {
                    return Err(DatabaseError::Configuration(format!(
                        "migration {} has no down statements",
                        migration.name()
                    )));
                }
                operations
                    .iter()
                    .map(|operation| operation.sql(db.driver()))
                    .collect::<DatabaseResult<Vec<_>>>()?
            };
            report_started(db, migration.name(), MigrationDirection::Down);
            let began = Instant::now();
            let reverted = async {
                if matches!(db.driver(), DatabaseDriver::Mysql | DatabaseDriver::Mariadb) {
                    for statement in &statements {
                        db.execute_trusted(statement).await?;
                    }
                    db.execute(
                        &db.placeholders("DELETE FROM schema_migrations WHERE name = ?"),
                        [migration.name().into()],
                    )
                    .await?;
                } else {
                    let mut transaction = db.pool().inner().begin().await?;
                    for statement in &statements {
                        sqlx::query(statement).execute(&mut *transaction).await?;
                    }
                    let record = db.placeholders("DELETE FROM schema_migrations WHERE name = ?");
                    sqlx::query(&record)
                        .bind(migration.name())
                        .execute(&mut *transaction)
                        .await?;
                    transaction.commit().await?;
                }
                Ok::<(), DatabaseError>(())
            }
            .await;
            report_finished(
                db,
                migration.name(),
                MigrationDirection::Down,
                batch,
                began,
                &reverted,
            );
            reverted?;
            rolled_back.push(migration.name());
        }
        Ok(rolled_back)
    }

    fn verify(&self, history: &[(String, i64)]) -> DatabaseResult<()> {
        for (name, _) in history {
            if !self
                .migrations
                .iter()
                .any(|migration| migration.name() == name)
            {
                return Err(DatabaseError::Configuration(format!(
                    "applied migration {name} is missing from source; restore its file"
                )));
            }
        }
        let mut pending = false;
        for migration in &self.migrations {
            if history.iter().any(|(name, _)| name == migration.name()) {
                if pending {
                    return Err(DatabaseError::Configuration(format!(
                        "migration {} was added before an already-applied migration; append new migrations at the end",
                        migration.name()
                    )));
                }
            } else {
                pending = true;
            }
        }
        Ok(())
    }
}

fn report_started(db: &Database, migration: &'static str, direction: MigrationDirection) {
    db.pool()
        .reporter()
        .emit(|connection| DatabaseEvent::MigrationStarted {
            connection,
            migration,
            direction,
        });
}

fn report_finished(
    db: &Database,
    migration: &'static str,
    direction: MigrationDirection,
    batch: i64,
    began: Instant,
    result: &DatabaseResult<()>,
) {
    let duration = began.elapsed();
    db.pool().reporter().emit(|connection| match result {
        Ok(()) => DatabaseEvent::MigrationFinished {
            connection,
            migration,
            direction,
            batch,
            duration,
        },
        Err(error) => DatabaseEvent::MigrationFailed {
            connection,
            migration,
            direction,
            duration,
            error: error.to_string(),
        },
    });
}

fn schema_for(driver: DatabaseDriver) -> SchemaBlueprint {
    SchemaBlueprint::new(match driver {
        DatabaseDriver::Postgres => DatabaseBackend::Postgres,
        DatabaseDriver::Mysql | DatabaseDriver::Mariadb => DatabaseBackend::MySql,
        DatabaseDriver::Sqlite => DatabaseBackend::Sqlite,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/migration.rs"]
mod tests;
