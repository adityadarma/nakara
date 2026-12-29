---
title: Console Commands
description: Run application commands, write your own, and use the code generators.
---

Every Nakara process is a console command. The application binary reads the command name from its arguments: `serve` starts HTTP, `queue:work` starts a worker, `migrate` runs migrations. Each framework crate owns its commands, so an application only has the commands of the features it enables.

## Running commands

```bash
cargo run -- list                 # show every command
cargo run -- migrate:status
cargo run -- make:controller Posts
cargo run                         # the default command
```

`list`, `help`, `-h`, and `--help` print the command list:

```text
Usage: blog <command> [arguments]

Available commands:
  list             Show available commands
  make:controller  Create a controller and register it: make:controller [name] [--module <module> --single|--folder]
  ...
```

Without arguments, the binary runs the kernel's default command: `serve` for the HTTP profile, `queue:work` for the worker profile, `schedule:work` for the scheduler profile. The console profile has none, so it prints the list. An unknown name prints the list to standard error and exits with an error.

In a release build, run the binary directly: `./target/release/blog queue:work`.

## Built-in commands

| Owner | Commands |
| --- | --- |
| Core | `make:service`, `make:provider` |
| HTTP | `serve`, `make:module`, `make:controller`, `make:middleware` |
| Database | `migrate`, `migrate:status`, `migrate:rollback`, `db:seed`, `make:model`, `make:migration`, `make:seeder`, `make:session-table`, `make:cache-table`, `make:queue-table`, `make:access-token-table` |
| Events | `make:event`, `make:listener` |
| Validation | `make:validation` |
| Queue | `queue:work`, `queue:failed`, `queue:retry`, `queue:stats`, `queue:health`, `make:job` |
| Schedule | `schedule:work`, `schedule:run`, `schedule:list` |
| Cache | `cache:clear`, `cache:prune` |
| Session | `session:prune` |
| Authentication | `auth:prune-tokens` (`auth:prune-tokens:<provider>` for each user type of `for_provider`) |

The pages for each feature describe their commands: [Migrations and Seeders](/database/migrations/), [Queues](/digging-deeper/queues/), [Task Scheduling](/digging-deeper/scheduling/), [Cache](/digging-deeper/cache/), [Sessions and CSRF](/security/sessions/), and [Authentication](/security/authentication/).

## Generators

Generators write plain Rust into the application and add the `mod` declarations and registry entries. Run them from the application root.

