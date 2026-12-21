//! `session:prune`, provided by `SessionProvider::commands`. Run it from cron
//! or a scheduler; requests never prune.

use nakara_core::{
    BoxError, Command, CommandContext, CommandFuture, ExecutionMode, ProviderSelection,
};

use crate::{SessionConfig, StoreFactory, module::build};

pub fn session_commands(factories: Vec<(String, StoreFactory)>) -> Vec<Box<dyn Command>> {
    vec![Box::new(Prune(factories))]
}

struct Prune(Vec<(String, StoreFactory)>);

impl Command for Prune {
    fn name(&self) -> &'static str {
        "session:prune"
    }

    fn description(&self) -> &'static str {
        "Remove expired sessions from the session store"
    }

    fn mode(&self) -> Option<ExecutionMode> {
        Some(ExecutionMode::Console)
    }

    /// `SessionProvider` itself runs only in HTTP mode; selecting it starts
    /// the modules it depends on, such as `database` or `redis`, whose
    /// connections the driver uses.
    fn providers(&self) -> ProviderSelection {
        ProviderSelection::Only(&["session"])
    }

    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            if !ctx.args().is_empty() {
                return Err("usage: session:prune".into());
            }
            let config = (*ctx.app().config::<SessionConfig>()?).clone();
            let application = ctx.app().config::<nakara_core::ApplicationConfig>().ok();
            let app_key = application
                .as_deref()
                .map(nakara_core::ApplicationConfig::app_key);
            let manager = build(config, &self.0, ctx.container(), app_key).map_err(|error| -> BoxError {
                format!(
                    "session: {error}. session:prune starts only `session` and the providers it depends on; declare them with SessionProvider::new().depends_on(&[\"database\"]) (or \"redis\") in providers/mod.rs"
                )
                .into()
            })?;
            let driver = manager.driver();
            match manager.kind() {
                "cookie" => {
                    println!("driver `{driver}` keeps sessions in the cookie; nothing to prune");
                    return Ok(());
                }
                // A new process has its own, empty map.
                "array" => {
                    println!(
                        "driver `{driver}` keeps sessions in each process's memory; they are removed when read or when the process exits"
                    );
                    return Ok(());
                }
                _ => {}
            }
            let removed = manager
                .prune()
                .await
                .map_err(|error| -> BoxError { format!("driver `{driver}`: {error}").into() })?;
            println!("pruned driver `{driver}`: {removed} expired sessions removed");
            Ok(())
        })
    }
}
#[cfg(test)]
#[path = "../tests/unit/commands.rs"]
mod tests;
