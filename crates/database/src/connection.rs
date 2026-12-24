use std::{
    sync::{Arc, RwLock},
    time::Instant,
};

use sqlx::{AnyPool, Row, any::AnyPoolOptions};

use nakara_core::EventBus;

use crate::event::{DatabaseEvent, QueryOperation, Reporter};
use crate::observability::observe_query;
use crate::{
    ConnectionConfig, DatabaseDriver, DatabaseError, PoolSettings,
    builder::{MutationResult, QueryResult, QueryValue},
    error::Result,
};

/// SQLx-backed connection pool used by the custom query builder.
///
/// `Pool` deliberately hides SQLx's `AnyPool` so the ORM-facing API remains
/// stable while the executor becomes more specialized later.
#[derive(Clone)]
pub struct Pool {
    driver: DatabaseDriver,
    inner: AnyPool,
    #[cfg_attr(not(any(feature = "postgres", feature = "mysql")), allow(dead_code))]
    connection_url: String,
    reporter: Reporter,
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pool")
            .field("driver", &self.driver)
            .finish_non_exhaustive()
    }
}

impl Pool {
    pub fn driver(&self) -> DatabaseDriver {
        self.driver
    }

    pub(crate) fn inner(&self) -> &AnyPool {
        &self.inner
    }

    pub(crate) fn reporter(&self) -> &Reporter {
        &self.reporter
    }

    /// Listeners of this connection's `DatabaseEvent`s. Clones of the pool
    /// share them.
    pub fn events(&self) -> &EventBus<DatabaseEvent> {
        self.reporter.events()
    }

    /// The connection name from `DatabaseConfig`; `default` for a pool
    /// opened with `connect_pool`.
    pub fn name(&self) -> &str {
        self.reporter.connection()
    }

    #[cfg_attr(not(any(feature = "postgres", feature = "mysql")), allow(dead_code))]
    pub(crate) fn connection_url(&self) -> &str {
        &self.connection_url
    }

    pub async fn ping(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(&self.inner).await?;
        Ok(())
    }

    pub async fn close(&self) {
        self.inner.close().await;
    }
}

/// Opens a SQLx pool from framework connection settings.
pub async fn connect_pool(config: &ConnectionConfig) -> Result<Pool> {
    connect_pool_with("default", config, false).await
}

fn pool_url(config: &ConnectionConfig) -> Result<(String, PoolSettings)> {
    // `AnyPool` requires its supported drivers to be registered once before
    // opening the first pool. This keeps the public pool abstraction backend
    // neutral while PostgreSQL, MySQL, and SQLite remain feature-selected.
    static INSTALL_DRIVERS: std::sync::Once = std::sync::Once::new();
    INSTALL_DRIVERS.call_once(sqlx::any::install_default_drivers);
    if !config.driver().is_compiled() {
        return Err(DatabaseError::configuration(format!(
            "the {:?} driver is not compiled in; enable the `{}` feature of nakara-database",
            config.driver(),
            config.driver().feature()
        )));
    }
    let url = config
        .connection_url()
        .map_err(DatabaseError::configuration)?
        .replacen("mariadb://", "mysql://", 1);
    let settings = config
        .pool_settings()
        .map_err(DatabaseError::configuration)?;
    Ok((url, settings))
}

async fn connect_pool_with(name: &str, config: &ConnectionConfig, lazy: bool) -> Result<Pool> {
    let (url, settings) = pool_url(config)?;
    let options = AnyPoolOptions::new()
        .max_connections(settings.max_connections)
        .min_connections(settings.min_connections)
        .acquire_timeout(settings.acquire_timeout)
        .idle_timeout(settings.idle_timeout)
        .max_lifetime(settings.max_lifetime);
    let inner = if lazy {
        options.connect_lazy(&url)?
    } else {
        options.connect(&url).await?
    };
    let pool = Pool {
        driver: config.driver(),
        inner,
        connection_url: url,
        reporter: Reporter::new(name, config.driver()),
    };
    if !lazy {
        pool.ping().await?;
    }
    Ok(pool)
}

