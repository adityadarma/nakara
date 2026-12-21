//! `cache:clear [store]` and `cache:prune [store]`, provided by
//! `CacheProvider::commands`. Both start only the `cache` module and its
//! dependencies, and use the default store unless one is named.

use nakara_core::{
    BoxError, Command, CommandContext, CommandFuture, ExecutionMode, ProviderSelection,
};

use crate::{Cache, CacheManager, Operation, Unsupported};

pub fn cache_commands() -> Vec<Box<dyn Command>> {
    vec![
        Box::new(Maintenance(Operation::Clear)),
        Box::new(Maintenance(Operation::Prune)),
    ]
}

struct Maintenance(Operation);

impl Command for Maintenance {
    fn name(&self) -> &'static str {
        match self.0 {
            Operation::Clear => "cache:clear",
            Operation::Prune => "cache:prune",
        }
    }

    fn description(&self) -> &'static str {
        match self.0 {
            Operation::Clear => "Remove every entry of a cache store: cache:clear [store]",
            Operation::Prune => "Remove expired entries of a cache store: cache:prune [store]",
        }
    }

    fn mode(&self) -> Option<ExecutionMode> {
        Some(ExecutionMode::Console)
    }

    fn providers(&self) -> ProviderSelection {
        ProviderSelection::Only(&["cache"])
    }

    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let requested = match ctx.args() {
                [] => None,
                [name] => Some(name.as_str()),
                _ => return Err(format!("usage: {} [store]", self.name()).into()),
            };
            let manager = ctx
                .container()
                .get::<CacheManager>()
                .ok_or("CacheManager is not registered; add CacheProvider to the providers")?;
            let name = requested.unwrap_or(manager.default_name());
            let store = manager.store(name)?;
            // An in-process store lives in each process's memory; this
            // command runs in a new process with an empty one.
            if manager.kind(name) == Some("array") {
                println!(
                    "store `{name}` keeps entries in each process's memory; restart the processes that use it to {}",
                    match self.0 {
                        Operation::Clear => "clear it",
                        Operation::Prune => "drop its expired entries",
                    }
                );
                return Ok(());
            }
            let removed = run(self.0, store.as_ref())
                .await
                .map_err(|error| -> BoxError {
                    match error.downcast_ref::<Unsupported>() {
                        Some(unsupported) => format!("store `{name}`: {unsupported}").into(),
                        None => format!("store `{name}`: {error}").into(),
                    }
                })?;
            match self.0 {
                Operation::Clear => println!("cleared store `{name}`: {removed} entries removed"),
                Operation::Prune => {
                    println!("pruned store `{name}`: {removed} expired entries removed")
                }
            }
            Ok(())
        })
    }
}

async fn run(operation: Operation, store: &dyn Cache) -> anyhow::Result<u64> {
    match operation {
        Operation::Clear => store.clear().await,
        Operation::Prune => store.prune().await,
    }
}
#[cfg(test)]
#[path = "../tests/unit/commands.rs"]
mod tests;
