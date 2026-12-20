use nakara_core::{
    Application, Command, CommandContext, CommandFuture, ConsoleKernel, ExecutionMode, Provider,
};

use crate::{HttpKernel, ServerConfig};

type KernelFactory = dyn Fn(Application) -> HttpKernel + Send + Sync;

/// `serve`: builds the application's `HttpKernel` and serves it until
/// SIGINT/SIGTERM. The kernel receives the console command's base container
/// (which contains the `Application`) and runs the HTTP module lifecycle;
/// providers such as `DatabaseProvider` open their resources there. The
/// address comes from the application's `ServerConfig` and replaces any
/// `server(..)` set by the factory. Runs without the console lifecycle
/// because `HttpKernel` owns the lifecycle in `ExecutionMode::Http`.
pub struct ServeCommand {
    kernel: Box<KernelFactory>,
}

impl ServeCommand {
    pub fn new(kernel: impl Fn(Application) -> HttpKernel + Send + Sync + 'static) -> Self {
        Self {
            kernel: Box::new(kernel),
        }
    }
}

impl Command for ServeCommand {
    fn name(&self) -> &'static str {
        "serve"
    }
    fn description(&self) -> &'static str {
        "Start the HTTP server"
    }
    fn mode(&self) -> Option<ExecutionMode> {
        None
    }
    fn bootstrap(&self) -> bool {
        true
    }
    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            ctx.no_args(self.name())?;
            let server = (*ctx.app().config::<ServerConfig>()?).clone();
            let kernel = (self.kernel)(ctx.app().clone()).base_container(ctx.container().clone());
            kernel.server(server).serve().await?;
            Ok(())
        })
    }
}

/// Adds `serve` to a console kernel and makes it the default command. With
/// the `scaffold` feature it also adds `make:module`, `make:controller`, and `make:middleware`.
pub trait ConsoleServe {
    fn serve(self, kernel: impl Fn(Application) -> HttpKernel + Send + Sync + 'static) -> Self;
}

impl<M: ?Sized + Provider> ConsoleServe for ConsoleKernel<M> {
    fn serve(self, kernel: impl Fn(Application) -> HttpKernel + Send + Sync + 'static) -> Self {
        let kernel = self.command(ServeCommand::new(kernel));
        #[cfg(feature = "scaffold")]
        let kernel = kernel.commands(crate::scaffold::commands());
        kernel.default_command("serve")
    }
}
#[cfg(test)]
#[path = "../tests/unit/command.rs"]
mod tests;
