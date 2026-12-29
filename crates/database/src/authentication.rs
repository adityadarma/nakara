use std::sync::Arc;

use nakara_authentication::{
    AuthConfig, AuthError, AuthFuture, AuthManager, AuthManagerBuilder, Authenticatable,
    CredentialStore, DatabaseProviderConfig, ProviderConfig, PruneTokens, UserProvider,
};
use nakara_core::{ExecutionMode, FrameworkError, Provider, RegisterContext, Result as CoreResult};
use nakara_hash::{Hash, HashConfig};
#[cfg(feature = "session")]
use nakara_session::SessionManager;

use crate::{Conditions, Db, Model, QueryChain, QueryValue, SqlAuthId, SqlCredentialStore};

/// Adds drivers or settings to the `AuthManagerBuilder` of a `DatabaseAuthProvider`.
type Configure<U> = Box<
    dyn Fn(AuthManagerBuilder<U>, &RegisterContext<'_>) -> Result<AuthManagerBuilder<U>, String>
        + Send
        + Sync,
>;

/// A convention-based user provider backed by a Nakara ORM model.
pub struct DatabaseUserProvider<U> {
    config: DatabaseProviderConfig,
    hash: Hash,
    /// Hash of a throwaway password made with the configured driver, checked
    /// when the user does not exist so both outcomes cost the same time.
    dummy: tokio::sync::OnceCell<String>,
    marker: std::marker::PhantomData<U>,
}

impl<U> DatabaseUserProvider<U> {
    pub fn new(config: DatabaseProviderConfig, hash: Hash) -> Self {
        Self {
            config,
            hash,
            dummy: tokio::sync::OnceCell::new(),
            marker: std::marker::PhantomData,
        }
    }
}

fn internal(error: impl std::fmt::Display) -> AuthError {
    AuthError::Internal(error.to_string())
}

impl<U> UserProvider<U> for DatabaseUserProvider<U>
where
    U: Authenticatable + Model + Clone + Send + Sync + 'static,
    U::Id: Into<QueryValue>,
{
    fn find_by_id(&self, id: U::Id) -> AuthFuture<'_, Option<U>> {
        Box::pin(async move {
            U::query()
                .map_err(internal)?
                .where_eq(U::PRIMARY_KEY, id)
                .map_err(internal)?
                .first()
                .await
                .map_err(internal)
        })
    }

    fn verify_credentials<'a>(
        &'a self,
        uid: &'a str,
        password: &'a str,
    ) -> AuthFuture<'a, Option<U>> {
        Box::pin(async move {
            if self.config.table != U::TABLE {
                return Err(internal(format!(
                    "provider table `{}` does not match model table `{}`",
                    self.config.table,
                    U::TABLE
                )));
            }
            let Some(user) = U::query()
                .map_err(internal)?
                .where_eq(&self.config.uid_column, uid)
                .map_err(internal)?
                .first()
                .await
                .map_err(internal)?
            else {
                let dummy = self
                    .dummy
                    .get_or_try_init(|| self.hash.make("nakara-dummy-password"))
                    .await
                    .map_err(internal)?;
                self.hash.check(password, dummy.clone()).await;
                return Ok(None);
            };
            let hash = user
                .column_values()
                .into_iter()
                .find(|(column, _)| *column == self.config.password_column)
                .and_then(|(_, value)| match value {
                    QueryValue::Text(value) => Some(value),
                    _ => None,
                })
                .ok_or_else(|| {
                    internal(format!(
                        "password column `{}` is missing or not text",
                        self.config.password_column
                    ))
                })?;
            Ok(self.hash.check(password, hash).await.then_some(user))
        })
    }

    fn supports_remember(&self) -> bool {
        self.config.remember_column.is_some()
    }

    fn remember_token(&self, id: U::Id) -> AuthFuture<'_, Option<String>> {
        Box::pin(async move {
            let Some(column) = &self.config.remember_column else {
                return Ok(None);
            };
            let row = Db::table(&self.config.table)
                .and_then(|query| query.select([column.as_str()]))
                .and_then(|query| query.where_eq(&self.config.id_column, id))
                .map_err(internal)?
                .first()
                .await
                .map_err(internal)?;
            let Some(row) = row else {
                return Ok(None);
            };
            if row.is_null(column).map_err(internal)? {
                return Ok(None);
            }
            row.try_get_text(column).map(Some).map_err(internal)
        })
    }

    fn set_remember_token(&self, id: U::Id, hash: Option<String>) -> AuthFuture<'_, ()> {
        Box::pin(async move {
            let column = self.config.remember_column.as_ref().ok_or_else(|| {
                internal("remember-me is off: set DatabaseProviderConfig::remember_column")
            })?;
            Db::update(&self.config.table)
                .and_then(|query| query.set(column, hash))
                .and_then(|query| query.where_eq(&self.config.id_column, id))
                .map_err(internal)?
                .execute()
                .await
                .map_err(internal)?;
            Ok(())
        })
    }
}

