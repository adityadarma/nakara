//! Generators behind `make:service` and `make:provider`.
//! It writes plain Rust into the application and declare the new file in the
//! nearest `mod` registry; nothing is discovered at build time. Other crates
//! reuse `Request`, `target`, and `write` for their own `make:*` commands
//! (`nakara-database` does for `make:model`, `nakara-http` for
//! `make:controller` and `make:middleware`).

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{BoxError, Command, CommandContext, CommandFuture, CommandResult, ExecutionMode};

type Result<T> = std::result::Result<T, BoxError>;

fn fail<T>(message: impl Into<String>) -> Result<T> {
    Err(message.into().into())
}

/// How a file is placed inside a module.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// `modules/<module>/<kind>.rs`.
    Single,
    /// `modules/<module>/<kinds>/<name>.rs`, listed in `<kinds>/mod.rs`.
    Folder,
}

/// What is generated, for example a service.
#[derive(Clone, Copy, Debug)]
pub struct Kind {
    pub singular: &'static str,
    pub plural: &'static str,
}

pub const SERVICE: Kind = Kind {
    singular: "service",
    plural: "services",
};
pub const MODEL: Kind = Kind {
    singular: "model",
    plural: "models",
};
pub const PROVIDER: Kind = Kind {
    singular: "provider",
    plural: "providers",
};

/// Arguments shared by every `make:*` command of this kind.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Request {
    /// Arguments that are not options, in order.
    pub args: Vec<String>,
    pub module: Option<String>,
    pub layout: Option<Layout>,
    pub force: bool,
    pub dry_run: bool,
}

impl Request {
    /// Parses `--module <name>` (or `--module=<name>`), `--single`,
    /// `--folder`, `--force`, and `--dry-run`.
    pub fn parse(args: &[String]) -> Result<Self> {
        let mut request = Self::default();
        let mut remaining = args.iter();
        while let Some(arg) = remaining.next() {
            if arg == "--single" || arg == "--folder" {
                if request.layout.is_some() {
                    return fail("choose only one of `--single` and `--folder`");
                }
                request.layout = Some(if arg == "--single" {
                    Layout::Single
                } else {
                    Layout::Folder
                });
            } else if arg == "--force" {
                request.force = true;
            } else if arg == "--dry-run" {
                request.dry_run = true;
            } else if arg == "--module" || arg.starts_with("--module=") {
                if request.module.is_some() {
                    return fail("`--module` may be given only once");
                }
                let value = match arg.strip_prefix("--module=") {
                    Some(value) => Some(value),
                    None => remaining.next().map(String::as_str),
                };
                match value {
                    Some(value) if !value.is_empty() && !value.starts_with('-') => {
                        request.module = Some(value.to_owned());
                    }
                    _ => return fail("`--module` needs a module name"),
                }
            } else if arg.starts_with('-') {
                return fail(format!("unknown option `{arg}`"));
            } else {
                request.args.push(arg.clone());
            }
        }
        Ok(request)
    }
}

/// A file to generate plus the `mod` declarations it needs.
#[derive(Debug)]
pub struct Target {
    pub file: PathBuf,
    /// snake_case name of the generated item.
    pub name: String,
    /// PascalCase form of `name`, without a suffix such as `Service`.
    pub type_name: String,
    /// Path of the file's module as written from where the module registers
    /// it, for example `service`, `services::post`, or `crate::services::post`.
    pub path: String,
    pub declarations: Vec<(PathBuf, String)>,
    /// Initial contents of a registry file that does not exist yet.
    pub registry_header: &'static str,
    /// The file may hold several items, as with `--single`: when it exists,
    /// `write` adds the new items below the old ones instead of failing.
    pub append: bool,
}

