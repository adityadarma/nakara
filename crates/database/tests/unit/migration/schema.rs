// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::DatabaseDriver;
use sea_query::{ColumnType, IntoColumnDef, Table};

fn sql(operation: &SchemaOperation, driver: DatabaseDriver) -> String {
    operation.sql(driver).unwrap()
}

#[test]
fn schema_maps_ids_and_indexes_for_each_backend() {
    for (backend, driver, expected) in [
        (
            DatabaseBackend::Sqlite,
            DatabaseDriver::Sqlite,
            ColumnType::Integer,
        ),
        (
            DatabaseBackend::Postgres,
            DatabaseDriver::Postgres,
            ColumnType::BigInteger,
        ),
        (
            DatabaseBackend::MySql,
            DatabaseDriver::Mysql,
            ColumnType::BigUnsigned,
        ),
    ] {
        let schema = SchemaBlueprint::new(backend);
        assert_eq!(
            schema.id().into_column_def().get_column_type(),
            Some(&expected)
        );
        assert_eq!(
            schema.id().into_column_def().get_column_type(),
            schema
                .foreign_id("owner_id")
                .into_column_def()
                .get_column_type()
        );
        let operations = schema.create("posts", |table| {
            table.id();
            table.string("title", 255).not_null().unique_key();
            table.foreign_id("owner_id");
            table.boolean("active", false);
            table.index("idx_posts_owner", "owner_id");
        });
        assert_eq!(
            operations.len(),
            if backend == DatabaseBackend::MySql {
                1
            } else {
                2
            }
        );
        let rendered = sql(&operations[0], driver);
        assert!(rendered.contains("title") && rendered.contains("owner_id"));
        if backend == DatabaseBackend::Sqlite {
            assert!(
                rendered.to_lowercase().contains("active")
                    && rendered.to_lowercase().contains("integer")
            );
        }
    }
}

#[test]
fn alter_sqlite_change_is_rejected_before_execution() {
    let schema = SchemaBlueprint::new(DatabaseBackend::Sqlite);
    let operation = schema
        .alter_builder("posts")
        .change_column(schema.big_integer("id"))
        .build()
        .pop()
        .unwrap();
    assert!(operation.sql(DatabaseDriver::Sqlite).is_err());
}

#[test]
fn create_and_alter_operations_compile_for_supported_dialects() {
    for (backend, driver) in [
        (DatabaseBackend::Sqlite, DatabaseDriver::Sqlite),
        (DatabaseBackend::Postgres, DatabaseDriver::Postgres),
        (DatabaseBackend::MySql, DatabaseDriver::Mysql),
    ] {
        let schema = SchemaBlueprint::new(backend);
        let create = schema
            .create_builder("events")
            .column(schema.id())
            .timestamps()
            .soft_deletes()
            .build();
        assert!(sql(&create[0], driver).contains("created_at"));
        let alter = schema
            .alter_builder("events")
            .add_column(schema.text("body"))
            .rename_column("body", "content")
            .build();
        assert!(
            alter
                .iter()
                .all(|operation| !sql(operation, driver).is_empty())
        );
    }
}

#[test]
fn seaquery_statements_remain_accepted_by_schema_builders() {
    let schema = SchemaBlueprint::new(DatabaseBackend::Sqlite);
    let operations = schema.create_table_with_index(
        "todos",
        Table::create().table("todos").col(schema.id()).to_owned(),
        "idx_todos_owner",
        "owner_id",
    );
    assert_eq!(operations.len(), 2);
}

#[test]
fn uuid_and_ulid_columns_are_not_primary_keys_unless_asked() {
    for (backend, driver) in [
        (DatabaseBackend::Sqlite, DatabaseDriver::Sqlite),
        (DatabaseBackend::Postgres, DatabaseDriver::Postgres),
        (DatabaseBackend::MySql, DatabaseDriver::Mysql),
    ] {
        let schema = SchemaBlueprint::new(backend);
        let plain = schema.create("tokens", |table| {
            table.id();
            table.uuid("public_id").unique_key();
            table.ulid("trace_id");
        });
        let rendered = sql(&plain[0], driver);
        assert_eq!(rendered.matches("PRIMARY KEY").count(), 1, "{rendered}");
        assert!(rendered.contains("public_id") && rendered.contains("trace_id"));

        let keyed = schema.create("orders", |table| {
            table.uuid("id").primary_key();
        });
        let rendered = sql(&keyed[0], driver);
        assert_eq!(rendered.matches("PRIMARY KEY").count(), 1, "{rendered}");
    }
}
