// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::{
    ConnectionConfig, DatabaseDriver,
    migration::{Migration, SchemaBlueprint, SchemaOperation},
};
use std::sync::{Arc, Mutex};

struct CreateExample;
impl Migration for CreateExample {
    fn name(&self) -> &'static str {
        "20261124_000001_create_example"
    }
    fn up(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema.create("example", |table| {
            table.id();
        })
    }
    fn down(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema.drop_table("example")
    }
}

fn migrator() -> DatabaseResult<Migrator> {
    Migrator::new(vec![Box::new(CreateExample)])
}

#[tokio::test]
async fn migrations_are_independent_per_named_connection() {
    use crate::{ConnectionConfig, DatabaseDriver};
    use nakara_core::{Application, CommandContext, Container};

    let directory = std::env::temp_dir().join(format!(
        "nakara-migrate-connections-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let url = |name: &str| {
        format!(
            "sqlite://{}?mode=rwc",
            directory.join(format!("{name}.db")).to_string_lossy()
        )
    };
    let config = DatabaseConfig::new("main")
        .connection(
            "main",
            ConnectionConfig::new(DatabaseDriver::Sqlite).url(url("main")),
        )
        .connection(
            "reporting",
            ConnectionConfig::new(DatabaseDriver::Sqlite).url(url("reporting")),
        );
    let loaded = config.clone();
    let app = Application::builder()
        .config(move || Ok::<_, String>(loaded.clone()))
        .build()
        .await
        .unwrap();
    let commands = database_commands(migrator, Vec::new);
    let migrate = commands
        .iter()
        .find(|command| command.name() == "migrate")
        .unwrap();
    let container = Container::new();

    let main_args = Vec::<String>::new();
    migrate
        .run(CommandContext::new(&app, &container, None, &main_args))
        .await
        .unwrap();
    let main = Database::new(connect_pool(&config.connections["main"]).await.unwrap());
    let reporting = Database::new(
        connect_pool(&config.connections["reporting"])
            .await
            .unwrap(),
    );
    assert!(
        migrator().unwrap().status(&main).await.unwrap()[0]
            .batch
            .is_some()
    );
    assert!(
        migrator().unwrap().status(&reporting).await.unwrap()[0]
            .batch
            .is_none()
    );

    let reporting_args = vec!["--connection=reporting".to_owned()];
    migrate
        .run(CommandContext::new(&app, &container, None, &reporting_args))
        .await
        .unwrap();
    assert!(
        migrator().unwrap().status(&reporting).await.unwrap()[0]
            .batch
            .is_some()
    );

    let unknown_args = vec!["--connection".to_owned(), "missing".to_owned()];
    let error = migrate
        .run(CommandContext::new(&app, &container, None, &unknown_args))
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("database connection `missing` is not defined")
    );

    let bad_args = vec!["--connection".to_owned()];
    let error = migrate
        .run(CommandContext::new(&app, &container, None, &bad_args))
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "usage: migrate [--connection <name>] [--lock-timeout <seconds>]"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn parses_connection_and_lock_timeout() {
    let args = |items: &[&str]| {
        items
            .iter()
            .map(|item| (*item).to_owned())
            .collect::<Vec<_>>()
    };
    let parsed = args(&["--connection", "pgsql", "--lock-timeout=5"]);
    assert_eq!(
        options("migrate", &parsed, true).unwrap(),
        Options {
            connection: Some("pgsql"),
            lock_timeout: Some(Duration::from_secs(5)),
        }
    );
    let parsed = args(&["--lock-timeout", "0"]);
    assert_eq!(
        options("migrate", &parsed, true).unwrap().lock_timeout,
        Some(Duration::ZERO)
    );
    for bad in [
        args(&["--lock-timeout", "soon"]),
        args(&["--lock-timeout"]),
        args(&["--connection=a", "--connection=b"]),
        args(&["extra"]),
    ] {
        assert!(options("migrate", &bad, true).is_err(), "{bad:?}");
    }
    // Status and seeding take no lock, so they reject the option.
    assert_eq!(
        options("db:seed", &args(&["--lock-timeout=5"]), false)
            .unwrap_err()
            .to_string(),
        "usage: db:seed [--connection <name>]"
    );
}

#[test]
fn parses_one_migration_or_seeder_target_alongside_flags() {
    let args = |items: &[&str]| {
        items
            .iter()
            .map(|item| (*item).to_owned())
            .collect::<Vec<_>>()
    };
    let input = args(&[
        "20261124_000001_create_example",
        "--connection",
        "reporting",
        "--lock-timeout=5",
    ]);
    let (target, flags) = command_target(&input).unwrap();
    assert_eq!(target, Some("20261124_000001_create_example"));
    assert_eq!(
        flags,
        args(&["--connection", "reporting", "--lock-timeout=5"])
    );
    assert!(command_target(&args(&["one", "two"])).is_err());
}

struct RecordingSeeder {
    name: &'static str,
    calls: Arc<Mutex<Vec<&'static str>>>,
}
impl DatabaseSeeder for RecordingSeeder {
    fn name(&self) -> &'static str {
        self.name
    }
    fn run<'a>(
        &'a self,
        _: &'a Database,
        _: &'a Application,
    ) -> crate::seeder::DatabaseSeedFuture<'a> {
        Box::pin(async move {
            self.calls.lock().unwrap().push(self.name);
            Ok(())
        })
    }
}

