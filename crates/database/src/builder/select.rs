use sea_query::{Alias, Expr, Func, Order as SeaOrder, Query, SelectStatement, Value};
use sqlx::Row;

use crate::error::Result;

use super::{
    DeleteBuilder, Executor, Identifier, UpdateBuilder,
    conditions::{Boolean, Comparison, Conditions, Predicate, Subquery, WhereClause},
    dialect::render,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    Asc,
    Desc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Join {
    Inner,
    Left,
    Right,
    FullOuter,
    Cross,
}

/// Row lock requested with `lock_for_update` or `lock_for_share`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lock {
    Update,
    Share,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LockBehavior {
    SkipLocked,
    NoWait,
}

impl Lock {
    /// SQLite has no row locks, so the clause is left out there.
    fn is_supported(self, driver: crate::DatabaseDriver) -> bool {
        driver != crate::DatabaseDriver::Sqlite
    }

    fn sql(self, driver: crate::DatabaseDriver) -> &'static str {
        use crate::DatabaseDriver::{Mariadb, Mysql, Postgres, Sqlite};
        match (self, driver) {
            (_, Sqlite) => "",
            (Self::Update, _) => " FOR UPDATE",
            (Self::Share, Postgres | Mysql) => " FOR SHARE",
            // MariaDB has no `FOR SHARE`.
            (Self::Share, Mariadb) => " LOCK IN SHARE MODE",
        }
    }
}

impl LockBehavior {
    fn sql(self) -> &'static str {
        match self {
            Self::SkipLocked => " SKIP LOCKED",
            Self::NoWait => " NOWAIT",
        }
    }
}

