//! Generators behind `make:event` and `make:listener`. They write plain Rust
//! into the application and declare the new file in the nearest `mod`
//! registry, like the core generators. `make:listener` also adds
//! `emitter.on(..)` to `register` in `src/listeners/mod.rs`, above the
//! `nakara:items:end` marker.

use std::{fs, path::Path};

use nakara_core::{
    Command, CommandContext, CommandFuture, CommandResult, ExecutionMode,
    scaffold::{
        Kind, Layout, Request, application_root, fill, pascal, snake, target, validate_name, write,
    },
};

const ITEMS_MARKER: &str = "// nakara:items:end";

const EVENT: Kind = Kind {
    singular: "event",
    plural: "events",
};
const LISTENER: Kind = Kind {
    singular: "listener",
    plural: "listeners",
};

struct Generate {
    name: &'static str,
    description: &'static str,
    kind: Kind,
    stub: &'static str,
    /// Takes the event type as a second argument, for `make:listener`.
    event_argument: bool,
    /// Adds the generated function to the listener registry.
    registers: bool,
}

const MAKE_EVENT: Generate = Generate {
    name: "make:event",
    description: "Create an event: make:event [name] [--module <module> --single|--folder]",
    kind: EVENT,
    stub: include_str!("../stubs/make/event.stub"),
    event_argument: false,
    registers: false,
};

const MAKE_LISTENER: Generate = Generate {
    name: "make:listener",
    description: "Create and register a listener: make:listener [name] [event-type] [--module <module>]",
    kind: LISTENER,
    stub: include_str!("../stubs/make/listener.stub"),
    event_argument: true,
    registers: true,
};

pub(crate) fn commands() -> Vec<Box<dyn Command>> {
    vec![Box::new(MAKE_EVENT), Box::new(MAKE_LISTENER)]
}

impl Generate {
    fn generate(&self, src: &Path, args: &[String]) -> CommandResult {
        let mut request = Request::parse(args)?;
        if self.registers && request.module.is_some() {
            if request.layout == Some(Layout::Single) {
                return Err(format!(
                    "{} writes one file per listener; drop `--single`",
                    self.name
                )
                .into());
            }
            request.layout = Some(Layout::Folder);
        }
        let (name, event) = match (request.args.as_slice(), self.event_argument) {
            ([], _) => (None, None),
            ([name], _) => (Some(name.as_str()), None),
            ([name, event], true) => (Some(name.as_str()), Some(event.as_str())),
            _ => {
                let event = if self.event_argument {
                    " [event-type]"
                } else {
                    ""
                };
                let layout = if self.registers {
                    ""
                } else {
                    " --single|--folder"
                };
                return Err(format!(
                    "usage: {} [name]{event} [--module <module>{layout}] [--force] [--dry-run]",
                    self.name
                )
                .into());
            }
        };
        if request.module.is_none() {
            let plural = self.kind.plural;
            let file = src.join(format!("{plural}.rs"));
            if file.exists() {
                return Err(format!(
                    "{} exists; move it to src/{plural}/mod.rs so each {} can have its own file",
                    file.display(),
                    self.kind.singular
                )
                .into());
            }
        }
        let registry = src.join("listeners/mod.rs");
        if self.registers {
            check_registry(&registry)?;
        }
        let mut target = target(src, self.kind, &request, name)?;
        if self.registers && request.module.is_some() {
            // The registry reaches the listener from outside its module.
            for (_, declaration) in &mut target.declarations {
                if declaration.starts_with("mod ") {
                    *declaration = format!("pub {declaration}");
                }
            }
        }
        let (event_type, event_import) = match event {
            Some(event) => event_type(event)?,
            None => ("()".to_owned(), String::new()),
        };
        let source = fill(
            self.stub,
            &[
                ("name", &target.name),
                ("struct", &target.type_name),
                ("path", &target.path),
                ("event", &event_type),
                ("event_import", &event_import),
            ],
        );
        write(&target, &source, request.force, request.dry_run)?;
        if !self.registers {
            return Ok(());
        }
        let entry = match &request.module {
            Some(module) => format!(
                "emitter.on(crate::modules::{module}::{}::handle);",
                target.path
            ),
            None => format!("emitter.on({}::handle);", target.name),
        };
        if request.dry_run {
            println!("would add `{entry}` to {}", registry.display());
            return Ok(());
        }
        add_entry(&registry, &entry)?;
        println!("Registered `{entry}` in {}.", registry.display());
        Ok(())
    }
}

/// The type a listener takes and the `use` line for it. A bare name follows
/// the layout `make:event` writes, `crate::events::<snake_case>::<Name>`; a
/// path such as `crate::billing::Paid` is imported as written.
fn event_type(event: &str) -> std::result::Result<(String, String), String> {
    if event.contains("::") {
        let valid = event
            .split("::")
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || c == '_'));
        let name = event.rsplit("::").next().unwrap_or(event);
        if !valid {
            return Err(format!("`{event}` is not a Rust path"));
        }
        return Ok((name.to_owned(), format!("\nuse {event};\n")));
    }
    let module = snake(event);
    validate_name(&module).map_err(|error| error.to_string())?;
    let name = pascal(&module);
    Ok((
        name.clone(),
        format!("\nuse crate::events::{module}::{name};\n"),
    ))
}

/// The registry must exist and keep its marker, so a failed check writes
/// nothing.
fn check_registry(registry: &Path) -> CommandResult {
    let contents = fs::read_to_string(registry).map_err(|_| {
        format!(
            "{} not found; run `nakara add events` first",
            registry.display()
        )
    })?;
    if !contents.lines().any(|line| line.trim() == ITEMS_MARKER) {
        return Err(format!(
            "{} has no `{ITEMS_MARKER}` marker; restore it before generating a listener",
            registry.display()
        )
        .into());
    }
    Ok(())
}

/// Adds `entry` before the marker, keeping its indent. An entry already
/// there stays as it is.
fn add_entry(registry: &Path, entry: &str) -> CommandResult {
    let contents = fs::read_to_string(registry)
        .map_err(|error| format!("read {}: {error}", registry.display()))?;
    if contents.lines().any(|line| line.trim() == entry) {
        return Ok(());
    }
    let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
    let Some(at) = lines.iter().position(|line| line.trim() == ITEMS_MARKER) else {
        return Err(format!(
            "{} has no `{ITEMS_MARKER}` marker; add `{entry}` by hand",
            registry.display()
        )
        .into());
    };
    let indent: String = lines[at]
        .chars()
        .take_while(|character| character.is_whitespace())
        .collect();
    lines.insert(at, format!("{indent}{entry}"));
    fs::write(registry, lines.join("\n") + "\n")
        .map_err(|error| format!("write {}: {error}", registry.display()))?;
    Ok(())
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
