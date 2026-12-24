use super::{Hook, ModelQuery, Original};
use crate::{
    Database, DatabaseDriver, DatabaseError, DatabaseResult,
    builder::{
        Conditions, DeleteBuilder, Executor, InsertBuilder, QueryResult, QueryValue, UpdateBuilder,
    },
};

/// Metadata, hydration, and persistence contract for an application model.
///
/// `#[derive(Model)]` implements it. Columns are the struct fields; relations
/// are not part of the derive. Declare them as functions on the model and load
/// them with `ModelQuery::preload` (see `HasMany`, `HasOne`, `BelongsTo`,
/// `ManyToMany`).
///
/// A model is unsaved while its primary key is `NULL`, numeric `0`, a nil UUID,
/// or a nil ULID; `save` inserts it and fills in generated values and defaults.
/// Otherwise `save` updates it.
#[allow(async_fn_in_trait)] // Convenience methods are not trait-object APIs.
pub trait Model: Sized {
    const TABLE: &'static str;
    const PRIMARY_KEY: &'static str = "id";
    const COLUMNS: &'static [&'static str] = &[];
    /// The `soft_delete` column, if the model has one.
    const SOFT_DELETE: Option<&'static str> = None;

    fn from_row(row: QueryResult) -> DatabaseResult<Self>;

    /// The primary key value, `NULL` when the model has none.
    fn primary_value(&self) -> QueryValue {
        QueryValue::Null
    }

    /// Every column and its current value, in declaration order.
    fn column_values(&self) -> Vec<(&'static str, QueryValue)> {
        Vec::new()
    }

    /// Sets `auto_create` fields when `creating` and `auto_update` fields on
    /// every save.
    fn touch(&mut self, _creating: bool) {}

    /// Hashes `#[column(hashed)]` fields that still hold plain text with the
    /// default hasher. A value that is already an encoded hash is kept.
    async fn hash_columns(&mut self) -> DatabaseResult<()> {
        Ok(())
    }

    /// `#[column(hashed)]` columns that currently hold plain text.
    fn unhashed_columns(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// Sets the `soft_delete` field to now.
    fn mark_deleted(&mut self) {}

    /// Clears the `soft_delete` field.
    fn mark_restored(&mut self) {}

    /// Sets one column from a `QueryValue`. Fails for an unknown column or a
    /// value of the wrong type.
    fn set_column(&mut self, column: &str, _value: QueryValue) -> DatabaseResult<()> {
        Err(DatabaseError::Unsupported(format!(
            "model `{}` cannot set column `{column}`; derive Model",
            Self::TABLE
        )))
    }

    /// Assigns several columns at once, like Lucid's `merge`. Nothing is
    /// saved. Use column names, not field names, and values that match the
    /// field type.
    ///
    /// ```ignore
    /// user.merge([("name", "Ada"), ("email", "ada@example.com")])?.save().await?;
    /// ```
    fn merge<I, K, V>(&mut self, values: I) -> DatabaseResult<&mut Self>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<QueryValue>,
    {
        for (column, value) in values {
            self.set_column(column.as_ref(), value.into())?;
        }
        Ok(self)
    }

    /// Runs a lifecycle hook. `#[model(hooks)]` routes it to `ModelHooks`.
    async fn run_hook(&mut self, _hook: Hook) -> DatabaseResult<()> {
        Ok(())
    }

    /// The snapshot kept by an `#[column(original)]` field, if the model has one.
    fn original(&self) -> Option<&Original> {
        None
    }

    fn set_original(&mut self, _original: Original) {}

    /// Columns whose value differs from the loaded or last saved row. Every
    /// column when the model has no `original` snapshot or was never saved.
    fn dirty_columns(&self) -> Vec<&'static str> {
        let values = self.column_values();
        match self.original().filter(|original| !original.is_empty()) {
            Some(original) => values
                .into_iter()
                .filter(|(column, value)| original.get(column) != Some(value))
                .map(|(column, _)| column)
                .collect(),
            None => values.into_iter().map(|(column, _)| column).collect(),
        }
    }

    fn is_dirty(&self) -> bool {
        !self.dirty_columns().is_empty()
    }

    /// Copies the column fields of `fresh` into `self`, leaving loaded
    /// relation fields alone.
    fn refresh_from(&mut self, _fresh: Self) {}

    /// Starts a query with no connection, like SeaORM's `Entity::find()`.
    /// Add conditions with `filter`, then finish with `all(&db)`, `one(&db)`,
    /// `count(&db)`, or `paginate(&db, size)`. A `soft_delete` model skips
    /// deleted rows unless `with_trashed()` is added.
    fn find() -> DatabaseResult<ModelQuery<Self, ()>> {
        ModelQuery::detached()
    }

    /// `find()` limited to one primary key: `User::find_by_id(1)?.one(&db)`.
    fn find_by_id<K>(key: K) -> DatabaseResult<ModelQuery<Self, ()>>
    where
        K: Into<QueryValue>,
    {
        Self::find()?.where_eq(Self::PRIMARY_KEY, key)
    }

    /// Starts a query on the default connection; finish with `get`, `first`,
    /// `find(key)`, or `paginate_page`. Use `.using(trx)` to run it inside a
    /// transaction.
    fn query() -> DatabaseResult<ModelQuery<Self>> {
        ModelQuery::new(&Database::default_connection()?)
    }

    /// Starts a typed query on an explicit executor: `&Database`, a cloned
    /// `Database`, or `&mut DatabaseTransaction`.
    fn query_on<E: Executor>(executor: E) -> DatabaseResult<ModelQuery<Self, E>> {
        ModelQuery::on(executor)
    }

    /// One `INSERT` of many models, like SeaORM's `insert_many`:
    /// `User::insert_many(users)?.exec(&db)`. It is much faster than
    /// `create_many` for large batches but returns only the row count, runs
    /// no hooks, and does not fill generated keys. The primary key column is
    /// left out when every model is unsaved (a nil key) and included
    /// when every model has one. Add `.returning(Self::COLUMNS)` and call
    /// `get` on a connection-bound builder to read rows back on PostgreSQL
    /// and SQLite.
    fn insert_many<I>(models: I) -> DatabaseResult<InsertBuilder<()>>
    where
        I: IntoIterator<Item = Self>,
    {
        let mut insert = InsertBuilder::new((), Self::TABLE)?;
        let mut keyed = None;
        let mut first = true;
        for mut model in models {
            if let Some(column) = model.unhashed_columns().first() {
                return Err(DatabaseError::Configuration(format!(
                    "insert_many does not hash `{column}` on `{}`; hash it first or use create_many",
                    Self::TABLE
                )));
            }
            model.touch(true);
            let has_key = !is_unsaved(&model.primary_value());
            match keyed {
                None => keyed = Some(has_key),
                Some(expected) if expected != has_key => {
                    return Err(DatabaseError::Configuration(
                        "insert_many needs every model to have a primary key, or none".into(),
                    ));
                }
                Some(_) => {}
            }
            let values = model
                .column_values()
                .into_iter()
                .filter(|(column, _)| has_key || *column != Self::PRIMARY_KEY)
                .collect::<Vec<_>>();
            if first {
                for (column, value) in values {
                    insert = insert.value(column, value)?;
                }
                first = false;
            } else {
                insert = insert.row(values.into_iter().map(|(_, value)| value))?;
            }
        }
        if first {
            return Err(DatabaseError::Configuration(
                "insert_many needs at least one model".into(),
            ));
        }
        Ok(insert)
    }

    /// `DELETE` of one primary key: `User::delete_by_id(1)?.exec(&db)`.
    /// Always removes the row, even for a `soft_delete` model.
    fn delete_by_id<K>(key: K) -> DatabaseResult<DeleteBuilder<()>>
    where
        K: Into<QueryValue>,
    {
        Self::delete_many()?.where_eq(Self::PRIMARY_KEY, key)
    }

    /// A `DELETE` on this table; add `filter(..)` and finish with
    /// `exec(&db)`. Always removes rows, even for a `soft_delete` model.
    fn delete_many() -> DatabaseResult<DeleteBuilder<()>> {
        DeleteBuilder::new((), Self::TABLE)
    }

    /// A bulk `UPDATE` on this table: `User::update_many()?.set("status", "x")?
    /// .filter(..)?.exec(&db)`.
    ///
    /// This is one SQL statement. It does not hydrate models, update automatic
    /// timestamps, or run `ModelHooks`. Save individual models when those
    /// lifecycle effects are required.
    fn update_many() -> DatabaseResult<UpdateBuilder<()>> {
        UpdateBuilder::new((), Self::TABLE)
    }

    /// Inserts the model, or updates it when it already has a primary key.
    /// Uses the default connection.
    async fn save(&mut self) -> DatabaseResult<()> {
        self.save_on(Database::default_connection()?).await
    }

    /// Like `save`, on an explicit executor such as `&mut *trx`.
    async fn save_on<E: Executor>(&mut self, executor: E) -> DatabaseResult<()> {
        if is_unsaved(&self.primary_value()) {
            insert(self, executor).await
        } else {
            update(self, executor).await
        }
    }

    /// Inserts the model and returns it with its generated key and defaults.
    async fn create(mut self) -> DatabaseResult<Self> {
        insert(&mut self, Database::default_connection()?).await?;
        Ok(self)
    }

    async fn create_on<E: Executor>(mut self, executor: E) -> DatabaseResult<Self> {
        insert(&mut self, executor).await?;
        Ok(self)
    }

    /// Inserts every model in order on one connection and returns them with
    /// their generated keys. Each insert is its own statement; wrap the call
    /// in `Db::transaction` (using `create_many_on`) to make them atomic.
    async fn create_many(models: Vec<Self>) -> DatabaseResult<Vec<Self>> {
        Self::create_many_on(Database::default_connection()?, models).await
    }

    async fn create_many_on<E: Executor>(
        mut executor: E,
        models: Vec<Self>,
    ) -> DatabaseResult<Vec<Self>> {
        let mut created = Vec::with_capacity(models.len());
        for mut model in models {
            insert(&mut model, &mut executor).await?;
            created.push(model);
        }
        Ok(created)
    }

    /// Deletes the model. A `soft_delete` model keeps its row and gets the
    /// deletion time instead; `force_delete` always removes the row.
    async fn delete(&mut self) -> DatabaseResult<u64> {
        self.delete_on(Database::default_connection()?).await
    }

    async fn delete_on<E: Executor>(&mut self, executor: E) -> DatabaseResult<u64> {
        remove(self, executor, Self::SOFT_DELETE.is_none()).await
    }

    /// Removes the row even when the model has a `soft_delete` field.
    async fn force_delete(&mut self) -> DatabaseResult<u64> {
        self.force_delete_on(Database::default_connection()?).await
    }

    async fn force_delete_on<E: Executor>(&mut self, executor: E) -> DatabaseResult<u64> {
        remove(self, executor, true).await
    }

    /// Clears the deletion time of a soft-deleted model.
    async fn restore(&mut self) -> DatabaseResult<()> {
        self.restore_on(Database::default_connection()?).await
    }

    async fn restore_on<E: Executor>(&mut self, executor: E) -> DatabaseResult<()> {
        let Some(column) = Self::SOFT_DELETE else {
            return Err(DatabaseError::Unsupported(format!(
                "model `{}` has no soft_delete field",
                Self::TABLE
            )));
        };
        self.mark_restored();
        let value = self
            .column_values()
            .into_iter()
            .find(|(name, _)| *name == column)
            .map(|(_, value)| value)
            .unwrap_or(QueryValue::Null);
        UpdateBuilder::new(executor, Self::TABLE)?
            .set(column, value)?
            .where_eq(Self::PRIMARY_KEY, self.primary_value())?
            .execute()
            .await?;
        self.set_original(Original::new(self.column_values()));
        Ok(())
    }
}

