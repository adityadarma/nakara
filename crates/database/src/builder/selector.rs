use std::marker::PhantomData;

use crate::error::Result;

use super::{Executor, QueryBuilder, QueryResult};

/// Builds a value from one result row. `#[derive(FromQueryResult)]` reads each
/// field from the column of the same name, so a custom projection, join, or
/// aggregate can fill a plain struct instead of a full model:
///
/// ```ignore
/// #[derive(FromQueryResult)]
/// struct StatusCount { status: String, total: i64 }
///
/// let counts = User::find()?
///     .select(["status"])?
///     .count_as("id", "total")?
///     .group_by(["status"])?
///     .into_model::<StatusCount>()?
///     .all(&db).await?;
/// ```
pub trait FromQueryResult: Sized {
    fn from_query_result(row: &QueryResult) -> Result<Self>;
}

/// A query whose rows become `T`. Created by `into_model`.
pub struct Selector<T, E> {
    builder: QueryBuilder<E>,
    result: PhantomData<fn() -> T>,
}

impl<E> QueryBuilder<E> {
    /// Hydrates each row as `T` instead of returning raw `QueryResult`s.
    pub fn into_model<T: FromQueryResult>(self) -> Selector<T, E> {
        Selector {
            builder: self,
            result: PhantomData,
        }
    }
}

impl QueryBuilder<()> {
    /// A `SELECT` from a derived table, `FROM (subquery) AS alias`, with no
    /// connection yet. Columns are qualified with `alias`.
    ///
    /// ```ignore
    /// let latest = QueryBuilder::from_table("posts")?
    ///     .select(["user_id"])?.max_as("id", "newest")?.group_by(["user_id"])?
    ///     .subquery();
    /// QueryBuilder::from_subquery(latest, "latest")?
    ///     .where_gt("newest", 10)?.into_model::<Newest>().all(&db).await?;
    /// ```
    pub fn from_subquery(subquery: super::Subquery, alias: impl AsRef<str>) -> Result<Self> {
        Ok(QueryBuilder::table((), alias.as_ref())?.with_source(subquery))
    }

    /// A `SELECT` on `table` with no connection yet; finish with
    /// `into_model::<T>().all(&db)`. `Model::find()` is the usual start.
    pub fn from_table(table: impl AsRef<str>) -> Result<Self> {
        QueryBuilder::table((), table.as_ref())
    }
}

impl<T: FromQueryResult> Selector<T, ()> {
    pub async fn all<C: Executor>(self, connection: C) -> Result<Vec<T>> {
        self.builder
            .with_executor(connection)
            .into_model()
            .get()
            .await
    }

    pub async fn one<C: Executor>(self, connection: C) -> Result<Option<T>> {
        self.builder
            .with_executor(connection)
            .into_model()
            .first()
            .await
    }
}

impl<T: FromQueryResult, E: Executor> Selector<T, E> {
    pub async fn get(self) -> Result<Vec<T>> {
        self.builder
            .get()
            .await?
            .iter()
            .map(T::from_query_result)
            .collect()
    }

    pub async fn first(self) -> Result<Option<T>> {
        self.builder
            .first()
            .await?
            .as_ref()
            .map(T::from_query_result)
            .transpose()
    }
}
