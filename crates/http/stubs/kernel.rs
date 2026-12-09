use nakara::prelude::*;

use crate::{modules, providers};

/// Framework providers only; route modules exist only in HTTP.
fn console_providers() -> Vec<Box<dyn Module>> {
    providers::all()
}

/// `serve` runs when no command is given. Framework modules add their own
/// commands, such as `migrate` or `queue:work`.
pub fn console(app: Application) -> ConsoleKernel<dyn Module> {
    ConsoleKernel::new(app)
        .providers(console_providers())
        .command(ServeCommand::new(http))
        .default_command("serve")
}

/// HTTP kernel for `serve`: providers bind services, route modules map URLs.
pub fn http(app: Application) -> HttpKernel {
    HttpKernel::new(app)
        .providers(providers::all())
        .routes(modules::routes())
}
