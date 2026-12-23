# Nakara

A modular web and background-job framework for Rust. Every feature is its own crate and Cargo feature, so an application compiles only what it uses: an HTTP API, a queue worker, a scheduler, a console tool, or any mix.

> Status: in development and not production-ready.

**Documentation: <https://adityadarma.github.io/nakara>**

## Quick start

Install the CLI, then create a project:

```bash
curl -fsSL https://adityadarma.github.io/nakara/install.sh | bash
# or: cargo install nakara-cli

nakara new blog --profile http --with database --driver database=sqlite
cd blog
cp .env.example .env
cargo run -- migrate
cargo run -- serve
```

See [Installation](https://adityadarma.github.io/nakara/getting-started/installation/) and [Your First Project](https://adityadarma.github.io/nakara/getting-started/first-project/).

## License

MIT. See [`LICENSE`](LICENSE).
