//! SQL implementation of `nakara_authentication::CredentialStore` over the
//! default `Database`. `make:access-token-table` creates its table. An
//! application on another ORM or library implements the same trait itself.

use nakara_authentication::{AccessToken, CredentialStore, NewAccessToken, StoreFuture};

use crate::{Conditions, DatabaseResult, Db, QueryChain, QueryResult, QueryValue};

/// A user id the SQL store can write to and read from a `BIGINT` or text
/// column: `i64`, `uuid::Uuid`, and `ulid::Ulid`.
pub trait SqlAuthId: Clone + Send + Sync + Into<QueryValue> + 'static {
    fn read(row: &QueryResult, column: &str) -> DatabaseResult<Self>;
}

impl SqlAuthId for i64 {
    fn read(row: &QueryResult, column: &str) -> DatabaseResult<Self> {
        Ok(row.try_get(column)?)
    }
}

impl SqlAuthId for uuid::Uuid {
    fn read(row: &QueryResult, column: &str) -> DatabaseResult<Self> {
        row.try_get_uuid(column)
    }
}

impl SqlAuthId for ulid::Ulid {
    fn read(row: &QueryResult, column: &str) -> DatabaseResult<Self> {
        row.try_get_ulid(column)
    }
}

fn failure(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Keeps rows that never expire or expire after `now`.
fn live<C: Conditions>(query: C) -> DatabaseResult<C> {
    let at = now();
    query.where_group(|group| {
        group
            .where_null("expires_at")?
            .or_where_group(|later| later.where_gt("expires_at", at))
    })
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}

/// Format of the token `id` column of `SqlCredentialStore`. It is independent
/// of the type of `user_id`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TokenId {
    /// Auto-increment `BIGINT` (`table.id()`), read back as text.
    #[default]
    Numeric,
    /// UUID v7 made by the store, in a `table.uuid("id").primary_key()` column.
    Uuid,
    /// ULID made by the store, in a `table.ulid("id").primary_key()` column.
    Ulid,
}

/// Table `id` (auto-increment, or a UUID or ULID with `token_id`), `hash` (`VARCHAR(64)`, unique), `user_id`,
/// `guard` (`VARCHAR(16)`), `name`, `abilities` (JSON text), `last_used_at`
/// (nullable `BIGINT`), and `expires_at` (nullable `BIGINT`, `NULL` for a
/// token that never expires), all times in Unix seconds. Uses the default
/// connection. Table names must be plain
/// identifiers.
pub struct SqlCredentialStore {
    table: String,
    token_id: TokenId,
}

impl SqlCredentialStore {
    pub const DEFAULT_TABLE: &'static str = "auth_access_tokens";

    pub fn new() -> Self {
        Self::with_table(Self::DEFAULT_TABLE)
    }

    /// An invalid `table` fails on first use.
    pub fn with_table(table: impl Into<String>) -> Self {
        Self {
            table: table.into(),
            token_id: TokenId::Numeric,
        }
    }

    /// The format of the `id` column. The table must use the same type, and
    /// `user_id` keeps whatever type the users table has.
    pub fn token_id(mut self, token_id: TokenId) -> Self {
        self.token_id = token_id;
        self
    }

    /// `id` as a query value. `None` for a numeric store when `id` is not a
    /// number, which no row can match.
    fn id_value(&self, id: &str) -> Option<QueryValue> {
        match self.token_id {
            TokenId::Numeric => id.parse::<i64>().ok().map(QueryValue::from),
            TokenId::Uuid | TokenId::Ulid => Some(QueryValue::Text(id.to_owned())),
        }
    }

    fn read_id(&self, row: &QueryResult) -> DatabaseResult<String> {
        match self.token_id {
            TokenId::Numeric => Ok(row.try_get::<i64, _>("id")?.to_string()),
            TokenId::Uuid | TokenId::Ulid => row.try_get_text("id"),
        }
    }

    fn token<I: SqlAuthId>(&self, row: &QueryResult) -> DatabaseResult<AccessToken<I>> {
        let last_used_at = if row.is_null("last_used_at")? {
            None
        } else {
            Some(row.try_get("last_used_at")?)
        };
        let abilities = serde_json::from_str(&row.try_get_text("abilities")?).map_err(|error| {
            crate::DatabaseError::Configuration(format!("token abilities are not JSON: {error}"))
        })?;
        let expires_at = if row.is_null("expires_at")? {
            None
        } else {
            Some(row.try_get("expires_at")?)
        };
        Ok(AccessToken {
            id: self.read_id(row)?,
            user_id: I::read(row, "user_id")?,
            name: row.try_get_text("name")?,
            abilities,
            last_used_at,
            expires_at,
        })
    }

    /// Inserts the token. For a UUID or ULID store the id is made here and
    /// returned; a numeric store returns `None`.
    async fn insert<I: SqlAuthId>(
        &self,
        token: NewAccessToken<'_, I>,
    ) -> Result<Option<String>, String> {
        let abilities = serde_json::to_string(token.abilities).map_err(failure)?;
        let id = match self.token_id {
            TokenId::Numeric => None,
            TokenId::Uuid => Some(crate::__private::new_uuid().to_string()),
            TokenId::Ulid => Some(crate::__private::new_ulid().to_string()),
        };
        let query = Db::insert_into(&self.table).map_err(failure)?;
        let query = match &id {
            Some(id) => query.value("id", id.as_str()).map_err(failure)?,
            None => query,
        };
        query
            .value("hash", token.hash)
            .and_then(|query| query.value("user_id", token.user_id))
            .and_then(|query| query.value("guard", token.kind))
            .and_then(|query| query.value("name", token.name))
            .and_then(|query| query.value("abilities", abilities))
            .and_then(|query| query.value("expires_at", token.expires_at))
            .map_err(failure)?
            .execute()
            .await
            .map_err(failure)?;
        Ok(id)
    }
}

