# nakara-storage

Named local and S3-compatible storage disks for the Nakara framework.

Part of [Nakara](https://github.com/adityadarma/nakara), a modular web and background-job framework for Rust. Applications normally use this crate through the `nakara` facade, where it is available as `nakara::storage`.

## Usage

Enable it in an application with the `nakara` CLI:

```bash
nakara add storage
```

or by hand in `Cargo.toml`:

```toml
[dependencies]
nakara = { version = "0.1", default-features = false, features = ["storage", "storage-s3"] }
```

## What it provides

- Named disks that are validated only when they are used.
- A `local` driver, and an S3-compatible driver with the `storage-s3` feature.
- Write, read, delete, copy, move, list, metadata, and URL operations, including streams and temporary URLs.

## Documentation

- [File Storage](https://adityadarma.github.io/nakara/digging-deeper/storage/)
- [Environment Variables](https://adityadarma.github.io/nakara/reference/environment/)

## Status

Nakara is in development and not production-ready. Licensed under MIT.