/// Deferred insert returned by a derive-generated `Model::create(input)`.
///
/// It separates application input from persistence: the generated input type
/// omits primary keys, automatic timestamps, loaded relations, and snapshots.
/// Call [`Create::exec_on`] with an explicit database, or [`Create::exec`] for
/// the default application connection.
pub struct Create<M> {
    model: M,
}

/// Deferred update returned by a derive-generated `model.update(input)`.
/// The model is updated only when [`Update::exec`] or [`Update::exec_on`] is
/// called, which also applies `auto_update` fields and lifecycle hooks.
pub struct Update<M> {
    model: M,
}

impl<M> Update<M> {
    pub fn new(model: M) -> Self {
        Self { model }
    }
}

impl<M: Model> Update<M> {
    pub async fn exec(self) -> DatabaseResult<M> {
        self.exec_on(Database::default_connection()?).await
    }

    pub async fn exec_on<E: Executor>(mut self, executor: E) -> DatabaseResult<M> {
        self.model.save_on(executor).await?;
        Ok(self.model)
    }
}

impl<M> Create<M> {
    pub fn new(model: M) -> Self {
        Self { model }
    }
}

impl<M: Model> Create<M> {
    pub async fn exec(self) -> DatabaseResult<M> {
        self.exec_on(Database::default_connection()?).await
    }