/// Decides where a file goes. `src` is the application's `src/` directory.
///
/// With `--module`, `--single` or `--folder` is required. `--single` takes an
/// optional name (default: the module's name); `--folder` requires one.
/// Without `--module` the file is `src/<kinds>/<name>.rs` and the name is
/// required.
pub fn target(src: &Path, kind: Kind, request: &Request, name: Option<&str>) -> Result<Target> {
    let name = name.map(snake);
    if let Some(name) = &name {
        validate_name(name)?;
    }
    let (singular, plural) = (kind.singular, kind.plural);
    let Some(module) = &request.module else {
        if request.layout.is_some() {
            return fail("`--single` and `--folder` apply only with `--module`");
        }
        let Some(name) = name else {
            return fail(format!("a {singular} name is required without `--module`"));
        };
        let dir = src.join(plural);
        let mut declarations = vec![(dir.join("mod.rs"), format!("pub mod {name};"))];
        let library = src.join("lib.rs");
        if library.is_file() {
            declarations.push((library, format!("pub mod {plural};")));
        }
        return Ok(Target {
            file: dir.join(format!("{name}.rs")),
            type_name: pascal(&name),
            path: format!("crate::{plural}::{name}"),
            declarations,
            registry_header: "",
            append: false,
            name,
        });
    };

    validate_name(module)?;
    let dir = src.join("modules").join(module);
    if !dir.join("mod.rs").is_file() {
        return fail(format!(
            "module `{module}` not found at {}; create it with `make:module {module}` first",
            dir.display()
        ));
    }
    match request.layout {
        None => fail(format!(
            "choose where the {singular} goes: `--single` writes {module}/{singular}.rs, `--folder` writes {module}/{plural}/<name>.rs"
        )),
        Some(Layout::Single) => {
            let name = name.unwrap_or_else(|| module.clone());
            Ok(Target {
                file: dir.join(format!("{singular}.rs")),
                type_name: pascal(&name),
                path: singular.to_owned(),
                declarations: vec![(dir.join("mod.rs"), format!("mod {singular};"))],
                registry_header: "",
                append: true,
                name,
            })
        }
        Some(Layout::Folder) => {
            let Some(name) = name else {
                return fail(format!("`--folder` needs a {singular} name"));
            };
            Ok(Target {
                file: dir.join(plural).join(format!("{name}.rs")),
                type_name: pascal(&name),
                path: format!("{plural}::{name}"),
                declarations: vec![
                    (dir.join("mod.rs"), format!("mod {plural};")),
                    (dir.join(plural).join("mod.rs"), format!("pub mod {name};")),
                ],
                registry_header: "",
                append: false,
                name,
            })
        }
    }
}

/// Writes `source` to the target file and adds its declarations. An existing
/// file is kept unless `force` is set. A target that allows `append` (the
/// `--single` layout) gets the new items below the old ones instead, and
/// fails only when one of them is already defined there. With `dry_run`,
/// only reports.
pub fn write(target: &Target, source: &str, force: bool, dry_run: bool) -> Result<()> {
    let exists = target.file.exists();
    let appending = exists && !force && target.append;
    if exists && !force && !appending {
        return fail(format!(
            "{} already exists; use --force to overwrite it",
            target.file.display()
        ));
    }
    let original = if appending {
        Some(
            fs::read_to_string(&target.file)
                .map_err(|error| format!("read {}: {error}", target.file.display()))?,
        )
    } else {
        None
    };
    let contents = match &original {
        Some(existing) => append(&target.file, existing, source)?,
        None => source.to_owned(),
    };
    let mut updates = Vec::new();
    for (registry, declaration) in &target.declarations {
        let contents = if registry.exists() {
            fs::read_to_string(registry)
                .map_err(|error| format!("read {}: {error}", registry.display()))?
        } else {
            target.registry_header.to_owned()
        };
        if let Some(updated) = declare(&contents, declaration) {
            updates.push((registry, updated, declaration));
        }
    }

    if dry_run {
        let action = if appending {
            "append to"
        } else if exists {
            "overwrite"
        } else {
            "create"
        };
        println!("would {action} {}", target.file.display());
        for (registry, _, declaration) in &updates {
            println!("would add `{declaration}` to {}", registry.display());
        }
        return Ok(());
    }

    if let Some(parent) = target.file.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("create {}: {error}", parent.display()))?;
    }
    fs::write(&target.file, &contents)
        .map_err(|error| format!("write {}: {error}", target.file.display()))?;
    for (registry, updated, declaration) in updates {
        if let Err(error) = fs::write(registry, updated) {
            match &original {
                Some(existing) => {
                    let _ = fs::write(&target.file, existing);
                }
                None if !exists => {
                    let _ = fs::remove_file(&target.file);
                }
                None => {}
            }
            return fail(format!(
                "add `{declaration}` to {}: {error}",
                registry.display()
            ));
        }
        println!("Added `{declaration}` to {}.", registry.display());
    }
    let action = if appending {
        "Appended to"
    } else if exists {
        "Overwrote"
    } else {
        "Created"
    };
    println!("{action} {}.", target.file.display());
    Ok(())
}