#[tokio::test]
async fn named_seeder_runs_only_its_target_and_rejects_unknown_names() {
    let config = DatabaseConfig::new("main").connection(
        "main",
        ConnectionConfig::new(DatabaseDriver::Sqlite).url("sqlite::memory:"),
    );
    let loaded = config.clone();
    let app = Application::builder()
        .config(move || Ok::<_, String>(loaded.clone()))
        .build()
        .await
        .unwrap();
    let db = Database::new(connect_pool(&config.connections["main"]).await.unwrap());
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seeders: Vec<Box<dyn DatabaseSeeder>> = vec![
        Box::new(RecordingSeeder {
            name: "Roles",
            calls: calls.clone(),
        }),
        Box::new(RecordingSeeder {
            name: "Users",
            calls: calls.clone(),
        }),
    ];
    crate::seeder::seed_database_named(&db, &app, &seeders, "Roles")
        .await
        .unwrap();
    assert_eq!(*calls.lock().unwrap(), vec!["Roles"]);
    assert!(
        crate::seeder::seed_database_named(&db, &app, &seeders, "Missing")
            .await
            .unwrap_err()
            .to_string()
            .contains("not registered")
    );
}

#[test]
fn provides_database_commands_without_lifecycle() {
    let commands = database_commands(migrator, Vec::new);
    let names: Vec<_> = commands.iter().map(|command| command.name()).collect();
    #[allow(unused_mut)]
    let mut expected = vec!["migrate", "migrate:status", "migrate:rollback", "db:seed"];
    #[cfg(feature = "scaffold")]
    expected.extend([
        "make:migration",
        "make:seeder",
        "make:model",
        "make:session-table",
        "make:cache-table",
        "make:queue-table",
        "make:access-token-table",
    ]);
    assert_eq!(names, expected);
    assert!(commands.iter().all(|command| command.mode().is_none()));
}

#[cfg(feature = "hash")]
struct HashingSeeder {
    hashed: Arc<Mutex<Option<String>>>,
}
#[cfg(feature = "hash")]
impl DatabaseSeeder for HashingSeeder {
    fn name(&self) -> &'static str {
        "hashing"
    }
    fn run<'a>(
        &'a self,
        _: &'a Database,
        _: &'a Application,
    ) -> crate::seeder::DatabaseSeedFuture<'a> {
        Box::pin(async move {
            let mut value = "password123".to_owned();
            crate::hashing::hash_value(&mut value).await?;
            *self.hashed.lock().unwrap() = Some(value);
            Ok(())
        })
    }
}

#[cfg(feature = "hash")]
#[tokio::test]
async fn db_seed_gives_hashed_columns_their_hasher() {
    use nakara_core::{CommandContext, Container};

    let config = DatabaseConfig::new("main").connection(
        "main",
        ConnectionConfig::new(DatabaseDriver::Sqlite).url("sqlite::memory:"),
    );
    let loaded = config.clone();
    let app = Application::builder()
        .config(move || Ok::<_, String>(loaded.clone()))
        .build()
        .await
        .unwrap();
    let hashed = Arc::new(Mutex::new(None));
    let seeded = hashed.clone();
    let commands = database_commands(migrator, move || {
        vec![Box::new(HashingSeeder {
            hashed: seeded.clone(),
        }) as Box<dyn DatabaseSeeder>]
    });
    let seed = commands
        .iter()
        .find(|command| command.name() == "db:seed")
        .unwrap();
    let container = Container::new();
    let args = Vec::<String>::new();
    seed.run(CommandContext::new(&app, &container, None, &args))
        .await
        .unwrap();
    let value = hashed.lock().unwrap().clone().unwrap();
    assert!(value.starts_with("$argon2id$"), "{value}");
}
