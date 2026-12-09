//! Shared `WHERE` state and the single chainable condition API.
//!
//! Every builder that filters rows (select, update, delete, condition groups,
//! and typed model queries) stores a [`WhereClause`] and implements
//! [`Conditions`]. The chainable methods exist only once, as default methods
//! of the trait.

use sea_query::{Alias, Expr, SimpleExpr};

use crate::{DatabaseError, error::Result};

use super::{Identifier, QueryValue};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Comparison {
    /// Equal to (`=`).
    Eq,
    /// Not equal to (`!=`).
    NotEq,
    /// Greater than (`>`).
    GreaterThan,
    /// Greater than or equal to (`>=`).
    GreaterOrEqual,
    /// Less than (`<`).
    LessThan,
    /// Less than or equal to (`<=`).
    LessOrEqual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Boolean {
    And,
    Or,
}

#[derive(Clone)]
pub(crate) enum Predicate {
    Comparison(Identifier, Comparison, QueryValue),
    Null(Identifier, bool),
    In(Identifier, Vec<QueryValue>, bool),
    Between(Identifier, QueryValue, QueryValue, bool),
    /// `LIKE` / `NOT LIKE` with the pattern bound as a value.
    Like(Identifier, QueryValue, bool),
    /// A fixed SQL condition with bound values.
    Raw(String, Vec<QueryValue>),
    /// `column IN (subquery)` / `NOT IN`.
    InSubquery(Identifier, Subquery, bool),
    /// `EXISTS (subquery)` / `NOT EXISTS`.
    Exists(Subquery, bool),
    /// Compares a column of this table with a column of another table, such
    /// as the outer table of a correlated subquery.
    Column(Identifier, Comparison, Identifier, Identifier),
    Group(Vec<(Boolean, Predicate)>),
}

/// A `SELECT` ready to sit inside another statement. Build it with
/// `QueryBuilder::subquery`; its bound values keep their order.
#[derive(Clone, Debug)]
pub struct Subquery {
    pub(crate) statement: sea_query::SelectStatement,
    pub(crate) values: Vec<QueryValue>,
}

/// Ordered predicates shared by every filtering builder.
#[derive(Clone, Default)]
pub struct WhereClause {
    predicates: Vec<(Boolean, Predicate)>,
}

impl WhereClause {
    pub(crate) fn push(&mut self, boolean: Boolean, predicate: Predicate) {
        self.predicates.push((boolean, predicate));
    }

    pub(crate) fn push_null(&mut self, column: &str, is_null: bool) -> Result<()> {
        self.push(
            Boolean::And,
            Predicate::Null(Identifier::new(column)?, is_null),
        );
        Ok(())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.predicates.is_empty()
    }

    /// Bound values in the order their placeholders appear in the SQL.
    pub(crate) fn values(&self) -> Vec<&QueryValue> {
        self.predicates
            .iter()
            .flat_map(|(_, predicate)| predicate.values())
            .collect()
    }

    /// Adds each predicate to a statement as a flat `AND`/`OR` chain.
    pub(crate) fn apply<S>(&self, statement: &mut S, table: &Alias)
    where
        S: sea_query::ConditionalStatement,
    {
        for (boolean, predicate) in &self.predicates {
            let expression = predicate.expression(table);
            match boolean {
                Boolean::And => {
                    statement.and_or_where(sea_query::LogicalChainOper::And(expression))
                }
                Boolean::Or => statement.and_or_where(sea_query::LogicalChainOper::Or(expression)),
            };
        }
    }

    /// Folds the predicates into one expression, used for `HAVING`.
    pub(crate) fn chain(&self, table: &Alias) -> Option<SimpleExpr> {
        predicate_chain(&self.predicates, table)
    }
}

impl Predicate {
    fn expression(&self, table: &Alias) -> SimpleExpr {
        let column = |column: &Identifier| Expr::col((table.clone(), Alias::new(column.as_str())));
        match self {
            Self::Comparison(name, comparison, value) => {
                let column = column(name);
                match comparison {
                    Comparison::Eq if value.is_null() => column.is_null(),
                    Comparison::NotEq if value.is_null() => column.is_not_null(),
                    Comparison::Eq => column.eq(value.sea_operand()),
                    Comparison::NotEq => column.ne(value.sea_operand()),
                    Comparison::GreaterThan => column.gt(value.sea_operand()),
                    Comparison::GreaterOrEqual => column.gte(value.sea_operand()),
                    Comparison::LessThan => column.lt(value.sea_operand()),
                    Comparison::LessOrEqual => column.lte(value.sea_operand()),
                }
            }
            Self::Null(name, true) => column(name).is_null(),
            Self::Null(name, false) => column(name).is_not_null(),
            Self::In(name, values, false) => column(name).is_in(
                values
                    .iter()
                    .filter(|value| !value.is_null())
                    .map(QueryValue::sea_value),
            ),
            Self::In(name, values, true) => column(name).is_not_in(
                values
                    .iter()
                    .filter(|value| !value.is_null())
                    .map(QueryValue::sea_value),
            ),
            Self::Between(name, lower, upper, false) => {
                column(name).between(lower.sea_operand(), upper.sea_operand())
            }
            Self::Between(name, lower, upper, true) => {
                column(name).not_between(lower.sea_operand(), upper.sea_operand())
            }
            Self::Like(name, pattern, false) => column(name).like(like_expr(pattern)),
            Self::Like(name, pattern, true) => column(name).not_like(like_expr(pattern)),
            Self::Raw(sql, _) => Expr::cust(sql.clone()),
            Self::InSubquery(name, subquery, false) => {
                column(name).in_subquery(subquery.statement.clone())
            }
            Self::InSubquery(name, subquery, true) => {
                column(name).not_in_subquery(subquery.statement.clone())
            }
            Self::Exists(subquery, false) => Expr::exists(subquery.statement.clone()),
            Self::Exists(subquery, true) => Expr::exists(subquery.statement.clone()).not(),
            Self::Column(name, comparison, other_table, other) => {
                let other_ref = || (Alias::new(other_table.as_str()), Alias::new(other.as_str()));
                let column = column(name);
                match comparison {
                    Comparison::Eq => column.equals(other_ref()),
                    Comparison::NotEq => column.not_equals(other_ref()),
                    Comparison::GreaterThan => column.gt(Expr::col(other_ref())),
                    Comparison::GreaterOrEqual => column.gte(Expr::col(other_ref())),
                    Comparison::LessThan => column.lt(Expr::col(other_ref())),
                    Comparison::LessOrEqual => column.lte(Expr::col(other_ref())),
                }
            }
            Self::Group(predicates) => predicate_chain(predicates, table)
                .expect("condition groups are validated before compilation"),
        }
    }

    fn values(&self) -> Vec<&QueryValue> {
        match self {
            Self::Comparison(_, _, value) if value.is_null() => Vec::new(),
            Self::Comparison(_, _, value) => vec![value],
            Self::Null(_, _) => Vec::new(),
            Self::In(_, values, _) => values.iter().filter(|value| !value.is_null()).collect(),
            Self::Between(_, lower, upper, _) => [lower, upper]
                .into_iter()
                .filter(|value| !value.is_null())
                .collect(),
            Self::Like(_, pattern, _) => vec![pattern],
            Self::InSubquery(_, subquery, _) | Self::Exists(subquery, _) => {
                subquery.values.iter().collect()
            }
            Self::Column(..) => Vec::new(),
            Self::Raw(_, values) => values.iter().collect(),
            Self::Group(predicates) => predicates
                .iter()
                .flat_map(|(_, predicate)| predicate.values())
                .collect(),
        }
    }
}

/// `\` escapes `%` and `_` on every driver; SQLite has no default escape.
fn like_expr(pattern: &QueryValue) -> sea_query::LikeExpr {
    sea_query::LikeExpr::new(pattern.sea_text()).escape('\\')
}

fn predicate_chain(predicates: &[(Boolean, Predicate)], table: &Alias) -> Option<SimpleExpr> {
    predicates
        .iter()
        .fold(None, |expression, (boolean, predicate)| {
            let next = predicate.expression(table);
            Some(match (expression, boolean) {
                (None, _) => next,
                (Some(expression), Boolean::And) => expression.and(next),
                (Some(expression), Boolean::Or) => expression.or(next),
            })
        })
}

fn collect_in<I, T>(values: I) -> Result<Vec<QueryValue>>
where
    I: IntoIterator<Item = T>,
    T: Into<QueryValue>,
{
    let values = values.into_iter().map(Into::into).collect::<Vec<_>>();
    if values.is_empty() {
        return Err(DatabaseError::Configuration(
            "where_in requires at least one value".into(),
        ));
    }
    Ok(values)
}

fn add<T: Conditions>(mut this: T, boolean: Boolean, predicate: Predicate) -> Result<T> {
    this.clause_mut().push(boolean, predicate);
    Ok(this)
}

fn compare<T, V>(
    this: T,
    boolean: Boolean,
    column: impl AsRef<str>,
    comparison: Comparison,
    value: V,
) -> Result<T>
where
    T: Conditions,
    V: Into<QueryValue>,
{
    add(
        this,
        boolean,
        Predicate::Comparison(Identifier::new(column)?, comparison, value.into()),
    )
}

fn group<T, F>(this: T, boolean: Boolean, name: &str, build: F) -> Result<T>
where
    T: Conditions,
    F: FnOnce(ConditionBuilder) -> Result<ConditionBuilder>,
{
    let group = build(ConditionBuilder::default())?;
    if group.clause.is_empty() {
        return Err(DatabaseError::Configuration(format!(
            "{name} requires at least one condition"
        )));
    }
    add(this, boolean, Predicate::Group(group.clause.predicates))
}

/// The one definition of every chainable `where_*` method.
///
/// Implementors provide access to their [`WhereClause`]; all conditions come
/// from the default methods. Import this trait to chain conditions on
/// `QueryBuilder`, `UpdateBuilder`, `DeleteBuilder`, `ConditionBuilder`, and
/// `ModelQuery`.
pub trait Conditions: Sized {
    #[doc(hidden)]
    fn clause_mut(&mut self) -> &mut WhereClause;

    fn where_compare<T>(
        self,
        column: impl AsRef<str>,
        comparison: Comparison,
        value: T,
    ) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        compare(self, Boolean::And, column, comparison, value)
    }

    fn or_where_compare<T>(
        self,
        column: impl AsRef<str>,
        comparison: Comparison,
        value: T,
    ) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        compare(self, Boolean::Or, column, comparison, value)
    }

    /// Adds `column = value` to the query.
    ///
    /// Example: `.where_eq("status", "active")?`.
    /// See also [`Conditions::where_is`] for a longer spelling.
    fn where_eq<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_compare(column, Comparison::Eq, value)
    }

    /// Adds `OR column = value` to the query.
    fn or_where_eq<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.or_where_compare(column, Comparison::Eq, value)
    }

    /// Adds `column = value` to the query.
    ///
    /// This is the descriptive form of [`Conditions::where_eq`]. Example:
    /// `.where_equal("status", "active")?`.
    fn where_equal<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_eq(column, value)
    }

    /// Adds `OR column = value` to the query.
    fn or_where_equal<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.or_where_eq(column, value)
    }

    /// Adds `column != value` to the query.
    ///
    /// Example: `.where_ne("status", "banned")?`.
    fn where_ne<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_compare(column, Comparison::NotEq, value)
    }

    /// Adds `column != value` to the query.
    fn where_not_equal<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_ne(column, value)
    }

    /// Adds `column > value` to the query.
    ///
    /// Example: `.where_gt("score", 80)?`.
    fn where_gt<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_compare(column, Comparison::GreaterThan, value)
    }

    /// Adds `column > value` to the query.
    fn where_greater_than<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_gt(column, value)
    }

    /// Adds `column >= value` to the query.
    ///
    /// `gte` means “greater than or equal to”. Example:
    /// `.where_gte("age", 18)?`.
    fn where_gte<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_compare(column, Comparison::GreaterOrEqual, value)
    }

    /// Adds `column >= value` to the query.
    fn where_greater_than_or_equal<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_gte(column, value)
    }

    /// Adds `column < value` to the query.
    ///
    /// Example: `.where_lt("age", 65)?`.
    fn where_lt<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_compare(column, Comparison::LessThan, value)
    }

    /// Adds `column < value` to the query.
    fn where_less_than<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_lt(column, value)
    }

    /// Adds `column <= value` to the query.
    ///
    /// `lte` means “less than or equal to”. Example:
    /// `.where_lte("login_attempts", 3)?`.
    fn where_lte<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_compare(column, Comparison::LessOrEqual, value)
    }

    /// Adds `column <= value` to the query.
    fn where_less_than_or_equal<T>(self, column: impl AsRef<str>, value: T) -> Result<Self>
    where
        T: Into<QueryValue>,
    {
        self.where_lte(column, value)
    }

    fn where_group<F>(self, build: F) -> Result<Self>
    where
        F: FnOnce(ConditionBuilder) -> Result<ConditionBuilder>,
    {
        group(self, Boolean::And, "where_group", build)
    }

    fn or_where_group<F>(self, build: F) -> Result<Self>
    where
        F: FnOnce(ConditionBuilder) -> Result<ConditionBuilder>,
    {
        group(self, Boolean::Or, "or_where_group", build)
    }

    fn where_null(self, column: impl AsRef<str>) -> Result<Self> {
        add(
            self,
            Boolean::And,
            Predicate::Null(Identifier::new(column)?, true),
        )
    }

    fn where_not_null(self, column: impl AsRef<str>) -> Result<Self> {
        add(
            self,
            Boolean::And,
            Predicate::Null(Identifier::new(column)?, false),
        )
    }

    fn or_where_null(self, column: impl AsRef<str>) -> Result<Self> {
        add(
            self,
            Boolean::Or,
            Predicate::Null(Identifier::new(column)?, true),
        )
    }

    fn or_where_not_null(self, column: impl AsRef<str>) -> Result<Self> {
        add(
            self,
            Boolean::Or,
            Predicate::Null(Identifier::new(column)?, false),
        )
    }

    fn where_in<I, T>(self, column: impl AsRef<str>, values: I) -> Result<Self>
    where
        I: IntoIterator<Item = T>,
        T: Into<QueryValue>,
    {
        add(
            self,
            Boolean::And,
            Predicate::In(Identifier::new(column)?, collect_in(values)?, false),
        )
    }

    fn where_not_in<I, T>(self, column: impl AsRef<str>, values: I) -> Result<Self>
    where
        I: IntoIterator<Item = T>,
        T: Into<QueryValue>,
    {
        add(
            self,
            Boolean::And,
            Predicate::In(Identifier::new(column)?, collect_in(values)?, true),
        )
    }

    fn or_where_in<I, T>(self, column: impl AsRef<str>, values: I) -> Result<Self>
    where
        I: IntoIterator<Item = T>,
        T: Into<QueryValue>,
    {
        add(
            self,
            Boolean::Or,
            Predicate::In(Identifier::new(column)?, collect_in(values)?, false),
        )
    }

    fn where_like(self, column: impl AsRef<str>, pattern: impl Into<String>) -> Result<Self> {
        add(
            self,
            Boolean::And,
            Predicate::Like(
                Identifier::new(column)?,
                QueryValue::Text(pattern.into()),
                false,
            ),
        )
    }

    fn where_not_like(self, column: impl AsRef<str>, pattern: impl Into<String>) -> Result<Self> {
        add(
            self,
            Boolean::And,
            Predicate::Like(
                Identifier::new(column)?,
                QueryValue::Text(pattern.into()),
                true,
            ),
        )
    }

    /// `column IN (SELECT ...)`. The subquery selects one column:
    /// `posts.select(["user_id"])?.subquery()`.
    fn where_in_subquery(self, column: impl AsRef<str>, subquery: Subquery) -> Result<Self> {
        add(
            self,
            Boolean::And,
            Predicate::InSubquery(Identifier::new(column)?, subquery, false),
        )
    }

    fn where_not_in_subquery(self, column: impl AsRef<str>, subquery: Subquery) -> Result<Self> {
        add(
            self,
            Boolean::And,
            Predicate::InSubquery(Identifier::new(column)?, subquery, true),
        )
    }

    /// `EXISTS (SELECT ...)`. Correlate it with the outer query through
    /// `where_column` on the subquery.
    fn where_exists(self, subquery: Subquery) -> Result<Self> {
        add(self, Boolean::And, Predicate::Exists(subquery, false))
    }

    fn where_not_exists(self, subquery: Subquery) -> Result<Self> {
        add(self, Boolean::And, Predicate::Exists(subquery, true))
    }

    /// A fixed SQL condition with `?` placeholders for bound values, such as
    /// `where_raw("LOWER(email) = ?", ["ada@example.com"])`. The SQL must be a
    /// string literal in your source (`&'static str`), so request data cannot
    /// become SQL text; pass it as a binding instead. Bindings cannot be
    /// `NULL`: write `IS NULL` in the SQL. Qualify columns with the table name
    /// when the query has joins.
    fn where_raw<I, T>(self, sql: &'static str, bindings: I) -> Result<Self>
    where
        I: IntoIterator<Item = T>,
        T: Into<QueryValue>,
    {
        let values = bindings.into_iter().map(Into::into).collect::<Vec<_>>();
        if values.iter().any(QueryValue::is_null) {
            return Err(DatabaseError::Configuration(
                "where_raw bindings cannot be NULL; write IS NULL in the SQL".into(),
            ));
        }
        if sql.contains(['$', super::dialect::RAW_PLACEHOLDER]) {
            return Err(DatabaseError::Configuration(
                "where_raw takes `?` placeholders, not `$n`".into(),
            ));
        }
        let marked = super::dialect::mark_raw_placeholders(sql);
        let placeholders = marked.matches(super::dialect::RAW_PLACEHOLDER).count();
        if placeholders != values.len() {
            return Err(DatabaseError::Configuration(format!(
                "where_raw has {placeholders} placeholders for {} bindings",
                values.len()
            )));
        }
        add(self, Boolean::And, Predicate::Raw(marked, values))
    }

    /// Compares a column of this table with a column of another table, for
    /// example the outer table inside a subquery:
    /// `posts.where_column("user_id", Comparison::Eq, "users", "id")`.
    fn where_column(
        self,
        column: impl AsRef<str>,
        comparison: Comparison,
        table: impl AsRef<str>,
        other: impl AsRef<str>,
    ) -> Result<Self> {
        add(
            self,
            Boolean::And,
            Predicate::Column(
                Identifier::new(column)?,
                comparison,
                Identifier::new(table)?,
                Identifier::new(other)?,
            ),
        )
    }

    /// Adds a condition built from typed columns, like SeaORM's `filter`.
    /// Several `filter` calls are joined with `AND`.
    ///
    /// ```ignore
    /// User::find()?.filter(UserColumn::Status.eq("active"))?
    ///     .filter(Cond::any().add(UserColumn::Role.eq("admin")).add(UserColumn::Id.eq(1)))?
    /// ```
    fn filter(self, condition: impl Into<Cond>) -> Result<Self> {
        match condition.into().into_predicate()? {
            Some(predicate) => add(self, Boolean::And, predicate),
            None => Ok(self),
        }
    }

    /// Like `filter`, joined to the previous conditions with `OR`.
    fn or_filter(self, condition: impl Into<Cond>) -> Result<Self> {
        match condition.into().into_predicate()? {
            Some(predicate) => add(self, Boolean::Or, predicate),
            None => Ok(self),
        }
    }

    fn where_between<A, B>(self, column: impl AsRef<str>, lower: A, upper: B) -> Result<Self>
    where
        A: Into<QueryValue>,
        B: Into<QueryValue>,
    {
        add(
            self,
            Boolean::And,
            Predicate::Between(Identifier::new(column)?, lower.into(), upper.into(), false),
        )
    }

    fn where_not_between<A, B>(self, column: impl AsRef<str>, lower: A, upper: B) -> Result<Self>
    where
        A: Into<QueryValue>,
        B: Into<QueryValue>,
    {
        add(
            self,
            Boolean::And,
            Predicate::Between(Identifier::new(column)?, lower.into(), upper.into(), true),
        )
    }
}