/// Registers a provider declared with `AuthConfig::provider(name, DatabaseProviderConfig::new())`.
pub trait DatabaseAuthBuilderExt<U: Authenticatable>: Sized {
    fn database_provider(self, name: &str, hash: Hash) -> Result<Self, String>;
}

impl<U> DatabaseAuthBuilderExt<U> for AuthManagerBuilder<U>
where
    U: Authenticatable + Model + Clone + Send + Sync + 'static,
    U::Id: Into<QueryValue>,
{
    fn database_provider(self, name: &str, hash: Hash) -> Result<Self, String> {
        let config = match self.provider_config(name) {
            Some(ProviderConfig::Database(config)) => config.clone(),
            Some(ProviderConfig::Custom) => {
                return Err(format!(
                    "provider `{name}` is custom, expected database configuration"
                ));
            }
            None => return Err(format!("provider `{name}` is not declared")),
        };
        Ok(self.provider(name, Arc::new(DatabaseUserProvider::<U>::new(config, hash))))
    }
}

/// Framework provider that builds `AuthManager<U>` for a database-backed user
/// model and binds it with the `Hash` service. Applications register this
/// provider instead of assembling the manager themselves.
///
/// The user source is the database provider declared in `AuthConfig`, and
/// tokens go to `SqlCredentialStore` (table `auth_access_tokens`). Both can be
/// chosen: `user_provider` and `with_credentials`.
///
/// One application can keep several user types, such as `User` and `Admin`
/// in two tables. Declare one `ProviderConfig::Database` per table in
/// `AuthConfig`, guards on each, and register one provider per type with
/// `for_provider(name)`. Each builds its own `AuthManager<U>` with only the
/// guards of that provider.
pub struct DatabaseAuthProvider<U: Authenticatable> {
    name: &'static str,
    prune_command: &'static str,
    user_provider: Option<String>,
    default_guard: Option<String>,
    credentials: Arc<dyn CredentialStore<U::Id>>,
    configurators: Vec<Configure<U>>,
}

impl<U> DatabaseAuthProvider<U>
where
    U: Authenticatable + Model + Clone + Send + Sync + 'static,
    U::Id: SqlAuthId,
{
    pub fn new() -> Self {
        Self::with_credentials(SqlCredentialStore::new())
    }
}

impl<U> Default for DatabaseAuthProvider<U>
where
    U: Authenticatable + Model + Clone + Send + Sync + 'static,
    U::Id: SqlAuthId,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<U> DatabaseAuthProvider<U>
