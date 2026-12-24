//! Database-owned source generators used by `make:migration`, `make:seeder`,
//! and `make:model`. Migrations and seeders update the explicit application
//! `DatabaseSource` registry; models are declared with `mod` lines. No build
//! discovery is involved.

use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use nakara_core::{
    BoxError,
    scaffold::{self, Layout, MODEL, Request, Target},
};

/// Registries before the `migrations!`/`seeders!` macros declared modules
/// above this marker.
const OLD_MODULES_MARKER: &str = "// nakara:modules:end";
const ITEMS_MARKER: &str = "// nakara:items:end";

pub fn application_root() -> Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    if cwd.join("Cargo.toml").is_file() && cwd.join("src").is_dir() {
        return Ok(cwd);
    }
    bail!("application source not found; run from the application root")
}

pub fn migration_path(root: &Path) -> Result<PathBuf> {
    layout_path(root, "migrations", "src/database/migrations")
}

pub fn seeder_path(root: &Path) -> Result<PathBuf> {
    layout_path(root, "seeders", "src/database/seeders")
}

pub fn model_path(root: &Path) -> Result<PathBuf> {
    layout_path(root, "models", "src/models")
}

fn layout_path(root: &Path, key: &str, default: &str) -> Result<PathBuf> {
    let manifest_path = root.join("Cargo.toml");
    let manifest: toml::Value = fs::read_to_string(&manifest_path)
        .with_context(|| format!("read {}", manifest_path.display()))?
        .parse()
        .with_context(|| format!("parse {}", manifest_path.display()))?;
    let value = manifest
        .get("package")
        .and_then(|value| value.get("metadata"))
        .and_then(|value| value.get("nakara"))
        .and_then(|value| value.get("database"))
        .and_then(|value| value.get(key))
        .map(|value| {
            value.as_str().ok_or_else(|| {
                anyhow::anyhow!("package.metadata.nakara.database.{key} must be a string")
            })
        })
        .transpose()?
        .unwrap_or(default);
    if value.trim().is_empty() {
        bail!("package.metadata.nakara.database.{key} must not be empty");
    }
    let path = PathBuf::from(value);
    Ok(if path.is_absolute() {
        path
    } else {
        root.join(path)
    })
}

/// Writes a migration that creates a table. The table is taken from a
/// `create_<table>` or `create_<table>_table` name, so `create_posts` creates
/// `posts`. Any other name is used as the table name; edit it in the file.
pub fn make_migration(name: &str, directory: &Path) -> Result<PathBuf> {
    validate_name(name)?;
    write_migration(
        name,
        &table_of_migration(name),
        include_str!("../stubs/make/migration.stub"),
        &[],
        directory,
    )
}

fn table_of_migration(name: &str) -> String {
    let Some(table) = name.strip_prefix("create_") else {
        return name.to_owned();
    };
    let table = table.strip_suffix("_table").unwrap_or(table);
    if validate_name(table).is_ok() {
        table.to_owned()
    } else {
        name.to_owned()
    }
}

/// Migration for the table of the `database` session driver. `table` is the
/// `DatabaseDriverConfig` table name and defaults to `sessions`.
pub fn make_session_table(table: Option<&str>, directory: &Path) -> Result<PathBuf> {
    make_store_table(
        table.unwrap_or("sessions"),
        include_str!("../stubs/make/session_table.stub"),
        directory,
    )
}

/// Migration for the table of the `database` cache store. `table` is the
/// `DatabaseStoreConfig` table name and defaults to `cache`.
pub fn make_cache_table(table: Option<&str>, directory: &Path) -> Result<PathBuf> {
    make_store_table(
        table.unwrap_or("cache"),
        include_str!("../stubs/make/cache_table.stub"),
        directory,
    )
}

/// Migration for the table of the `database` queue driver. `table` is the
/// `DatabaseQueueConfig` table name and defaults to `jobs`.
pub fn make_queue_table(table: Option<&str>, directory: &Path) -> Result<PathBuf> {
    make_store_table(
        table.unwrap_or("jobs"),
        include_str!("../stubs/make/queue_table.stub"),
        directory,
    )
}