/// A parenthesized `WHERE` condition group.
#[derive(Clone, Default)]
pub struct ConditionBuilder {
    clause: WhereClause,
}

impl Conditions for ConditionBuilder {
    fn clause_mut(&mut self) -> &mut WhereClause {
        &mut self.clause
    }
}

/// A condition built without a query, such as `UserColumn::Status.eq("x")`,
/// combined with `and`, `or`, `Cond::all()`, and `Cond::any()`. It is a plain
/// value, so a reusable "scope" is just a function returning one:
///
/// ```ignore
/// impl User {
///     fn active() -> Cond { UserColumn::Status.eq("active").into() }
/// }
/// User::find()?.filter(User::active())?.all(&db).await?
/// ```
///
/// Column names are checked when the condition is added to a query.
#[derive(Clone, Debug)]
pub struct Cond(CondKind);

#[derive(Clone, Debug)]
enum CondKind {
    Compare(String, Comparison, QueryValue),
    Null(String, bool),
    In(String, Vec<QueryValue>, bool),
    Between(String, QueryValue, QueryValue, bool),
    Like(String, QueryValue, bool),
    InSubquery(String, Subquery, bool),
    Exists(Subquery, bool),
    Group(Boolean, Vec<Cond>),
}

impl Cond {
    /// Every added condition must hold. Empty means "no condition".
    pub fn all() -> Self {
        Self(CondKind::Group(Boolean::And, Vec::new()))
    }

