use sea_query::{
    Alias, ColumnDef, ForeignKey, ForeignKeyAction, Index, IntoColumnDef, SimpleExpr, Table,
    TableAlterStatement, TableCreateStatement,
};

use super::{DatabaseBackend, SchemaOperation};

/// Column and index mapping for SQLite, PostgreSQL, and MySQL/MariaDB.
/// This policy preserves the DDL shape of the application's initial migrations.
#[derive(Clone, Copy)]
pub struct SchemaBlueprint {
    backend: DatabaseBackend,
}

/// Column builder with by-value chaining. Can be passed directly to `Table::col()`.
pub struct ColumnBlueprint(ColumnDef);

/// Table builder with portable columns and indexes.
pub struct CreateTableBlueprint {
    schema: SchemaBlueprint,
    name: String,
    table: TableCreateStatement,
    indexes: Vec<(String, String)>,
}

impl CreateTableBlueprint {
    pub fn column(mut self, column: impl IntoColumnDef) -> Self {
        self.table.col(column);
        self
    }

    /// Add nullable created_at and updated_at without database defaults.
    pub fn timestamps(self) -> Self {
        let schema = self.schema;
        self.column(schema.timestamp("created_at").nullable())
            .column(schema.timestamp("updated_at").nullable())
    }

    /// Add nullable deleted_at for soft deletes; NULL means not deleted.
    pub fn soft_deletes(self) -> Self {
        let schema = self.schema;
        self.column(schema.timestamp("deleted_at").nullable())
    }

    /// Add nullable Unix epoch seconds as BIGINT without database defaults.
    pub fn epoch_timestamps(self) -> Self {
        let schema = self.schema;
        self.column(schema.epoch_time("created_at").nullable())
            .column(schema.epoch_time("updated_at").nullable())
    }

    /// Nullable Unix epoch seconds for soft deletes.
    pub fn epoch_soft_deletes(self) -> Self {
        let schema = self.schema;
        self.column(schema.epoch_time("deleted_at").nullable())
    }

    pub fn foreign_key(
        mut self,
        name: &str,
        column: &str,
        referenced: &str,
        cascade: bool,
    ) -> Self {
        self.table.foreign_key(
            &mut self
                .schema
                .foreign_key(name, &self.name, column, referenced, cascade),
        );
        self
    }

    pub fn index(mut self, name: &str, column: &str) -> Self {
        self.indexes.push((name.into(), column.into()));
        self
    }

    pub fn build(mut self) -> Vec<SchemaOperation> {
        let mut operations = Vec::new();
        for (name, column) in &self.indexes {
            if self.schema.backend == DatabaseBackend::MySql {
                self.table
                    .index(Index::create().name(name.clone()).col(Alias::new(column)));
            }
        }
        operations.push(SchemaOperation::CreateTable(self.table));
        if self.schema.backend != DatabaseBackend::MySql {
            for (name, column) in self.indexes {
                operations.push(SchemaOperation::CreateIndex(
                    Index::create()
                        .name(name)
                        .table(Alias::new(&self.name))
                        .col(Alias::new(column))
                        .to_owned(),
                ));
            }
        }
        operations
    }
}

/// Each change uses its own ALTER TABLE for SQLite compatibility.
pub struct AlterTableBlueprint {
    name: String,
    operations: Vec<SchemaOperation>,
}

/// Definition passed to `SchemaBlueprint::create`. Column methods register
/// immediately and return a mutable definition for one-line modifiers.
pub struct CreateTableDefinition {
    schema: SchemaBlueprint,
    columns: Vec<ColumnDef>,
    foreign_keys: Vec<(String, String, String, bool)>,
    indexes: Vec<(String, String)>,
}

impl CreateTableDefinition {
    fn column(&mut self, column: ColumnBlueprint) -> &mut ColumnDef {
        self.columns.push(column.into_column_def());
        self.columns.last_mut().expect("column was just pushed")
    }

    pub fn id(&mut self) -> &mut ColumnDef {
        self.column(self.schema.id())
    }
    pub fn foreign_key(&mut self, name: &str, column: &str, referenced: &str, cascade: bool) {
        self.foreign_keys
            .push((name.into(), column.into(), referenced.into(), cascade));
    }
    pub fn index(&mut self, name: &str, column: &str) {
        self.indexes.push((name.into(), column.into()));
    }
}

enum AlterAction {
    Add(ColumnDef),
    Change(ColumnDef),
    Rename(String, String),
    Drop(String),
}

/// Definition passed to `SchemaBlueprint::alter`. `change_*` methods replace
/// a column's full definition; SQLite rejects type changes before executing DDL.
pub struct AlterTableDefinition {
    schema: SchemaBlueprint,
    actions: Vec<AlterAction>,
}