/// Type of the user key that `make:access-token-table` stores in `user_id`.
/// It must match the primary key of the users table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UserKey {
    /// `table.id()` on the users table: a `BIGINT` `user_id`.
    #[default]
    Numeric,
    /// A `uuid::Uuid` key: a `VARCHAR(36)` `user_id`.
    Uuid,
    /// An `ulid::Ulid` key: a `VARCHAR(26)` `user_id`.
    Ulid,
}

impl UserKey {
    fn column(self) -> &'static str {
        match self {
            Self::Numeric => "foreign_id(\"user_id\")",
            Self::Uuid => "uuid(\"user_id\")",
            Self::Ulid => "ulid(\"user_id\")",
        }
    }
}

/// Migration for the table of `SqlCredentialStore`. `table` defaults to
/// `auth_access_tokens`. `key` is the type of the users table key.
pub fn make_access_token_table(
    table: Option<&str>,
    key: UserKey,
    directory: &Path,
) -> Result<PathBuf> {
    let table = table.unwrap_or("auth_access_tokens");
    validate_name(table)?;
    write_migration(
        &format!("create_{table}_table"),
        table,
        include_str!("../stubs/make/access_token_table.stub"),
        &[("user_id", key.column())],
        directory,
    )
}

fn make_store_table(table: &str, stub: &str, directory: &Path) -> Result<PathBuf> {
    validate_name(table)?;
    write_migration(
        &format!("create_{table}_table"),
        table,
        stub,
        &[],
        directory,
    )
}

fn write_migration(
    name: &str,
    table: &str,
    stub: &str,
    extra: &[(&str, &str)],
    directory: &Path,
) -> Result<PathBuf> {
    validate_name(name)?;
    let prefix = chrono::Utc::now().format("%Y%m%d_%H%M%S").to_string();
    let migration_name = format!("{prefix}_{name}");
    let module = format!("m{migration_name}");
    let file = directory.join(format!("{module}.rs"));
    if file.exists() {
        bail!("migration already exists: {}", file.display());
    }
    let struct_name = pascal(name);
    fs::create_dir_all(directory).with_context(|| format!("create {}", directory.display()))?;
    let mut values = vec![
        ("struct", struct_name.as_str()),
        ("migration", migration_name.as_str()),
        ("table", table),
    ];
    values.extend_from_slice(extra);
    let source = fill(stub, &values);
    create(&file, source.as_bytes())?;
    if let Err(error) = register_source(
        &directory.join("mod.rs"),
        include_str!("../stubs/migrations/mod.rs"),
        "nakara::database::migrations!",
        &format!("{module}::{struct_name},"),
    ) {
        let _ = fs::remove_file(&file);
        return Err(error);
    }
    Ok(file)
}

pub fn make_seeder(name: &str, directory: &Path) -> Result<PathBuf> {
    validate_name(name)?;
    let file = directory.join(format!("{name}.rs"));
    let struct_name = pascal(name);
    fs::create_dir_all(directory).with_context(|| format!("create {}", directory.display()))?;
    let source = fill(
        include_str!("../stubs/make/seeder.stub"),
        &[("struct", &struct_name), ("name", name)],
    );
    create(&file, source.as_bytes())?;
    if let Err(error) = register_source(
        &directory.join("mod.rs"),
        include_str!("../stubs/seeders/mod.rs"),
        "nakara::database::database_seeders!",
        &format!("{name}::{struct_name},"),
    ) {
        let _ = fs::remove_file(&file);
        return Err(error);
    }
    Ok(file)
}