/// What an `ORDER BY` item sorts by.
#[derive(Clone, Debug)]
enum OrderTerm {
    Column(Identifier),
    /// A fixed SQL expression written in the source code.
    Raw(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Projection {
    /// The columns the caller selected.
    Selected,
    /// A constant, for counting the rows of a grouped query.
    One,
}

#[derive(Clone)]
struct JoinClause {
    kind: Join,
    table: Identifier,
    left: Identifier,
    right: Identifier,
}

/// Fluent `SELECT`. `E` is where it runs: a `Database` by default, or a
/// transaction when created by `DatabaseTransaction::table`.
#[derive(Clone)]
pub struct QueryBuilder<E = crate::Database> {
    executor: E,
    table: Identifier,
    select: Vec<Identifier>,
    projections: Vec<(Identifier, Identifier, Identifier)>,
    aggregates: Vec<(Aggregate, Identifier, Identifier)>,
    clause: WhereClause,
    joins: Vec<JoinClause>,
    group_by: Vec<Identifier>,
    having: WhereClause,
    order: Vec<(OrderTerm, Order)>,
    source: Option<Subquery>,
    raw_selects: Vec<(&'static str, Identifier)>,
    limit: Option<u64>,
    offset: Option<u64>,
    distinct: bool,
    lock: Option<Lock>,
    lock_behavior: Option<LockBehavior>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aggregate {
    Count,
    Sum,
    Average,
    Minimum,
    Maximum,
}

impl<E> Conditions for QueryBuilder<E> {
    fn clause_mut(&mut self) -> &mut WhereClause {
        &mut self.clause
    }
}

impl<E> QueryBuilder<E> {
    /// Reuses this query's table and predicates for a bulk update. Projection,
    /// joins, grouping, ordering, and pagination are intentionally discarded.
    pub(crate) fn into_update(self) -> UpdateBuilder<E> {
        UpdateBuilder::from_select(self.executor, self.table, self.clause)
    }

    /// Reuses this query's table and predicates for a bulk delete. Projection,
    /// joins, grouping, ordering, and pagination are intentionally discarded.
    pub(crate) fn into_delete(self) -> DeleteBuilder<E> {
        DeleteBuilder::from_select(self.executor, self.table, self.clause)
    }
}

/// Chainable projection, join, grouping, ordering, and pagination methods.
///
/// Implemented by `QueryBuilder` and by typed `ModelQuery`, which forwards to
/// the builder it wraps. Implementors only expose the builder; every method
/// is defined here once. Filtering comes from the [`Conditions`] supertrait.
pub trait QueryChain: Conditions {
    /// The executor of the wrapped `QueryBuilder`.
    #[doc(hidden)]
    type Executor;

    #[doc(hidden)]
    fn builder_mut(&mut self) -> &mut QueryBuilder<Self::Executor>;

    fn select<I, S>(mut self, columns: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.builder_mut().select = identifiers(columns)?;
        Ok(self)
    }

    fn add_select<I, S>(mut self, columns: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let columns = identifiers(columns)?;
        self.builder_mut().select.extend(columns);
        Ok(self)
    }

    /// Selects a base-table column under a safe result alias.
    fn select_as(mut self, column: impl AsRef<str>, alias: impl AsRef<str>) -> Result<Self> {
        let builder = self.builder_mut();
        let table = builder.table.clone();
        builder
            .projections
            .push((table, Identifier::new(column)?, Identifier::new(alias)?));
        Ok(self)
    }

    /// Selects a joined-table column under a safe result alias.
    fn select_join_as(
        mut self,
        table: impl AsRef<str>,
        column: impl AsRef<str>,
        alias: impl AsRef<str>,
    ) -> Result<Self> {
        self.builder_mut().projections.push((
            Identifier::new(table)?,
            Identifier::new(column)?,
            Identifier::new(alias)?,
        ));
        Ok(self)
    }

    /// Adds a portable aggregate column with a validated result alias.
    fn aggregate_as(
        mut self,
        aggregate: Aggregate,
        column: impl AsRef<str>,
        alias: impl AsRef<str>,
    ) -> Result<Self> {
        self.builder_mut().aggregates.push((
            aggregate,
            Identifier::new(column)?,
            Identifier::new(alias)?,
        ));
        Ok(self)
    }

    fn count_as(self, column: impl AsRef<str>, alias: impl AsRef<str>) -> Result<Self> {
        self.aggregate_as(Aggregate::Count, column, alias)
    }

    fn sum_as(self, column: impl AsRef<str>, alias: impl AsRef<str>) -> Result<Self> {
        self.aggregate_as(Aggregate::Sum, column, alias)
    }

    fn average_as(self, column: impl AsRef<str>, alias: impl AsRef<str>) -> Result<Self> {
        self.aggregate_as(Aggregate::Average, column, alias)
    }

    fn min_as(self, column: impl AsRef<str>, alias: impl AsRef<str>) -> Result<Self> {
        self.aggregate_as(Aggregate::Minimum, column, alias)
    }

    fn max_as(self, column: impl AsRef<str>, alias: impl AsRef<str>) -> Result<Self> {
        self.aggregate_as(Aggregate::Maximum, column, alias)
    }

    fn distinct(mut self) -> Self {
        self.builder_mut().distinct = true;
        self
    }

    fn inner_join(
        self,
        table: impl AsRef<str>,
        base_column: impl AsRef<str>,
        joined_column: impl AsRef<str>,
    ) -> Result<Self> {
        self.join(Join::Inner, table, base_column, joined_column)
    }

    fn left_join(
        self,
        table: impl AsRef<str>,
        base_column: impl AsRef<str>,
        joined_column: impl AsRef<str>,
    ) -> Result<Self> {
        self.join(Join::Left, table, base_column, joined_column)
    }

    fn right_join(
        self,
        table: impl AsRef<str>,
        base_column: impl AsRef<str>,
        joined_column: impl AsRef<str>,
    ) -> Result<Self> {
        self.join(Join::Right, table, base_column, joined_column)
    }

    fn full_outer_join(
        self,
        table: impl AsRef<str>,
        base_column: impl AsRef<str>,
        joined_column: impl AsRef<str>,
    ) -> Result<Self> {
        self.join(Join::FullOuter, table, base_column, joined_column)
    }

    fn join(
        mut self,
        kind: Join,
        table: impl AsRef<str>,
        base_column: impl AsRef<str>,
        joined_column: impl AsRef<str>,
    ) -> Result<Self> {
        self.builder_mut().joins.push(JoinClause {
            kind,
            table: Identifier::new(table)?,
            left: Identifier::new(base_column)?,
            right: Identifier::new(joined_column)?,
        });
        Ok(self)
    }

    fn group_by<I, S>(mut self, columns: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.builder_mut().group_by = identifiers(columns)?;
        Ok(self)
    }

    fn having_compare<T>(
        mut self,
        column: impl AsRef<str>,
        comparison: Comparison,
        value: T,
    ) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.builder_mut().having.push(
            Boolean::And,
            Predicate::Comparison(Identifier::new(column)?, comparison, value.into()),
        );
        Ok(self)
    }

    fn or_having_compare<T>(
        mut self,
        column: impl AsRef<str>,
        comparison: Comparison,
        value: T,
    ) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.builder_mut().having.push(
            Boolean::Or,
            Predicate::Comparison(Identifier::new(column)?, comparison, value.into()),
        );
        Ok(self)
    }

    fn order_by(mut self, column: impl AsRef<str>, order: Order) -> Result<Self> {
        self.builder_mut()
            .order
            .push((OrderTerm::Column(Identifier::new(column)?), order));
        Ok(self)
    }

    /// Adds a SQL expression to the select list under a safe alias, for
    /// things the builder has no method for, such as `COALESCE(nickname, name)`.
    /// The expression must be a string literal in your source: a `&'static str`
    /// cannot be assembled from request data at run time, which keeps user
    /// input out of the SQL text. It takes no bound values; qualify columns
    /// with the table name when the query has joins.
    fn select_raw(mut self, sql: &'static str, alias: impl AsRef<str>) -> Result<Self> {
        self.builder_mut()
            .raw_selects
            .push((sql, Identifier::new(alias)?));
        Ok(self)
    }

    /// Orders by a fixed SQL expression, such as `LOWER(name)`. The same
    /// `&'static str` rule as `select_raw` applies.
    fn order_by_raw(mut self, sql: &'static str, order: Order) -> Self {
        self.builder_mut().order.push((OrderTerm::Raw(sql), order));
        self
    }

    fn order_by_desc(self, column: impl AsRef<str>) -> Result<Self> {
        self.order_by(column, Order::Desc)
    }

    fn order_by_asc(self, column: impl AsRef<str>) -> Result<Self> {
        self.order_by(column, Order::Asc)
    }

    /// `SELECT ... FOR UPDATE`: locks the selected rows until the transaction
    /// ends, so a read-then-write cannot race with another writer. Use it
    /// inside a transaction.
    ///
    /// PostgreSQL and MySQL/MariaDB lock rows. SQLite has no row locks and
    /// ignores this; it serializes writers per database file instead.
    fn lock_for_update(mut self) -> Self {
        self.builder_mut().lock = Some(Lock::Update);
        self
    }

    /// `FOR SHARE` (`LOCK IN SHARE MODE` on MariaDB): other transactions can
    /// read the rows but not change them. Ignored on SQLite.
    fn lock_for_share(mut self) -> Self {
        self.builder_mut().lock = Some(Lock::Share);
        self
    }

    /// With a lock, skips rows another transaction holds instead of waiting,
    /// which suits work queues. Not supported by MariaDB before 10.6.
    fn skip_locked(mut self) -> Self {
        self.builder_mut().lock_behavior = Some(LockBehavior::SkipLocked);
        self
    }

    /// With a lock, fails at once when a row is held instead of waiting.
    fn no_wait(mut self) -> Self {
        self.builder_mut().lock_behavior = Some(LockBehavior::NoWait);
        self
    }

    fn limit(mut self, value: u64) -> Self {
        self.builder_mut().limit = Some(value);
        self
    }

    fn offset(mut self, value: u64) -> Self {
        self.builder_mut().offset = Some(value);
        self
    }
}

impl<E> QueryChain for QueryBuilder<E> {
    type Executor = E;

    fn builder_mut(&mut self) -> &mut QueryBuilder<E> {
        self
    }
}

fn identifiers<I, S>(columns: I) -> Result<Vec<Identifier>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    columns.into_iter().map(Identifier::new).collect()
}

impl<E> QueryBuilder<E> {
    pub(crate) fn table(executor: E, table: &str) -> Result<Self> {
        Ok(Self {
            executor,
            table: Identifier::new(table)?,
            select: Vec::new(),
            projections: Vec::new(),
            aggregates: Vec::new(),
            clause: WhereClause::default(),
            joins: Vec::new(),
            group_by: Vec::new(),
            having: WhereClause::default(),
            order: Vec::new(),
            source: None,
            raw_selects: Vec::new(),
            limit: None,
            offset: None,
            distinct: false,
            lock: None,
            lock_behavior: None,
        })
    }