/// The existing file with the items of `source` below them. A `use` line the
/// file already has is dropped, and the other `use` lines join its `use`
/// block. Fails when the file already defines a top-level item of `source`,
/// such as the same struct, so a repeated command cannot write it twice.
fn append(file: &Path, existing: &str, source: &str) -> Result<String> {
    let defined = top_level_items(existing);
    if let Some(name) = top_level_items(source)
        .into_iter()
        .find(|name| defined.contains(name))
    {
        return fail(format!(
            "{} already defines `{name}`; use --force to overwrite the file",
            file.display()
        ));
    }
    let have: Vec<&str> = existing.lines().map(str::trim_end).collect();
    let (mut uses, mut body) = (Vec::new(), Vec::new());
    for line in source.lines() {
        if is_use(line) {
            if !have.contains(&line.trim_end()) && !uses.contains(&line) {
                uses.push(line);
            }
        } else {
            body.push(line);
        }
    }
    while body.first().is_some_and(|line| line.trim().is_empty()) {
        body.remove(0);
    }
    while body.last().is_some_and(|line| line.trim().is_empty()) {
        body.pop();
    }

    let mut lines: Vec<&str> = existing.lines().collect();
    if !uses.is_empty() {
        let has_uses = lines.iter().any(|line| line.starts_with("use "));
        let at = use_insert_point(&lines);
        let mut inserted = uses;
        if !has_uses {
            inserted.push("");
        }
        lines.splice(at..at, inserted);
    }
    let head = lines.join("\n");
    Ok(format!("{}\n\n{}\n", head.trim_end(), body.join("\n")))
}

fn is_use(line: &str) -> bool {
    line.starts_with("use ") && line.trim_end().ends_with(';')
}

/// Where new `use` lines go: after the last `use` statement, else after the
/// leading `//!` documentation and the blank lines below it.
fn use_insert_point(lines: &[&str]) -> usize {
    if let Some(last) = lines.iter().rposition(|line| line.starts_with("use ")) {
        let mut end = last;
        while end + 1 < lines.len() && !lines[end].trim_end().ends_with(';') {
            end += 1;
        }
        return end + 1;
    }
    let docs = lines
        .iter()
        .take_while(|line| line.starts_with("//!"))
        .count();
    docs + lines[docs..]
        .iter()
        .take_while(|line| line.trim().is_empty())
        .count()
}

/// Names of the items declared at the top level of `text`: structs, enums,
/// traits, functions, types, and constants, public or not. Indented lines,
/// such as methods inside an `impl`, are not top level.
fn top_level_items(text: &str) -> Vec<String> {
    const KEYWORDS: [&str; 7] = [
        "struct ",
        "enum ",
        "trait ",
        "async fn ",
        "fn ",
        "type ",
        "const ",
    ];
    text.lines()
        .filter_map(|line| {
            let line = line.strip_prefix("pub ").unwrap_or(line);
            let rest = KEYWORDS
                .iter()
                .find_map(|keyword| line.strip_prefix(keyword))?;
            let name: String = rest
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '_')
                .collect();
            (!name.is_empty()).then_some(name)
        })
        .collect()
}

/// Application root: the current directory, which must hold `Cargo.toml` and
/// `src/`.
pub fn application_root() -> Result<PathBuf> {
    let cwd = std::env::current_dir()?;
    if cwd.join("Cargo.toml").is_file() && cwd.join("src").is_dir() {
        return Ok(cwd);
    }
    fail("application source not found; run from the application root")
}

