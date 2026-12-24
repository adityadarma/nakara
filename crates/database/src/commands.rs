use std::{sync::Arc, time::Duration};

use crate::{
    Database, DatabaseConfig, DatabaseResult, connect_pool, migration::Migrator,
    seeder::DatabaseSeeder,
};
use nakara_core::{
    Application, BoxError, Command, CommandContext, CommandFuture, ExecutionMode,
    NamedResourceError,
};

type MigratorFactory = dyn Fn() -> DatabaseResult<Migrator> + Send + Sync;
type DatabaseSeederFactory = dyn Fn() -> Vec<Box<dyn DatabaseSeeder>> + Send + Sync;

struct Sources {
    migrator: Box<MigratorFactory>,
    database_seeders: Box<DatabaseSeederFactory>,
}

/// `migrate`, `migrate:status`, `migrate:rollback`, and `db:seed`. The
/// `DatabaseProvider::commands` creates these commands from the explicitly
/// composed `DatabaseSource`s. `migrator` and `seeders` run only when one of
/// these commands is invoked. Every command uses the default connection or
/// `--connection <name>` from the application's `DatabaseConfig`, and runs
/// without the module lifecycle.
pub fn database_commands(
    migrator: impl Fn() -> DatabaseResult<Migrator> + Send + Sync + 'static,
    database_seeders: impl Fn() -> Vec<Box<dyn DatabaseSeeder>> + Send + Sync + 'static,
) -> Vec<Box<dyn Command>> {
    let sources = Arc::new(Sources {
        migrator: Box::new(migrator),
        database_seeders: Box::new(database_seeders),
    });
    #[allow(unused_mut)]
    let mut commands: Vec<Box<dyn Command>> = vec![
        Box::new(Migrate(sources.clone())),
        Box::new(MigrateStatus(sources.clone())),
        Box::new(MigrateRollback(sources.clone())),
        Box::new(DbSeed(sources)),
    ];
    #[cfg(feature = "scaffold")]
    commands.extend([
        Box::new(MakeMigration) as Box<dyn Command>,
        Box::new(MakeSeeder),
        Box::new(MakeModel),
        Box::new(MakeSessionTable),
        Box::new(MakeCacheTable),
        Box::new(MakeQueueTable),
        Box::new(MakeAccessTokenTable),
    ]);
    commands
}

/// Options of the database commands. `--lock-timeout` is accepted only by
/// the commands that take the migration lock.
#[derive(Debug, Default, PartialEq)]
struct Options<'a> {
    connection: Option<&'a str>,
    lock_timeout: Option<Duration>,
}

fn options<'a>(command: &str, args: &'a [String], locking: bool) -> Result<Options<'a>, BoxError> {
    let usage = || -> BoxError {
        if locking {
            format!("usage: {command} [--connection <name>] [--lock-timeout <seconds>]").into()
        } else {
            format!("usage: {command} [--connection <name>]").into()
        }
    };
    let mut options = Options::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (arg.as_str(), None),
        };
        let value = match inline {
            Some(value) => value,
            None => args.next().map(String::as_str).ok_or_else(usage)?,
        };
        if value.is_empty() {
            return Err(usage());
        }
        match flag {
            "--connection" if options.connection.is_none() => options.connection = Some(value),
            "--lock-timeout" if locking && options.lock_timeout.is_none() => {
                let seconds: u64 = value.parse().map_err(|_| {
                    format!(
                        "--lock-timeout must be a whole number of seconds; {}",
                        usage()
                    )
                })?;
                options.lock_timeout = Some(Duration::from_secs(seconds));
            }
            _ => return Err(usage()),
        }
    }
    Ok(options)
}

/// The migrator of the composed sources with the requested lock timeout.
fn migrator(sources: &Sources, options: &Options<'_>) -> DatabaseResult<Migrator> {
    let migrator = (sources.migrator)()?;
    Ok(match options.lock_timeout {
        Some(timeout) => migrator.lock_timeout(timeout),
        None => migrator,
    })
}

async fn database(app: &Application, connection: Option<&str>) -> Result<Database, BoxError> {
    let config = app.config::<DatabaseConfig>()?;
    let selected = match connection {
        Some(name) => config
            .connections
            .get(name)
            .ok_or_else(|| NamedResourceError::not_defined("database connection", name))?,
        None => config.default_connection()?.1,
    };
    Ok(Database::new(connect_pool(selected).await?))
}

struct Migrate(Arc<Sources>);

