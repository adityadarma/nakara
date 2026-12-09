use std::{marker::PhantomData, sync::Arc};

use crate::{
    Database, DatabaseError, DatabaseResult,
    builder::{
        Conditions, DynExecutor, Executor, QueryBuilder, QueryChain, QueryValue, WhereClause,
    },
};

use super::{Model, Page, PageRequest, relations::Preload};
use crate::builder::{Comparison, Cond, Order};

/// Which soft-deleted rows a query sees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Trashed {
    /// Only rows that are not deleted. The default.
    #[default]
    Without,
    /// Deleted and live rows.
    With,
    /// Only deleted rows.
    Only,
}

/// A query builder that hydrates rows into `M`.
///
/// It wraps a [`QueryBuilder`] and forwards to it, so every chainable method
/// from [`Conditions`] and [`QueryChain`] is available without being
/// redefined. Only the terminal methods differ: they return models instead of
/// raw rows, and fill relations requested with `preload`.
///
/// Two ways to run it:
/// - `Model::find()` has no connection yet; finish with `all(&db)`,
///   `one(&db)`, `count(&db)`, or `paginate(&db, size)`, like SeaORM.
/// - `Model::query()` is bound to the default connection; finish with `get()`,
///   `first()`, and so on. `.using(trx)` moves it into a transaction.
pub struct ModelQuery<M, E = Database> {
    builder: QueryBuilder<E>,
    preloads: Vec<Arc<dyn Preload<M>>>,
    trashed: Trashed,
    soft_filter_added: bool,
    model: PhantomData<fn() -> M>,
}

impl<M, E: Clone> Clone for ModelQuery<M, E> {
    fn clone(&self) -> Self {
        Self {
            builder: self.builder.clone(),
            preloads: self.preloads.clone(),
            trashed: self.trashed,
            soft_filter_added: self.soft_filter_added,
            model: PhantomData,
        }
    }
}

impl<M, E> Conditions for ModelQuery<M, E> {
    fn clause_mut(&mut self) -> &mut WhereClause {
        self.builder.clause_mut()
    }
}

impl<M, E> QueryChain for ModelQuery<M, E> {
    type Executor = E;

    fn builder_mut(&mut self) -> &mut QueryBuilder<E> {
        &mut self.builder
    }
}

impl<M, E> ModelQuery<M, E> {
    /// Hydrates the rows of an existing builder as `M`.
    pub fn from_builder(builder: QueryBuilder<E>) -> Self {
        Self {
            builder,
            preloads: Vec::new(),
            trashed: Trashed::Without,
            soft_filter_added: false,
            model: PhantomData,
        }
    }

    pub(crate) fn with_executor<X>(self, executor: X) -> ModelQuery<M, X> {
        ModelQuery {
            builder: self.builder.with_executor(executor),
            preloads: self.preloads,
            trashed: self.trashed,
            soft_filter_added: self.soft_filter_added,
            model: PhantomData,
        }
    }

    /// Runs this query inside an open transaction. The parameter is a
    /// concrete `&mut DatabaseTransaction`, so the same `trx` can be passed
    /// to many queries in turn without moving it.
    pub fn using<'transaction, 'database>(
        self,
        transaction: &'transaction mut crate::DatabaseTransaction<'database>,
    ) -> ModelQuery<M, &'transaction mut crate::DatabaseTransaction<'database>> {
        self.with_executor(transaction)
    }

    /// Drops model hydration and preloads, and returns the untyped builder.
    /// Soft-delete filtering is not applied to it.
    pub fn into_builder(self) -> QueryBuilder<E> {
        self.builder
    }

    /// Hydrates the rows as `T` instead of the model, for a custom projection,
    /// join, or aggregate. Add `select`, `count_as`, `group_by`, or joins
    /// first. The soft-delete filter is applied.
    pub fn into_model<T: crate::builder::FromQueryResult>(
        mut self,
    ) -> DatabaseResult<crate::builder::Selector<T, E>>
    where
        M: Model,
    {
        self.apply_soft_delete()?;
        Ok(self.builder.into_model())
    }

    /// This query as a subquery, with the soft-delete filter applied:
    /// `Post::find()?.select(["user_id"])?.subquery()?`.
    pub fn subquery(mut self) -> DatabaseResult<crate::builder::Subquery>
    where
        M: Model,
    {
        self.apply_soft_delete()?;
        Ok(self.builder.subquery())
    }

