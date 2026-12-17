//! `make:module`, `make:controller`, and `make:middleware`, registered next to `serve` by
//! `ConsoleServe::serve`. They write plain Rust into the application and
//! declare it in the nearest `mod` registry, like the generators of
//! `nakara-core`.

use std::{fs, path::Path};

use nakara_core::{
    Command, CommandContext, CommandFuture, CommandResult, ExecutionMode,
    scaffold::{self, Kind, Layout, Request, Target},
};

const CONTROLLER: Kind = Kind {
    singular: "controller",
    plural: "controllers",
};
/// Both words are the same: `src/middleware/<name>.rs`.
const MIDDLEWARE: Kind = Kind {
    singular: "middleware",
    plural: "middleware",
};
const ROUTES_MARKER: &str = "// nakara:routes:end";
const MODULE_STUB: &str = include_str!("../stubs/make/module.stub");
const CONTROLLER_STUB: &str = include_str!("../stubs/make/controller.stub");
const ATTRIBUTE_STUB: &str = include_str!("../stubs/make/controller_attributes.stub");
const MIDDLEWARE_STUB: &str = include_str!("../stubs/make/middleware.stub");
const MODULE_USAGE: &str = "usage: make:module <name> [--dry-run]";
const MIDDLEWARE_USAGE: &str =
    "usage: make:middleware [name] [--module <module> --single|--folder] [--force] [--dry-run]";
const CONTROLLER_USAGE: &str = "usage: make:controller [name] [--module <module> --single|--folder] [--macro] [--force] [--dry-run]";

struct Make {
    name: &'static str,
    description: &'static str,
    run: fn(&Path, &[String]) -> CommandResult,
}

const MAKE_MODULE: Make = Make {
    name: "make:module",
    description: "Create an HTTP route module and register it: make:module <name> [--dry-run]",
    run: make_module,
};

const MAKE_CONTROLLER: Make = Make {
    name: "make:controller",
    description: "Create a controller: make:controller [name] [--module <module> --single|--folder] [--macro]",
    run: make_controller,
};

impl Command for Make {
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
        Box::pin(async move {
            let root = scaffold::application_root()?;
            (self.run)(&root.join("src"), ctx.args())
        })
    }
}

const MAKE_MIDDLEWARE: Make = Make {
    name: "make:middleware",
    description: "Create a middleware: make:middleware [name] [--module <module> --single|--folder]",
    run: make_middleware,
};

/// The generator commands of this crate.
pub fn commands() -> Vec<Box<dyn Command>> {
    vec![
        Box::new(MAKE_MODULE),
        Box::new(MAKE_CONTROLLER),
        Box::new(MAKE_MIDDLEWARE),
    ]
}

/// Creates `modules/<name>/mod.rs` with a `<Name>Routes` route module,
/// declares it in `modules/mod.rs`, and adds it to `routes()` before the
/// `nakara:routes:end` marker. `src` is the application's `src/` directory.
fn make_module(src: &Path, args: &[String]) -> CommandResult {
    let mut dry_run = false;
    let mut names = Vec::new();
    for arg in args {
        match arg.as_str() {
            "--dry-run" => dry_run = true,
            option if option.starts_with('-') => {
                return Err(format!("unknown option `{option}`").into());
            }
            name => names.push(name),
        }
    }
    let [name] = names.as_slice() else {
        return Err(MODULE_USAGE.into());
    };
    let name = scaffold::snake(name);
    scaffold::validate_name(&name)?;

    let modules = src.join("modules");
    let index = modules.join("mod.rs");
    let contents =
        fs::read_to_string(&index).map_err(|error| format!("read {}: {error}", index.display()))?;
    if !contents.lines().any(|line| line.trim() == ROUTES_MARKER) {
        return Err(format!(
            "{} has no `{ROUTES_MARKER}` marker; restore the HTTP route registry before generating a module",
            index.display()
        )
        .into());
    }
    let dir = modules.join(&name);
    if dir.exists() || modules.join(format!("{name}.rs")).exists() {
        return Err(format!("module already exists: {}", dir.display()).into());
    }

    let type_name = scaffold::pascal(&name);
    let target = Target {
        file: dir.join("mod.rs"),
        name: name.clone(),
        type_name: type_name.clone(),
        path: name.clone(),
        declarations: vec![(index.clone(), format!("pub mod {name};"))],
        registry_header: "",
    };
    let source = scaffold::fill(MODULE_STUB, &[("name", &name), ("struct", &type_name)]);
    scaffold::write(&target, &source, false, dry_run)?;
    let route = format!("Box::new({name}::{type_name}Routes),");
    if dry_run {
        println!("would add `{route}` to {}", index.display());
        return Ok(());
    }
    insert_route(&index, &route)?;
    println!("Registered {type_name}Routes in {}.", index.display());
    println!("Next: `make:service|controller|middleware|model --module {name} --single|--folder`.");
    Ok(())
}

