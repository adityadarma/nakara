use nakara::prelude::*;

use crate::{modules, providers};

/// `serve` runs when no command is given. Framework modules add their own
/// commands, such as `migrate` or `queue:work`. Route modules are only in
/// `http`.
pub fn console(app: Application) -> ConsoleKernel<dyn Module> {
    ConsoleKernel::new(app)
        .providers(providers::all())
        .serve(http)
}

/// HTTP kernel for `serve`: providers bind services, route modules map URLs.
pub fn http(app: Application) -> HttpKernel {
    HttpKernel::new(app)
        .providers(providers::all())
        .routes(modules::routes())
}
