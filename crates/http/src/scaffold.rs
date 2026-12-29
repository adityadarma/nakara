//! `make:module`, `make:controller`, and `make:middleware`, registered next to `serve` by
//! `ConsoleServe::serve`. They write plain Rust into the application and
//! declare it in the nearest `mod` registry, like the generators of
//! `nakara-core`.

use std::{fs, path::Path};

use nakara_core::{
    Command, CommandContext, CommandFuture, CommandResult, ExecutionMode,
    scaffold::{self, Kind, Request, Target},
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
/// Registries `make:controller` and `make:module` create the first time they
/// are needed, so a project has only the ones it uses.
const CONTROLLERS_REGISTRY: &str = include_str!("../stubs/controllers/mod.rs");
const MODULES_REGISTRY: &str = include_str!("../stubs/modules.rs");
const MODULE_STUB: &str = include_str!("../stubs/make/module.stub");
const CONTROLLER_STUB: &str = include_str!("../stubs/make/controller.stub");
const MIDDLEWARE_STUB: &str = include_str!("../stubs/make/middleware.stub");
const MODULE_USAGE: &str = "usage: make:module <name> [--dry-run]";
const MIDDLEWARE_USAGE: &str = "usage: make:middleware <name> [--force] [--dry-run]";
const CONTROLLER_USAGE: &str =
    "usage: make:controller [name] [--module <module> --single|--folder] [--force] [--dry-run]";

struct Make {
    name: &'static str,
    description: &'static str,
    run: fn(&Path, &[String]) -> CommandResult,
}

const MAKE_MODULE: Make = Make {
    name: "make:module",
    description: "Create a module folder for one feature: make:module <name> [--dry-run]",
    run: make_module,
};

const MAKE_CONTROLLER: Make = Make {
    name: "make:controller",
    description: "Create a controller and register it: make:controller [name] [--module <module> --single|--folder]",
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
    description: "Create src/middleware/<name>.rs: make:middleware <name> [--force] [--dry-run]",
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

/// Creates `modules/<name>/mod.rs` and declares it in `modules/mod.rs`. A
/// module is the folder of one feature; its controllers, services, and models
/// come from the other `make:*` commands with `--module <name>`. The first
/// module also creates `src/modules/mod.rs` and adds
/// `.routes(crate::modules::routes())` to `src/kernel.rs`.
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
    let dir = modules.join(&name);
    if dir.exists() || modules.join(format!("{name}.rs")).exists() {
        return Err(format!("module already exists: {}", dir.display()).into());
    }
    let created = !index.is_file();
    let mut declarations = vec![(index, format!("pub mod {name};"))];
    let library = src.join("lib.rs");
    if created && library.is_file() {
        declarations.push((library, "pub mod modules;".to_owned()));
    }

    let target = Target {
        file: dir.join("mod.rs"),
        name: name.clone(),
        type_name: scaffold::pascal(&name),
        path: name.clone(),
        declarations,
        registry_header: if created { MODULES_REGISTRY } else { "" },
        append: false,
    };
    let source = scaffold::fill(MODULE_STUB, &[("name", &name)]);
    scaffold::write(&target, &source, false, dry_run)?;
    if created {
        route_kernel(src, "modules", dry_run)?;
    }
    if !dry_run {
        println!("Next: `make:controller|service|model --module {name} --single|--folder`.");
    }
    Ok(())
}

/// Adds `.routes(crate::<registry>::routes())` above the `nakara:routes:end`
/// marker of the `http` function in `src/kernel.rs`. Nothing happens when the
/// application has no HTTP kernel or already lists the registry. A kernel
/// without the marker is left alone and the line is printed for you to add.
fn route_kernel(src: &Path, registry: &str, dry_run: bool) -> CommandResult {
    let kernel = src.join("kernel.rs");
    let Ok(contents) = fs::read_to_string(&kernel) else {
        return Ok(());
    };
    if !contents.contains("HttpKernel") {
        return Ok(());
    }
    let call = format!("{registry}::routes()");
    if contents.lines().any(|line| {
        let line = line.trim();
        line.starts_with(".routes(") && line.contains(&call)
    }) {
        return Ok(());
    }
    let entry = format!(".routes(crate::{call})");
    let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
    let Some(at) = lines.iter().position(|line| line.trim() == ROUTES_MARKER) else {
        println!(
            "Add `{entry}` to the HttpKernel in {} by hand: it has no `{ROUTES_MARKER}` marker.",
            kernel.display()
        );
        return Ok(());
    };
    if dry_run {
        println!("would add `{entry}` to {}", kernel.display());
        return Ok(());
    }
    let indent: String = lines[at]
        .chars()
        .take_while(|character| character.is_whitespace())
        .collect();
    lines.insert(at, format!("{indent}{entry}"));
    fs::write(&kernel, lines.join("\n") + "\n")
        .map_err(|error| format!("write {}: {error}", kernel.display()))?;
    println!("Added `{entry}` to {}.", kernel.display());
    Ok(())
}

/// Adds `entry` before the `nakara:routes:end` marker of a controller registry.
fn register_controller(index: &Path, entry: &str) -> CommandResult {
    let contents =
        fs::read_to_string(index).map_err(|error| format!("read {}: {error}", index.display()))?;
    if contents.lines().any(|line| line.trim() == entry) {
        return Ok(());
    }
    let mut lines: Vec<String> = contents.lines().map(str::to_owned).collect();
    let at = lines
        .iter()
        .position(|line| line.trim() == ROUTES_MARKER)
        .ok_or_else(|| {
            format!(
                "{} has no `{ROUTES_MARKER}` marker; add `{entry}` by hand or restore the marker",
                index.display()
            )
        })?;
    let indent: String = lines[at]
        .chars()
        .take_while(|character| character.is_whitespace())
        .collect();
    lines.insert(at, format!("{indent}{entry}"));
    fs::write(index, lines.join("\n") + "\n")
        .map_err(|error| format!("write {}: {error}", index.display()))?;
    Ok(())
}

/// Whether `index` is a controller registry: it exists and keeps its marker.
fn has_routes_marker(index: &Path) -> bool {
    fs::read_to_string(index)
        .is_ok_and(|contents| contents.lines().any(|line| line.trim() == ROUTES_MARKER))
}

/// Writes a `<Name>Controller` struct whose routes are declared with the
/// `#[controller]` attributes, and registers it. A controller outside a module
/// goes to `controllers::routes()` in `src/controllers/mod.rs`, which the first
/// controller creates together with its line in `src/kernel.rs`. A controller
/// inside a module uses `modules::routes()` in `src/modules/mod.rs`. A project
/// whose `src/controllers/mod.rs` has no marker (made before the registry
/// existed) keeps registering in `src/modules/mod.rs`.
fn make_controller(src: &Path, args: &[String]) -> CommandResult {
    let request = Request::parse(args)?;
    let name = match request.args.as_slice() {
        [] => None,
        [name] => Some(name.as_str()),
        _ => return Err(CONTROLLER_USAGE.into()),
    };
    let controllers = src.join("controllers/mod.rs");
    let legacy =
        request.module.is_none() && controllers.is_file() && !has_routes_marker(&controllers);
    let in_controllers = request.module.is_none() && !legacy;
    let (index, registry_name) = if in_controllers {
        (controllers, "controllers::routes()")
    } else {
        (src.join("modules/mod.rs"), "modules::routes()")
    };
    let created = !index.is_file();
    if created && !in_controllers {
        let module = request.module.as_deref().unwrap_or("<name>");
        return Err(format!(
            "{} not found; create the module first with `make:module {module}`",
            index.display()
        )
        .into());
    }
    let registry = if created {
        CONTROLLERS_REGISTRY.to_owned()
    } else {
        fs::read_to_string(&index).map_err(|error| format!("read {}: {error}", index.display()))?
    };
    if !registry.lines().any(|line| line.trim() == ROUTES_MARKER) {
        return Err(format!(
            "{} has no `{ROUTES_MARKER}` marker; restore the controller registry before generating a controller",
            index.display()
        )
        .into());
    }

    let mut target = scaffold::target(src, CONTROLLER, &request, name)?;
    if created {
        target.registry_header = CONTROLLERS_REGISTRY;
    }
    // The registry names the controller from outside its module.
    for (_, declaration) in &mut target.declarations {
        if declaration.starts_with("mod ") {
            *declaration = format!("pub {declaration}");
        }
    }
    let struct_name = format!("{}Controller", target.type_name);
    let entry = match (&request.module, in_controllers) {
        (Some(module), _) => format!("Box::new({module}::{}::{struct_name}),", target.path),
        (None, true) => format!("Box::new({}::{struct_name}),", target.name),
        (None, false) => format!("Box::new({}::{struct_name}),", target.path),
    };
    let source = scaffold::fill(
        CONTROLLER_STUB,
        &[
            ("name", &target.name),
            ("struct", &struct_name),
            ("registry", registry_name),
        ],
    );
    scaffold::write(&target, &source, request.force, request.dry_run)?;
    if request.dry_run {
        println!("would add `{entry}` to {}", index.display());
        if created {
            route_kernel(src, "controllers", true)?;
        }
        return Ok(());
    }
    register_controller(&index, &entry)?;
    println!("Registered {struct_name} in {}.", index.display());
    if created {
        route_kernel(src, "controllers", false)?;
    }
    Ok(())
}

/// Writes `src/middleware/<name>.rs` with `pub fn middleware() -> HttpMiddleware`
/// and declares it `pub` in `src/middleware/mod.rs` and `src/lib.rs`, so an
/// unused middleware does not warn. Middleware is shared by routes and groups
/// of every module, so it has no `--module` form.
fn make_middleware(src: &Path, args: &[String]) -> CommandResult {
    let request = Request::parse(args)?;
    if request.module.is_some() || request.layout.is_some() {
        return Err(
            "middleware always goes to src/middleware/<name>.rs; `--module`, `--single`, and `--folder` do not apply"
                .into(),
        );
    }
    let name = match request.args.as_slice() {
        [name] => name.as_str(),
        _ => return Err(MIDDLEWARE_USAGE.into()),
    };
    // `middleware.rs` and `middleware/mod.rs` cannot exist together.
    let file = src.join("middleware.rs");
    if file.exists() {
        return Err(format!(
            "{} exists; move it to src/middleware/mod.rs so each middleware can have its own file",
            file.display()
        )
        .into());
    }
    let target = scaffold::target(src, MIDDLEWARE, &request, Some(name))?;
    let source = scaffold::fill(
        MIDDLEWARE_STUB,
        &[("name", &target.name), ("path", &target.path)],
    );
    scaffold::write(&target, &source, request.force, request.dry_run)
}

#[cfg(test)]
#[path = "../tests/unit/scaffold.rs"]
mod tests;