impl Default for SqlCredentialStore {
    fn default() -> Self {
        Self::new()
    }
}

impl<I: SqlAuthId> CredentialStore<I> for SqlCredentialStore {
    fn create<'a>(
        &'a self,
        hash: &'a str,
        user_id: I,
        kind: &'a str,
        expires: Option<i64>,
    ) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            self.insert(NewAccessToken {
                hash,
                user_id,
                kind,
                name: "login",
                abilities: &["*".to_owned()],
                expires_at: expires,
            })
            .await
            .map(|_| ())
        })
    }

    fn find<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, Option<I>> {
        Box::pin(async move {
            let row = Db::table(&self.table)
                .and_then(|query| query.select(["user_id"]))
                .and_then(|query| query.where_eq("hash", hash))
                .and_then(|query| query.where_eq("guard", kind))
                .and_then(live)
                .map_err(failure)?
                .first()
                .await
                .map_err(failure)?;
            row.map(|row| I::read(&row, "user_id").map_err(failure))
                .transpose()
        })
    }

    fn revoke<'a>(&'a self, hash: &'a str, kind: &'a str) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            Db::delete_from(&self.table)
                .and_then(|query| query.where_eq("hash", hash))
                .and_then(|query| query.where_eq("guard", kind))
                .map_err(failure)?
                .execute()
                .await
                .map_err(failure)?;
            Ok(())
        })
    }

    fn create_token<'a>(&'a self, token: NewAccessToken<'a, I>) -> StoreFuture<'a, String> {
        Box::pin(async move {
            let hash = token.hash;
            if let Some(id) = self.insert(token).await? {
                return Ok(id);
            }
            // An auto-increment id is read back by hash because MySQL,
            // PostgreSQL, and SQLite report it in different ways.
            let row = Db::table(&self.table)
                .and_then(|query| query.select(["id"]))
                .and_then(|query| query.where_eq("hash", hash))
                .map_err(failure)?
                .first()
                .await
                .map_err(failure)?
                .ok_or("token was not stored")?;
            self.read_id(&row).map_err(failure)
        })
    }

    fn find_token<'a>(
        &'a self,
        hash: &'a str,
        kind: &'a str,
    ) -> StoreFuture<'a, Option<AccessToken<I>>> {
        Box::pin(async move {
            let row = Db::table(&self.table)
                .and_then(|query| query.where_eq("hash", hash))
                .and_then(|query| query.where_eq("guard", kind))
                .and_then(live)
                .map_err(failure)?
                .first()
                .await
                .map_err(failure)?;
            row.map(|row| self.token(&row).map_err(failure))
                .transpose()
        })
    }

    fn touch<'a>(&'a self, id: &'a str, at: i64) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            let Some(id) = self.id_value(id) else {
                return Ok(());
            };
            Db::update(&self.table)
                .and_then(|query| query.set("last_used_at", at))
                .and_then(|query| query.where_eq("id", id))
                .map_err(failure)?
                .execute()
                .await
                .map_err(failure)?;
            Ok(())
        })
    }

    fn list<'a>(&'a self, user_id: I, kind: &'a str) -> StoreFuture<'a, Vec<AccessToken<I>>> {
        Box::pin(async move {
            let rows = Db::table(&self.table)
                .and_then(|query| query.where_eq("user_id", user_id))
                .and_then(|query| query.where_eq("guard", kind))
                .and_then(live)
                .and_then(|query| query.order_by_desc("id"))
                .map_err(failure)?
                .get()
                .await
                .map_err(failure)?;
            rows.iter()
                .map(|row| self.token(row).map_err(failure))
                .collect()
        })
    }

    fn revoke_by_id<'a>(
        &'a self,
        user_id: I,
        kind: &'a str,
        id: &'a str,
    ) -> StoreFuture<'a, bool> {
        Box::pin(async move {
            let Some(id) = self.id_value(id) else {
                return Ok(false);
            };
            let removed = Db::delete_from(&self.table)
                .and_then(|query| query.where_eq("id", id))
                .and_then(|query| query.where_eq("user_id", user_id))
                .and_then(|query| query.where_eq("guard", kind))
                .map_err(failure)?
                .execute()
                .await
                .map_err(failure)?
                .rows_affected();
            Ok(removed > 0)
        })
    }

    fn revoke_all<'a>(
        &'a self,
        user_id: I,
        kind: &'a str,
        except_id: Option<&'a str>,
    ) -> StoreFuture<'a, u64> {
        Box::pin(async move {
            let mut query = Db::delete_from(&self.table)
                .and_then(|query| query.where_eq("user_id", user_id))
                .and_then(|query| query.where_eq("guard", kind))
                .map_err(failure)?;
            if let Some(id) = except_id.and_then(|id| self.id_value(id)) {
                query = query.where_ne("id", id).map_err(failure)?;
            }
            Ok(query.execute().await.map_err(failure)?.rows_affected() as u64)
        })
    }

    fn prune(&self, before: i64) -> StoreFuture<'_, u64> {
        Box::pin(async move {
            let removed = Db::delete_from(&self.table)
                .and_then(|query| query.where_not_null("expires_at"))
                .and_then(|query| query.where_lte("expires_at", before))
                .map_err(failure)?
                .execute()
                .await
                .map_err(failure)?
                .rows_affected();
            Ok(removed as u64)
        })
    }
}