    /// Moves this query onto another executor.
    pub(crate) fn with_executor<X>(self, executor: X) -> QueryBuilder<X> {
        QueryBuilder {
            executor,
            table: self.table,
            select: self.select,
            projections: self.projections,
            aggregates: self.aggregates,
            clause: self.clause,
            joins: self.joins,
            group_by: self.group_by,
            having: self.having,
            order: self.order,
            source: self.source,
            raw_selects: self.raw_selects,
            limit: self.limit,
            offset: self.offset,
            distinct: self.distinct,
            lock: self.lock,
            lock_behavior: self.lock_behavior,
        }
    }

    /// Runs this query inside an open transaction. The parameter is a
    /// concrete `&mut DatabaseTransaction`, so the same `trx` can be passed
    /// to many queries in turn without moving it.
    pub fn using<'transaction, 'database>(
        self,
        transaction: &'transaction mut crate::DatabaseTransaction<'database>,
    ) -> QueryBuilder<&'transaction mut crate::DatabaseTransaction<'database>> {
        self.with_executor(transaction)
    }

    pub(crate) fn set_page(&mut self, offset: u64, limit: u64) {
        self.offset = Some(offset);
        self.limit = Some(limit);
    }

    pub(crate) fn with_source(mut self, source: Subquery) -> Self {
        self.source = Some(source);
        self
    }