    /// Loads a relation for every returned model with one batched query.
    /// Relations are declared on the model, for example `User::posts()`.
    pub fn preload(mut self, relation: impl Preload<M> + 'static) -> Self {
        self.preloads.push(Arc::new(relation));
        self
    }

    /// Applies an equality filter from an HTTP query parameter only when its
    /// field appears in `allowed`. Request text can therefore never become an
    /// arbitrary SQL identifier.
    pub fn where_allowed_equal<C>(
        self,
        field: &str,
        value: impl Into<crate::QueryValue>,
        allowed: &[C],
    ) -> DatabaseResult<Self>
    where
        C: crate::ColumnTrait,
    {
        let column = allowed
            .iter()
            .find(|column| column.as_ref() == field)
            .ok_or_else(|| {
                DatabaseError::Configuration(format!("filter `{field}` is not allowed"))
            })?;
        self.where_equal(column, value)
    }

    /// Applies `sort` from an HTTP query parameter using a typed allowlist.
    /// Prefix the requested field with `-` for descending order; otherwise it
    /// is ascending. For example: `sort=-created_at`.
    pub fn order_by_allowed<C>(self, sort: Option<&str>, allowed: &[C]) -> DatabaseResult<Self>
    where
        C: crate::ColumnTrait,
    {
        let Some(sort) = sort.filter(|sort| !sort.is_empty()) else {
            return Ok(self);
        };
        let (direction, field) = match sort.strip_prefix('-') {
            Some(field) => (Order::Desc, field),
            None => (Order::Asc, sort),
        };
        let column = allowed
            .iter()
            .find(|column| column.as_ref() == field)
            .ok_or_else(|| {
                DatabaseError::Configuration(format!("sort `{field}` is not allowed"))
            })?;
        self.order_by(column, direction)
    }

    /// Includes soft-deleted rows. Only models with a `soft_delete` field are
    /// filtered by default.
    pub fn with_trashed(mut self) -> Self {
        self.trashed = Trashed::With;
        self
    }

    /// Returns only soft-deleted rows.
    pub fn only_trashed(mut self) -> Self {
        self.trashed = Trashed::Only;
        self
    }
}

impl<M: Model, E> ModelQuery<M, E> {
    /// Adds the soft-delete condition once, before the query runs.
    fn apply_soft_delete(&mut self) -> DatabaseResult<()> {
        if self.soft_filter_added {
            return Ok(());
        }
        self.soft_filter_added = true;
        let Some(column) = M::SOFT_DELETE else {
            return Ok(());
        };
        let clause = self.builder.clause_mut();
        match self.trashed {
            Trashed::With => {}
            Trashed::Without => clause.push_null(column, true)?,
            Trashed::Only => clause.push_null(column, false)?,
        }
        Ok(())
    }
}

impl<M: Model, E: Executor> ModelQuery<M, E> {
    pub fn to_sql(&self) -> String {
        self.builder.to_sql()
    }

    pub fn bind_count(&self) -> usize {
        self.builder.bind_count()
    }

    pub async fn count(mut self) -> DatabaseResult<i64> {
        self.apply_soft_delete()?;
        self.builder.count().await
    }

    pub async fn exists(mut self) -> DatabaseResult<bool> {
        self.apply_soft_delete()?;
        self.builder.exists().await
    }

    /// `SUM` of a column over this query's rows, honoring soft deletes.
    pub async fn sum(mut self, column: impl AsRef<str>) -> DatabaseResult<Option<f64>> {
        self.apply_soft_delete()?;
        self.builder.sum(column).await
    }

    pub async fn average(mut self, column: impl AsRef<str>) -> DatabaseResult<Option<f64>> {
        self.apply_soft_delete()?;
        self.builder.average(column).await
    }

    pub async fn min(mut self, column: impl AsRef<str>) -> DatabaseResult<Option<f64>> {
        self.apply_soft_delete()?;
        self.builder.min(column).await
    }

    pub async fn max(mut self, column: impl AsRef<str>) -> DatabaseResult<Option<f64>> {
        self.apply_soft_delete()?;
        self.builder.max(column).await
    }

