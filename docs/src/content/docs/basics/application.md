---
title: Application and Providers
description: How a Nakara application starts, how providers bind services, and how kernels run each process kind.
---

A Nakara application is a normal Rust binary. `src/main.rs` calls `app::run()`, which builds an `Application` from the registered configs and hands it to the console kernel. The console kernel reads the command from the arguments and runs it. `serve` starts HTTP, `queue:work` starts a worker, and so on.

## Startup

The generated `src/lib.rs`:

```rust
pub mod config;
pub mod kernel;
pub mod modules;
pub mod providers;
// nakara:modules:end

pub async fn run() -> anyhow::Result<()> {
    let app = config::register(nakara::core::Application::builder())
        .build()
        .await?;
    kernel::console(app)
        .run(std::env::args().skip(1))
        .await
        .map_err(|error| anyhow::anyhow!(error))
}
```

`config::register` adds one loader per config file (see [Configuration](/getting-started/configuration/)). Loaders run on first use, not at startup.

## Kernels

`src/kernel.rs` wires providers and controllers to a kernel. Its content depends on the profile, which `nakara new` infers from the features.

### HTTP profile

```rust
use nakara::prelude::*;

use crate::providers;

pub fn console(app: Application) -> ConsoleKernel<dyn Provider> {
    ConsoleKernel::new(app)
        .providers(providers::all())
        .serve(http)
}

pub fn http(app: Application) -> HttpKernel {
    HttpKernel::new(app)
        .providers(providers::all())
        // nakara:routes:end
}
```

`make:controller` and `make:module` add `.routes(crate::controllers::routes())` and `.routes(crate::modules::routes())` above the marker the first time you use each, so a project has only the registries it uses.

`ConsoleServe::serve` registers the `serve` command, makes it the default command, and adds the `make:module`, `make:controller`, and `make:middleware` generators. `serve` calls `http(app)` to build the HTTP kernel.

### Worker, scheduler, and console profiles

These profiles have no HTTP kernel:

```rust
pub fn console(app: Application) -> ConsoleKernel<dyn Provider> {
    ConsoleKernel::new(app)
        .providers(providers::all())
        .modules(modules::all())
        .default_command("queue:work") // worker; "schedule:work" for scheduler
}
```

The console profile has no `default_command`, so running the binary without arguments prints the command list.

### `ConsoleKernel` methods

| Method | Purpose |
| --- | --- |
| `providers(..)` | Framework and third-party providers |
| `modules(..)` | Application providers for console, worker, and scheduler processes |
| `command(cmd)` / `commands(..)` | Register commands directly |
| `default_command(name)` | Command to run when no arguments are given |
| `bootstrap(hook)` | Extend the initial container before a command runs |
| `run(args)` | Parse the arguments and run the command |

### `HttpKernel` methods

| Method | Purpose |
| --- | --- |
| `provider(p)` / `providers(..)` | Providers that bind services. Providers own no routes |
| `route(c)` / `routes(..)` | Controllers |
| `middleware(m)` | Global middleware, see [Middleware](/basics/middleware/) |
| `middleware_group(name, [..])` | Define a named group, replacing an earlier one |
| `append_to_group` / `prepend_to_group` | Add to a group, creating it if needed |
| `server(config)` | Override the host and port from `src/config/server.rs` |
| `adapter(a)` | Choose the server adapter (Axum by default, Actix with `http-actix`) |
| `into_application()` | Start every provider without opening a port, for tests and embedding |

## Providers

A provider binds services into the container and owns console commands. Framework crates ship their own providers (`DatabaseProvider`, `CacheProvider`, `SessionProvider`, ...). `nakara add` registers them in `src/providers/mod.rs`:

```rust
use nakara::core::Provider;
use nakara::database::DatabaseProvider;
// nakara:imports:end

#[rustfmt::skip]
pub fn all() -> Vec<Box<dyn Provider>> {
    vec![
        Box::new(DatabaseProvider::new().source(crate::database::ApplicationDatabase)),
        // nakara:providers:end
    ]
}
```

Keep the `// nakara:*:end` markers. `nakara add`, `nakara remove`, and `make:provider` insert lines above them.

### Writing a provider

```bash
cargo run -- make:provider billing
```

This writes `src/providers/billing.rs` and adds `Box::new(billing::BillingProvider),` to `providers::all()`:

```rust
use nakara::prelude::*;

pub struct BillingProvider;

impl Provider for BillingProvider {
    fn name(&self) -> &'static str {
        "billing"
    }

    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        ctx.bind(BillingClient::new("https://billing.example.com"));
        Ok(())
    }
}
```

`make:provider` accepts `--force` and `--dry-run`. Providers always go to `src/providers/`, so `--module`, `--single`, and `--folder` are rejected.

### The `Provider` trait

Every method except `name` has a default:

| Method | When it runs | Use it to |
| --- | --- | --- |
| `name()` | Always | Identify the provider. Other providers list it in `dependencies` |
| `dependencies()` | Before start | List providers that must start first |
| `modes()` | Before start | Limit the provider to some `ExecutionMode`s (`Http`, `Console`, `Worker`, `Scheduler`) |
| `init(ctx)` | First, async, one provider at a time | Open connections and other async setup |
| `register(ctx)` | After every `init` | Bind services into the container |
| `boot(ctx)` | After every `register` | Read services other providers bound |
| `shutdown(ctx)` | After the process finishes, in reverse order | Release resources |
| `commands()` | When the kernel is built | Provide console commands |

A provider always runs after the providers in its `dependencies()`. Once its `init` succeeds, `shutdown` is called exactly once, also when a later step fails, so `shutdown` must cope with a provider that only partly started.

`RegisterContext` and `ProviderContext` expose `mode()`, `config::<T>()`, `resolve::<T>()`, `get::<T>()`, and `contains::<T>()`. `RegisterContext` also has `bind`, `bind_arc`, `bind_named`, and `extend`.

## The container

The container maps a type, optionally with a name, to a shared `Arc<T>`.

```rust
ctx.bind(PaymentGateway::new());
ctx.bind_named("reports", ReportStore::new());

let gateway = ctx.resolve::<PaymentGateway>()?; // error when missing
let maybe = ctx.get::<PaymentGateway>();        // Option
let reports = ctx.resolve_named::<ReportStore>("reports")?;
```

In HTTP handlers, take a bound value with the `Inject<T>` extractor. See [Requests and Responses](/basics/requests-responses/).

## Services

Application logic lives in services: plain structs that controllers create. They need no provider.

```bash
cargo run -- make:service PostPublisher                        # src/services/post_publisher.rs
cargo run -- make:service --module blog --single               # src/modules/blog/service.rs
cargo run -- make:service PostPublisher --module blog --folder # src/modules/blog/services/post_publisher.rs
```

```rust
#[derive(Clone, Default)]
pub struct PostPublisher;

impl PostPublisher {
    pub fn new() -> Self {
        Self
    }
}
```

Bind a service in a provider only when it holds shared state, such as a client with a connection pool.

## Configuration access

Any code with the `Application` reads configs with `app.config::<T>()`. The first call runs the loader and validates the result. Later calls return the cached value:

```rust
let database = app.config::<nakara::database::DatabaseConfig>()?;
```