impl AlterTableDefinition {
    fn add(&mut self, column: ColumnBlueprint) -> &mut ColumnDef {
        self.actions
            .push(AlterAction::Add(column.into_column_def()));
        match self.actions.last_mut().expect("action was just pushed") {
            AlterAction::Add(column) => column,
            _ => unreachable!(),
        }
    }
    fn change(&mut self, column: ColumnBlueprint) -> &mut ColumnDef {
        self.actions
            .push(AlterAction::Change(column.into_column_def()));
        match self.actions.last_mut().expect("action was just pushed") {
            AlterAction::Change(column) => column,
            _ => unreachable!(),
        }
    }
    pub fn add_column(&mut self, column: ColumnBlueprint) -> &mut ColumnDef {
        self.add(column)
    }
    pub fn change_string(&mut self, name: &str, length: u32) -> &mut ColumnDef {
        self.change(self.schema.string(name, length))
    }
    pub fn change_text(&mut self, name: &str) -> &mut ColumnDef {
        self.change(self.schema.text(name))
    }
    pub fn change_integer(&mut self, name: &str) -> &mut ColumnDef {
        self.change(self.schema.integer(name))
    }
    pub fn change_big_integer(&mut self, name: &str) -> &mut ColumnDef {
        self.change(self.schema.big_integer(name))
    }
    pub fn change_timestamp(&mut self, name: &str) -> &mut ColumnDef {
        self.change(self.schema.timestamp(name))
    }
    pub fn change_epoch_time(&mut self, name: &str) -> &mut ColumnDef {
        self.change(self.schema.epoch_time(name))
    }
    pub fn rename_column(&mut self, from: &str, to: &str) {
        self.actions
            .push(AlterAction::Rename(from.into(), to.into()));
    }
    pub fn drop_column(&mut self, name: &str) {
        self.actions.push(AlterAction::Drop(name.into()));
    }
}

// One column API for CREATE (defines new columns) and ALTER
// (adds columns). Storage details stay in each definition.
macro_rules! column_methods {
    ($definition:ident, $register:ident) => {
        impl $definition {
            pub fn foreign_id(&mut self, name: &str) -> &mut ColumnDef {
                self.$register(self.schema.foreign_id(name))
            }
            pub fn uuid(&mut self, name: &str) -> &mut ColumnDef {
                self.$register(self.schema.uuid(name))
            }
            pub fn ulid(&mut self, name: &str) -> &mut ColumnDef {
                self.$register(self.schema.ulid(name))
            }
            pub fn foreign_uuid(&mut self, name: &str) -> &mut ColumnDef {
                self.$register(self.schema.foreign_uuid(name))
            }
            pub fn foreign_ulid(&mut self, name: &str) -> &mut ColumnDef {
                self.$register(self.schema.foreign_ulid(name))
            }
            pub fn string(&mut self, name: &str, length: u32) -> &mut ColumnDef {
                self.$register(self.schema.string(name, length))
            }
            pub fn fixed_string(&mut self, name: &str, length: u32) -> &mut ColumnDef {
                self.$register(self.schema.nullable_string(name, length))
            }
            pub fn text(&mut self, name: &str) -> &mut ColumnDef {
                self.$register(self.schema.text(name))
            }
            pub fn integer(&mut self, name: &str) -> &mut ColumnDef {
                self.$register(self.schema.integer(name))
            }
            pub fn big_integer(&mut self, name: &str) -> &mut ColumnDef {
                self.$register(self.schema.big_integer(name))
            }
            pub fn decimal(&mut self, name: &str, precision: u32, scale: u32) -> &mut ColumnDef {
                self.$register(self.schema.decimal(name, precision, scale))
            }
            pub fn boolean(&mut self, name: &str, default: bool) -> &mut ColumnDef {
                self.$register(self.schema.boolean(name, default))
            }
            pub fn timestamp(&mut self, name: &str) -> &mut ColumnDef {
                self.$register(self.schema.timestamp(name))
            }
            pub fn epoch_time(&mut self, name: &str) -> &mut ColumnDef {
                self.$register(self.schema.epoch_time(name))
            }

            pub fn timestamps(&mut self) {
                self.timestamp("created_at").null();
                self.timestamp("updated_at").null();
            }
            pub fn soft_deletes(&mut self) {
                self.timestamp("deleted_at").null();
            }
            pub fn epoch_timestamps(&mut self) {
                self.epoch_time("created_at").null();
                self.epoch_time("updated_at").null();
            }
            pub fn epoch_soft_deletes(&mut self) {
                self.epoch_time("deleted_at").null();
            }
        }
    };
}

column_methods!(CreateTableDefinition, column);
column_methods!(AlterTableDefinition, add);

impl AlterTableBlueprint {
    fn alter(&self) -> TableAlterStatement {
        Table::alter().table(Alias::new(&self.name)).to_owned()
    }