    pub(crate) fn clear_order(&mut self) {
        self.order.clear();
    }

    pub(crate) fn limit_one(&mut self) {
        self.limit = Some(1);
    }

    pub(crate) fn executor_mut(&mut self) -> &mut E {
        &mut self.executor
    }
}

impl<E> QueryBuilder<E> {
    fn statement(&self) -> SelectStatement {
        self.build(Projection::Selected)
    }

    fn build(&self, projection: Projection) -> SelectStatement {
        let table = Alias::new(self.table.as_str());
        let mut query = Query::select();
        if projection == Projection::One {
            query.expr(Expr::cust("1"));
        } else if self.select.is_empty()
            && self.projections.is_empty()
            && self.aggregates.is_empty()
            && self.raw_selects.is_empty()
        {
            query.expr(Expr::cust("*"));
        } else {
            for column in &self.select {
                query.column((table.clone(), Alias::new(column.as_str())));
            }
            for (projection_table, column, alias) in &self.projections {
                query.expr_as(
                    Expr::col((
                        Alias::new(projection_table.as_str()),
                        Alias::new(column.as_str()),
                    )),
                    Alias::new(alias.as_str()),
                );
            }
            for (sql, alias) in &self.raw_selects {
                query.expr_as(Expr::cust(*sql), Alias::new(alias.as_str()));
            }
            for (aggregate, column, alias) in &self.aggregates {
                let column = Expr::col((table.clone(), Alias::new(column.as_str())));
                let expression = match aggregate {
                    Aggregate::Count => column.count(),
                    Aggregate::Sum => column.sum(),
                    Aggregate::Average => Func::avg(column).into(),
                    Aggregate::Minimum => column.min(),
                    Aggregate::Maximum => column.max(),
                };
                query.expr_as(expression, Alias::new(alias.as_str()));
            }
        }
        if self.distinct {
            query.distinct();
        }
        self.apply_from(&mut query, &table);
        self.apply_joins(&mut query, &table);
        self.clause.apply(&mut query, &table);
        if projection == Projection::Selected {
            for (term, order) in &self.order {
                let direction = match order {
                    Order::Asc => SeaOrder::Asc,
                    Order::Desc => SeaOrder::Desc,
                };
                match term {
                    OrderTerm::Column(column) => {
                        query.order_by((table.clone(), Alias::new(column.as_str())), direction);
                    }
                    OrderTerm::Raw(sql) => {
                        query.order_by_expr(Expr::cust(*sql), direction);
                    }
                }
            }
        }
        for column in &self.group_by {
            query.group_by_col((table.clone(), Alias::new(column.as_str())));
        }
        if let Some(expression) = self.having.chain(&table) {
            query.and_having(expression);
        }
        query.to_owned()
    }