/// SQLx pool registry mirroring the framework's named database connections.
#[derive(Clone, Debug)]
pub struct Pools {
    default: String,
    open: std::collections::BTreeMap<String, Pool>,
    unavailable: std::collections::BTreeMap<String, String>,
}

impl Pools {
    pub fn default_name(&self) -> &str {
        &self.default
    }

    pub fn default_pool(&self) -> &Pool {
        &self.open[&self.default]
    }

    pub fn get(&self, name: &str) -> Option<&Pool> {
        self.open.get(name)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.open.keys().map(String::as_str)
    }

    /// Registers `listener` on every open pool. Pools cloned from these,
    /// such as each `Database`, share it.
    pub fn listen(&self, listener: impl Fn(&DatabaseEvent) + Send + Sync + 'static) {
        let listener: nakara_core::Listener<DatabaseEvent> = Arc::new(listener);
        for pool in self.open.values() {
            pool.events().listen_arc(listener.clone());
        }
    }

    /// Reason a configured non-default pool is unavailable, without secrets.
    pub fn unavailable_reason(&self, name: &str) -> Option<&str> {
        self.unavailable.get(name).map(String::as_str)
    }
}

/// Opens every configured SQLx pool. The default pool is opened and pinged;
/// non-default pools are lazy, matching the compatibility connection registry.
pub async fn open_pools(config: &crate::DatabaseConfig) -> Result<Pools> {
    let (default, _) = config
        .default_connection()
        .map_err(DatabaseError::configuration)?;
    let mut open = std::collections::BTreeMap::new();
    let mut unavailable = std::collections::BTreeMap::new();
    let default_config = config
        .connections
        .get(default)
        .ok_or_else(|| DatabaseError::configuration("default connection is not open"))?;
    open.insert(
        default.to_owned(),
        connect_pool_with(default, default_config, false).await?,
    );
    for (name, connection) in &config.connections {
        if name == default {
            continue;
        }
        match connect_pool_with(name, connection, true).await {
            Ok(pool) => {
                open.insert(name.clone(), pool);
            }
            Err(error) => {
                unavailable.insert(name.clone(), error.to_string());
            }
        }
    }
    let events = config
        .events_enabled()
        .map_err(DatabaseError::configuration)?;
    for pool in open.values() {
        pool.events().set_enabled(events);
    }
    Ok(Pools {
        default: default.to_owned(),
        open,
        unavailable,
    })
}

/// The boxed, `Send` future a managed-transaction closure returns. It is
/// boxed because the future borrows the transaction handed to the closure,
/// which a plain `FnOnce` bound cannot express.
pub type TransactionFuture<'a, T, E> =
    std::pin::Pin<Box<dyn std::future::Future<Output = std::result::Result<T, E>> + Send + 'a>>;

static DEFAULT_CONNECTION: RwLock<Option<Database>> = RwLock::new(None);

tokio::task_local! {
    static SCOPED_CONNECTION: Database;
}

/// Shared executor selected from a pool registry.
#[derive(Clone, Debug)]
pub struct Database(Arc<Pool>);

/// Explicit SQLx transaction for operations that must commit or roll back as
/// one unit. It rolls back when dropped before `commit`.
pub struct DatabaseTransaction<'a> {
    driver: DatabaseDriver,
    inner: sqlx::Transaction<'a, sqlx::Any>,
    reporter: Reporter,
    started: Instant,
}

impl Database {
    pub fn new(pool: Pool) -> Self {
        Self(Arc::new(pool))
    }

    /// Registers this database as the application's default connection, used
    /// by `Db`, `Model::query()`, and the other connection-less entry points.
    /// `DatabaseProvider` calls this at boot.
    pub fn set_default(&self) {
        *DEFAULT_CONNECTION
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(self.clone());
    }

