use nakara::prelude::*;

use crate::{modules, providers};

/// Framework modules first, then application modules.
pub fn console(app: Application) -> ConsoleKernel<dyn Module> {
    ConsoleKernel::new(app)
        .providers(providers::all())
        .modules(modules::all())
        .default_command("queue:work")
}