fn insert_route(index: &Path, route: &str) -> CommandResult {
    let contents =
        fs::read_to_string(index).map_err(|error| format!("read {}: {error}", index.display()))?;
    if contents.lines().any(|line| line.trim() == route) {
        return Ok(());
    }
    let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
    let at = lines
        .iter()
        .position(|line| line.trim() == ROUTES_MARKER)
        .ok_or_else(|| {
            format!(
                "{} has no `{ROUTES_MARKER}` marker; add `{route}` by hand or restore the marker",
                index.display()
            )
        })?;
    let indent: String = lines[at]
        .chars()
        .take_while(|character| character.is_whitespace())
        .collect();
    lines.insert(at, format!("{indent}{route}"));
    fs::write(index, lines.join("\n") + "\n")
        .map_err(|error| format!("write {}: {error}", index.display()))?;
    Ok(())
}

/// Writes a controller of plain handler functions, or with `--macro` a struct
/// that uses the `#[controller]` route attributes.
fn make_controller(src: &Path, args: &[String]) -> CommandResult {
    let attributes = args.iter().any(|arg| arg == "--macro");
    let rest: Vec<String> = args
        .iter()
        .filter(|arg| *arg != "--macro")
        .cloned()
        .collect();
    let request = Request::parse(&rest)?;
    let name = match request.args.as_slice() {
        [] => None,
        [name] => Some(name.as_str()),
        _ => return Err(CONTROLLER_USAGE.into()),
    };
    let target = scaffold::target(src, CONTROLLER, &request, name)?;
    let (stub, struct_name) = if attributes {
        (ATTRIBUTE_STUB, format!("{}Controller", target.type_name))
    } else {
        (CONTROLLER_STUB, target.type_name.clone())
    };
    let source = scaffold::fill(
        stub,
        &[
            ("name", &target.name),
            ("struct", &struct_name),
            ("path", &target.path),
        ],
    );
    scaffold::write(&target, &source, request.force, request.dry_run)?;
    if attributes && !request.dry_run {
        println!(
            "Next: mount it from the module's `routes()`: `{}::{struct_name}.routes(router);`",
            target.path
        );
    }
    Ok(())
}

/// Writes a file with `pub fn middleware() -> HttpMiddleware`, for example
/// `src/middleware/auth.rs`. Without `--module` it is declared `pub` in
/// `src/lib.rs`, so an unused middleware does not warn.
fn make_middleware(src: &Path, args: &[String]) -> CommandResult {
    let request = Request::parse(args)?;
    let name = match request.args.as_slice() {
        [] => None,
        [name] => Some(name.as_str()),
        _ => return Err(MIDDLEWARE_USAGE.into()),
    };
    let target = scaffold::target(src, MIDDLEWARE, &request, name)?;
    // `middleware.rs` and `middleware/mod.rs` cannot exist together.
    if let (Some(module), Some(layout)) = (&request.module, request.layout) {
        let dir = src.join("modules").join(module);
        let (other, flag) = match layout {
            Layout::Single => (dir.join("middleware"), "--folder"),
            Layout::Folder => (dir.join("middleware.rs"), "--single"),
        };
        if other.exists() {
            return Err(format!(
                "{} exists, and a module cannot use both `--single` and `--folder` for middleware; keep using `{flag}`",
                other.display()
            )
            .into());
        }
    }
    let source = scaffold::fill(
        MIDDLEWARE_STUB,
        &[("name", &target.name), ("path", &target.path)],
    );
    scaffold::write(&target, &source, request.force, request.dry_run)
}

#[cfg(test)]
#[path = "../tests/unit/scaffold.rs"]
mod tests;