    /// This query as a subquery for `where_in_subquery` or `where_exists`.
    /// Its conditions, joins, and bound values travel with it.
    pub fn subquery(&self) -> Subquery {
        Subquery {
            statement: self.statement(),
            values: self.bound_values().into_iter().cloned().collect(),
        }
    }
}

impl<E: Executor> QueryBuilder<E> {
    fn compiled(&self) -> String {
        let driver = self.executor.driver();
        let mut sql = render(driver, &self.statement());
        // Pagination amounts are unsigned integers owned by the builder, not
        // caller-provided SQL. Rendering them here avoids a second bind-value
        // conversion path while values in predicates remain SQLx binds.
        if let Some(limit) = self.limit {
            sql.push_str(&format!(" LIMIT {limit}"));
        }
        if let Some(offset) = self.offset {
            sql.push_str(&format!(" OFFSET {offset}"));
        }
        // The lock clause comes after LIMIT and OFFSET, so SeaQuery cannot
        // place it. These are fixed keywords, never user text.
        if let Some(lock) = self.lock {
            sql.push_str(lock.sql(driver));
            if let Some(behavior) = self.lock_behavior.filter(|_| lock.is_supported(driver)) {
                sql.push_str(behavior.sql());
            }
        }
        sql
    }

    /// Compiles for the pool's database dialect without exposing bound values.
    /// Use `bind_count` in tests when a query contains sensitive values.
    pub fn to_sql(&self) -> String {
        self.compiled()
    }

    pub fn bind_count(&self) -> usize {
        self.bound_values().len()
    }

    pub async fn get(mut self) -> Result<Vec<QueryResult>> {
        self.fetch().await
    }

    /// Runs the query without consuming the builder, so the caller can keep
    /// using its executor afterwards.
    pub(crate) async fn fetch(&mut self) -> Result<Vec<QueryResult>> {
        let sql = self.compiled();
        let values = self.bound_values().into_iter().cloned().collect::<Vec<_>>();
        self.executor.fetch_statement(&sql, &values).await
    }

    pub async fn first(mut self) -> Result<Option<QueryResult>> {
        self.limit = Some(1);
        Ok(self.get().await?.into_iter().next())
    }

    pub async fn exists(self) -> Result<bool> {
        Ok(self.first().await?.is_some())
    }

    pub async fn count(mut self) -> Result<i64> {
        self.count_rows().await
    }

    /// `SUM` of `column` over the matching rows as a float, or `None` when no
    /// row matches. Ordering, paging, and projections are ignored.
    pub async fn sum(self, column: impl AsRef<str>) -> Result<Option<f64>> {
        self.scalar(Aggregate::Sum, column).await
    }

    pub async fn average(self, column: impl AsRef<str>) -> Result<Option<f64>> {
        self.scalar(Aggregate::Average, column).await
    }

    pub async fn min(self, column: impl AsRef<str>) -> Result<Option<f64>> {
        self.scalar(Aggregate::Minimum, column).await
    }

    pub async fn max(self, column: impl AsRef<str>) -> Result<Option<f64>> {
        self.scalar(Aggregate::Maximum, column).await
    }

    async fn scalar(self, aggregate: Aggregate, column: impl AsRef<str>) -> Result<Option<f64>> {
        let driver = self.executor.driver();
        let column = Identifier::new(column)?;
        let table = Alias::new(self.table.as_str());
        let column = Expr::col((table.clone(), Alias::new(column.as_str())));
        let expression = match aggregate {
            Aggregate::Count => column.count(),
            Aggregate::Sum => column.sum(),
            Aggregate::Average => Func::avg(column).into(),
            Aggregate::Minimum => column.min(),
            Aggregate::Maximum => column.max(),
        };
        // `SUM` and `AVG` are `NUMERIC` on PostgreSQL, which SQLx `Any` cannot
        // decode, so every backend returns a double.
        let float = match driver {
            crate::DatabaseDriver::Postgres => "DOUBLE PRECISION",
            crate::DatabaseDriver::Sqlite => "REAL",
            _ => "DOUBLE",
        };
        let mut query = Query::select();
        query.expr_as(expression.cast_as(Alias::new(float)), Alias::new("value"));
        self.apply_from(&mut query, &table);
        self.apply_joins(&mut query, &table);
        self.clause.apply(&mut query, &table);
        let sql = render(driver, &query);
        let values = self.bound_values().into_iter().cloned().collect::<Vec<_>>();
        let mut executor = self.executor;
        let rows = executor.fetch_statement(&sql, &values).await?;
        match rows.first() {
            Some(row) => Ok(row.try_get::<Option<f64>, _>("value")?),
            None => Ok(None),
        }
    }

