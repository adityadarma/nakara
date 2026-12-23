# nakara-crypt

Authenticated encryption of strings, bytes, and serialized fields with AES-256-GCM for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::crypt`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add crypt
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["crypt"] }
```

## What it provides

- Ciphertext in the form `nakara:v1:<key-id>:<nonce>:<ciphertext>`.
- A key taken from `APP_KEY`, with key IDs so that a key can be rotated.

## Documentation

- [Encryption](https://adityadarma.github.io/nakara/security/encryption/)
- [Environment Variables](https://adityadarma.github.io/nakara/reference/environment/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