    /// Converts this filtered model query into one bulk `UPDATE` statement.
    /// It does not hydrate models, update automatic timestamps, or run
    /// `ModelHooks`. Call `.set(...)` and then `.execute().await`.
    pub fn bulk_update(mut self) -> DatabaseResult<crate::UpdateBuilder<E>> {
        self.apply_soft_delete()?;
        Ok(self.builder.into_update())
    }

    /// Converts this filtered model query into one hard `DELETE` statement.
    /// It does not hydrate models or run `ModelHooks`, and bypasses soft-delete
    /// persistence. Use per-model `delete` for a soft delete.
    pub fn bulk_delete(mut self) -> DatabaseResult<crate::DeleteBuilder<E>> {
        self.apply_soft_delete()?;
        Ok(self.builder.into_delete())
    }
}

impl<M: Model> ModelQuery<M, ()> {
    /// A query with no executor yet. `Model::find()` returns one.
    pub(crate) fn detached() -> DatabaseResult<Self> {
        let query = Self::from_builder(QueryBuilder::table((), M::TABLE)?);
        if M::COLUMNS.is_empty() {
            Ok(query)
        } else {
            query.select(M::COLUMNS)
        }
    }

    /// Runs the query and returns every matching model.
    pub async fn all<C: Executor>(self, connection: C) -> DatabaseResult<Vec<M>> {
        self.with_executor(connection).get().await
    }

    /// Runs the query and returns the first matching model, if any.
    pub async fn one<C: Executor>(self, connection: C) -> DatabaseResult<Option<M>> {
        self.with_executor(connection).first().await
    }

    /// Like `one`, but a missing row is a `NotFound` error.
    pub async fn one_or_fail<C: Executor>(self, connection: C) -> DatabaseResult<M> {
        self.with_executor(connection).first_or_fail().await
    }

    pub async fn count<C: Executor>(self, connection: C) -> DatabaseResult<i64> {
        self.with_executor(connection).count().await
    }

    pub async fn exists<C: Executor>(self, connection: C) -> DatabaseResult<bool> {
        self.with_executor(connection).exists().await
    }

    /// Pages through the results `page_size` rows at a time, like SeaORM's
    /// `paginate`. Pages are numbered from 0.
    pub fn paginate<C: Executor>(self, connection: C, page_size: u64) -> Paginator<M, C> {
        Paginator {
            query: self.with_executor(connection),
            page_size: page_size.max(1),
            page: 0,
        }
    }
}

impl<M: Model> ModelQuery<M, Database> {
    /// Starts a query on the default connection's `M::TABLE`.
    pub fn new(database: &Database) -> DatabaseResult<Self> {
        Self::on(database.clone())
    }
}

impl<M: Model, E: Executor> ModelQuery<M, E> {
    /// Starts a query that runs on `executor`, for example an open
    /// transaction: `ModelQuery::<User, _>::on(&mut tx)`.
    pub fn on(executor: E) -> DatabaseResult<Self> {
        Ok(ModelQuery::<M, ()>::detached()?.with_executor(executor))
    }

    /// Fetches and hydrates rows, then runs the requested preloads on the
    /// same executor.
    async fn run(&mut self) -> DatabaseResult<Vec<M>> {
        self.apply_soft_delete()?;
        let mut models = self
            .builder
            .fetch()
            .await?
            .into_iter()
            .map(M::from_row)
            .collect::<DatabaseResult<Vec<_>>>()?;
        if !models.is_empty() {
            let executor: &mut dyn DynExecutor = self.builder.executor_mut();
            for relation in &self.preloads {
                relation.preload(&mut *executor, &mut models).await?;
            }
        }
        Ok(models)
    }

    pub async fn get(mut self) -> DatabaseResult<Vec<M>> {
        self.run().await
    }

    pub async fn first(mut self) -> DatabaseResult<Option<M>> {
        self.run_first().await
    }

    async fn run_first(&mut self) -> DatabaseResult<Option<M>> {
        self.builder.limit_one();
        Ok(self.run().await?.into_iter().next())
    }

    /// Returns the first row matching this query's conditions, or saves the
    /// model from `make` and returns that. The check and the insert are
    /// separate statements, so back this with a unique index when concurrent
    /// callers can race.
    ///
    /// ```ignore
    /// User::query()?.filter(UserColumn::Email.eq(&email))?
    ///     .first_or_create(|| User::new(&email)).await?
    /// ```
    pub async fn first_or_create(mut self, make: impl FnOnce() -> M) -> DatabaseResult<M> {
        if let Some(found) = self.run_first().await? {
            return Ok(found);
        }
        let mut model = make();
        model.save_on(self.builder.executor_mut()).await?;
        Ok(model)
    }

