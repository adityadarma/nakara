use nakara_core::Container;

use crate::{
    Database, DatabaseError, DatabaseResult, DatabaseTransaction, TransactionFuture,
    builder::{DeleteBuilder, InsertBuilder, QueryBuilder, UpdateBuilder},
};

/// Connection-less entry point to the default database, like Lucid's `db`.
///
/// ```ignore
/// let todos = Db::table("todos")?.where_eq("done", false)?.get().await?;
///
/// Db::transaction(|trx| Box::pin(async move {
///     let order = Order::query()?.using(trx).find_or_fail(id).await?;
///     Db::update("orders")?.set("status", "paid")?.where_eq("id", id)?
///         .using(trx).execute().await?;
///     Ok::<_, DatabaseError>(order)
/// })).await?;
/// ```
///
/// It uses the connection registered by `DatabaseProvider`. Pass an open
/// transaction to any query with `.using(trx)` to run that query inside it.
pub struct Db;

impl Db {
    pub fn connection() -> DatabaseResult<Database> {
        Database::default_connection()
    }

    pub fn table(table: impl AsRef<str>) -> DatabaseResult<QueryBuilder> {
        Self::connection()?.table(table)
    }

    pub fn insert_into(table: impl AsRef<str>) -> DatabaseResult<InsertBuilder> {
        Self::connection()?.insert_into(table)
    }

    pub fn update(table: impl AsRef<str>) -> DatabaseResult<UpdateBuilder> {
        Self::connection()?.update(table)
    }

    pub fn delete_from(table: impl AsRef<str>) -> DatabaseResult<DeleteBuilder> {
        Self::connection()?.delete_from(table)
    }

    /// Opens a transaction to commit or roll back by hand. Dropping it
    /// without `commit` rolls it back.
    pub async fn begin() -> DatabaseResult<DatabaseTransaction<'static>> {
        Self::connection()?.begin().await
    }

    /// Runs `work` in a transaction on the default connection: commit on
    /// `Ok`, roll back on `Err`. Write the closure as
    /// `|trx| Box::pin(async move { ... })`. The returned future may borrow
    /// only `trx`; clone or move any other data into the closure. Code that
    /// must borrow its environment can use `Db::begin()` and `commit()`.
    pub async fn transaction<T, E, F>(work: F) -> Result<T, E>
    where
        F: for<'t> FnOnce(&'t mut DatabaseTransaction<'static>) -> TransactionFuture<'t, T, E>,
        E: From<DatabaseError>,
    {
        Self::connection()?.transaction(work).await
    }
}

/// Runs `future` with the `Database` bound in `container` as the default
/// connection of the current task, if the container has one.
///
/// The framework's runners already do this through `Container::scoped`
/// (HTTP requests, queue jobs, scheduled tasks, console commands). Use it for
/// work you start yourself, such as the body of a `tokio::spawn`, which does
/// not inherit the scope. Without any scope, `Db` and `Model::query()` use the
/// process-wide default registered by `DatabaseProvider`.
///
/// ```ignore
/// let container = container.clone();
/// tokio::spawn(async move {
///     nakara::database::scoped(&container, async { /* ... */ }).await
/// });
/// ```
pub async fn scoped<F: std::future::Future>(container: &Container, future: F) -> F::Output {
    match container.get::<Database>() {
        Some(database) => database.scope(future).await,
        None => future.await,
    }
}
