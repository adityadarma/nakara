---
title: Hashing
description: Hash and verify passwords with Argon2id, bcrypt, or scrypt, and upgrade old hashes.
---

`nakara-hash` hashes passwords. It supports Argon2id, bcrypt, and scrypt. Use it only for passwords. Tokens and session ids are hashed with SHA-256 by the crates that own them.

## Installing

```bash
nakara add hash                       # argon2id
nakara add hash --driver hash=bcrypt
```

Each driver is its own Cargo feature: `hash-argon2id`, `hash-bcrypt`, and `hash-scrypt`. Choose several drivers with repeated `--driver` flags. The CLI writes `src/config/hash.rs` and adds `HASH_DRIVER` to `.env.example`. `hash` has no provider of its own.

Database authentication (`authentication-database`) turns on `hash` and uses the default driver to check passwords.

With `database` on too, a model field marked `#[column(hashed)]` is hashed with the default driver when the model is saved. See [Hashed columns](/database/models/#hashed-columns).

## Configuration

With all three drivers installed, `src/config/hash.rs` looks like this:

```rust
use nakara::core::env::{self, EnvError};
use nakara::hash::HashConfig;

pub fn hash() -> Result<HashConfig, EnvError> {
    Ok(HashConfig {
        default: env::string("HASH_DRIVER").default("argon2id").into(),
        drivers: [
            (
                "argon2id".into(),
                nakara::hash::HashDriverConfig::Argon2id(nakara::hash::Argon2idConfig {
                    memory_kib: env::parse("HASH_MEMORY_KIB").into(),
                    iterations: env::parse("HASH_ITERATIONS").into(),
                    parallelism: env::parse("HASH_PARALLELISM").into(),
                }),
            ),
            (
                "bcrypt".into(),
                nakara::hash::HashDriverConfig::Bcrypt(nakara::hash::BcryptConfig {
                    cost: env::parse("HASH_BCRYPT_COST").into(),
                }),
            ),
            (
                "scrypt".into(),
                nakara::hash::HashDriverConfig::Scrypt(nakara::hash::ScryptConfig {
                    log_n: env::parse("HASH_SCRYPT_LOG_N").into(),
                    r: env::parse("HASH_SCRYPT_R").into(),
                    p: env::parse("HASH_SCRYPT_P").into(),
                }),
            ),
        ]
        .into(),
    })
}
```

`default` is the driver for new hashes and must be a key of `drivers`. `drivers` maps a name to an algorithm and its costs.

| Variable | Driver | Allowed | Default when unset |
| --- | --- | --- | --- |
| `HASH_DRIVER` | all | a key of `drivers` | `argon2id` |
| `HASH_MEMORY_KIB` | `argon2id` | 8192 to 262144 | argon2 crate default (19456) |
| `HASH_ITERATIONS` | `argon2id` | 1 to 10 | argon2 crate default (2) |
| `HASH_PARALLELISM` | `argon2id` | 1 to 8 | argon2 crate default (1) |
| `HASH_BCRYPT_COST` | `bcrypt` | 10 to 14 | bcrypt crate default (12) |
| `HASH_SCRYPT_LOG_N` | `scrypt` | 14 to 18 | scrypt crate recommendation (17) |
| `HASH_SCRYPT_R` | `scrypt` | 1 to 16 | scrypt crate recommendation (8) |
| `HASH_SCRYPT_P` | `scrypt` | 1 to 4 | scrypt crate recommendation (1) |

The defaults are the constants `Argon2idConfig::DEFAULT_MEMORY_KIB`, `DEFAULT_ITERATIONS`, `DEFAULT_PARALLELISM`, `BcryptConfig::DEFAULT_COST`, and `ScryptConfig::DEFAULT_LOG_N`, `DEFAULT_R`, `DEFAULT_P`, which follow the underlying crates.

When the config loads, the framework checks:

- that `default` is a key of `drivers`;
- that every driver name is 1 to 16 characters of `a-z`, `0-9`, or `_`;
- the cost limits of every driver, not only the default one.

An invalid value fails startup with a message that names the driver and variable, for example ``hash driver `bcrypt`: HASH_BCRYPT_COST is invalid``. The value itself is never printed.

Without a registered `hash` config, the framework uses `HashConfig::new()`: the three built-in drivers at their defaults, with Argon2id for new hashes.

## Hashing and verifying

`Hash` has `make`, `check`, and `needs_rehash`, plus `Hash::is_hashed`, which needs no instance:

```rust
use nakara::hash::Hash;

let encoded = hash.make("correct horse battery staple").await?;
assert!(hash.check("correct horse battery staple", &encoded).await);

if hash.needs_rehash(&encoded) {
    // the hash uses another algorithm or older costs
}

assert!(Hash::is_hashed(&encoded));
assert!(!Hash::is_hashed("correct horse battery staple"));
```

`is_hashed` tells whether a value is already an encoded bcrypt, Argon2id, or scrypt hash, whatever the configured driver. It checks the shape only and does not verify anything. `#[column(hashed)]` uses it to skip a value that is already hashed.

- `make` uses a random salt. Argon2id and scrypt return PHC strings (`$argon2id$...`, `$scrypt$...`); bcrypt returns `$2b$...`.
- `check` returns `false` for a wrong password and for a hash it cannot read. It never returns an error.
- `make` and `check` run on Tokio's blocking pool, so they do not stall the HTTP server.

### Getting a hasher

When database authentication is installed, its provider binds a `Hash` for the default driver. Take it in a handler with `Inject<Hash>`:

```rust
use nakara::hash::Hash;
use nakara::http::StatusCode;
use nakara::prelude::*;

#[post("/password")]
async fn change_password(Inject(hash): Inject<Hash>, Json(input): Json<NewPassword>) -> HttpResult<StatusCode> {
    let encoded = hash.make(input.password).await.map_err(HttpError::internal)?;
    // store `encoded`
    Ok(StatusCode::NO_CONTENT)
}
```

Without it, build a hasher from the config and bind it in a provider:

```rust
use nakara::hash::{Hash, HashConfig};
use nakara::prelude::*;

pub struct HashingProvider;

impl Provider for HashingProvider {
    fn name(&self) -> &'static str {
        "hashing"
    }

    fn register(&self, ctx: &mut RegisterContext<'_>) -> Result<()> {
        let hash = Hash::from_config(&*ctx.config::<HashConfig>()?)
            .map_err(|error| FrameworkError::Configuration(error.to_string()))?;
        ctx.bind(hash);
        Ok(())
    }
}
```

Other ways to build one:

```rust
use nakara::hash::{Argon2idConfig, BcryptConfig, Hash, ScryptConfig};

let default = Hash::from_config(&config)?;                    // the default driver
let bcrypt = Hash::from_driver(&config.drivers["bcrypt"])?;    // one named driver
let argon = Hash::argon2id(Argon2idConfig::new())?;
let strong = Hash::bcrypt(BcryptConfig::new().cost(13))?;
let scrypt = Hash::scrypt(ScryptConfig::new())?;
```

## Changing algorithms

Old hashes keep working after you change `HASH_DRIVER` or raise a cost:

- `check` detects the algorithm from the hash prefix (`$argon2id$`, `$scrypt$`, `$2a$`, `$2b$`, `$2y$`) and verifies with that algorithm, as long as its feature is compiled in.
- `needs_rehash` returns `true` for a hash made with another algorithm or with costs that differ from the current driver.

After a successful login, rehash the password and store the new hash:

```rust
if hash.check(&password, &user.password).await && hash.needs_rehash(&user.password) {
    let upgraded = hash.make(password).await?;
    // save `upgraded` for this user
}
```

Keep the feature of the old algorithm enabled until no stored hash uses it.

## Limits

- Cost limits are applied when hashing and when verifying a stored hash. A hash from an untrusted source cannot ask for more memory or CPU than the limits allow; such a hash simply fails to verify.
- bcrypt reads at most 72 bytes. `make` rejects a longer password with `HashError::Hashing`, and `check` returns `false` for it, instead of silently truncating.

## Errors

| Variant | When |
| --- | --- |
| `HashError::Configuration` | A cost outside its limits, an unknown default driver, or an invalid env value |
| `HashError::Hashing` | The algorithm failed, or a bcrypt password is longer than 72 bytes |
| `HashError::Task` | The blocking task panicked or was cancelled |

## Custom drivers

Implement `HashDriver` to use another algorithm, and wrap it with `Hash::new`:

```rust
use nakara::hash::{Hash, HashDriver, HashError};

struct Pbkdf2Driver;

impl HashDriver for Pbkdf2Driver {
    fn algorithm(&self) -> &'static str {
        "pbkdf2"
    }
    fn make(&self, password: &str) -> Result<String, HashError> { todo!() }
    fn check(&self, password: &str, hash: &str) -> bool { todo!() }
    fn needs_rehash(&self, hash: &str) -> bool { todo!() }
}

let hash = Hash::new(Pbkdf2Driver);
```

Hashes with a built-in prefix are still verified by the built-in algorithm, so an application can move from a custom driver to Argon2id or back.
