use std::fmt;

/// Cryptographic failures never include keys, plaintext, ciphertext, or backend errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CryptErrorKind {
    Configuration,
    MalformedCiphertext,
    Decryption,
    InvalidText,
    Serialization,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CryptError {
    kind: CryptErrorKind,
}

impl CryptError {
    pub(crate) fn configuration() -> Self {
        Self {
            kind: CryptErrorKind::Configuration,
        }
    }
    pub(crate) fn malformed_ciphertext() -> Self {
        Self {
            kind: CryptErrorKind::MalformedCiphertext,
        }
    }
    pub(crate) fn decryption() -> Self {
        Self {
            kind: CryptErrorKind::Decryption,
        }
    }
    pub(crate) fn invalid_text() -> Self {
        Self {
            kind: CryptErrorKind::InvalidText,
        }
    }
    pub(crate) fn serialization() -> Self {
        Self {
            kind: CryptErrorKind::Serialization,
        }
    }
    pub fn kind(&self) -> CryptErrorKind {
        self.kind
    }
}

impl fmt::Display for CryptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            CryptErrorKind::Configuration => f.write_str("crypt: invalid configuration"),
            CryptErrorKind::MalformedCiphertext => f.write_str("crypt: malformed ciphertext"),
            CryptErrorKind::Decryption => f.write_str("crypt: decryption failed"),
            CryptErrorKind::InvalidText => f.write_str("crypt: decrypted value is not valid UTF-8"),
            CryptErrorKind::Serialization => f.write_str("crypt: serialization failed"),
        }
    }
}

impl std::error::Error for CryptError {}

/// Lets handlers use `?` on crypt calls. Every kind is a generic 500: a bad
/// key or a tampered value is the server's problem, and the cause never
/// reaches the client.
#[cfg(feature = "http")]
impl From<CryptError> for nakara_http::HttpError {
    fn from(error: CryptError) -> Self {
        Self::internal(error)
    }
}