    /// Runs `future` with this database as the default connection of the
    /// current task, taking priority over `set_default`. An HTTP layer uses
    /// it to bind each request to its application's database, which keeps
    /// several applications in one process (such as parallel tests) apart.
    /// Tasks spawned inside `future` do not inherit it and fall back to the
    /// registered default.
    pub async fn scope<F: std::future::Future>(&self, future: F) -> F::Output {
        SCOPED_CONNECTION.scope(self.clone(), future).await
    }

    /// The scoped connection of the current task, else the one registered
    /// with `set_default`.
    pub fn default_connection() -> Result<Database> {
        if let Ok(database) = SCOPED_CONNECTION.try_with(Database::clone) {
            return Ok(database);
        }
        DEFAULT_CONNECTION
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
            .ok_or_else(|| {
                DatabaseError::Configuration(
                    "no default database connection; boot DatabaseProvider or call Database::set_default"
                        .into(),
                )
            })
    }

    /// Runs `work` in a transaction. It commits when `work` returns `Ok` and
    /// rolls back when it returns `Err` or panics. Write the closure as
    /// `|trx| Box::pin(async move { ... })`.
    pub async fn transaction<T, E, F>(&self, work: F) -> std::result::Result<T, E>
    where
        F: for<'t> FnOnce(&'t mut DatabaseTransaction<'static>) -> TransactionFuture<'t, T, E>,
        E: From<DatabaseError>,
    {
        let mut transaction = self.begin().await?;
        match work(&mut transaction).await {
            Ok(value) => {
                transaction.commit().await?;
                Ok(value)
            }
            Err(error) => {
                transaction.rollback().await?;
                Err(error)
            }
        }
    }

    pub fn pool(&self) -> &Pool {
        &self.0
    }

    pub fn driver(&self) -> DatabaseDriver {
        self.0.driver()
    }

    /// Selects a named SQLx pool from `Pools`.
    pub fn named(pools: &Pools, name: &str) -> Option<Self> {
        pools.get(name).cloned().map(Self::new)
    }