impl Command for Migrate {
    fn name(&self) -> &'static str {
        "migrate"
    }
    fn description(&self) -> &'static str {
        "Run pending migrations, optionally through one file/ID: migrate [<migration>] [--connection <name>] [--lock-timeout <seconds>]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let (target, flags) = command_target(ctx.args())?;
            let options = options(self.name(), &flags, true)?;
            let migrator = migrator(&self.0, &options)?;
            let db = database(ctx.app(), options.connection).await?;
            let ran = match target {
                Some(target) => migrator.up_to(&db, target).await?,
                None => migrator.up(&db).await?,
            };
            if ran.is_empty() {
                println!("no pending migrations");
            }
            for name in ran {
                println!("migrated: {name}");
            }
            Ok(())
        })
    }
}

struct MigrateStatus(Arc<Sources>);

impl Command for MigrateStatus {
    fn name(&self) -> &'static str {
        "migrate:status"
    }
    fn description(&self) -> &'static str {
        "Show migration status: migrate:status [--connection <name>]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let options = options(self.name(), ctx.args(), false)?;
            for migration in (self.0.migrator)()?
                .status(&database(ctx.app(), options.connection).await?)
                .await?
            {
                match migration.batch {
                    Some(batch) => println!("[batch {batch}] {}", migration.name),
                    None => println!("[pending] {}", migration.name),
                }
            }
            Ok(())
        })
    }
}

struct MigrateRollback(Arc<Sources>);

impl Command for MigrateRollback {
    fn name(&self) -> &'static str {
        "migrate:rollback"
    }
    fn description(&self) -> &'static str {
        "Roll back latest batch: migrate:rollback [--connection <name>] [--lock-timeout <seconds>]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let options = options(self.name(), ctx.args(), true)?;
            let ran = migrator(&self.0, &options)?
                .rollback(&database(ctx.app(), options.connection).await?)
                .await?;
            if ran.is_empty() {
                println!("nothing to roll back");
            }
            for name in ran {
                println!("rolled back: {name}");
            }
            Ok(())
        })
    }
}

struct DbSeed(Arc<Sources>);

impl Command for DbSeed {
    fn name(&self) -> &'static str {
        "db:seed"
    }
    fn description(&self) -> &'static str {
        "Run database seeders, or one named seeder: db:seed [<seeder>] [--connection <name>]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let (target, flags) = command_target(ctx.args())?;
            let options = options(self.name(), &flags, false)?;
            let db = database(ctx.app(), options.connection).await?;
            let seeders = (self.0.database_seeders)();
            match target {
                Some(target) => {
                    crate::seeder::seed_database_named(&db, ctx.app(), &seeders, target).await?
                }
                None => crate::seeder::seed_database(&db, ctx.app(), &seeders).await?,
            }
            println!("seeders completed");
            Ok(())
        })
    }
}

fn command_target(args: &[String]) -> Result<(Option<&str>, Vec<String>), BoxError> {
    let mut target = None;
    let mut flags = Vec::new();
    let mut values_flag = false;
    for arg in args {
        if values_flag {
            flags.push(arg.clone());
            values_flag = false;
        } else if matches!(arg.as_str(), "--connection" | "--lock-timeout") {
            flags.push(arg.clone());
            values_flag = true;
        } else if arg.starts_with("--") {
            flags.push(arg.clone());
        } else if target.replace(arg.as_str()).is_some() {
            return Err("only one migration or seeder target may be provided".into());
        }
    }
    Ok((target, flags))
}

#[cfg(feature = "scaffold")]
struct MakeMigration;
#[cfg(feature = "scaffold")]
impl Command for MakeMigration {
    fn name(&self) -> &'static str {
        "make:migration"
    }
    fn description(&self) -> &'static str {
        "Create and register a migration: make:migration <name>"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let [name] = ctx.args() else {
                return Err("usage: make:migration <name>".into());
            };
            let root = crate::scaffold::application_root()?;
            let file =
                crate::scaffold::make_migration(name, &crate::scaffold::migration_path(&root)?)?;
            println!("Created and registered {}.", file.display());
            Ok(())
        })
    }
}

