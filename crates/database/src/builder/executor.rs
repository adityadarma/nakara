use std::{future::Future, time::Instant};

use crate::{Database, DatabaseDriver, error::Result, observability::observe_query};

use super::{MutationResult, QueryResult, QueryValue};

/// Where a mutation builder runs: a [`Database`] pool, or an open
/// `&mut DatabaseTransaction`. One builder type serves both.
pub trait Executor: Send {
    /// Update and delete builders reject an empty `WHERE` on executors that
    /// set this, which guards against accidental table-wide writes inside
    /// transactions.
    #[doc(hidden)]
    const REQUIRES_FILTER: bool = false;

    fn driver(&self) -> DatabaseDriver;

    #[doc(hidden)]
    fn execute_statement(
        &mut self,
        sql: &str,
        values: &[QueryValue],
    ) -> impl Future<Output = Result<MutationResult>> + Send;

    #[doc(hidden)]
    fn fetch_statement(
        &mut self,
        sql: &str,
        values: &[QueryValue],
    ) -> impl Future<Output = Result<Vec<QueryResult>>> + Send;
}

impl Executor for Database {
    fn driver(&self) -> DatabaseDriver {
        Database::driver(self)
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
        let result = MutationResult::from_sqlx(query.execute(self.pool().inner()).await?);
        tracing::debug!(target: "nakara.database.query", operation = "execute", duration_ms = started.elapsed().as_millis() as u64, rows = result.rows_affected(), binds = values.len(), "database query completed");
        Ok(result)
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
        let rows = query
            .fetch_all(self.pool().inner())
            .await?
            .into_iter()
            .map(QueryResult::from_row)
            .collect::<Vec<_>>();
        tracing::debug!(target: "nakara.database.query", operation = "fetch", duration_ms = started.elapsed().as_millis() as u64, rows = rows.len(), binds = values.len(), "database query completed");
        Ok(rows)
    }
}

/// A `&Database` is an executor too, so a pool can be passed by reference.
impl Executor for &Database {
    fn driver(&self) -> DatabaseDriver {
        Database::driver(self)
    }

    async fn execute_statement(
        &mut self,
        sql: &str,
        values: &[QueryValue],
    ) -> Result<MutationResult> {
        let mut database = Database::clone(self);
        database.execute_statement(sql, values).await
    }

    async fn fetch_statement(
        &mut self,
        sql: &str,
        values: &[QueryValue],
    ) -> Result<Vec<QueryResult>> {
        let mut database = Database::clone(self);
        database.fetch_statement(sql, values).await
    }
}

/// Lets one executor serve several queries: pass `&mut executor` each time.
impl<E: Executor> Executor for &mut E {
    const REQUIRES_FILTER: bool = E::REQUIRES_FILTER;

    fn driver(&self) -> DatabaseDriver {
        (**self).driver()
    }

    fn execute_statement(
        &mut self,
        sql: &str,
        values: &[QueryValue],
    ) -> impl Future<Output = Result<MutationResult>> + Send {
        (**self).execute_statement(sql, values)
    }

    fn fetch_statement(
        &mut self,
        sql: &str,
        values: &[QueryValue],
    ) -> impl Future<Output = Result<Vec<QueryResult>>> + Send {
        (**self).fetch_statement(sql, values)
    }
}

type BoxFuture<'a, T> = std::pin::Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Object-safe view of an [`Executor`]. Relation preloading runs after the
/// main query, on whatever executor that query used, so it takes the
/// executor as `&mut dyn DynExecutor`.
pub trait DynExecutor: Send {
    #[doc(hidden)]
    fn dyn_driver(&self) -> DatabaseDriver;

    #[doc(hidden)]
    fn dyn_execute<'a>(
        &'a mut self,
        sql: &'a str,
        values: &'a [QueryValue],
    ) -> BoxFuture<'a, Result<MutationResult>>;

    #[doc(hidden)]
    fn dyn_fetch<'a>(
        &'a mut self,
        sql: &'a str,
        values: &'a [QueryValue],
    ) -> BoxFuture<'a, Result<Vec<QueryResult>>>;
}

impl<E: Executor> DynExecutor for E {
    fn dyn_driver(&self) -> DatabaseDriver {
        self.driver()
    }

    fn dyn_execute<'a>(
        &'a mut self,
        sql: &'a str,
        values: &'a [QueryValue],
    ) -> BoxFuture<'a, Result<MutationResult>> {
        Box::pin(self.execute_statement(sql, values))
    }

    fn dyn_fetch<'a>(
        &'a mut self,
        sql: &'a str,
        values: &'a [QueryValue],
    ) -> BoxFuture<'a, Result<Vec<QueryResult>>> {
        Box::pin(self.fetch_statement(sql, values))
    }
}

/// An [`Executor`] that forwards to a `&mut dyn DynExecutor`.
pub struct ErasedExecutor<'a>(&'a mut dyn DynExecutor);

impl<'a> ErasedExecutor<'a> {
    pub fn new(executor: &'a mut dyn DynExecutor) -> Self {
        Self(executor)
    }
}

impl Executor for ErasedExecutor<'_> {
    fn driver(&self) -> DatabaseDriver {
        self.0.dyn_driver()
    }

    async fn execute_statement(
        &mut self,
        sql: &str,
        values: &[QueryValue],
    ) -> Result<MutationResult> {
        self.0.dyn_execute(sql, values).await
    }

    async fn fetch_statement(
        &mut self,
        sql: &str,
        values: &[QueryValue],
    ) -> Result<Vec<QueryResult>> {
        self.0.dyn_fetch(sql, values).await
    }
}