    /// Opens a transaction. The transaction owns its connection, so it does
    /// not borrow this `Database`.
    pub async fn begin(&self) -> Result<DatabaseTransaction<'static>> {
        let inner = self.0.inner().begin().await?;
        let reporter = self.0.reporter().clone();
        reporter.emit(|connection| DatabaseEvent::TransactionBegan { connection });
        Ok(DatabaseTransaction {
            driver: self.driver(),
            inner,
            reporter,
            started: Instant::now(),
        })
    }

    pub fn table(&self, table: impl AsRef<str>) -> Result<crate::builder::QueryBuilder> {
        crate::builder::QueryBuilder::table(self.clone(), table.as_ref())
    }

    pub fn insert_into(&self, table: impl AsRef<str>) -> Result<crate::builder::InsertBuilder> {
        crate::builder::InsertBuilder::new(self.clone(), table.as_ref())
    }

    pub fn update(&self, table: impl AsRef<str>) -> Result<crate::builder::UpdateBuilder> {
        crate::builder::UpdateBuilder::new(self.clone(), table.as_ref())
    }

    pub fn delete_from(&self, table: impl AsRef<str>) -> Result<crate::builder::DeleteBuilder> {
        crate::builder::DeleteBuilder::new(self.clone(), table.as_ref())
    }

    /// Explicit trusted SQL escape hatch. Values should still be bound through SQLx.
    pub async fn execute_trusted(&self, sql: &str) -> Result<u64> {
        let started = Instant::now();
        let result = sqlx::query(sql)
            .execute(self.0.inner())
            .await
            .map(|result| result.rows_affected())
            .map_err(DatabaseError::from);
        self.0.reporter().finish(
            QueryOperation::Execute,
            sql,
            0,
            started,
            false,
            &result,
            |rows| *rows,
        );
        result
    }

    /// Executes application-controlled SQL with parameterized values.
    /// SQL structure and identifiers must be static or validated separately;
    /// every dynamic value belongs in `values`.
    pub async fn execute<I>(&self, sql: &str, values: I) -> Result<MutationResult>
    where
        I: IntoIterator<Item = QueryValue>,
    {
        let started = Instant::now();
        let mut binds = 0;
        let mut query = sqlx::query(sql);
        for value in values {
            binds += 1;
            query = value.bind(query);
        }
        let result = query
            .execute(self.0.inner())
            .await
            .map(MutationResult::from_sqlx)
            .map_err(DatabaseError::from);
        self.0.reporter().finish(
            QueryOperation::Execute,
            sql,
            binds,
            started,
            false,
            &result,
            |result| result.rows_affected(),
        );
        result
    }

    /// Converts portable `?` placeholders to PostgreSQL's numbered form.
    /// It recognizes SQL string and quoted identifier delimiters so question
    /// marks inside them remain literal. Callers still supply only
    /// application-controlled SQL templates.
    pub fn placeholders(&self, sql: &str) -> String {
        if self.driver() != DatabaseDriver::Postgres {
            return sql.to_owned();
        }
        let mut rendered = String::with_capacity(sql.len() + 8);
        let mut index = 0;
        let mut quoted = None;
        for character in sql.chars() {
            if let Some(delimiter) = quoted {
                rendered.push(character);
                if character == delimiter {
                    quoted = None;
                }
            } else if matches!(character, '\'' | '"' | '`') {
                quoted = Some(character);
                rendered.push(character);
            } else if character == '?' {
                index += 1;
                rendered.push_str(&format!("${index}"));
            } else {
                rendered.push(character);
            }
        }
        rendered
    }

    /// Fetches at most one row from application-controlled parameterized SQL.
    pub async fn fetch_optional<I>(&self, sql: &str, values: I) -> Result<Option<QueryResult>>
    where
        I: IntoIterator<Item = QueryValue>,
    {
        let started = Instant::now();
        let mut binds = 0;
        let mut query = sqlx::query(sql);
        for value in values {
            binds += 1;
            query = value.bind(query);
        }
        let result = query
            .fetch_optional(self.0.inner())
            .await
            .map(|row| row.map(QueryResult::from_row))
            .map_err(DatabaseError::from);
        self.0.reporter().finish(
            QueryOperation::Fetch,
            sql,
            binds,
            started,
            false,
            &result,
            |row| u64::from(row.is_some()),
        );
        result
    }

    /// Fetches application-controlled parameterized SQL rows.
    pub async fn fetch_all<I>(&self, sql: &str, values: I) -> Result<Vec<QueryResult>>
    where
        I: IntoIterator<Item = QueryValue>,
    {
        let started = Instant::now();
        let mut binds = 0;
        let mut query = sqlx::query(sql);
        for value in values {
            if value.is_null() {
                return Err(DatabaseError::Unsupported(
                    "NULL raw query parameters are not supported; write NULL in controlled SQL"
                        .into(),
                ));
            }
            binds += 1;
            query = value.bind(query);
        }
        let result = query
            .fetch_all(self.0.inner())
            .await
            .map(|rows| {
                rows.into_iter()
                    .map(QueryResult::from_row)
                    .collect::<Vec<_>>()
            })
            .map_err(DatabaseError::from);
        self.0.reporter().finish(
            QueryOperation::Fetch,
            sql,
            binds,
            started,
            false,
            &result,
            |rows| rows.len() as u64,
        );
        result
    }

    pub async fn scalar_i64_trusted(&self, sql: &str) -> Result<i64> {
        let started = Instant::now();
        let result = async {
            sqlx::query(sql)
                .fetch_one(self.0.inner())
                .await?
                .try_get::<i64, _>(0)
        }
        .await
        .map_err(DatabaseError::from);
        self.0.reporter().finish(
            QueryOperation::Fetch,
            sql,
            0,
            started,
            false,
            &result,
            |_| 1,
        );
        result
    }
}