#[cfg(feature = "scaffold")]
struct MakeSeeder;
#[cfg(feature = "scaffold")]
impl Command for MakeSeeder {
    fn name(&self) -> &'static str {
        "make:seeder"
    }
    fn description(&self) -> &'static str {
        "Create and register a seeder: make:seeder <name>"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let [name] = ctx.args() else {
                return Err("usage: make:seeder <name>".into());
            };
            let root = crate::scaffold::application_root()?;
            let file = crate::scaffold::make_seeder(name, &crate::scaffold::seeder_path(&root)?)?;
            println!("Created and registered {}.", file.display());
            Ok(())
        })
    }
}
#[cfg(feature = "scaffold")]
struct MakeModel;
#[cfg(feature = "scaffold")]
impl Command for MakeModel {
    fn name(&self) -> &'static str {
        "make:model"
    }
    fn description(&self) -> &'static str {
        "Create a model: make:model [name] [table] [--module <module>]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let root = crate::scaffold::application_root()?;
            crate::scaffold::make_model(&root, ctx.args())
        })
    }
}
#[cfg(feature = "scaffold")]
struct MakeSessionTable;
#[cfg(feature = "scaffold")]
impl Command for MakeSessionTable {
    fn name(&self) -> &'static str {
        "make:session-table"
    }
    fn description(&self) -> &'static str {
        "Create and register the migration of the database session table: make:session-table [table]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let table = match ctx.args() {
                [] => None,
                [table] => Some(table.as_str()),
                _ => return Err("usage: make:session-table [table]".into()),
            };
            let root = crate::scaffold::application_root()?;
            let file = crate::scaffold::make_session_table(
                table,
                &crate::scaffold::migration_path(&root)?,
            )?;
            println!("Created and registered {}.", file.display());
            Ok(())
        })
    }
}

#[cfg(feature = "scaffold")]
struct MakeCacheTable;
#[cfg(feature = "scaffold")]
impl Command for MakeCacheTable {
    fn name(&self) -> &'static str {
        "make:cache-table"
    }
    fn description(&self) -> &'static str {
        "Create and register the migration of the database cache table: make:cache-table [table]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let table = match ctx.args() {
                [] => None,
                [table] => Some(table.as_str()),
                _ => return Err("usage: make:cache-table [table]".into()),
            };
            let root = crate::scaffold::application_root()?;
            let file =
                crate::scaffold::make_cache_table(table, &crate::scaffold::migration_path(&root)?)?;
            println!("Created and registered {}.", file.display());
            Ok(())
        })
    }
}
#[cfg(feature = "scaffold")]
struct MakeAccessTokenTable;
#[cfg(feature = "scaffold")]
impl Command for MakeAccessTokenTable {
    fn name(&self) -> &'static str {
        "make:access-token-table"
    }
    fn description(&self) -> &'static str {
        "Create and register the migration of the access token table: make:access-token-table [table] [--uuid|--ulid]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            const USAGE: &str = "usage: make:access-token-table [table] [--uuid|--ulid]";
            let mut table = None;
            let mut key = None;
            for arg in ctx.args() {
                let chosen = match arg.as_str() {
                    "--uuid" => Some(crate::scaffold::UserKey::Uuid),
                    "--ulid" => Some(crate::scaffold::UserKey::Ulid),
                    option if option.starts_with('-') => {
                        return Err(format!("unknown option `{option}`; {USAGE}").into());
                    }
                    name => {
                        if table.replace(name).is_some() {
                            return Err(USAGE.into());
                        }
                        None
                    }
                };
                if let Some(chosen) = chosen
                    && key.replace(chosen).is_some()
                {
                    return Err("choose only one of `--uuid` and `--ulid`".into());
                }
            }
            let root = crate::scaffold::application_root()?;
            let file = crate::scaffold::make_access_token_table(
                table,
                key.unwrap_or_default(),
                &crate::scaffold::migration_path(&root)?,
            )?;
            println!("Created and registered {}.", file.display());
            Ok(())
        })
    }
}
#[cfg(feature = "scaffold")]
struct MakeQueueTable;
#[cfg(feature = "scaffold")]
impl Command for MakeQueueTable {
    fn name(&self) -> &'static str {
        "make:queue-table"
    }
    fn description(&self) -> &'static str {
        "Create and register the migration of the database queue table: make:queue-table [table]"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let table = match ctx.args() {
                [] => None,
                [table] => Some(table.as_str()),
                _ => return Err("usage: make:queue-table [table]".into()),
            };
            let root = crate::scaffold::application_root()?;
            let file =
                crate::scaffold::make_queue_table(table, &crate::scaffold::migration_path(&root)?)?;
            println!("Created and registered {}.", file.display());
            Ok(())
        })
    }
}
#[cfg(test)]
#[path = "../tests/unit/commands.rs"]
mod tests;