    pub fn add_column(mut self, column: impl IntoColumnDef) -> Self {
        self.operations.push(SchemaOperation::AlterTable(
            self.alter().add_column(column).to_owned(),
        ));
        self
    }

    /// Provide the full definition (including nullability/default on MySQL).
    /// SQLite needs a separate table-rebuild migration for type changes.
    pub fn change_column(mut self, column: impl IntoColumnDef) -> Self {
        self.operations.push(SchemaOperation::ChangeColumn(
            self.alter().modify_column(column).to_owned(),
        ));
        self
    }

    pub fn rename_column(mut self, from: &str, to: &str) -> Self {
        self.operations.push(SchemaOperation::AlterTable(
            self.alter()
                .rename_column(Alias::new(from), Alias::new(to))
                .to_owned(),
        ));
        self
    }

    pub fn drop_column(mut self, name: &str) -> Self {
        self.operations.push(SchemaOperation::AlterTable(
            self.alter().drop_column(Alias::new(name)).to_owned(),
        ));
        self
    }

    pub fn build(self) -> Vec<SchemaOperation> {
        self.operations
    }
}

impl ColumnBlueprint {
    pub fn nullable(mut self) -> Self {
        self.0.null();
        self
    }
    pub fn not_null(mut self) -> Self {
        self.0.not_null();
        self
    }

    pub fn unique(mut self) -> Self {
        self.0.unique_key();
        self
    }

    pub fn primary_key(mut self) -> Self {
        self.0.primary_key();
        self
    }

    pub fn default(mut self, value: impl Into<SimpleExpr>) -> Self {
        self.0.default(value);
        self
    }
}

impl IntoColumnDef for ColumnBlueprint {
    fn into_column_def(self) -> ColumnDef {
        self.0
    }
}

impl SchemaBlueprint {
    pub fn new(backend: DatabaseBackend) -> Self {
        Self { backend }
    }

    pub fn create(
        &self,
        name: &str,
        define: impl FnOnce(&mut CreateTableDefinition),
    ) -> Vec<SchemaOperation> {
        let mut definition = CreateTableDefinition {
            schema: *self,
            columns: Vec::new(),
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
        };
        define(&mut definition);
        let mut table = self.create_builder(name);
        for column in definition.columns {
            table = table.column(column);
        }
        for (key, column, referenced, cascade) in definition.foreign_keys {
            table = table.foreign_key(&key, &column, &referenced, cascade);
        }
        for (index, column) in definition.indexes {
            table = table.index(&index, &column);
        }
        table.build()
    }

    pub fn create_builder(&self, name: &str) -> CreateTableBlueprint {
        CreateTableBlueprint {
            schema: *self,
            name: name.into(),
            table: Table::create().table(Alias::new(name)).to_owned(),
            indexes: Vec::new(),
        }
    }

    pub fn alter(
        &self,
        name: &str,
        define: impl FnOnce(&mut AlterTableDefinition),
    ) -> Vec<SchemaOperation> {
        let mut definition = AlterTableDefinition {
            schema: *self,
            actions: Vec::new(),
        };
        define(&mut definition);
        let mut table = self.alter_builder(name);
        for action in definition.actions {
            table = match action {
                AlterAction::Add(column) => table.add_column(column),
                AlterAction::Change(column) => table.change_column(column),
                AlterAction::Rename(from, to) => table.rename_column(&from, &to),
                AlterAction::Drop(name) => table.drop_column(&name),
            };
        }
        table.build()
    }

    pub fn alter_builder(&self, name: &str) -> AlterTableBlueprint {
        AlterTableBlueprint {
            name: name.into(),
            operations: Vec::new(),
        }
    }

    /// Default auto-increment key: unsigned BIGINT on MySQL/MariaDB, signed
    /// BIGINT on PostgreSQL and INTEGER on SQLite (portable to i64::MAX).
    pub fn id(&self) -> ColumnBlueprint {
        let mut column = ColumnDef::new("id");
        match self.backend {
            DatabaseBackend::MySql => {
                column.big_unsigned();
            }
            DatabaseBackend::Postgres => {
                column.big_integer();
            }
            DatabaseBackend::Sqlite => {
                column.integer();
            }
        }
        column.not_null().primary_key().auto_increment();
        ColumnBlueprint(column)
    }