impl<'database> DatabaseTransaction<'database> {
    pub fn driver(&self) -> DatabaseDriver {
        self.driver
    }

    pub fn placeholders(&self, sql: &str) -> String {
        placeholders(self.driver, sql)
    }

    /// Starts a `SELECT` scoped to this transaction.
    pub fn table<'transaction>(
        &'transaction mut self,
        table: impl AsRef<str>,
    ) -> Result<crate::QueryBuilder<&'transaction mut DatabaseTransaction<'database>>> {
        crate::QueryBuilder::table(self, table.as_ref())
    }

    /// Starts a parameterized insert scoped to this transaction.
    pub fn insert_into<'transaction>(
        &'transaction mut self,
        table: impl AsRef<str>,
    ) -> Result<crate::TransactionInsertBuilder<'transaction, 'database>> {
        crate::InsertBuilder::new(self, table.as_ref())
    }

    /// Starts a parameterized update scoped to this transaction.
    pub fn update<'transaction>(
        &'transaction mut self,
        table: impl AsRef<str>,
    ) -> Result<crate::TransactionUpdateBuilder<'transaction, 'database>> {
        crate::UpdateBuilder::new(self, table.as_ref())
    }

    /// Starts a parameterized delete scoped to this transaction.
    pub fn delete_from<'transaction>(
        &'transaction mut self,
        table: impl AsRef<str>,
    ) -> Result<crate::TransactionDeleteBuilder<'transaction, 'database>> {
        crate::DeleteBuilder::new(self, table.as_ref())
    }

    pub async fn execute<I>(&mut self, sql: &str, values: I) -> Result<MutationResult>
    where
        I: IntoIterator<Item = QueryValue>,
    {
        let started = Instant::now();
        let mut binds = 0;
        let mut query = sqlx::query(sql);
        for value in values {
            if value.is_null() {
                return Err(DatabaseError::Unsupported(
                    "NULL raw query parameters are not supported; write NULL in controlled SQL"
                        .into(),
                ));
            }
            binds += 1;
            query = value.bind(query);
        }
        let result = query
            .execute(&mut *self.inner)
            .await
            .map(MutationResult::from_sqlx)
            .map_err(DatabaseError::from);
        self.reporter.finish(
            QueryOperation::Execute,
            sql,
            binds,
            started,
            true,
            &result,
            |result| result.rows_affected(),
        );
        result
    }

    pub async fn fetch_optional<I>(&mut self, sql: &str, values: I) -> Result<Option<QueryResult>>
    where
        I: IntoIterator<Item = QueryValue>,
    {
        let started = Instant::now();
        let mut binds = 0;
        let mut query = sqlx::query(sql);
        for value in values {
            if value.is_null() {
                return Err(DatabaseError::Unsupported(
                    "NULL raw query parameters are not supported; write NULL in controlled SQL"
                        .into(),
                ));
            }
            binds += 1;
            query = value.bind(query);
        }
        let result = query
            .fetch_optional(&mut *self.inner)
            .await
            .map(|row| row.map(QueryResult::from_row))
            .map_err(DatabaseError::from);
        self.reporter.finish(
            QueryOperation::Fetch,
            sql,
            binds,
            started,
            true,
            &result,
            |row| u64::from(row.is_some()),
        );
        result
    }

    pub async fn fetch_all<I>(&mut self, sql: &str, values: I) -> Result<Vec<QueryResult>>
    where
        I: IntoIterator<Item = QueryValue>,
    {
        let started = Instant::now();
        let mut binds = 0;
        let mut query = sqlx::query(sql);
        for value in values {
            binds += 1;
            query = value.bind(query);
        }
        let result = query
            .fetch_all(&mut *self.inner)
            .await
            .map(|rows| {
                rows.into_iter()
                    .map(QueryResult::from_row)
                    .collect::<Vec<_>>()
            })
            .map_err(DatabaseError::from);
        self.reporter.finish(
            QueryOperation::Fetch,
            sql,
            binds,
            started,
            true,
            &result,
            |rows| rows.len() as u64,
        );
        result
    }

    /// Executes an insert and returns its affected-row metadata. Values stay
    /// bound; the table and column names are validated by the regular builder.
    pub async fn insert_values(
        &mut self,
        table: impl AsRef<str>,
        values: impl IntoIterator<Item = (String, QueryValue)>,
    ) -> Result<MutationResult> {
        let table = crate::Identifier::new(table)?;
        let values = values
            .into_iter()
            .map(|(column, value)| Ok((crate::Identifier::new(column)?, value)))
            .collect::<Result<Vec<_>>>()?;
        if values.is_empty() {
            return Err(DatabaseError::Configuration(
                "transaction insert requires at least one value".into(),
            ));
        }
        let columns = values
            .iter()
            .map(|(column, _)| quote_identifier(self.driver, column.as_str()))
            .collect::<Vec<_>>();
        let placeholders = (0..values.len())
            .map(|_| "?")
            .collect::<Vec<_>>()
            .join(", ");
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({placeholders})",
            quote_identifier(self.driver, table.as_str()),
            columns.join(", ")
        );
        self.execute(
            &self.placeholders(&sql),
            values.into_iter().map(|(_, value)| value),
        )
        .await
    }

    /// Updates rows selected by equality predicates inside this transaction.
    /// Empty predicates are rejected to prevent an accidental table-wide
    /// update; use an explicit trusted SQL statement for migrations.
    pub async fn update_values(
        &mut self,
        table: impl AsRef<str>,
        values: impl IntoIterator<Item = (String, QueryValue)>,
        predicates: impl IntoIterator<Item = (String, QueryValue)>,
    ) -> Result<MutationResult> {
        let table = crate::Identifier::new(table)?;
        let values = validate_pairs(values)?;
        let predicates = validate_pairs(predicates)?;
        if values.is_empty() {
            return Err(DatabaseError::Configuration(
                "transaction update requires at least one value".into(),
            ));
        }
        if predicates.is_empty() {
            return Err(DatabaseError::Configuration(
                "transaction update requires at least one predicate".into(),
            ));
        }
        let assignments = values
            .iter()
            .map(|(column, value)| {
                if value.is_null() {
                    format!("{} = NULL", quote_identifier(self.driver, column.as_str()))
                } else {
                    format!("{} = ?", quote_identifier(self.driver, column.as_str()))
                }
            })
            .collect::<Vec<_>>();
        let filters = predicates
            .iter()
            .map(|(column, value)| {
                if value.is_null() {
                    format!("{} IS NULL", quote_identifier(self.driver, column.as_str()))
                } else {
                    format!("{} = ?", quote_identifier(self.driver, column.as_str()))
                }
            })
            .collect::<Vec<_>>();
        let values = values
            .into_iter()
            .chain(predicates)
            .filter_map(|(_, value)| (!value.is_null()).then_some(value))
            .collect::<Vec<_>>();
        self.execute(
            &self.placeholders(&format!(
                "UPDATE {} SET {} WHERE {}",
                quote_identifier(self.driver, table.as_str()),
                assignments.join(", "),
                filters.join(" AND ")
            )),
            values,
        )
        .await
    }

    /// Deletes rows selected by equality predicates inside this transaction.
    /// Empty predicates are rejected to avoid accidental table-wide deletes.
    pub async fn delete_where(
        &mut self,
        table: impl AsRef<str>,
        predicates: impl IntoIterator<Item = (String, QueryValue)>,
    ) -> Result<MutationResult> {
        let table = crate::Identifier::new(table)?;
        let predicates = validate_pairs(predicates)?;
        if predicates.is_empty() {
            return Err(DatabaseError::Configuration(
                "transaction delete requires at least one predicate".into(),
            ));
        }
        let filters = predicates
            .iter()
            .map(|(column, value)| {
                if value.is_null() {
                    format!("{} IS NULL", quote_identifier(self.driver, column.as_str()))
                } else {
                    format!("{} = ?", quote_identifier(self.driver, column.as_str()))
                }
            })
            .collect::<Vec<_>>();
        self.execute(
            &self.placeholders(&format!(
                "DELETE FROM {} WHERE {}",
                quote_identifier(self.driver, table.as_str()),
                filters.join(" AND ")
            )),
            predicates
                .into_iter()
                .filter_map(|(_, value)| (!value.is_null()).then_some(value)),
        )
        .await
    }

    pub async fn commit(self) -> Result<()> {
        self.inner.commit().await?;
        let duration = self.started.elapsed();
        self.reporter
            .emit(|connection| DatabaseEvent::TransactionCommitted {
                connection,
                duration,
            });
        Ok(())
    }

    pub async fn rollback(self) -> Result<()> {
        self.inner.rollback().await?;
        let duration = self.started.elapsed();
        self.reporter
            .emit(|connection| DatabaseEvent::TransactionRolledBack {
                connection,
                duration,
            });
        Ok(())
    }
}

