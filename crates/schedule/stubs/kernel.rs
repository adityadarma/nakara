use nakara::prelude::*;

use crate::{modules, providers};

/// Framework providers first, then application modules. `schedule:work`
/// runs when no command is given.
pub fn console(app: Application) -> ConsoleKernel<dyn Provider> {
    ConsoleKernel::new(app)
        .providers(providers::all())
        .modules(modules::all())
        .default_command("schedule:work")
}