    /// At least one added condition must hold.
    pub fn any() -> Self {
        Self(CondKind::Group(Boolean::Or, Vec::new()))
    }

    /// Adds a condition to an `all()` or `any()` group; on any other
    /// condition it wraps both in an `AND` group.
    #[allow(clippy::should_implement_trait)]
    pub fn add(self, condition: impl Into<Cond>) -> Self {
        let condition = condition.into();
        match self.0 {
            CondKind::Group(boolean, mut items) => {
                items.push(condition);
                Self(CondKind::Group(boolean, items))
            }
            other => Self(CondKind::Group(Boolean::And, vec![Self(other), condition])),
        }
    }

    pub fn and(self, other: impl Into<Cond>) -> Self {
        Cond::all().add(self).add(other)
    }

    pub fn or(self, other: impl Into<Cond>) -> Self {
        Cond::any().add(self).add(other)
    }

    pub(crate) fn compare(
        column: &str,
        comparison: Comparison,
        value: impl Into<QueryValue>,
    ) -> Self {
        Self(CondKind::Compare(column.into(), comparison, value.into()))
    }

    pub(crate) fn null(column: &str, is_null: bool) -> Self {
        Self(CondKind::Null(column.into(), is_null))
    }

    pub(crate) fn in_list<I, T>(column: &str, values: I, negated: bool) -> Self
    where
        I: IntoIterator<Item = T>,
        T: Into<QueryValue>,
    {
        Self(CondKind::In(
            column.into(),
            values.into_iter().map(Into::into).collect(),
            negated,
        ))
    }