where
    U: Authenticatable + Model + Clone + Send + Sync + 'static,
    U::Id: Into<QueryValue>,
{
    /// Keeps tokens in `credentials`: another table
    /// (`SqlCredentialStore::with_table`) or a store of your own.
    pub fn with_credentials(credentials: impl CredentialStore<U::Id> + 'static) -> Self {
        Self {
            name: "auth",
            prune_command: PruneTokens::<U::Id>::NAME,
            user_provider: None,
            default_guard: None,
            credentials: Arc::new(credentials),
            configurators: Vec::new(),
        }
    }

    /// Adds to the `AuthManagerBuilder` before it is built, mostly to register
    /// a driver of your own with `AuthManagerBuilder::extend`. `ctx` gives the
    /// application configs, so the driver can read its own settings:
    ///
    /// ```ignore
    /// DatabaseAuthProvider::<User>::for_provider("users").configure(|builder, ctx| {
    ///     let jwt = ctx.config::<JwtConfig>().map_err(|e| e.to_string())?;
    ///     Ok(builder.extend("jwt", move |guard| {
    ///         Ok(JwtGuard::new(guard.name(), guard.provider(), jwt.clone()))
    ///     }))
    /// })
    /// ```
    ///
    /// Declare the guard as `DriverConfig::Custom("jwt".into())` in `AuthConfig`.
    /// Calls run in the order they were added. An `Err` stops startup.
    pub fn configure<F>(mut self, configure: F) -> Self
    where
        F: Fn(AuthManagerBuilder<U>, &RegisterContext<'_>) -> Result<AuthManagerBuilder<U>, String>
            + Send
            + Sync
            + 'static,
    {
        self.configurators.push(Box::new(configure));
        self
    }

    /// The `AuthConfig::provider` name that finds users. Needed only when
    /// the config declares more than one database provider.
    ///
    /// Naming the provider also limits `AuthManager<U>` to the guards that
    /// use it, so the guards and providers of another user type are left to
    /// that type's own `DatabaseAuthProvider`.
    pub fn user_provider(mut self, name: impl Into<String>) -> Self {
        self.user_provider = Some(name.into());
        self
    }

    /// The default guard of `AuthManager<U>`, when the guards of this user
    /// provider are several and `AuthConfig::guard` is not one of them. With
    /// one guard it is not needed.
    pub fn default_guard(mut self, name: impl Into<String>) -> Self {
        self.default_guard = Some(name.into());
        self
    }
}

impl<U> DatabaseAuthProvider<U>
where
    U: Authenticatable + Model + Clone + Send + Sync + 'static,
    U::Id: SqlAuthId,
{
    /// One user type of an application that keeps several, whose users the
    /// `AuthConfig::provider` named `provider` finds:
    /// `DatabaseAuthProvider::<User>::for_provider("users")` and
    /// `DatabaseAuthProvider::<Admin>::for_provider("admins")`.
    ///
    /// The framework provider is named `auth:<provider>` and its command
    /// `auth:prune-tokens:<provider>`, so two types do not clash. Tokens go
    /// to the `auth_access_tokens` table, told apart by guard name, so both
    /// commands remove the expired tokens of the whole table. For one user
    /// type, `new()` keeps the names `auth` and `auth:prune-tokens`.
    pub fn for_provider(provider: &str) -> Self {
        // Names must be `'static`. This runs once per provider while the
        // application is built, so the leak is a few bytes.
        let name: &'static str = Box::leak(format!("auth:{provider}").into_boxed_str());
        let prune_command: &'static str =
            Box::leak(format!("{}:{provider}", PruneTokens::<U::Id>::NAME).into_boxed_str());
        let mut this = Self::new();
        this.name = name;
        this.prune_command = prune_command;
        this.user_provider = Some(provider.to_owned());
        this
    }
}

/// `chosen`, or the only database provider `config` declares.
fn user_provider_name(config: &AuthConfig, chosen: Option<&str>) -> Result<String, String> {
    if let Some(name) = chosen {
        return Ok(name.to_owned());
    }
    let databases: Vec<&str> = config
        .providers
        .iter()
        .filter(|(_, provider)| matches!(provider, ProviderConfig::Database(_)))
        .map(|(name, _)| name.as_str())
        .collect();
    match databases.as_slice() {
        [one] => Ok((*one).to_owned()),
        [] => Err("AuthConfig declares no database provider; add one with \
                   `AuthConfig::provider(name, DatabaseProviderConfig::new())`"
            .into()),
        many => Err(format!(
            "AuthConfig declares several database providers ({}); choose one with \
             `DatabaseAuthProvider::user_provider(name)`",
            many.join(", ")
        )),
    }
}

impl<U> Provider for DatabaseAuthProvider<U>
where
    U: Authenticatable + Model + Clone + Send + Sync + 'static,
    U::Id: Into<QueryValue>,
{
    fn name(&self) -> &'static str {
        self.name
    }

    fn dependencies(&self) -> &'static [&'static str] {
        #[cfg(feature = "session")]
        {
            &["session", "database"]
        }
        #[cfg(not(feature = "session"))]
        {
            &["database"]
        }
    }

    fn modes(&self) -> &'static [ExecutionMode] {
        &[ExecutionMode::Http]
    }

    fn register(&self, ctx: &mut RegisterContext<'_>) -> CoreResult<()> {
        let config = (*ctx.config::<AuthConfig>()?).clone();
        let user_provider = user_provider_name(&config, self.user_provider.as_deref())
            .map_err(FrameworkError::Configuration)?;
        let hasher = Hash::from_config(&*ctx.config::<HashConfig>()?)
            .map_err(|error| FrameworkError::Configuration(error.to_string()))?;
        ctx.bind(hasher.clone());
        let mut builder = AuthManager::<U>::builder(config)
            .database_provider(&user_provider, hasher)
            .map_err(FrameworkError::Configuration)?
            .credentials(self.credentials.clone());
        if self.user_provider.is_some() {
            builder = builder.only_provider(&user_provider);
        }
        if let Some(guard) = &self.default_guard {
            builder = builder.default_guard(guard);
        }
        for configure in &self.configurators {
            builder = configure(builder, ctx).map_err(FrameworkError::Configuration)?;
        }
        #[cfg(feature = "session")]
        let builder = builder.sessions(ctx.resolve::<SessionManager>()?);
        let manager = builder.build().map_err(FrameworkError::Configuration)?;
        ctx.bind(manager);
        Ok(())
    }

    fn commands(&self) -> Vec<Box<dyn nakara_core::Command>> {
        vec![Box::new(PruneTokens::named(
            self.prune_command,
            self.credentials.clone(),
            &["database"],
        ))]
    }
}

#[cfg(test)]
#[path = "../tests/unit/authentication.rs"]
mod tests;
