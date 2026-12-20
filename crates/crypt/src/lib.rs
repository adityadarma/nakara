//! Authenticated encryption for application strings, bytes, and serialized fields.
//!
//! Ciphertext format is `nakara:v1:<key-id>:<nonce>:<ciphertext>`, encoded with
//! unpadded base64url. AES-256-GCM authenticates the format, key ID, nonce, and
//! optional caller-provided context. Keep contexts stable for each field, such as
//! `"users.email"`, to prevent ciphertext from being moved between fields.

mod config;
mod error;
mod module;

use aes_gcm::{
    Aes256Gcm, KeyInit, Nonce,
    aead::{Aead, OsRng, Payload},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use serde::{Serialize, de::DeserializeOwned};

pub use config::CryptConfig;
pub use error::{CryptError, CryptErrorKind};
pub use module::CryptProvider;

const PREFIX: &str = "nakara";
const VERSION: &str = "v1";
const NONCE_BYTES: usize = 12;
const MAX_CIPHERTEXT_BYTES: usize = 16 * 1024 * 1024;

/// AES-256-GCM encryption service. It contains secret material and deliberately
/// has no `Debug` implementation.
#[derive(Clone)]
pub struct Crypt {
    primary: String,
    cipher: Aes256Gcm,
}

impl Crypt {
    pub fn from_config(
        config: &CryptConfig,
        app_key: &nakara_core::ApplicationKey,
    ) -> Result<Self, CryptError> {
        nakara_core::Configuration::validate(config).map_err(|_| CryptError::configuration())?;
        let secret = app_key.secret().map_err(|_| CryptError::configuration())?;
        let key = Self::derive_key(secret);
        Ok(Self {
            primary: config
                .primary_id()
                .map_err(|_| CryptError::configuration())?
                .to_owned(),
            cipher: Aes256Gcm::new_from_slice(&key).map_err(|_| CryptError::configuration())?,
        })
    }

    pub fn encrypt(&self, plaintext: impl AsRef<[u8]>) -> Result<String, CryptError> {
        self.encrypt_with_context(plaintext, b"")
    }

    pub fn decrypt(&self, ciphertext: &str) -> Result<Vec<u8>, CryptError> {
        self.decrypt_with_context(ciphertext, b"")
    }

    pub fn encrypt_string(&self, plaintext: &str) -> Result<String, CryptError> {
        self.encrypt(plaintext.as_bytes())
    }

    pub fn decrypt_string(&self, ciphertext: &str) -> Result<String, CryptError> {
        String::from_utf8(self.decrypt(ciphertext)?).map_err(|_| CryptError::invalid_text())
    }

    /// Encrypts a serialized field. Use a stable context that identifies the
    /// field, for example `b"users.tax_id"`.
    pub fn encrypt_value<T: Serialize>(
        &self,
        value: &T,
        context: &[u8],
    ) -> Result<String, CryptError> {
        let bytes = serde_json::to_vec(value).map_err(|_| CryptError::serialization())?;
        self.encrypt_with_context(bytes, context)
    }

    /// Decrypts and deserializes a field encrypted with `encrypt_value`.
    pub fn decrypt_value<T: DeserializeOwned>(
        &self,
        ciphertext: &str,
        context: &[u8],
    ) -> Result<T, CryptError> {
        let bytes = self.decrypt_with_context(ciphertext, context)?;
        serde_json::from_slice(&bytes).map_err(|_| CryptError::serialization())
    }

    pub fn encrypt_with_context(
        &self,
        plaintext: impl AsRef<[u8]>,
        context: &[u8],
    ) -> Result<String, CryptError> {
        let key_id = &self.primary;
        let mut nonce = [0u8; NONCE_BYTES];
        aes_gcm::aead::rand_core::RngCore::fill_bytes(&mut OsRng, &mut nonce);
        let aad = aad(key_id, context);
        let encrypted = self
            .cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: plaintext.as_ref(),
                    aad: &aad,
                },
            )
            .map_err(|_| CryptError::decryption())?;
        Ok(format!(
            "{PREFIX}:{VERSION}:{key_id}:{}:{}",
            URL_SAFE_NO_PAD.encode(nonce),
            URL_SAFE_NO_PAD.encode(encrypted)
        ))
    }

    pub fn decrypt_with_context(
        &self,
        ciphertext: &str,
        context: &[u8],
    ) -> Result<Vec<u8>, CryptError> {
        if ciphertext.len() > MAX_CIPHERTEXT_BYTES * 2 {
            return Err(CryptError::malformed_ciphertext());
        }
        let mut parts = ciphertext.split(':');
        let (Some(prefix), Some(version), Some(key_id), Some(nonce), Some(encrypted), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return Err(CryptError::malformed_ciphertext());
        };
        if prefix != PREFIX || version != VERSION || !config::valid_key_id(key_id) {
            return Err(CryptError::malformed_ciphertext());
        }
        let nonce = URL_SAFE_NO_PAD
            .decode(nonce)
            .map_err(|_| CryptError::malformed_ciphertext())?;
        let encrypted = URL_SAFE_NO_PAD
            .decode(encrypted)
            .map_err(|_| CryptError::malformed_ciphertext())?;
        if nonce.len() != NONCE_BYTES
            || encrypted.len() < 16
            || encrypted.len() > MAX_CIPHERTEXT_BYTES
        {
            return Err(CryptError::malformed_ciphertext());
        }
        let aad = aad(key_id, context);
        self.cipher
            .decrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &encrypted,
                    aad: &aad,
                },
            )
            .map_err(|_| CryptError::decryption())
    }

    fn derive_key(secret: &str) -> [u8; 32] {
        use sha2::{Digest, Sha256};

        // Domain separation prevents an APP_KEY from being reused directly by
        // another subsystem. SHA-256 deterministically yields AES-256 key material.
        let mut hash = Sha256::new();
        hash.update(b"nakara-crypt/aes-256-gcm/v1\0");
        hash.update(secret.as_bytes());
        hash.finalize().into()
    }
}

fn aad(key_id: &str, context: &[u8]) -> Vec<u8> {
    let mut aad = format!("{PREFIX}:{VERSION}:{key_id}:").into_bytes();
    aad.extend_from_slice(context);
    aad
}

pub mod prelude {
    pub use crate::{Crypt, CryptConfig, CryptError, CryptProvider};
}
#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;