/// Arguments of `make:model [name] [table] [--module <module>] [--force]
/// [--dry-run]`, with `root` as the application root.
///
/// Inside a module the model is always written to
/// `modules/<module>/models/<name>.rs` (name required), so `--single` and
/// `--folder` are not accepted. Without `--module` the model goes to the
/// `models` directory of the application (`src/models` unless
/// `[package.metadata.nakara.database] models` says otherwise). `table`
/// defaults to the name plus `s`.
pub fn make_model(root: &Path, args: &[String]) -> std::result::Result<(), BoxError> {
    let mut request = Request::parse(args)?;
    if request.module.is_some() {
        if request.layout.is_some() {
            return Err(
                "`make:model --module` always writes modules/<module>/models/<name>.rs; remove `--single`/`--folder`"
                    .into(),
            );
        }
        request.layout = Some(Layout::Folder);
    }
    let (name, table) = match request.args.as_slice() {
        [] => (None, None),
        [name] => (Some(name.as_str()), None),
        [name, table] => (Some(name.as_str()), Some(table.as_str())),
        _ => {
            return Err(
                "usage: make:model [name] [table] [--module <module>] [--force] [--dry-run]".into(),
            );
        }
    };
    let target = if request.module.is_some() {
        scaffold::target(&root.join("src"), MODEL, &request, name)?
    } else {
        if request.layout.is_some() {
            return Err("`--single` and `--folder` are not used by `make:model`".into());
        }
        let Some(name) = name.map(scaffold::snake) else {
            return Err("a model name is required without `--module`".into());
        };
        validate_name(&name)?;
        let directory = model_path(root)?;
        let mut declarations = vec![(directory.join("mod.rs"), format!("pub mod {name};"))];
        let library = root.join("src/lib.rs");
        if directory == root.join("src/models") && library.is_file() {
            declarations.push((library, "pub mod models;".to_owned()));
        }
        Target {
            file: directory.join(format!("{name}.rs")),
            type_name: pascal(&name),
            path: format!("models::{name}"),
            declarations,
            registry_header: "//! Models of this application.\n\n",
            name,
        }
    };
    let table = table
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{}s", target.name));
    validate_name(&table)?;
    let source = fill(
        include_str!("../stubs/make/model.stub"),
        &[("struct", &target.type_name), ("table", &table)],
    );
    scaffold::write(&target, &source, request.force, request.dry_run)?;
    if request.module.is_none()
        && !request.dry_run
        && !target
            .declarations
            .iter()
            .any(|(_, line)| line == "pub mod models;")
    {
        println!("Declare `mod models;` in the crate root if it is not there yet.");
    }
    Ok(())
}

fn create(path: &Path, contents: &[u8]) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("create {}", path.display()))?;
    file.write_all(contents)?;
    Ok(())
}

/// Adds `item` to the registry list in `index` (created from `template`),
/// on its own line above the `nakara:items:end` marker.
fn register_source(index: &Path, template: &str, registry: &str, item: &str) -> Result<()> {
    let contents = if index.exists() {
        fs::read_to_string(index)?
    } else {
        template.to_owned()
    };
    if contents.lines().any(|line| line.trim() == item) {
        return Ok(());
    }
    if contents.contains(OLD_MODULES_MARKER) {
        bail!(
            "{} uses the old registry format with separate `mod` lines; replace it with `{registry}[module::Type, ...]` ending in `{ITEMS_MARKER}` (see the stub in nakara-database)",
            index.display()
        );
    }
    let mut lines: Vec<&str> = contents.lines().collect();
    let Some(marker) = lines.iter().position(|line| line.trim() == ITEMS_MARKER) else {
        bail!(
            "{} is not an Nakara database source registry: `{ITEMS_MARKER}` is missing",
            index.display()
        );
    };
    let indent = &lines[marker][..lines[marker].len() - lines[marker].trim_start().len()];
    let entry = format!("{indent}{item}");
    lines.insert(marker, &entry);
    let temporary = index.with_extension("rs.updating");
    fs::write(&temporary, lines.join("\n") + "\n")?;
    fs::rename(&temporary, index)?;
    Ok(())
}

/// Replaces every `{{ key }}` in `stub` with its value.
fn fill(stub: &str, values: &[(&str, &str)]) -> String {
    values.iter().fold(stub.to_owned(), |text, (key, value)| {
        text.replace(&format!("{{{{ {key} }}}}"), value)
    })
}

/// Rust keywords and crate names a module may not use; `seeders!` turns
/// the name into `mod <name>;`.
const RESERVED: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield", "std", "core", "alloc",
    "nakara",
];

fn validate_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        || name.starts_with(|c: char| c.is_ascii_digit() || c == '_')
        || name.ends_with('_')
        || name.contains("__")
        || RESERVED.contains(&name)
    {
        bail!("name must be a snake_case Rust identifier that is not a keyword");
    }
    Ok(())
}

fn pascal(name: &str) -> String {
    name.split('_')
        .map(|part| {
            let mut chars = part.chars();
            chars.next().unwrap().to_uppercase().collect::<String>() + chars.as_str()
        })
        .collect()
}
#[cfg(test)]
#[path = "../tests/unit/scaffold.rs"]
mod tests;
