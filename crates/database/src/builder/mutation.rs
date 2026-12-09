use sea_query::{Alias, Expr, IntoColumnRef, Query, SimpleExpr};

use crate::{Database, DatabaseDriver, DatabaseError, error::Result};

use super::{
    Executor, Identifier, QueryResult, QueryValue,
    conditions::{Conditions, WhereClause},
    dialect::render,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MutationResult {
    rows_affected: u64,
    last_insert_id: Option<i64>,
}

impl MutationResult {
    pub(crate) fn from_sqlx(result: sqlx::any::AnyQueryResult) -> Self {
        Self {
            rows_affected: result.rows_affected(),
            last_insert_id: result.last_insert_id(),
        }
    }

    /// Adds the counts of a later statement of the same logical insert. The
    /// insert ID stays that of the first statement.
    pub(crate) fn merged(self, later: Self) -> Self {
        Self {
            rows_affected: self.rows_affected + later.rows_affected,
            last_insert_id: self.last_insert_id,
        }
    }

    pub fn rows_affected(self) -> u64 {
        self.rows_affected
    }

    pub fn last_insert_id(self) -> Option<i64> {
        self.last_insert_id
    }
}

/// Parameterized insert. `E` is where it runs: a [`Database`] by default, or
/// a transaction when created by `DatabaseTransaction::insert_into`.
#[derive(Clone)]
pub struct InsertBuilder<E = Database> {
    executor: E,
    table: Identifier,
    values: Vec<(Identifier, QueryValue)>,
    /// Further rows for a multi-row insert, in the order of `values`.
    rows: Vec<Vec<QueryValue>>,
    on_conflict: Option<OnConflict>,
    returning: Vec<Identifier>,
}

/// What an insert does when a row violates a unique key, like SeaORM's
/// `OnConflict`:
///
/// ```ignore
/// User::insert_many(users)?
///     .on_conflict(OnConflict::columns(["email"])?.update_columns(["name"])?)
///     .exec(&db).await?;
/// ```
///
/// PostgreSQL and SQLite use `ON CONFLICT (..) DO UPDATE` or `DO NOTHING`.
/// MySQL and MariaDB use `ON DUPLICATE KEY UPDATE`, which applies to whichever
/// unique key conflicts, so the listed columns only name the key for the other
/// drivers. `update_columns` takes the value the insert would have written.
/// With `do_nothing` (the default), conflicting rows are skipped.
#[derive(Clone, Debug)]
pub struct OnConflict {
    targets: Vec<Identifier>,
    update: Option<Vec<Identifier>>,
}

impl OnConflict {
    /// The unique key (one or more columns) whose conflict is handled.
    pub fn columns<I, S>(columns: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let targets = identifiers(columns)?;
        if targets.is_empty() {
            return Err(DatabaseError::Configuration(
                "on_conflict needs at least one column".into(),
            ));
        }
        Ok(Self {
            targets,
            update: None,
        })
    }

    /// Skip conflicting rows.
    pub fn do_nothing(mut self) -> Self {
        self.update = None;
        self
    }

    /// Overwrite these columns of the existing row with the inserted values.
    pub fn update_columns<I, S>(mut self, columns: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let columns = identifiers(columns)?;
        if columns.is_empty() {
            return Err(DatabaseError::Configuration(
                "update_columns needs at least one column".into(),
            ));
        }
        self.update = Some(columns);
        Ok(self)
    }

    fn clause(&self) -> sea_query::OnConflict {
        let targets = self
            .targets
            .iter()
            .map(|column| Alias::new(column.as_str()));
        let mut clause = sea_query::OnConflict::columns(targets.clone());
        match &self.update {
            Some(columns) => {
                clause.update_columns(columns.iter().map(|column| Alias::new(column.as_str())));
            }
            // MySQL has no DO NOTHING; sea-query writes a no-op update of the
            // first key column instead.
            None => {
                clause.do_nothing_on(targets);
            }
        }
        clause
    }
}

/// Parameterized insert scoped to an open transaction.
pub type TransactionInsertBuilder<'transaction, 'database> =
    InsertBuilder<&'transaction mut crate::DatabaseTransaction<'database>>;

/// Bound values allowed in one statement. SQLite allows 32,766 and
/// PostgreSQL and MySQL 65,535, so large inserts are split below the lowest.
const MAX_BOUND_VALUES: usize = 30_000;

impl<E> InsertBuilder<E> {
    pub(crate) fn new(executor: E, table: &str) -> Result<Self> {
        Ok(Self {
            executor,
            table: Identifier::new(table)?,
            values: Vec::new(),
            rows: Vec::new(),
            on_conflict: None,
            returning: Vec::new(),
        })
    }

    /// Moves this statement onto another executor.
    pub(crate) fn with_executor<X>(self, executor: X) -> InsertBuilder<X> {
        InsertBuilder {
            executor,
            table: self.table,
            values: self.values,
            rows: self.rows,
            on_conflict: self.on_conflict,
            returning: self.returning,
        }
    }

    /// Handles a unique-key conflict instead of failing: skip the row or
    /// update the existing one.
    pub fn on_conflict(mut self, on_conflict: OnConflict) -> Self {
        self.on_conflict = Some(on_conflict);
        self
    }

    /// Runs this query inside an open transaction. The parameter is a
    /// concrete `&mut DatabaseTransaction`, so the same `trx` can be passed
    /// to many queries in turn without moving it.
    pub fn using<'transaction, 'database>(
        self,
        transaction: &'transaction mut crate::DatabaseTransaction<'database>,
    ) -> InsertBuilder<&'transaction mut crate::DatabaseTransaction<'database>> {
        self.with_executor(transaction)
    }
}

impl InsertBuilder<()> {
    /// Runs the statement on `connection`, like SeaORM's `exec`.
    pub async fn exec<C: Executor>(self, connection: C) -> Result<MutationResult> {
        self.with_executor(connection).execute().await
    }
}

impl<E> InsertBuilder<E> {
    pub fn value<T>(mut self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        let column = Identifier::new(column)?;
        if self.values.iter().any(|(existing, _)| existing == &column) {
            return Err(DatabaseError::Configuration(format!(
                "insert column `{}` is specified more than once",
                column.as_str()
            )));
        }
        if !self.rows.is_empty() {
            return Err(DatabaseError::Configuration(
                "add every column with `value` before adding further `row`s".into(),
            ));
        }
        self.values.push((column, value.into()));
        Ok(self)
    }

    /// Adds another row to the same statement. Give one value per column set
    /// with `value`, in the same order; the first row's values come from
    /// `value`. Rows beyond what one statement can bind are split into
    /// several statements, which are only atomic inside a transaction.
    pub fn row<I, T>(mut self, values: I) -> Result<Self>
    where
        I: IntoIterator<Item = T>,
        T: Into<QueryValue>,
    {
        let row = values.into_iter().map(Into::into).collect::<Vec<_>>();
        if row.len() != self.values.len() {
            return Err(DatabaseError::Configuration(format!(
                "insert row has {} values for {} columns",
                row.len(),
                self.values.len()
            )));
        }
        self.rows.push(row);
        Ok(self)
    }

    /// Selects inserted columns on PostgreSQL and SQLite. MySQL and MariaDB
    /// callers must use `execute` and their driver-provided insert ID.
    pub fn returning<I, S>(mut self, columns: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.returning = identifiers(columns)?;
        Ok(self)
    }
}

impl<E: Executor> InsertBuilder<E> {
    /// Rows to put in each statement, so no statement binds too many values.
    fn batch_size(&self) -> usize {
        (MAX_BOUND_VALUES / self.values.len().max(1)).max(1)
    }

    pub async fn execute(mut self) -> Result<MutationResult> {
        let mut total: Option<MutationResult> = None;
        let batch = self.batch_size();
        let mut extra = std::mem::take(&mut self.rows);
        let mut first = true;
        loop {
            let take = if first { batch - 1 } else { batch }.min(extra.len());
            let chunk = extra.drain(..take).collect::<Vec<_>>();
            let (sql, values) = self.compile(false, &chunk, first)?;
            let result = self.executor.execute_statement(&sql, &values).await?;
            total = Some(match total {
                None => result,
                Some(previous) => previous.merged(result),
            });
            first = false;
            if extra.is_empty() {
                break;
            }
        }
        Ok(total.expect("at least one statement runs"))
    }

    /// Inserts and returns rows on PostgreSQL and SQLite.
    pub async fn get(mut self) -> Result<Vec<QueryResult>> {
        let mut rows = Vec::new();
        let batch = self.batch_size();
        let mut extra = std::mem::take(&mut self.rows);
        let mut first = true;
        loop {
            let take = if first { batch - 1 } else { batch }.min(extra.len());
            let chunk = extra.drain(..take).collect::<Vec<_>>();
            let (sql, values) = self.compile(true, &chunk, first)?;
            rows.extend(self.executor.fetch_statement(&sql, &values).await?);
            first = false;
            if extra.is_empty() {
                break;
            }
        }
        Ok(rows)
    }

    /// Compiles one statement. The first statement carries the `value` row
    /// plus `chunk`; later statements carry only `chunk`, whose first row
    /// takes the place of the `value` row.
    fn compile(
        &self,
        with_returning: bool,
        chunk: &[Vec<QueryValue>],
        includes_first_row: bool,
    ) -> Result<(String, Vec<QueryValue>)> {
        if self.values.is_empty() {
            return Err(DatabaseError::Configuration(
                "insert requires at least one value".into(),
            ));
        }
        let driver = self.executor.driver();
        validate_returning(driver, &self.returning, with_returning)?;
        let table = Alias::new(self.table.as_str());
        let mut statement = Query::insert();
        statement.into_table(table);
        statement.columns(
            self.values
                .iter()
                .map(|(column, _)| Alias::new(column.as_str())),
        );
        let mut rows: Vec<Vec<&QueryValue>> = Vec::new();
        if includes_first_row {
            rows.push(self.values.iter().map(|(_, value)| value).collect());
        }
        rows.extend(chunk.iter().map(|row| row.iter().collect::<Vec<_>>()));
        for row in &rows {
            statement.values_panic(
                row.iter()
                    .map(|value| value_expr(value))
                    .collect::<Vec<_>>(),
            );
        }
        if let Some(on_conflict) = &self.on_conflict {
            statement.on_conflict(on_conflict.clause());
        }
        if with_returning {
            statement.returning(returning_clause(&self.returning));
        }
        Ok((
            render(driver, &statement),
            rows.into_iter()
                .flatten()
                .filter(|value| !value.is_null())
                .cloned()
                .collect(),
        ))
    }
}

/// Parameterized update. Filtering comes from [`Conditions`].
#[derive(Clone)]
pub struct UpdateBuilder<E = Database> {
    executor: E,
    table: Identifier,
    values: Vec<(Identifier, QueryValue)>,
    arithmetic: Vec<(Identifier, QueryValue, bool)>,
    clause: WhereClause,
    returning: Vec<Identifier>,
}

/// Parameterized update scoped to an open transaction.
pub type TransactionUpdateBuilder<'transaction, 'database> =
    UpdateBuilder<&'transaction mut crate::DatabaseTransaction<'database>>;

impl<E> Conditions for UpdateBuilder<E> {
    fn clause_mut(&mut self) -> &mut WhereClause {
        &mut self.clause
    }
}

impl<E> UpdateBuilder<E> {
    pub(crate) fn new(executor: E, table: &str) -> Result<Self> {
        Ok(Self {
            executor,
            table: Identifier::new(table)?,
            values: Vec::new(),
            arithmetic: Vec::new(),
            clause: WhereClause::default(),
            returning: Vec::new(),
        })
    }

    pub(crate) fn from_select(executor: E, table: Identifier, clause: WhereClause) -> Self {
        Self {
            executor,
            table,
            values: Vec::new(),
            arithmetic: Vec::new(),
            clause,
            returning: Vec::new(),
        }
    }

    /// Moves this statement onto another executor.
    pub(crate) fn with_executor<X>(self, executor: X) -> UpdateBuilder<X> {
        UpdateBuilder {
            executor,
            table: self.table,
            values: self.values,
            arithmetic: self.arithmetic,
            clause: self.clause,
            returning: self.returning,
        }
    }

    /// Runs this query inside an open transaction. The parameter is a
    /// concrete `&mut DatabaseTransaction`, so the same `trx` can be passed
    /// to many queries in turn without moving it.
    pub fn using<'transaction, 'database>(
        self,
        transaction: &'transaction mut crate::DatabaseTransaction<'database>,
    ) -> UpdateBuilder<&'transaction mut crate::DatabaseTransaction<'database>> {
        UpdateBuilder {
            executor: transaction,
            table: self.table,
            values: self.values,
            arithmetic: self.arithmetic,
            clause: self.clause,
            returning: self.returning,
        }
    }
}

impl UpdateBuilder<()> {
    /// Runs the statement on `connection`, like SeaORM's `exec`.
    pub async fn exec<C: Executor>(self, connection: C) -> Result<MutationResult> {
        self.with_executor(connection).execute().await
    }
}

impl<E> UpdateBuilder<E> {
    pub fn set<T>(mut self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        let column = Identifier::new(column)?;
        if self.values.iter().any(|(existing, _)| existing == &column) {
            return Err(DatabaseError::Configuration(format!(
                "update column `{}` is specified more than once",
                column.as_str()
            )));
        }
        self.values.push((column, value.into()));
        Ok(self)
    }

    /// Adds a bound amount to a numeric column in one atomic statement.
    pub fn increment<T>(mut self, column: impl AsRef<str>, amount: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.arithmetic
            .push((Identifier::new(column)?, amount.into(), true));
        Ok(self)
    }

    /// Subtracts a bound amount from a numeric column in one atomic statement.
    pub fn decrement<T>(mut self, column: impl AsRef<str>, amount: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.arithmetic
            .push((Identifier::new(column)?, amount.into(), false));
        Ok(self)
    }

    pub fn returning<I, S>(mut self, columns: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.returning = identifiers(columns)?;
        Ok(self)
    }
}

impl<E: Executor> UpdateBuilder<E> {
    pub async fn execute(mut self) -> Result<MutationResult> {
        let (sql, values) = self.compile(false)?;
        self.executor.execute_statement(&sql, &values).await
    }

    pub async fn get(mut self) -> Result<Vec<QueryResult>> {
        let (sql, values) = self.compile(true)?;
        self.executor.fetch_statement(&sql, &values).await
    }

    fn compile(&self, with_returning: bool) -> Result<(String, Vec<QueryValue>)> {
        if self.values.is_empty() && self.arithmetic.is_empty() {
            return Err(DatabaseError::Configuration(
                "update requires at least one value".into(),
            ));
        }
        if E::REQUIRES_FILTER && self.clause.is_empty() {
            return Err(DatabaseError::Configuration(
                "transaction update requires at least one predicate".into(),
            ));
        }
        let driver = self.executor.driver();
        validate_returning(driver, &self.returning, with_returning)?;
        let table = Alias::new(self.table.as_str());
        let mut statement = Query::update();
        statement.table(table.clone());
        statement.values(
            self.values
                .iter()
                .map(|(column, value)| (Alias::new(column.as_str()), value_expr(value))),
        );
        for (column, amount, increment) in &self.arithmetic {
            let column_ref = Expr::col((table.clone(), Alias::new(column.as_str())));
            let expression = if *increment {
                column_ref.add(Expr::val(amount.sea_value()))
            } else {
                column_ref.sub(Expr::val(amount.sea_value()))
            };
            statement.value(Alias::new(column.as_str()), expression);
        }
        self.clause.apply(&mut statement, &table);
        if with_returning {
            statement.returning(returning_clause(&self.returning));
        }
        Ok((
            render(driver, &statement),
            self.values
                .iter()
                .map(|(_, value)| value)
                .chain(self.arithmetic.iter().map(|(_, value, _)| value))
                .chain(self.clause.values())
                .filter(|value| !value.is_null())
                .cloned()
                .collect(),
        ))
    }
}

/// Parameterized delete. Filtering comes from [`Conditions`].
#[derive(Clone)]
pub struct DeleteBuilder<E = Database> {
    executor: E,
    table: Identifier,
    clause: WhereClause,
    returning: Vec<Identifier>,
}

/// Parameterized delete scoped to an open transaction.
pub type TransactionDeleteBuilder<'transaction, 'database> =
    DeleteBuilder<&'transaction mut crate::DatabaseTransaction<'database>>;

impl<E> Conditions for DeleteBuilder<E> {
    fn clause_mut(&mut self) -> &mut WhereClause {
        &mut self.clause
    }
}

impl<E> DeleteBuilder<E> {
    pub(crate) fn new(executor: E, table: &str) -> Result<Self> {
        Ok(Self {
            executor,
            table: Identifier::new(table)?,
            clause: WhereClause::default(),
            returning: Vec::new(),
        })
    }

    pub(crate) fn from_select(executor: E, table: Identifier, clause: WhereClause) -> Self {
        Self {
            executor,
            table,
            clause,
            returning: Vec::new(),
        }
    }

    /// Moves this statement onto another executor.
    pub(crate) fn with_executor<X>(self, executor: X) -> DeleteBuilder<X> {
        DeleteBuilder {
            executor,
            table: self.table,
            clause: self.clause,
            returning: self.returning,
        }
    }

    /// Runs this query inside an open transaction. The parameter is a
    /// concrete `&mut DatabaseTransaction`, so the same `trx` can be passed
    /// to many queries in turn without moving it.
    pub fn using<'transaction, 'database>(
        self,
        transaction: &'transaction mut crate::DatabaseTransaction<'database>,
    ) -> DeleteBuilder<&'transaction mut crate::DatabaseTransaction<'database>> {
        DeleteBuilder {
            executor: transaction,
            table: self.table,
            clause: self.clause,
            returning: self.returning,
        }
    }
}

impl DeleteBuilder<()> {
    /// Runs the statement on `connection`, like SeaORM's `exec`.
    pub async fn exec<C: Executor>(self, connection: C) -> Result<MutationResult> {
        self.with_executor(connection).execute().await
    }
}

impl<E> DeleteBuilder<E> {
    pub fn returning<I, S>(mut self, columns: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.returning = identifiers(columns)?;
        Ok(self)
    }
}

impl<E: Executor> DeleteBuilder<E> {
    pub async fn execute(mut self) -> Result<MutationResult> {
        let (sql, values) = self.compile(false)?;
        self.executor.execute_statement(&sql, &values).await
    }

    pub async fn get(mut self) -> Result<Vec<QueryResult>> {
        let (sql, values) = self.compile(true)?;
        self.executor.fetch_statement(&sql, &values).await
    }

    fn compile(&self, with_returning: bool) -> Result<(String, Vec<QueryValue>)> {
        if E::REQUIRES_FILTER && self.clause.is_empty() {
            return Err(DatabaseError::Configuration(
                "transaction delete requires at least one predicate".into(),
            ));
        }
        let driver = self.executor.driver();
        validate_returning(driver, &self.returning, with_returning)?;
        let table = Alias::new(self.table.as_str());
        let mut statement = Query::delete();
        statement.from_table(table.clone());
        self.clause.apply(&mut statement, &table);
        if with_returning {
            statement.returning(returning_clause(&self.returning));
        }
        Ok((
            render(driver, &statement),
            self.clause
                .values()
                .into_iter()
                .filter(|value| !value.is_null())
                .cloned()
                .collect(),
        ))
    }
}

fn identifiers<I, S>(columns: I) -> Result<Vec<Identifier>>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    columns.into_iter().map(Identifier::new).collect()
}

fn value_expr(value: &QueryValue) -> SimpleExpr {
    value.sea_operand()
}

fn returning_clause(columns: &[Identifier]) -> sea_query::ReturningClause {
    sea_query::ReturningClause::Columns(
        columns
            .iter()
            .map(|column| Alias::new(column.as_str()).into_column_ref())
            .collect(),
    )
}

fn validate_returning(
    driver: DatabaseDriver,
    returning: &[Identifier],
    requested: bool,
) -> Result<()> {
    if !requested {
        return Ok(());
    }
    if returning.is_empty() {
        return Err(DatabaseError::Configuration(
            "returning requires at least one column".into(),
        ));
    }
    if matches!(driver, DatabaseDriver::Mysql | DatabaseDriver::Mariadb) {
        return Err(DatabaseError::Unsupported(
            "RETURNING is not supported by MySQL or MariaDB".into(),
        ));
    }
    Ok(())
}