    /// Foreign key compatible with `id()` on the selected backend.
    pub fn foreign_id(&self, name: &str) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        match self.backend {
            DatabaseBackend::MySql => {
                column.big_unsigned();
            }
            DatabaseBackend::Postgres => {
                column.big_integer();
            }
            DatabaseBackend::Sqlite => {
                column.integer();
            }
        }
        column.not_null();
        ColumnBlueprint(column)
    }

    /// Canonical 36-character UUID text on every backend; generate IDs in the
    /// application. Values are bound and read as text, which native `UUID` and
    /// `BINARY(16)` columns reject through the driver-neutral executor. The
    /// column is `NOT NULL` and not a primary key; chain `.primary_key()` to
    /// make it one.
    pub fn uuid(&self, name: &str) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        column.string_len(36).not_null();
        ColumnBlueprint(column)
    }

    pub fn foreign_uuid(&self, name: &str) -> ColumnBlueprint {
        self.uuid(name)
    }

    /// Canonical 26-character ULID text; generate IDs in the application. The
    /// column is `NOT NULL` and not a primary key; chain `.primary_key()` to
    /// make it one.
    pub fn ulid(&self, name: &str) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        column.string_len(26).not_null();
        ColumnBlueprint(column)
    }

    pub fn foreign_ulid(&self, name: &str) -> ColumnBlueprint {
        self.ulid(name)
    }

    /// Bounded string on MySQL (index-friendly), TEXT on SQLite/PostgreSQL.
    pub fn string(&self, name: &str, length: u32) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        if self.backend == DatabaseBackend::MySql {
            column.string_len(length);
        } else {
            column.text();
        }
        ColumnBlueprint(column)
    }

    /// Unbounded text on every backend.
    pub fn text(&self, name: &str) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        column.text();
        ColumnBlueprint(column)
    }

    pub fn nullable_string(&self, name: &str, length: u32) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        column.string_len(length);
        ColumnBlueprint(column)
    }

    pub fn boolean(&self, name: &str, default: bool) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        if self.backend == DatabaseBackend::Sqlite {
            // SQLx `Any` cannot decode SQLite's declared BOOLEAN type. Store
            // the portable 0/1 representation as INTEGER instead.
            column.integer().not_null().default(i64::from(default));
        } else {
            column.boolean().not_null().default(default);
        }
        ColumnBlueprint(column)
    }

    pub fn big_integer(&self, name: &str) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        column.big_integer().not_null();
        ColumnBlueprint(column)
    }

    pub fn integer(&self, name: &str) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        column.integer();
        ColumnBlueprint(column)
    }

    pub fn decimal(&self, name: &str, precision: u32, scale: u32) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        column.decimal_len(precision, scale);
        ColumnBlueprint(column)
    }

    /// Native timestamp. PostgreSQL uses TIMESTAMPTZ; MySQL/MariaDB use
    /// DATETIME (avoids TIMESTAMP's limited range); SQLite stores ISO text.
    pub fn timestamp(&self, name: &str) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        match self.backend {
            DatabaseBackend::Postgres => {
                column.timestamp_with_time_zone();
            }
            DatabaseBackend::MySql => {
                column.date_time();
            }
            DatabaseBackend::Sqlite => {
                column.timestamp();
            }
        }
        ColumnBlueprint(column)
    }

    /// Unix epoch seconds in a signed BIGINT, not milliseconds.
    pub fn epoch_time(&self, name: &str) -> ColumnBlueprint {
        let mut column = ColumnDef::new(Alias::new(name));
        column.big_integer();
        ColumnBlueprint(column)
    }

    pub fn foreign_key(
        &self,
        name: &str,
        table: &str,
        column: &str,
        referenced: &str,
        cascade: bool,
    ) -> sea_query::ForeignKeyCreateStatement {
        let mut key = ForeignKey::create();
        key.name(name.to_owned())
            .from(Alias::new(table), Alias::new(column))
            .to(Alias::new(referenced), "id");
        if cascade {
            key.on_delete(ForeignKeyAction::Cascade);
        }
        key.to_owned()
    }

    /// MySQL needs the index inline for compatibility with historical DDL;
    /// SQLite/PostgreSQL create the index after the table.
    pub fn create_table_with_index(
        &self,
        table: &str,
        mut definition: TableCreateStatement,
        name: &str,
        column: &str,
    ) -> Vec<SchemaOperation> {
        if self.backend == DatabaseBackend::MySql {
            definition.index(
                Index::create()
                    .name(name.to_owned())
                    .col(Alias::new(column)),
            );
            vec![SchemaOperation::CreateTable(definition)]
        } else {
            vec![
                SchemaOperation::CreateTable(definition),
                SchemaOperation::CreateIndex(
                    Index::create()
                        .name(name.to_owned())
                        .table(Alias::new(table))
                        .col(Alias::new(column))
                        .to_owned(),
                ),
            ]
        }
    }

    pub fn drop_table(&self, name: &str) -> Vec<SchemaOperation> {
        vec![SchemaOperation::DropTable(
            Table::drop().table(Alias::new(name)).to_owned(),
        )]
    }
}
#[cfg(test)]
#[path = "../../tests/unit/migration/schema.rs"]
mod tests;