impl crate::Executor for DatabaseTransaction<'_> {
    const REQUIRES_FILTER: bool = true;

    fn driver(&self) -> DatabaseDriver {
        self.driver
    }

    async fn execute_statement(
        &mut self,
        sql: &str,
        values: &[QueryValue],
    ) -> Result<MutationResult> {
        observe_query(sql);
        let started = Instant::now();
        let mut query = sqlx::query(sql);
        for value in values {
            query = value.bind(query);
        }
        let result = query
            .execute(&mut *self.inner)
            .await
            .map(MutationResult::from_sqlx)
            .map_err(DatabaseError::from);
        self.reporter.finish(
            QueryOperation::Execute,
            sql,
            values.len(),
            started,
            true,
            &result,
            |result| result.rows_affected(),
        );
        result
    }

    async fn fetch_statement(
        &mut self,
        sql: &str,
        values: &[QueryValue],
    ) -> Result<Vec<QueryResult>> {
        observe_query(sql);
        let started = Instant::now();
        let mut query = sqlx::query(sql);
        for value in values {
            query = value.bind(query);
        }
        let result = query
            .fetch_all(&mut *self.inner)
            .await
            .map(|rows| {
                rows.into_iter()
                    .map(QueryResult::from_row)
                    .collect::<Vec<_>>()
            })
            .map_err(DatabaseError::from);
        self.reporter.finish(
            QueryOperation::Fetch,
            sql,
            values.len(),
            started,
            true,
            &result,
            |rows| rows.len() as u64,
        );
        result
    }
}

