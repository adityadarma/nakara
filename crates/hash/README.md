# nakara-hash

Password hashing (Argon2id, bcrypt, scrypt) for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::hash`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add hash --driver hash=argon2id
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["hash-argon2id"] }
```

## What it provides

- Argon2id, bcrypt, and scrypt behind one interface. Enable at least one of `hash-argon2id`, `hash-bcrypt`, or `hash-scrypt`; the crate does not compile without a driver feature.
- Verification of hashes made by another driver, and a rehash check.

## Documentation

- [Hashing](https://adityadarma.github.io/nakara/security/hashing/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