/// Adds `declaration` after the last top-level `mod` line, or at the top.
/// Returns `None` when the module is already declared.
fn declare(contents: &str, declaration: &str) -> Option<String> {
    let name = declaration
        .trim_start_matches("pub ")
        .trim_start_matches("mod ");
    let is_mod = |line: &str| {
        (line.starts_with("mod ") || line.starts_with("pub mod ")) && line.trim_end().ends_with(';')
    };
    if contents.lines().any(|line| {
        is_mod(line) && line.trim_start_matches("pub ").trim_start_matches("mod ") == name
    }) {
        return None;
    }
    let mut lines: Vec<&str> = contents.lines().collect();
    match lines.iter().rposition(|line| is_mod(line)) {
        Some(last) => {
            // rustfmt keeps a run of `mod` lines sorted, so insert in order.
            let mut first = last;
            while first > 0 && is_mod(lines[first - 1]) {
                first -= 1;
            }
            let module_name = |line: &str| {
                line.trim_start_matches("pub ")
                    .trim_start_matches("mod ")
                    .trim_end_matches(';')
                    .to_owned()
            };
            let wanted = module_name(declaration);
            let at = (first..=last)
                .find(|&index| module_name(lines[index]) > wanted)
                .unwrap_or(last + 1);
            lines.insert(at, declaration);
        }
        None => {
            // Keep the leading `//!` documentation and the blank line after it on top.
            let docs = lines
                .iter()
                .take_while(|line| line.starts_with("//!"))
                .count();
            let at = docs
                + lines[docs..]
                    .iter()
                    .take_while(|line| line.trim().is_empty())
                    .count();
            if at == lines.len() {
                lines.push(declaration);
            } else {
                lines.insert(at, "");
                lines.insert(at, declaration);
            }
        }
    }
    Some(lines.join("\n") + "\n")
}

/// Replaces every `{{ key }}` in `stub` with its value.
pub fn fill(stub: &str, values: &[(&str, &str)]) -> String {
    values.iter().fold(stub.to_owned(), |text, (key, value)| {
        text.replace(&format!("{{{{ {key} }}}}"), value)
    })
}

/// Converts `PostPublisher` to `post_publisher`; snake_case input is unchanged.
pub fn snake(name: &str) -> String {
    let mut output = String::new();
    for (index, c) in name.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if index > 0 && !output.ends_with('_') {
                output.push('_');
            }
            output.push(c.to_ascii_lowercase());
        } else {
            output.push(c);
        }
    }
    output
}

pub fn pascal(name: &str) -> String {
    name.split('_')
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_uppercase().collect::<String>() + chars.as_str()
            })
        })
        .collect()
}

/// Rust keywords and crate names a module may not use.
const RESERVED: &[&str] = &[
    "abstract", "as", "async", "await", "become", "box", "break", "const", "continue", "crate",
    "do", "dyn", "else", "enum", "extern", "false", "final", "fn", "for", "gen", "if", "impl",
    "in", "let", "loop", "macro", "match", "mod", "move", "mut", "override", "priv", "pub", "ref",
    "return", "self", "static", "struct", "super", "trait", "true", "try", "type", "typeof",
    "unsafe", "unsized", "use", "virtual", "where", "while", "yield", "std", "core", "alloc",
    "nakara",
];

/// Checks that `name` is a snake_case identifier that is not a keyword.
pub fn validate_name(name: &str) -> Result<()> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        || name.starts_with(|c: char| c.is_ascii_digit() || c == '_')
        || name.ends_with('_')
        || name.contains("__")
        || RESERVED.contains(&name)
    {
        return fail(format!(
            "`{name}` must be a snake_case or PascalCase Rust identifier that is not a keyword"
        ));
    }
    Ok(())
}

/// The generator commands of this module, registered by `ConsoleKernel`.
pub fn commands() -> Vec<Box<dyn Command>> {
    vec![Box::new(MAKE_SERVICE), Box::new(MakeProvider)]
}

const PROVIDERS_MARKER: &str = "// nakara:providers:end";
const PROVIDER_STUB: &str = include_str!("../stubs/make/provider.stub");
const PROVIDER_USAGE: &str = "usage: make:provider <name> [--force] [--dry-run]";

/// `make:provider <name>`: writes `src/providers/<name>.rs` with a
/// `<Name>Provider` struct, declares it `pub` in `src/providers/mod.rs` and
/// `src/lib.rs`, and adds it to `providers::all()` before the
/// `nakara:providers:end` marker. Providers are shared by every module, so
/// there is no `--module` form.
struct MakeProvider;

