// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::{ConnectionConfig, connect_pool};
use sea_query::{ColumnDef, Table};

struct CreateExample;

impl Migration for CreateExample {
    fn name(&self) -> &'static str {
        "20261124_000001_create_example"
    }

    fn up(&self, _: &SchemaBlueprint) -> Vec<SchemaOperation> {
        vec![SchemaOperation::CreateTable(
            Table::create()
                .table("example")
                .col(ColumnDef::new("id").integer().primary_key())
                .to_owned(),
        )]
    }

    fn down(&self, _: &SchemaBlueprint) -> Vec<SchemaOperation> {
        vec![SchemaOperation::DropTable(
            Table::drop().table("example").to_owned(),
        )]
    }
}

struct Broken;

impl Migration for Broken {
    fn name(&self) -> &'static str {
        "20261124_000002_broken"
    }

    fn up(&self, _: &SchemaBlueprint) -> Vec<SchemaOperation> {
        vec![
            SchemaOperation::CreateTable(
                Table::create()
                    .table("partial")
                    .col(ColumnDef::new("id").integer())
                    .to_owned(),
            ),
            SchemaOperation::CreateTable(
                Table::create()
                    .table("partial")
                    .col(ColumnDef::new("id").integer())
                    .to_owned(),
            ),
        ]
    }

    fn down(&self, _: &SchemaBlueprint) -> Vec<SchemaOperation> {
        vec![SchemaOperation::DropTable(
            Table::drop().table("partial").to_owned(),
        )]
    }
}

struct CreateSecond;
impl Migration for CreateSecond {
    fn name(&self) -> &'static str {
        "20261124_000002_create_second"
    }
    fn up(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema.create("second", |table| {
            table.id();
        })
    }
    fn down(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema.drop_table("second")
    }
}

struct ChangeExample;

impl Migration for ChangeExample {
    fn name(&self) -> &'static str {
        "20261124_000002_change_example"
    }

    fn up(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema
            .alter_builder("example")
            .change_column(schema.big_integer("id"))
            .build()
    }

    fn down(&self, schema: &SchemaBlueprint) -> Vec<SchemaOperation> {
        schema
            .alter_builder("example")
            .change_column(schema.integer("id"))
            .build()
    }
}

async fn database(url: &str) -> Database {
    Database::new(
        connect_pool(
            &ConnectionConfig::new(DatabaseDriver::Sqlite)
                .url(url)
                .max_connections(1),
        )
        .await
        .unwrap(),
    )
}

#[tokio::test]
async fn applies_reports_and_rolls_back_migrations() {
    let db = database("sqlite::memory:").await;
    let migrator = Migrator::new(vec![Box::new(CreateExample)]).unwrap();
    assert_eq!(migrator.status(&db).await.unwrap()[0].batch, None);
    assert_eq!(migrator.up(&db).await.unwrap(), [CreateExample.name()]);
    assert!(migrator.up(&db).await.unwrap().is_empty());
    assert_eq!(migrator.status(&db).await.unwrap()[0].batch, Some(1));
    assert_eq!(
        migrator.rollback(&db).await.unwrap(),
        [CreateExample.name()]
    );
    assert_eq!(migrator.status(&db).await.unwrap()[0].batch, None);
}

#[tokio::test]
async fn applies_pending_migrations_through_a_named_target() {
    let db = database("sqlite::memory:").await;
    let migrator = Migrator::new(vec![Box::new(CreateExample), Box::new(CreateSecond)]).unwrap();
    assert_eq!(
        migrator.up_to(&db, CreateExample.name()).await.unwrap(),
        [CreateExample.name()]
    );
    let status = migrator.status(&db).await.unwrap();
    assert_eq!(status[0].batch, Some(1));
    assert_eq!(status[1].batch, None);
    assert!(
        migrator
            .up_to(&db, "missing")
            .await
            .unwrap_err()
            .to_string()
            .contains("not registered")
    );
}

#[tokio::test]
async fn failure_rolls_back_sqlite_schema_and_history() {
    let db = database("sqlite::memory:").await;
    let migrator = Migrator::new(vec![Box::new(CreateExample), Box::new(Broken)]).unwrap();
    assert!(migrator.up(&db).await.is_err());
    let status = migrator.status(&db).await.unwrap();
    assert_eq!(status[0].batch, Some(1));
    assert_eq!(status[1].batch, None);
    assert!(
        db.fetch_optional(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'partial'",
            [],
        )
        .await
        .unwrap()
        .is_none()
    );
}

#[tokio::test]
async fn rejects_sqlite_type_changes_before_ddl() {
    let db = database("sqlite::memory:").await;
    Migrator::new(vec![Box::new(CreateExample)])
        .unwrap()
        .up(&db)
        .await
        .unwrap();
    let migrator = Migrator::new(vec![Box::new(CreateExample), Box::new(ChangeExample)]).unwrap();
    assert!(
        migrator
            .up(&db)
            .await
            .unwrap_err()
            .to_string()
            .contains("SQLite cannot change")
    );
    assert_eq!(migrator.status(&db).await.unwrap()[1].batch, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sqlite_file_runners_take_turns() {
    let directory = std::env::temp_dir().join(format!(
        "nakara-migration-lock-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&directory).unwrap();
    let url = format!("sqlite://{}?mode=rwc", directory.join("app.db").display());
    let first = database(&url).await;
    let second = database(&url).await;
    let run = |db: Database| async move {
        Migrator::new(vec![Box::new(CreateExample)])
            .unwrap()
            .up(&db)
            .await
    };
    let (first, second) = tokio::join!(run(first), run(second));
    assert_eq!(first.unwrap().len() + second.unwrap().len(), 1);
    assert!(directory.join("app.db.migrate.lock").is_file());
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn migration_events_report_each_run_with_batch_and_duration() {
    use std::sync::{Arc, Mutex};

    let db = database("sqlite::memory:").await;
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    db.pool()
        .events()
        .listen(move |event| sink.lock().unwrap().push(event.clone()));
    let migrator = Migrator::new(vec![Box::new(CreateExample), Box::new(Broken)]).unwrap();
    assert!(migrator.up(&db).await.is_err());
    migrator.rollback(&db).await.unwrap();

    let events = events.lock().unwrap();
    let migrations: Vec<_> = events
        .iter()
        .filter(|event| {
            matches!(
                event,
                DatabaseEvent::MigrationStarted { .. }
                    | DatabaseEvent::MigrationFinished { .. }
                    | DatabaseEvent::MigrationFailed { .. }
            )
        })
        .collect();
    assert!(matches!(
        migrations[0],
        DatabaseEvent::MigrationStarted { migration, direction: MigrationDirection::Up, .. }
            if *migration == CreateExample.name()
    ));
    assert!(matches!(
        migrations[1],
        DatabaseEvent::MigrationFinished {
            batch: 1,
            direction: MigrationDirection::Up,
            ..
        }
    ));
    assert!(matches!(
        migrations[2],
        DatabaseEvent::MigrationStarted { migration, .. } if *migration == Broken.name()
    ));
    assert!(matches!(
        migrations[3],
        DatabaseEvent::MigrationFailed { migration, direction: MigrationDirection::Up, .. }
            if *migration == Broken.name()
    ));
    assert!(matches!(
        migrations[5],
        DatabaseEvent::MigrationFinished {
            batch: 1,
            direction: MigrationDirection::Down,
            ..
        }
    ));
}
