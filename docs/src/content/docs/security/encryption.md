---
title: Encryption
description: Encrypt strings, bytes, and serialized fields with AES-256-GCM using the application key.
---

`nakara-crypt` encrypts and decrypts application data with AES-256-GCM. Use it for values you must read back later, such as API credentials of a third party or personal data stored in a column. For passwords, use [Hashing](/security/hashing/) instead.

## Installing

```bash
nakara add crypt
```

This enables the `crypt` feature, writes `src/config/crypt.rs`, and registers `CryptProvider` in `src/providers/mod.rs`. `CryptProvider` binds a `Crypt` service in every process kind: HTTP, console, worker, and scheduler.

## The application key

The secret is `APP_KEY`, read by `src/config/app.rs` as part of `ApplicationConfig`:

```rust
use nakara::core::{ApplicationConfig, ApplicationKey, env};

pub fn app() -> Result<ApplicationConfig, env::EnvError> {
    Ok(ApplicationConfig {
        key: ApplicationKey::new(env::string("APP_KEY")),
        timezone: env::string("APP_TIMEZONE").into(),
    })
}
```

`APP_KEY` must contain at least 32 bytes. Use random bytes, for example:

```bash
openssl rand -base64 48 | tr -d '\n'
```

Put the result in `.env` for local work, and in your deployment's environment or secret manager in production. Never commit it. The generated `.env.example` only holds the placeholder `APP_KEY=replace-with-a-random-secret-at-least-32-bytes`; replace it before you rely on encryption.

An unset key is not an error by itself. Only the services that need it fail: `CryptProvider` stops startup with `crypt: invalid configuration`, and the `cookie` session driver requires it too (see [Sessions and CSRF](/security/sessions/)). A key shorter than 32 bytes fails when the config loads. The key never appears in `Debug` output or error messages.

`nakara-crypt` does not use `APP_KEY` directly as the AES key. It derives a 256-bit key with SHA-256 over a fixed label and the secret, so the same `APP_KEY` cannot be reused by another subsystem as the same key.

## Configuration

```rust
use nakara::core::{Setting, env::EnvError};
use nakara::crypt::CryptConfig;

pub fn crypt() -> Result<CryptConfig, EnvError> {
    Ok(CryptConfig {
        primary: Setting::Unset,
    })
}
```

`primary` is the key ID written into new ciphertext. It is not secret. Unset means `app` (`CryptConfig::PRIMARY_KEY_ID`). A key ID is 1 to 32 characters of `a-z`, `0-9`, or `_`. Change it only to mark a boundary, for example during a data migration, so you can tell old ciphertext from new.

## Encrypting and decrypting

Take the service with `Inject<Crypt>` in a handler, or resolve it from the container in a command or job:

```rust
use nakara::crypt::{Crypt, CryptError};

fn protect(crypt: &Crypt) -> Result<(), CryptError> {
    // Strings
    let token = crypt.encrypt_string("sk_live_abc123")?;
    let plain = crypt.decrypt_string(&token)?;

    // Bytes
    let blob = crypt.encrypt(b"\x00\x01\x02")?;
    let bytes: Vec<u8> = crypt.decrypt(&blob)?;
    Ok(())
}
```

```rust
use nakara::crypt::Crypt;
use nakara::http::StatusCode;
use nakara::prelude::*;

#[post("/integrations")]
async fn store(Inject(crypt): Inject<Crypt>, Json(input): Json<NewIntegration>) -> HttpResult<StatusCode> {
    let secret = crypt.encrypt_string(&input.api_key).map_err(HttpError::internal)?;
    // store `secret`
    Ok(StatusCode::CREATED)
}
```

Every call to `encrypt` uses a fresh random nonce, so encrypting the same value twice gives different ciphertext.

### Contexts

A context binds ciphertext to the place it belongs. Ciphertext made with one context does not decrypt with another, so a value copied from `users.tax_id` into `users.email` is rejected. Use a stable context per field:

```rust
#[derive(serde::Serialize, serde::Deserialize)]
struct Profile {
    phone: String,
    birthday: String,
}

let stored = crypt.encrypt_value(&profile, b"users.profile")?;
let profile: Profile = crypt.decrypt_value(&stored, b"users.profile")?;

let raw = crypt.encrypt_with_context(b"bytes", b"documents.body")?;
let back = crypt.decrypt_with_context(&raw, b"documents.body")?;
```

| Method | Input | Output |
| --- | --- | --- |
| `encrypt(bytes)`, `decrypt(text)` | bytes | `String`, `Vec<u8>` |
| `encrypt_string(&str)`, `decrypt_string(text)` | UTF-8 text | `String` |
| `encrypt_value(&T, context)`, `decrypt_value::<T>(text, context)` | any `Serialize`/`Deserialize` value, as JSON | `String`, `T` |
| `encrypt_with_context(bytes, context)`, `decrypt_with_context(text, context)` | bytes | `String`, `Vec<u8>` |

`encrypt` and `encrypt_string` use an empty context.

## Ciphertext format

```text
nakara:v1:<key-id>:<nonce>:<ciphertext>
```

- `nakara:v1` names the format and its version.
- `<key-id>` is the `primary` key ID, `app` by default.
- `<nonce>` is 12 random bytes, and `<ciphertext>` is the AES-256-GCM output with its 16-byte tag. Both use unpadded base64url.

The prefix, version, key ID, and context are authenticated together with the data. Changing any part, or decrypting with the wrong context, fails. Ciphertext is plain ASCII, so it fits a `TEXT` column. Encrypted payloads are limited to 16 MiB.

## Errors

`CryptError::kind()` returns one of:

| Kind | When |
| --- | --- |
| `Configuration` | `APP_KEY` is missing or too short, or the key ID is invalid |
| `MalformedCiphertext` | The text is not in the format above |
| `Decryption` | Wrong key, wrong context, or the ciphertext was changed |
| `InvalidText` | `decrypt_string` got bytes that are not UTF-8 |
| `Serialization` | `encrypt_value` or `decrypt_value` could not convert JSON |

Errors never contain the key, the plaintext, the ciphertext, or details from the cipher library, so they are safe to log.

## Changing the key

Only one key is active. Changing `APP_KEY` makes all existing ciphertext unreadable, and it ends every `cookie` driver session.

To rotate a key:

1. Back up the old key in your secret manager.
2. Write a command that decrypts each value with a `Crypt` built from the old key and encrypts it with a `Crypt` built from the new key. `Crypt::from_config(&CryptConfig::new(), &ApplicationKey::new(old_secret))` builds one for a given key. Optionally set a new `primary` key ID so migrated rows are easy to recognize.
3. Deploy the new `APP_KEY` once every value is migrated.
4. Delete the old key when the migration is done.