impl MakeProvider {
    fn generate(&self, src: &Path, args: &[String]) -> CommandResult {
        let request = Request::parse(args)?;
        if request.module.is_some() || request.layout.is_some() {
            return fail(
                "providers always go to src/providers/<name>.rs; `--module`, `--single`, and `--folder` do not apply",
            );
        }
        let name = match request.args.as_slice() {
            [name] => name.as_str(),
            _ => return fail(PROVIDER_USAGE),
        };
        let file = src.join("providers.rs");
        if file.exists() {
            return fail(format!(
                "{} exists; move it to src/providers/mod.rs so each provider can have its own file",
                file.display()
            ));
        }
        let index = src.join("providers/mod.rs");
        let registry = fs::read_to_string(&index)
            .map_err(|error| format!("read {}: {error}", index.display()))?;
        if !registry.lines().any(|line| line.trim() == PROVIDERS_MARKER) {
            return fail(format!(
                "{} has no `{PROVIDERS_MARKER}` marker; restore it before generating a provider",
                index.display()
            ));
        }

        let target = target(src, PROVIDER, &request, Some(name))?;
        let struct_name = format!("{}Provider", target.type_name);
        let entry = format!("Box::new({}::{struct_name}),", target.name);
        let source = fill(
            PROVIDER_STUB,
            &[("name", &target.name), ("struct", &struct_name)],
        );
        write(&target, &source, request.force, request.dry_run)?;
        if request.dry_run {
            println!("would add `{entry}` to {}", index.display());
            return Ok(());
        }
        register(&index, &entry)?;
        println!("Registered {struct_name} in {}.", index.display());
        Ok(())
    }
}

/// Adds `entry` before the `nakara:providers:end` marker, keeping its indent.
fn register(index: &Path, entry: &str) -> Result<()> {
    let contents =
        fs::read_to_string(index).map_err(|error| format!("read {}: {error}", index.display()))?;
    if contents.lines().any(|line| line.trim() == entry) {
        return Ok(());
    }
    let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
    let Some(at) = lines
        .iter()
        .position(|line| line.trim() == PROVIDERS_MARKER)
    else {
        return fail(format!(
            "{} has no `{PROVIDERS_MARKER}` marker; add `{entry}` by hand",
            index.display()
        ));
    };
    let indent: String = lines[at]
        .chars()
        .take_while(|character| character.is_whitespace())
        .collect();
    lines.insert(at, format!("{indent}{entry}"));
    fs::write(index, lines.join("\n") + "\n")
        .map_err(|error| format!("write {}: {error}", index.display()))?;
    Ok(())
}

impl Command for MakeProvider {
    fn name(&self) -> &'static str {
        "make:provider"
    }

    fn description(&self) -> &'static str {
        "Create src/providers/<name>.rs and register it: make:provider <name> [--force] [--dry-run]"
    }

    fn mode(&self) -> Option<ExecutionMode> {
        None
    }

    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move { self.generate(&application_root()?.join("src"), ctx.args()) })
    }
}

struct Generate {
    name: &'static str,
    description: &'static str,
    kind: Kind,
    /// Appended to the type name, for example `Service`.
    suffix: &'static str,
    stub: &'static str,
}

const MAKE_SERVICE: Generate = Generate {
    name: "make:service",
    description: "Create a service: make:service [name] [--module <module> --single|--folder]",
    kind: SERVICE,
    suffix: "Service",
    stub: include_str!("../stubs/make/service.stub"),
};

impl Generate {
    fn generate(&self, src: &Path, args: &[String]) -> CommandResult {
        let request = Request::parse(args)?;
        let name = match request.args.as_slice() {
            [] => None,
            [name] => Some(name.as_str()),
            _ => {
                return fail(format!(
                    "usage: {} [name] [--module <module> --single|--folder] [--force] [--dry-run]",
                    self.name
                ));
            }
        };
        let target = target(src, self.kind, &request, name)?;
        let type_name = format!("{}{}", target.type_name, self.suffix);
        let source = fill(
            self.stub,
            &[
                ("name", &target.name),
                ("struct", &type_name),
                ("path", &target.path),
            ],
        );
        write(&target, &source, request.force, request.dry_run)
    }
}

impl Command for Generate {
    fn name(&self) -> &'static str {
        self.name
    }

    fn description(&self) -> &'static str {
        self.description
    }

    fn mode(&self) -> Option<ExecutionMode> {
        None
    }

    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move { self.generate(&application_root()?.join("src"), ctx.args()) })
    }
}
#[cfg(test)]
#[path = "../tests/unit/scaffold.rs"]
mod tests;