    pub(crate) fn between(
        column: &str,
        lower: impl Into<QueryValue>,
        upper: impl Into<QueryValue>,
        negated: bool,
    ) -> Self {
        Self(CondKind::Between(
            column.into(),
            lower.into(),
            upper.into(),
            negated,
        ))
    }

    pub(crate) fn in_subquery(column: &str, subquery: Subquery, negated: bool) -> Self {
        Self(CondKind::InSubquery(column.into(), subquery, negated))
    }

    /// `EXISTS (subquery)`.
    pub fn exists(subquery: Subquery) -> Self {
        Self(CondKind::Exists(subquery, false))
    }

    pub fn not_exists(subquery: Subquery) -> Self {
        Self(CondKind::Exists(subquery, true))
    }

    pub(crate) fn like(column: &str, pattern: String, negated: bool) -> Self {
        Self(CondKind::Like(
            column.into(),
            QueryValue::Text(pattern),
            negated,
        ))
    }

    fn into_predicate(self) -> Result<Option<Predicate>> {
        Ok(Some(match self.0 {
            CondKind::Compare(column, comparison, value) => {
                Predicate::Comparison(Identifier::new(column)?, comparison, value)
            }
            CondKind::Null(column, is_null) => Predicate::Null(Identifier::new(column)?, is_null),
            CondKind::In(column, values, negated) => {
                if values.is_empty() {
                    return Err(DatabaseError::Configuration(
                        "is_in requires at least one value".into(),
                    ));
                }
                Predicate::In(Identifier::new(column)?, values, negated)
            }
            CondKind::Between(column, lower, upper, negated) => {
                Predicate::Between(Identifier::new(column)?, lower, upper, negated)
            }
            CondKind::Like(column, pattern, negated) => {
                Predicate::Like(Identifier::new(column)?, pattern, negated)
            }
            CondKind::InSubquery(column, subquery, negated) => {
                Predicate::InSubquery(Identifier::new(column)?, subquery, negated)
            }
            CondKind::Exists(subquery, negated) => Predicate::Exists(subquery, negated),
            CondKind::Group(boolean, items) => {
                let mut members = Vec::new();
                for item in items {
                    if let Some(predicate) = item.into_predicate()? {
                        // The first member's operator is ignored; later ones
                        // join with the group's operator.
                        members.push((boolean, predicate));
                    }
                }
                match members.len() {
                    0 => return Ok(None),
                    1 => members.remove(0).1,
                    _ => Predicate::Group(members),
                }
            }
        }))
    }
}