    /// Counts matching rows without consuming the builder, so a caller can
    /// count and then fetch a page on an executor that cannot be cloned.
    pub(crate) async fn count_rows(&mut self) -> Result<i64> {
        let sql = render(self.executor.driver(), &self.count_statement());
        let values = self.bound_values().into_iter().cloned().collect::<Vec<_>>();
        let rows = self.executor.fetch_statement(&sql, &values).await?;
        Ok(rows
            .first()
            .ok_or_else(|| crate::DatabaseError::NotFound(self.table.as_str().into()))?
            .try_get("count")?)
    }
}

impl<E> QueryBuilder<E> {
    /// Counts the rows this query returns, ignoring ordering and paging.
    /// Joins and conditions count in place. `DISTINCT`, `GROUP BY`, `HAVING`,
    /// and aggregates change what a row is, so those count the rows of the
    /// query itself through a subquery.
    fn count_statement(&self) -> SelectStatement {
        let wrapped = self.distinct
            || !self.group_by.is_empty()
            || !self.having.is_empty()
            || !self.aggregates.is_empty();
        let mut count = Query::select();
        if wrapped {
            // Only `DISTINCT` needs the real columns; otherwise a constant
            // avoids duplicate column names from joined tables.
            let inner = if self.distinct {
                self.build(Projection::Selected)
            } else {
                self.build(Projection::One)
            };
            count
                .expr_as(Expr::cust("COUNT(*)"), Alias::new("count"))
                .from_subquery(self.without_order(inner), Alias::new("nakara_count"));
        } else {
            let table = Alias::new(self.table.as_str());
            count.expr_as(Expr::cust("COUNT(*)"), Alias::new("count"));
            self.apply_from(&mut count, &table);
            self.apply_joins(&mut count, &table);
            self.clause.apply(&mut count, &table);
        }
        count
    }

    /// `FROM table`, or `FROM (subquery) AS alias` for a derived table.
    fn apply_from(&self, query: &mut SelectStatement, table: &Alias) {
        match &self.source {
            Some(source) => query.from_subquery(source.statement.clone(), table.clone()),
            None => query.from(table.clone()),
        };
    }

    /// Bound values in the order their placeholders appear: the derived
    /// table, then `WHERE`, then `HAVING`.
    fn bound_values(&self) -> Vec<&QueryValue> {
        self.source
            .iter()
            .flat_map(|source| source.values.iter())
            .chain(self.clause.values())
            .chain(self.having.values())
            .collect()
    }

    fn apply_joins(&self, query: &mut SelectStatement, table: &Alias) {
        for join in &self.joins {
            let joined = Alias::new(join.table.as_str());
            let condition = Expr::col((table.clone(), Alias::new(join.left.as_str())))
                .equals((joined.clone(), Alias::new(join.right.as_str())));
            match join.kind {
                Join::Inner => query.inner_join(joined, condition),
                Join::Left => query.left_join(joined, condition),
                Join::Right => query.right_join(joined, condition),
                Join::FullOuter => query.full_outer_join(joined, condition),
                Join::Cross => query.cross_join(joined, condition),
            };
        }
    }

    fn without_order(&self, mut statement: SelectStatement) -> SelectStatement {
        statement.clear_order_by();
        statement
    }
}

/// A portable bind value supported by the driver-neutral SQLx executor.
/// More database-specific types will be added with typed pool execution.
#[derive(Clone, Debug, PartialEq)]
pub enum QueryValue {
    Null,
    Bool(bool),
    Integer(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
    Json(serde_json::Value),
    Uuid(uuid::Uuid),
    Ulid(ulid::Ulid),
    DateTime(chrono::DateTime<chrono::Utc>),
    NaiveDateTime(chrono::NaiveDateTime),
}

impl QueryValue {
    pub(crate) fn sea_value(&self) -> Value {
        match self {
            Self::Null => Value::String(None),
            Self::Bool(value) => (*value).into(),
            Self::Integer(value) => (*value).into(),
            Self::Float(value) => (*value).into(),
            Self::Text(value) => value.clone().into(),
            Self::Bytes(value) => value.clone().into(),
            Self::Json(value) => value.to_string().into(),
            Self::Uuid(value) => value.to_string().into(),
            Self::Ulid(value) => value.to_string().into(),
            Self::DateTime(value) => value.to_rfc3339().into(),
            Self::NaiveDateTime(value) => value.format("%Y-%m-%dT%H:%M:%S%.f").to_string().into(),
        }
    }