    /// Like `first_or_create`, but applies `update` to an existing row and
    /// saves it (only changed columns, when the model tracks `original`).
    pub async fn update_or_create(
        mut self,
        make: impl FnOnce() -> M,
        update: impl FnOnce(&mut M),
    ) -> DatabaseResult<M> {
        let mut model = match self.run_first().await? {
            Some(mut found) => {
                update(&mut found);
                found
            }
            None => make(),
        };
        model.save_on(self.builder.executor_mut()).await?;
        Ok(model)
    }

    /// Finds one model by primary key.
    pub async fn find<K>(self, key: K) -> DatabaseResult<Option<M>>
    where
        K: Into<QueryValue>,
    {
        self.where_eq(M::PRIMARY_KEY, key)?.first().await
    }

    pub async fn find_or_fail<K>(self, key: K) -> DatabaseResult<M>
    where
        K: Into<QueryValue>,
    {
        self.where_eq(M::PRIMARY_KEY, key)?.first_or_fail().await
    }

    pub async fn first_or_fail(self) -> DatabaseResult<M> {
        self.first()
            .await?
            .ok_or_else(|| DatabaseError::NotFound(M::TABLE.into()))
    }

    pub async fn paginate_page(mut self, request: PageRequest) -> DatabaseResult<Page<M>> {
        self.apply_soft_delete()?;
        let total = self.builder.count_rows().await?;
        let items = self
            .offset(request.offset())
            .limit(request.per_page)
            .get()
            .await?;
        Ok(Page {
            items,
            total,
            request,
        })
    }
}

/// Walks a query page by page. Created by `ModelQuery::paginate(&db, size)`.
pub struct Paginator<M, E> {
    query: ModelQuery<M, E>,
    page_size: u64,
    page: u64,
}

impl<M: Model, E: Executor> Paginator<M, E> {
    /// Rows of page `page`, numbered from 0.
    pub async fn fetch_page(&mut self, page: u64) -> DatabaseResult<Vec<M>> {
        self.query
            .builder
            .set_page(page.saturating_mul(self.page_size), self.page_size);
        self.query.run().await
    }

    /// Rows of the current page, then moves to the next one. Empty when the
    /// pages run out.
    pub async fn fetch_and_next(&mut self) -> DatabaseResult<Option<Vec<M>>> {
        let rows = self.fetch_page(self.page).await?;
        if rows.is_empty() {
            return Ok(None);
        }
        self.page += 1;
        Ok(Some(rows))
    }

    pub async fn num_items(&mut self) -> DatabaseResult<u64> {
        self.query.apply_soft_delete()?;
        Ok(self.query.builder.count_rows().await?.max(0) as u64)
    }

    pub async fn num_pages(&mut self) -> DatabaseResult<u64> {
        Ok(self.num_items().await?.div_ceil(self.page_size))
    }
}

impl<M, E> ModelQuery<M, E> {
    /// Keyset pagination on one column, like SeaORM's `cursor_by`. The cursor
    /// orders by `column`, so use a unique, indexed column (usually the
    /// primary key), and any `order_by` already on the query is replaced.
    ///
    /// ```ignore
    /// let page = User::find()?.cursor_by("id").after(last_seen).first(20).all(&db).await?;
    /// ```
    ///
    /// Unlike offset pagination, the cost of a page does not grow with its
    /// position, and rows added while paging do not shift later pages.
    pub fn cursor_by(self, column: impl AsRef<str>) -> Cursor<M, E> {
        self.cursor_by_columns([column])
    }

    /// Keyset pagination on several columns taken together, such as
    /// `["created_at", "id"]`, for orderings where the first column repeats.
    /// Give one value per column to `after_values` or `before_values`. All
    /// columns sort the same direction and must not be `NULL`.
    pub fn cursor_by_columns<I, S>(self, columns: I) -> Cursor<M, E>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Cursor {
            query: self,
            columns: columns
                .into_iter()
                .map(|column| column.as_ref().to_owned())
                .collect(),
            after: None,
            before: None,
            take: Take::All,
        }
    }
}

#[derive(Clone, Copy)]
enum Take {
    All,
    First(u64),
    Last(u64),
}

