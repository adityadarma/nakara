//! `auth:prune-tokens`: deletes expired access tokens. Run it from cron or a
//! scheduler; requests never prune. Tokens without an expiry are kept.

use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use nakara_core::{
    BoxError, Command, CommandContext, CommandFuture, ExecutionMode, ProviderSelection,
};

use crate::CredentialStore;

/// Provided by the module that owns the `CredentialStore`. `providers` names the
/// providers the store needs at run time, for example `&["database"]`.
pub struct PruneTokens<I: Clone + Send + Sync + 'static> {
    name: &'static str,
    store: Arc<dyn CredentialStore<I>>,
    providers: &'static [&'static str],
}

impl<I: Clone + Send + Sync + 'static> PruneTokens<I> {
    pub const NAME: &'static str = "auth:prune-tokens";

    /// The command `auth:prune-tokens`.
    pub fn new(store: Arc<dyn CredentialStore<I>>, providers: &'static [&'static str]) -> Self {
        Self::named(Self::NAME, store, providers)
    }

    /// The same command under another name, for an application that keeps
    /// the tokens of each user type in its own store, such as
    /// `auth:prune-tokens:admins`. A command name is registered once.
    pub fn named(
        name: &'static str,
        store: Arc<dyn CredentialStore<I>>,
        providers: &'static [&'static str],
    ) -> Self {
        Self {
            name,
            store,
            providers,
        }
    }
}

impl<I: Clone + Send + Sync + 'static> Command for PruneTokens<I> {
    fn name(&self) -> &'static str {
        self.name
    }

    fn description(&self) -> &'static str {
        "Remove expired access tokens from the credential store"
    }

    fn mode(&self) -> Option<ExecutionMode> {
        Some(ExecutionMode::Console)
    }

    fn providers(&self) -> ProviderSelection {
        ProviderSelection::Only(self.providers)
    }

    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            if !ctx.args().is_empty() {
                return Err(format!("usage: {}", self.name).into());
            }
            let before = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs() as i64;
            let removed = self
                .store
                .prune(before)
                .await
                .map_err(|error| -> BoxError { format!("{}: {error}", self.name).into() })?;
            println!("pruned {removed} expired access tokens");
            Ok(())
        })
    }
}