    /// An SQL operand: `NULL` is written into the statement as a literal,
    /// because NULL is never bound (a placeholder with no bind would shift
    /// every later parameter).
    pub(crate) fn sea_operand(&self) -> sea_query::SimpleExpr {
        if self.is_null() {
            Expr::cust("NULL")
        } else {
            Expr::val(self.sea_value()).into()
        }
    }

    /// The text of a `LIKE` pattern as a SeaQuery value.
    pub(crate) fn sea_text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            other => format!("{other:?}"),
        }
    }

    pub(crate) fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    pub(crate) fn bind<'q>(
        &self,
        query: sqlx::query::Query<'q, sqlx::Any, sqlx::any::AnyArguments<'q>>,
    ) -> sqlx::query::Query<'q, sqlx::Any, sqlx::any::AnyArguments<'q>> {
        match self {
            Self::Null => unreachable!("NULL is emitted into SQL and never bound"),
            Self::Bool(value) => query.bind(*value),
            Self::Integer(value) => query.bind(*value),
            Self::Float(value) => query.bind(*value),
            Self::Text(value) => query.bind(value.clone()),
            Self::Bytes(value) => query.bind(value.clone()),
            Self::Json(value) => query.bind(value.to_string()),
            Self::Uuid(value) => query.bind(value.to_string()),
            Self::Ulid(value) => query.bind(value.to_string()),
            Self::DateTime(value) => query.bind(value.to_rfc3339()),
            Self::NaiveDateTime(value) => {
                query.bind(value.format("%Y-%m-%dT%H:%M:%S%.f").to_string())
            }
        }
    }
}

impl From<String> for QueryValue {
    fn from(value: String) -> Self {
        Self::Text(value)
    }
}

impl<T> From<Option<T>> for QueryValue
where
    T: Into<QueryValue>,
{
    fn from(value: Option<T>) -> Self {
        value.map(Into::into).unwrap_or(Self::Null)
    }
}

impl From<&str> for QueryValue {
    fn from(value: &str) -> Self {
        Self::Text(value.into())
    }
}

impl From<bool> for QueryValue {
    fn from(value: bool) -> Self {
        Self::Bool(value)
    }
}

impl From<i64> for QueryValue {
    fn from(value: i64) -> Self {
        Self::Integer(value)
    }
}

impl From<i32> for QueryValue {
    fn from(value: i32) -> Self {
        Self::Integer(value.into())
    }
}

impl From<u32> for QueryValue {
    fn from(value: u32) -> Self {
        Self::Integer(value.into())
    }
}

impl From<f64> for QueryValue {
    fn from(value: f64) -> Self {
        Self::Float(value)
    }
}

impl From<f32> for QueryValue {
    fn from(value: f32) -> Self {
        Self::Float(value.into())
    }
}

impl From<Vec<u8>> for QueryValue {
    fn from(value: Vec<u8>) -> Self {
        Self::Bytes(value)
    }
}

impl From<serde_json::Value> for QueryValue {
    fn from(value: serde_json::Value) -> Self {
        Self::Json(value)
    }
}

impl From<uuid::Uuid> for QueryValue {
    fn from(value: uuid::Uuid) -> Self {
        Self::Uuid(value)
    }
}

impl From<ulid::Ulid> for QueryValue {
    fn from(value: ulid::Ulid) -> Self {
        Self::Ulid(value)
    }
}

impl From<chrono::DateTime<chrono::Utc>> for QueryValue {
    fn from(value: chrono::DateTime<chrono::Utc>) -> Self {
        Self::DateTime(value)
    }
}

impl From<chrono::NaiveDateTime> for QueryValue {
    fn from(value: chrono::NaiveDateTime) -> Self {
        Self::NaiveDateTime(value)
    }
}

/// Driver-neutral row wrapper. Typed hydration is added by the ORM layer.
///
/// A row can be viewed through a column-name prefix (see `with_prefix`), which
/// lets one joined row hydrate two models whose column names collide.
#[derive(Clone)]
pub struct QueryResult {
    row: std::sync::Arc<sqlx::any::AnyRow>,
    prefix: Option<std::sync::Arc<str>>,
}

impl std::fmt::Debug for QueryResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("QueryResult").field(&"[row]").finish()
    }
}