/// A keyset-paginated query. Created by `ModelQuery::cursor_by`.
pub struct Cursor<M, E> {
    query: ModelQuery<M, E>,
    columns: Vec<String>,
    after: Option<Vec<QueryValue>>,
    before: Option<Vec<QueryValue>>,
    take: Take,
}

/// `(a, b) > (x, y)` as `a > x OR (a = x AND b > y)`, which every database
/// understands, unlike tuple comparison.
fn beyond(columns: &[String], values: &[QueryValue], comparison: Comparison) -> Cond {
    let mut any = Cond::any();
    for index in 0..columns.len() {
        let mut all = Cond::all();
        for before in 0..index {
            all = all.add(Cond::compare(
                &columns[before],
                Comparison::Eq,
                values[before].clone(),
            ));
        }
        all = all.add(Cond::compare(
            &columns[index],
            comparison,
            values[index].clone(),
        ));
        any = any.add(all);
    }
    any
}

impl<M, E> Cursor<M, E> {
    /// Rows whose cursor column is greater than `value` (single-column
    /// cursors).
    pub fn after(self, value: impl Into<QueryValue>) -> Self {
        self.after_values([value.into()])
    }

    /// Rows whose cursor column is less than `value` (single-column cursors).
    pub fn before(self, value: impl Into<QueryValue>) -> Self {
        self.before_values([value.into()])
    }

    /// Rows after these values, one per cursor column, in column order.
    pub fn after_values<I, T>(mut self, values: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<QueryValue>,
    {
        self.after = Some(values.into_iter().map(Into::into).collect());
        self
    }

    /// Rows before these values, one per cursor column, in column order.
    pub fn before_values<I, T>(mut self, values: I) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<QueryValue>,
    {
        self.before = Some(values.into_iter().map(Into::into).collect());
        self
    }

    /// The first `count` rows in ascending order.
    pub fn first(mut self, count: u64) -> Self {
        self.take = Take::First(count);
        self
    }

    /// The last `count` rows. They come back in ascending order.
    pub fn last(mut self, count: u64) -> Self {
        self.take = Take::Last(count);
        self
    }

    /// Adds the cursor conditions, ordering, and limit. Returns whether the
    /// rows must be reversed after fetching.
    fn prepare(mut self) -> DatabaseResult<(ModelQuery<M, E>, bool)> {
        if self.columns.is_empty() {
            return Err(DatabaseError::Configuration(
                "a cursor needs at least one column".into(),
            ));
        }
        for (name, bound) in [("after", &self.after), ("before", &self.before)] {
            if bound
                .as_ref()
                .is_some_and(|values| values.len() != self.columns.len())
            {
                return Err(DatabaseError::Configuration(format!(
                    "cursor `{name}` needs one value for each of its {} columns",
                    self.columns.len()
                )));
            }
        }
        if let Some(values) = self.after.take() {
            let condition = beyond(&self.columns, &values, Comparison::GreaterThan);
            self.query = self.query.filter(condition)?;
        }
        if let Some(values) = self.before.take() {
            let condition = beyond(&self.columns, &values, Comparison::LessThan);
            self.query = self.query.filter(condition)?;
        }
        self.query.builder.clear_order();
        let reverse = matches!(self.take, Take::Last(_));
        let order = if reverse { Order::Desc } else { Order::Asc };
        let mut query = self.query;
        for column in &self.columns {
            query = query.order_by(column, order)?;
        }
        match self.take {
            Take::First(count) | Take::Last(count) => query = query.limit(count),
            Take::All => {}
        }
        Ok((query, reverse))
    }
}

impl<M: Model> Cursor<M, ()> {
    pub async fn all<C: Executor>(self, connection: C) -> DatabaseResult<Vec<M>> {
        let (query, reverse) = self.prepare()?;
        let mut rows = query.with_executor(connection).get().await?;
        if reverse {
            rows.reverse();
        }
        Ok(rows)
    }
}

impl<M: Model, E: Executor> Cursor<M, E> {
    pub async fn get(self) -> DatabaseResult<Vec<M>> {
        let (query, reverse) = self.prepare()?;
        let mut rows = query.get().await?;
        if reverse {
            rows.reverse();
        }
        Ok(rows)
    }
}

impl<M: Model, E> ModelQuery<M, E> {
    /// Left-joins another model and returns both from one query, like SeaORM's
    /// `find_also_related`:
    ///
    /// ```ignore
    /// let rows: Vec<(User, Option<Post>)> = User::find()?
    ///     .also_related::<Post>("id", "user_id")?   // users.id = posts.user_id
    ///     .all(&db).await?;
    /// ```
    ///
    /// The result has one row per match, so a user with two posts appears
    /// twice, and a user with none appears once with `None`. Use `preload` to
    /// load children without repeating the parent. Conditions and ordering on
    /// the query apply to `M`'s table. The related model's own `soft_delete`
    /// column is not filtered.
    pub fn also_related<R: Model>(
        self,
        local_column: impl AsRef<str>,
        related_column: impl AsRef<str>,
    ) -> DatabaseResult<JoinedQuery<M, R, E>> {
        // Both models' columns share names such as `id`, so each is selected
        // under a prefix and read back through a prefixed view of the row.
        let mut query = self.select(Vec::<&str>::new())?;
        for column in M::COLUMNS {
            query = query.select_as(column, format!("{BASE_PREFIX}{column}"))?;
        }
        for column in R::COLUMNS {
            query = query.select_join_as(R::TABLE, column, format!("{RELATED_PREFIX}{column}"))?;
        }
        let query = query.left_join(R::TABLE, local_column, related_column)?;
        Ok(JoinedQuery {
            query,
            related: PhantomData,
        })
    }
}

const BASE_PREFIX: &str = "t0_";
const RELATED_PREFIX: &str = "t1_";

/// A query that returns a model together with a left-joined related model.
/// Created by `ModelQuery::also_related`.
pub struct JoinedQuery<M, R, E> {
    query: ModelQuery<M, E>,
    related: PhantomData<fn() -> R>,
}

impl<M, R, E> Conditions for JoinedQuery<M, R, E> {
    fn clause_mut(&mut self) -> &mut WhereClause {
        self.query.clause_mut()
    }
}

impl<M, R, E> QueryChain for JoinedQuery<M, R, E> {
    type Executor = E;