    pub async fn exec_on<E: Executor>(self, executor: E) -> DatabaseResult<M> {
        M::create_on(self.model, executor).await
    }
}

async fn remove<M: Model, E: Executor>(
    model: &mut M,
    executor: E,
    hard: bool,
) -> DatabaseResult<u64> {
    let key = model.primary_value();
    if is_unsaved(&key) {
        return Err(DatabaseError::Configuration(format!(
            "cannot delete an unsaved `{}` model",
            M::TABLE
        )));
    }
    model.run_hook(Hook::BeforeDelete).await?;
    let affected = if hard {
        DeleteBuilder::new(executor, M::TABLE)?
            .where_eq(M::PRIMARY_KEY, key)?
            .execute()
            .await?
            .rows_affected()
    } else {
        let column = M::SOFT_DELETE.expect("soft delete column");
        model.mark_deleted();
        let value = model
            .column_values()
            .into_iter()
            .find(|(name, _)| *name == column)
            .map(|(_, value)| value)
            .unwrap_or(QueryValue::Null);
        let affected = UpdateBuilder::new(executor, M::TABLE)?
            .set(column, value)?
            .where_eq(M::PRIMARY_KEY, key)?
            .execute()
            .await?
            .rows_affected();
        model.set_original(Original::new(model.column_values()));
        affected
    };
    model.run_hook(Hook::AfterDelete).await?;
    Ok(affected)
}

