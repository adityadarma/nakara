#[cfg(feature = "argon2id")]
mod argon2id;
#[cfg(feature = "bcrypt")]
mod bcrypt;
#[cfg(feature = "scrypt")]
mod scrypt;

#[cfg(feature = "argon2id")]
pub use argon2id::{Argon2id, Argon2idConfig};
#[cfg(feature = "bcrypt")]
pub use bcrypt::{Bcrypt, BcryptConfig};
#[cfg(feature = "scrypt")]
pub use scrypt::{Scrypt, ScryptConfig};

/// An env variable in a driver config that failed to parse.
#[cfg(any(feature = "argon2id", feature = "bcrypt", feature = "scrypt"))]
pub(crate) fn env_error(error: nakara_core::env::EnvError) -> crate::HashError {
    crate::HashError::Configuration(error.to_string())
}