impl QueryResult {
    pub(crate) fn from_row(row: sqlx::any::AnyRow) -> Self {
        Self {
            row: std::sync::Arc::new(row),
            prefix: None,
        }
    }

    /// The same row, where every column name is looked up with `prefix` in
    /// front: `with_prefix("t1_").try_get("id")` reads column `t1_id`.
    pub(crate) fn with_prefix(&self, prefix: &str) -> Self {
        Self {
            row: self.row.clone(),
            prefix: Some(prefix.into()),
        }
    }

    fn name(&self, column: impl AsRef<str>) -> String {
        match &self.prefix {
            Some(prefix) => format!("{prefix}{}", column.as_ref()),
            None => column.as_ref().to_owned(),
        }
    }

    pub fn try_get<T, I>(&self, column: I) -> std::result::Result<T, sqlx::Error>
    where
        T: for<'r> sqlx::Decode<'r, sqlx::Any> + sqlx::Type<sqlx::Any>,
        I: AsRef<str>,
    {
        self.row.try_get(self.name(column).as_str())
    }

    /// Decodes a boolean from native backend booleans or SQLite's integer
    /// representation, which SQLx `Any` exposes as an integer.
    pub fn try_get_bool(&self, column: impl AsRef<str>) -> std::result::Result<bool, sqlx::Error> {
        let name = self.name(column);
        match self.row.try_get::<i64, _>(name.as_str()) {
            Ok(value) => Ok(value != 0),
            Err(_) => self.row.try_get::<bool, _>(name.as_str()),
        }
    }

    /// Whether the column of this row is `NULL`.
    pub fn is_null(&self, column: impl AsRef<str>) -> std::result::Result<bool, sqlx::Error> {
        use sqlx::ValueRef;
        Ok(self.row.try_get_raw(self.name(column).as_str())?.is_null())
    }

    /// Decodes a text column. MySQL and MariaDB report `TEXT` columns as
    /// `BLOB` through SQLx `Any`, so this falls back to the bytes, which
    /// must be valid UTF-8.
    pub fn try_get_text(&self, column: impl AsRef<str>) -> crate::DatabaseResult<String> {
        let column = column.as_ref();
        if let Ok(text) = self.try_get::<String, _>(column) {
            return Ok(text);
        }
        let bytes: Vec<u8> = self.try_get(column)?;
        String::from_utf8(bytes).map_err(|_| {
            crate::DatabaseError::Configuration(format!("column `{column}` is not valid UTF-8"))
        })
    }

    pub fn try_get_uuid(&self, column: impl AsRef<str>) -> crate::DatabaseResult<uuid::Uuid> {
        let value: String = self.try_get(column)?;
        value.parse().map_err(|error| {
            crate::DatabaseError::Configuration(format!("could not decode UUID column: {error}"))
        })
    }

    pub fn try_get_ulid(&self, column: impl AsRef<str>) -> crate::DatabaseResult<ulid::Ulid> {
        let value: String = self.try_get(column)?;
        value.parse().map_err(|error| {
            crate::DatabaseError::Configuration(format!("could not decode ULID column: {error}"))
        })
    }

    pub fn try_get_json(
        &self,
        column: impl AsRef<str>,
    ) -> crate::DatabaseResult<serde_json::Value> {
        let value: String = self.try_get(column)?;
        serde_json::from_str(&value).map_err(|error| {
            crate::DatabaseError::Configuration(format!("could not decode JSON column: {error}"))
        })
    }

    pub fn try_get_datetime_utc(
        &self,
        column: impl AsRef<str>,
    ) -> crate::DatabaseResult<chrono::DateTime<chrono::Utc>> {
        let value: String = self.try_get(column)?;
        chrono::DateTime::parse_from_rfc3339(&value)
            .map(|value| value.with_timezone(&chrono::Utc))
            .map_err(|error| {
                crate::DatabaseError::Configuration(format!(
                    "could not decode RFC3339 datetime column: {error}"
                ))
            })
    }

    pub fn try_get_naive_datetime(
        &self,
        column: impl AsRef<str>,
    ) -> crate::DatabaseResult<chrono::NaiveDateTime> {
        let value: String = self.try_get(column)?;
        chrono::NaiveDateTime::parse_from_str(&value, "%Y-%m-%dT%H:%M:%S%.f").map_err(|error| {
            crate::DatabaseError::Configuration(format!(
                "could not decode naive datetime column: {error}"
            ))
        })
    }
}
