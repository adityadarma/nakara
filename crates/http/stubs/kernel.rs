use nakara::prelude::*;

use crate::providers;

/// `serve` runs when no command is given. Framework modules add their own
/// commands, such as `migrate` or `queue:work`. Controllers are only in
/// `http`.
pub fn console(app: Application) -> ConsoleKernel<dyn Provider> {
    ConsoleKernel::new(app)
        .providers(providers::all())
        .serve(http)
}

/// HTTP kernel for `serve`: providers bind services, controllers map URLs.
/// `make:controller` and `make:module` add the `.routes(..)` line above the
/// marker the first time you use them. The marker sits inside the chain, where
/// `rustfmt` leaves it alone.
pub fn http(app: Application) -> HttpKernel {
    HttpKernel::new(app)
        // nakara:routes:end
        .providers(providers::all())
}