    fn builder_mut(&mut self) -> &mut QueryBuilder<E> {
        self.query.builder_mut()
    }
}

impl<M, R, E> JoinedQuery<M, R, E> {
    pub fn preload(mut self, relation: impl Preload<M> + 'static) -> Self {
        self.query = self.query.preload(relation);
        self
    }
}

impl<M: Model, R: Model> JoinedQuery<M, R, ()> {
    pub async fn all<C: Executor>(self, connection: C) -> DatabaseResult<Vec<(M, Option<R>)>> {
        JoinedQuery {
            query: self.query.with_executor(connection),
            related: PhantomData::<fn() -> R>,
        }
        .get()
        .await
    }

    pub async fn one<C: Executor>(self, connection: C) -> DatabaseResult<Option<(M, Option<R>)>> {
        JoinedQuery {
            query: self.query.with_executor(connection),
            related: PhantomData::<fn() -> R>,
        }
        .first()
        .await
    }
}

impl<M: Model, R: Model, E: Executor> JoinedQuery<M, R, E> {
    async fn run(&mut self) -> DatabaseResult<Vec<(M, Option<R>)>> {
        self.query.apply_soft_delete()?;
        let rows = self.query.builder.fetch().await?;
        let mut models = Vec::with_capacity(rows.len());
        let mut related = Vec::with_capacity(rows.len());
        for row in &rows {
            models.push(M::from_row(row.with_prefix(BASE_PREFIX))?);
            // A left join with no match leaves every related column NULL.
            let missing = row.is_null(format!("{RELATED_PREFIX}{}", R::PRIMARY_KEY))?;
            related.push(if missing {
                None
            } else {
                Some(R::from_row(row.with_prefix(RELATED_PREFIX))?)
            });
        }
        if !models.is_empty() {
            let executor: &mut dyn DynExecutor = self.query.builder.executor_mut();
            for relation in &self.query.preloads {
                relation.preload(&mut *executor, &mut models).await?;
            }
        }
        Ok(models.into_iter().zip(related).collect())
    }

    pub async fn get(mut self) -> DatabaseResult<Vec<(M, Option<R>)>> {
        self.run().await
    }

    pub async fn first(mut self) -> DatabaseResult<Option<(M, Option<R>)>> {
        self.query.builder.limit_one();
        Ok(self.run().await?.into_iter().next())
    }
}