fn is_unsaved(key: &QueryValue) -> bool {
    match key {
        QueryValue::Null | QueryValue::Integer(0) => true,
        QueryValue::Uuid(uuid) => uuid.is_nil(),
        QueryValue::Ulid(value) => *value == ulid::Ulid::nil(),
        _ => false,
    }
}

fn no_persistence<M: Model>() -> DatabaseError {
    DatabaseError::Unsupported(format!(
        "model `{}` does not describe its columns; derive Model to persist it",
        M::TABLE
    ))
}

async fn insert<M: Model, E: Executor>(model: &mut M, mut executor: E) -> DatabaseResult<()> {
    model.run_hook(Hook::BeforeSave).await?;
    model.run_hook(Hook::BeforeCreate).await?;
    model.hash_columns().await?;
    model.touch(true);
    let key = model.primary_value();
    let provided = !is_unsaved(&key);
    let values = model
        .column_values()
        .into_iter()
        .filter(|(column, _)| provided || *column != M::PRIMARY_KEY)
        .collect::<Vec<_>>();
    if values.is_empty() {
        return Err(no_persistence::<M>());
    }
    let driver = executor.driver();
    let mut insert = InsertBuilder::new(&mut executor, M::TABLE)?;
    for (column, value) in values {
        insert = insert.value(column, value)?;
    }
    let fresh = if matches!(driver, DatabaseDriver::Mysql | DatabaseDriver::Mariadb) {
        // No RETURNING: read the row back by key.
        let result = insert.execute().await?;
        let key = if provided {
            key
        } else {
            result
                .last_insert_id()
                .map(QueryValue::from)
                .ok_or_else(|| {
                    DatabaseError::Unsupported("the driver did not return an inserted ID".into())
                })?
        };
        M::query_on(&mut executor)?
            .where_eq(M::PRIMARY_KEY, key)?
            .first_or_fail()
            .await?
    } else {
        let row = insert
            .returning(M::COLUMNS)?
            .get()
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| DatabaseError::NotFound(M::TABLE.into()))?;
        M::from_row(row)?
    };
    model.refresh_from(fresh);
    model.set_original(Original::new(model.column_values()));
    model.run_hook(Hook::AfterCreate).await?;
    model.run_hook(Hook::AfterSave).await?;
    Ok(())
}

