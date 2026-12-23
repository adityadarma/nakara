# nakara-core

Core of the Nakara framework: application lifecycle, providers, container, configuration, and console commands.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::core`.

## Usage

It is part of every Nakara application and needs no feature of its own. `nakara new` wires it into the project.

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = [] }
```

## What it provides

- `Application` builder and the provider lifecycle: `init`, `register`, `boot`, and `shutdown`, in dependency order.
- A service container shared by every provider, with task scopes for requests, jobs, and commands.
- Typed configuration read from the environment (`env::string`, `env::parse`, `Setting<T>`), loaded and validated on first use.
- `ConsoleKernel` and the `Command` trait, plus the `make:provider` and `make:service` generators.

## Documentation

- [Application and Providers](https://adityadarma.github.io/nakara/basics/application/)
- [Modules](https://adityadarma.github.io/nakara/basics/modules/)
- [Console Commands](https://adityadarma.github.io/nakara/basics/console/)
- [Configuration](https://adityadarma.github.io/nakara/getting-started/configuration/)
- [Architecture](https://adityadarma.github.io/nakara/reference/architecture/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