fn quote_identifier(driver: DatabaseDriver, identifier: &str) -> String {
    match driver {
        DatabaseDriver::Mysql | DatabaseDriver::Mariadb => format!("`{identifier}`"),
        DatabaseDriver::Postgres | DatabaseDriver::Sqlite => format!("\"{identifier}\""),
    }
}

fn validate_pairs(
    pairs: impl IntoIterator<Item = (String, QueryValue)>,
) -> Result<Vec<(crate::Identifier, QueryValue)>> {
    pairs
        .into_iter()
        .map(|(column, value)| Ok((crate::Identifier::new(column)?, value)))
        .collect()
}

fn placeholders(driver: DatabaseDriver, sql: &str) -> String {
    if driver != DatabaseDriver::Postgres {
        return sql.to_owned();
    }
    let mut rendered = String::with_capacity(sql.len() + 8);
    let mut index = 0;
    let mut quoted = None;
    for character in sql.chars() {
        if let Some(delimiter) = quoted {
            rendered.push(character);
            if character == delimiter {
                quoted = None;
            }
        } else if matches!(character, '\'' | '"' | '`') {
            quoted = Some(character);
            rendered.push(character);
        } else if character == '?' {
            index += 1;
            rendered.push_str(&format!("${index}"));
        } else {
            rendered.push(character);
        }
    }
    rendered
}