async fn update<M: Model, E: Executor>(model: &mut M, executor: E) -> DatabaseResult<()> {
    // With a snapshot, an unchanged model costs no query and keeps its
    // `auto_update` fields; otherwise every column is written.
    let tracked = model
        .original()
        .is_some_and(|original| !original.is_empty());
    if tracked && !model.is_dirty() {
        return Ok(());
    }
    model.run_hook(Hook::BeforeSave).await?;
    model.run_hook(Hook::BeforeUpdate).await?;
    model.hash_columns().await?;
    model.touch(false);
    let dirty = model.dirty_columns();
    let values = model
        .column_values()
        .into_iter()
        .filter(|(column, _)| *column != M::PRIMARY_KEY && dirty.contains(column))
        .collect::<Vec<_>>();
    if values.is_empty() {
        return Ok(());
    }
    let mut update = UpdateBuilder::new(executor, M::TABLE)?;
    for (column, value) in values {
        update = update.set(column, value)?;
    }
    update
        .where_eq(M::PRIMARY_KEY, model.primary_value())?
        .execute()
        .await?;
    model.set_original(Original::new(model.column_values()));
    model.run_hook(Hook::AfterUpdate).await?;
    model.run_hook(Hook::AfterSave).await?;
    Ok(())
}

/// Offset pagination input. Page numbers start at one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageRequest {
    pub number: u64,
    pub per_page: u64,
}

impl PageRequest {
    pub fn new(number: u64, per_page: u64) -> DatabaseResult<Self> {
        if number == 0 || per_page == 0 {
            return Err(DatabaseError::Configuration(
                "page number and per_page must be greater than zero".into(),
            ));
        }
        Ok(Self { number, per_page })
    }

    pub fn offset(self) -> u64 {
        self.number.saturating_sub(1).saturating_mul(self.per_page)
    }

    /// Builds a page request from optional HTTP query parameters. Missing
    /// values use `default_per_page`; requested sizes are capped at `max_per_page`.
    pub fn from_http(
        number: Option<u64>,
        per_page: Option<u64>,
        default_per_page: u64,
        max_per_page: u64,
    ) -> DatabaseResult<Self> {
        if default_per_page == 0 || max_per_page == 0 {
            return Err(DatabaseError::Configuration(
                "default_per_page and max_per_page must be greater than zero".into(),
            ));
        }
        Self::new(
            number.unwrap_or(1),
            per_page.unwrap_or(default_per_page).min(max_per_page),
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub total: i64,
    pub request: PageRequest,
}

impl<T> Page<T> {
    pub fn total_pages(&self) -> u64 {
        if self.total <= 0 {
            0
        } else {
            (self.total as u64).div_ceil(self.request.per_page)
        }
    }

    pub fn current_page(&self) -> u64 {
        self.request.number
    }
    pub fn per_page(&self) -> u64 {
        self.request.per_page
    }
    pub fn has_next_page(&self) -> bool {
        self.current_page() < self.total_pages()
    }
    pub fn has_previous_page(&self) -> bool {
        self.current_page() > 1
    }
}
