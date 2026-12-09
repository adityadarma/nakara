use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, AeadCore, KeyInit, OsRng, Payload as AeadPayload},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::now;
use crate::SessionError;
use crate::session::Payload;

/// Version tag of the encrypted cookie, also bound into the ciphertext.
const FORMAT: &str = "v1";
/// Browsers keep cookies up to about 4096 bytes including name and attributes.
const MAX_VALUE: usize = 3800;
const NONCE_LEN: usize = 24;

/// What the encrypted cookie carries.
#[derive(Serialize, Deserialize)]
pub(crate) struct CookieBody {
    pub expires_at: i64,
    pub payload: Payload,
}

/// The `cookie` driver (`CookieDriverConfig`): the whole session is
/// encrypted into the cookie value with XChaCha20-Poly1305, so the server
/// keeps nothing. The value is `v1.base64url(nonce || ciphertext)`; the
/// format and cookie name are authenticated too, so a value cannot be
/// replayed under another cookie name.
pub(crate) struct CookieDriver {
    cipher: XChaCha20Poly1305,
    aad: String,
}

impl CookieDriver {
    /// `secret` is at least 32 bytes (checked by `SessionConfig`); SHA-256
    /// turns it into the 256-bit key.
    pub(crate) fn new(secret: &str, cookie_name: &str) -> Self {
        let key = Sha256::digest(secret.as_bytes());
        Self {
            cipher: XChaCha20Poly1305::new(&key),
            aad: format!("nakara-session|{FORMAT}|{cookie_name}"),
        }
    }

    pub(crate) fn seal(&self, body: &CookieBody) -> Result<String, SessionError> {
        let plaintext = serde_json::to_vec(body).map_err(|e| e.to_string())?;
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let ciphertext = self
            .cipher
            .encrypt(
                &nonce,
                AeadPayload {
                    msg: &plaintext,
                    aad: self.aad.as_bytes(),
                },
            )
            .map_err(|_| "cookie driver: encryption failed")?;
        let mut sealed = nonce.to_vec();
        sealed.extend_from_slice(&ciphertext);
        let value = format!("{FORMAT}.{}", URL_SAFE_NO_PAD.encode(sealed));
        if value.len() > MAX_VALUE {
            return Err(SessionError::new(format!(
                "cookie driver: session is {} bytes encrypted, over the {MAX_VALUE}-byte limit; store less or use another driver",
                value.len()
            )));
        }
        Ok(value)
    }

    /// `None` for a forged, altered, expired, or foreign cookie.
    pub(crate) fn open(&self, value: &str) -> Option<CookieBody> {
        let sealed = URL_SAFE_NO_PAD
            .decode(value.strip_prefix(FORMAT)?.strip_prefix('.')?)
            .ok()?;
        if sealed.len() < NONCE_LEN {
            return None;
        }
        let (nonce, ciphertext) = sealed.split_at(NONCE_LEN);
        let plaintext = self
            .cipher
            .decrypt(
                XNonce::from_slice(nonce),
                AeadPayload {
                    msg: ciphertext,
                    aad: self.aad.as_bytes(),
                },
            )
            .ok()?;
        let body: CookieBody = serde_json::from_slice(&plaintext).ok()?;
        (body.expires_at > now()).then_some(body)
    }
}
#[cfg(test)]
#[path = "../../tests/unit/driver/cookie.rs"]
mod tests;
