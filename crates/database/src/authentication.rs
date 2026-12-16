use std::sync::Arc;

use nakara_authentication::{
    AuthConfig, AuthError, AuthFuture, AuthManager, AuthManagerBuilder, Authenticatable,
    CredentialStore, DatabaseProviderConfig, ProviderConfig, PruneTokens, UserProvider,
};
use nakara_core::{ExecutionMode, FrameworkError, Module, RegisterContext, Result as CoreResult};
use nakara_hash::{Hash, HashConfig};
#[cfg(feature = "session")]
use nakara_session::SessionManager;

use crate::{Conditions, Model, QueryValue};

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
pub struct DatabaseAuthModule<U: Authenticatable> {
    provider: String,
    credentials: Arc<dyn CredentialStore<U::Id>>,
}

impl<U> DatabaseAuthModule<U>
where
    U: Authenticatable + Model + Clone + Send + Sync + 'static,
    U::Id: Into<QueryValue>,
{
    /// `provider` is the `DatabaseProviderConfig` name declared in `AuthConfig`.
    pub fn new(
        provider: impl Into<String>,
        credentials: impl CredentialStore<U::Id> + 'static,
    ) -> Self {
        Self {
            provider: provider.into(),
            credentials: Arc::new(credentials),
        }
    }
}

impl<U> Module for DatabaseAuthModule<U>
where
    U: Authenticatable + Model + Clone + Send + Sync + 'static,
    U::Id: Into<QueryValue>,
{
    fn name(&self) -> &'static str {
        "auth"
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
        let hasher = Hash::from_config(&*ctx.config::<HashConfig>()?)
            .map_err(|error| FrameworkError::Configuration(error.to_string()))?;
        ctx.bind(hasher.clone());
        let builder = AuthManager::<U>::builder(config)
            .database_provider(&self.provider, hasher)
            .map_err(FrameworkError::Configuration)?
            .credentials(self.credentials.clone());
        #[cfg(feature = "session")]
        let builder = builder.sessions(ctx.resolve::<SessionManager>()?);
        let manager = builder.build().map_err(FrameworkError::Configuration)?;
        ctx.bind(manager);
        Ok(())
    }

    fn commands(&self) -> Vec<Box<dyn nakara_core::Command>> {
        vec![Box::new(PruneTokens::new(
            self.credentials.clone(),
            &["database"],
        ))]
    }
}
