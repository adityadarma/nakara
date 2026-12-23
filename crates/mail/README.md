# nakara-mail

Named mail transports for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::mail`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add mail
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["mail", "mail-smtp"] }
```

## What it provides

- `smtp` (feature `mail-smtp`), `sendmail` (feature `mail-sendmail`), `log`, `array`, and `fail` transports, and custom transports.
- Several named mailers in one application.

## Documentation

- [Mail](https://adityadarma.github.io/nakara/digging-deeper/mail/)
- [Environment Variables](https://adityadarma.github.io/nakara/reference/environment/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
