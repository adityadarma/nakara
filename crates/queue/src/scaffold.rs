//! Queue-owned job generator used by `make:job`. It updates the explicit
//! application `JobSource` registry; no build discovery is involved.

use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

/// Registries before the `jobs!` macro declared modules above this marker.
const OLD_MODULES_MARKER: &str = "// nakara:modules:end";
const ITEMS_MARKER: &str = "// nakara:items:end";

pub fn application_root() -> Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    for root in [
        cwd.clone(),
        cwd.join("examples/app"),
        cwd.join("examples/worker"),
    ] {
        if root.join("Cargo.toml").is_file() && root.join("src").is_dir() {
            return Ok(root);
        }
    }
    bail!("application source not found; run from the application or framework root")
}

pub fn jobs_path(root: &Path) -> Result<PathBuf> {
    let manifest_path = root.join("Cargo.toml");
    let manifest: toml::Value = fs::read_to_string(&manifest_path)
        .with_context(|| format!("read {}", manifest_path.display()))?
        .parse()
        .with_context(|| format!("parse {}", manifest_path.display()))?;
    let value = manifest
        .get("package")
        .and_then(|value| value.get("metadata"))
        .and_then(|value| value.get("nakara"))
        .and_then(|value| value.get("queue"))
        .and_then(|value| value.get("jobs"))
        .map(|value| {
            value.as_str().ok_or_else(|| {
                anyhow::anyhow!("package.metadata.nakara.queue.jobs must be a string")
            })
        })
        .transpose()?
        .unwrap_or("src/jobs");
    if value.trim().is_empty() {
        bail!("package.metadata.nakara.queue.jobs must not be empty");
    }
    let path = PathBuf::from(value);
    Ok(if path.is_absolute() {
        path
    } else {
        root.join(path)
    })
}

pub fn make_job(name: &str, directory: &Path, force: bool) -> Result<PathBuf> {
    let name = snake(name);
    validate_name(&name)?;
    let type_name = pascal(&name);
    let file = directory.join(format!("{name}.rs"));
    fs::create_dir_all(directory).with_context(|| format!("create {}", directory.display()))?;
    if file.exists() && !force {
        bail!(
            "job already exists: {}; use --force to overwrite",
            file.display()
        );
    }
    let source = include_str!("../stubs/make/job.stub")
        .replace("{{ struct }}", &type_name)
        .replace("{{ name }}", &name);
    fs::write(&file, source).with_context(|| format!("write {}", file.display()))?;
    if let Err(error) = register_source(&directory.join("mod.rs"), &format!("{name}::{type_name},"))
    {
        let _ = fs::remove_file(&file);
        return Err(error);
    }
    Ok(file)
}

/// Adds `item` to the `jobs!` list in `index`, on its own line above the
/// `nakara:items:end` marker.
fn register_source(index: &Path, item: &str) -> Result<()> {
    let template = include_str!("../stubs/jobs/mod.rs");
    let contents = if index.exists() {
        fs::read_to_string(index)?
    } else {
        template.into()
    };
    if contents.lines().any(|line| line.trim() == item) {
        return Ok(());
    }
    if contents.contains(OLD_MODULES_MARKER) {
        bail!(
            "{} uses the old registry format with separate `mod` lines; replace it with `nakara::queue::jobs![module::Type, ...]` ending in `{ITEMS_MARKER}` (see the stub in nakara-queue)",
            index.display()
        );
    }
    let mut lines: Vec<&str> = contents.lines().collect();
    let Some(marker) = lines.iter().position(|line| line.trim() == ITEMS_MARKER) else {
        bail!(
            "{} is not an Nakara job source registry: `{ITEMS_MARKER}` is missing",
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

fn snake(value: &str) -> String {
    let mut output = String::new();
    for (index, character) in value.chars().enumerate() {
        if character.is_ascii_uppercase() {
            if index > 0 {
                output.push('_');
            }
            output.push(character.to_ascii_lowercase());
        } else {
            output.push(character);
        }
    }
    output
}

/// Rust keywords and crate names a module may not use; `jobs!` turns the
/// name into `mod <name>;`.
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
        bail!("name must be a snake_case or PascalCase Rust identifier that is not a keyword");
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