| Command | Writes |
| --- | --- |
| `make:module <name>` | `src/modules/<name>/mod.rs` |
| `make:controller [name]` | A controller, registered in `controllers::routes()`, or in `modules::routes()` with `--module`. Creates the registry and its `src/kernel.rs` line the first time |
| `make:service [name]` | A service struct |
| `make:event [name]` | An event struct, in `src/events/<name>.rs`. Needs `events` |
| `make:listener [name] [event-type]` | A listener function, in `src/listeners/<name>.rs` (`src/modules/<module>/listeners/<name>.rs` with `--module`), registered in `src/listeners/mod.rs`. See [Events](/digging-deeper/events/#application-events). Needs `events` |
| `make:model <name>` | A database model |
| `make:middleware <name>` | `src/middleware/<name>.rs` |
| `make:provider <name>` | `src/providers/<name>.rs`, registered in `providers::all()` |
| `make:validation [name]` | A validation struct, in `src/validations/<name>.rs`. See [Validation](/basics/validation/#generating-a-validation). Needs `validation` |
| `make:job <name>` | A queue job |
| `make:migration <name>` | A migration file |
| `make:seeder <name>` | A seeder |

### Flags

| Flag | Effect |
| --- | --- |
| `--module <name>` (or `--module=<name>`) | Write inside `src/modules/<name>/`. The module must exist |
| `--single` | Inside a module: `modules/<module>/<kind>.rs` |
| `--folder` | Inside a module: `modules/<module>/<kinds>/<name>.rs` |
| `--force` | Overwrite an existing file |
| `--dry-run` | Print what would change and write nothing |

Rules:

- Inside a module, choose `--single` or `--folder`. `make:model` and `make:listener` are the exceptions. `make:model` always writes `models/<name>.rs`. `make:listener` always writes `<module>/listeners/<name>.rs`, because every listener is a function named `handle`, and refuses `--single`.
- `--single` and `--folder` without `--module` are an error.
- `--single` on an existing file appends the new item below the old ones and merges `use` lines. The command fails when that name is already defined in the file. `--force` overwrites the whole file instead.
- Only `--single` appends. Without it, an existing file always needs `--force`.
- Without `--module`, the name is required and the file goes to `src/<kinds>/<name>.rs`, for example `src/services/mailer.rs`.
- `make:middleware` and `make:provider` always write to `src/middleware/` and `src/providers/`; `--module` does not apply.
- Names are converted to `snake_case` for files and `PascalCase` for types: `make:service PostPublisher` writes `post_publisher.rs` with `struct PostPublisher`.

```bash
cargo run -- make:service --module blog --single                # src/modules/blog/service.rs
cargo run -- make:service PostPublisher --module blog --folder  # src/modules/blog/services/post_publisher.rs
cargo run -- make:service Mailer                                # src/services/mailer.rs
cargo run -- make:model post_comment --module blog              # src/modules/blog/models/post_comment.rs
```

See [Modules](/basics/modules/) for module layouts.

## Writing a command

Implement the `Command` trait:

```rust
use nakara::prelude::*;

pub struct SendReport;

impl Command for SendReport {
    fn name(&self) -> &'static str {
        "report:send"
    }

    fn description(&self) -> &'static str {
        "Email the daily report: report:send [recipient]"
    }

    fn run<'a>(&'a self, ctx: CommandContext<'a>) -> CommandFuture<'a> {
        Box::pin(async move {
            let recipient = ctx.args().first().map(String::as_str).unwrap_or("team@example.com");
            let mailer = ctx.resolve::<nakara::mail::MailManager>()?;
            // ...
            println!("report sent to {recipient}");
            Ok(())
        })
    }
}
```

Register it on the console kernel in `src/kernel.rs`:

```rust
ConsoleKernel::new(app)
    .providers(providers::all())
    .command(crate::commands::SendReport)
    .serve(http)
```

Or return it from a provider, which keeps the command next to the services it uses:

```rust
impl Provider for ReportsProvider {
    fn name(&self) -> &'static str {
        "reports"
    }

    fn commands(&self) -> Vec<Box<dyn Command>> {
        vec![Box::new(SendReport)]
    }
}
```

Command names must not be empty, start with `-`, contain whitespace, or reuse `list`, `help`, `-h`, or `--help`. Two commands with the same name fail at startup.

### The `Command` trait

| Method | Default | Purpose |
| --- | --- | --- |
| `name()` | required | Name typed by the user, such as `report:send` |
| `description()` | required | One line shown by `list` |
| `mode()` | `Some(ExecutionMode::Console)` | Which providers start before `run`. `None` runs without the provider lifecycle |
| `providers()` | `ProviderSelection::All` | `ProviderSelection::Only(&["mail"])` starts only those providers and their dependencies |
| `bootstrap()` | `mode().is_some()` | Whether the kernel's bootstrap hooks build the initial container |
| `run(ctx)` | required | The command body |

With `mode()` set, the kernel starts the providers active in that mode, runs the command, and shuts the providers down afterwards. Return `None` for commands that need no services, such as generators.

Starting only the providers a command needs makes it faster and avoids connecting to services it does not use:

```rust
fn providers(&self) -> ProviderSelection {
    ProviderSelection::Only(&["mail"])
}
```

### `CommandContext`

| Method | Returns |
| --- | --- |
| `args()` | Arguments after the command name |
| `no_args("name")` | An error when any argument was given |
| `resolve::<T>()` | A service from the container |
| `container()` | The container |
| `app()` | The `Application`, for `app().config::<T>()` |
| `mode()` | The execution mode, or `None` |

A command returns `CommandResult`, which is `Result<(), Box<dyn Error + Send + Sync>>`. An error is printed and the process exits with a non-zero status.
