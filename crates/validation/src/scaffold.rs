//! Generator behind `make:validation`. It writes plain Rust into the
//! application and declares the new file in the nearest `mod` registry, like
//! the core generators: `src/validations/<name>.rs`, listed in
//! `src/validations/mod.rs` and `src/lib.rs`.

use std::path::Path;

use nakara_core::{
    Command, CommandContext, CommandFuture, CommandResult, ExecutionMode,
    scaffold::{Kind, Request, application_root, fill, target, write},
};

const VALIDATION: Kind = Kind {
    singular: "validation",
    plural: "validations",
};
const STUB: &str = include_str!("../stubs/make/validation.stub");
const USAGE: &str =
    "usage: make:validation [name] [--module <module> --single|--folder] [--force] [--dry-run]";

struct MakeValidation;

pub(crate) fn commands() -> Vec<Box<dyn Command>> {
    vec![Box::new(MakeValidation)]
}

impl MakeValidation {
    fn generate(&self, src: &Path, args: &[String]) -> CommandResult {
        let request = Request::parse(args)?;
        let name = match request.args.as_slice() {
            [] => None,
            [name] => Some(name.as_str()),
            _ => return Err(USAGE.into()),
        };
        if request.module.is_none() {
            let file = src.join("validations.rs");
            if file.exists() {
                return Err(format!(
                    "{} exists; move it to src/validations/mod.rs so each validation can have its own file",
                    file.display()
                )
                .into());
            }
        }
        let target = target(src, VALIDATION, &request, name)?;
        let source = fill(STUB, &[("struct", &target.type_name)]);
        write(&target, &source, request.force, request.dry_run)
    }
}

impl Command for MakeValidation {
    fn name(&self) -> &'static str {
        "make:validation"
    }

    fn description(&self) -> &'static str {
        "Create a validation struct: make:validation [name] [--module <module> --single|--folder]"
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
