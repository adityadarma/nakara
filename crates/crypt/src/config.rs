use nakara_core::{Configuration, Setting};

/// Encryption settings. The primary secret is always `nakara_core::ApplicationKey`
/// (`APP_KEY`). `primary` changes only the non-secret ciphertext key ID, for
/// example when applications need to distinguish a migration boundary.
pub struct CryptConfig {
    pub primary: Setting<String>,
}

impl std::fmt::Debug for CryptConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CryptConfig")
            .field("primary", &self.primary)
            .finish_non_exhaustive()
    }
}

impl CryptConfig {
    pub const PRIMARY_KEY_ID: &'static str = "app";

    pub fn new() -> Self {
        Self {
            primary: Setting::Unset,
        }
    }

    /// Selects the key ID for new ciphertext. Defaults to `app`.
    pub fn primary(mut self, key_id: impl Into<Setting<String>>) -> Self {
        self.primary = key_id.into();
        self
    }

    pub fn primary_id(&self) -> Result<&str, String> {
        let id = self
            .primary
            .get()
            .map_err(|_| "invalid primary key ID")?
            .map_or(Self::PRIMARY_KEY_ID, String::as_str);
        if !valid_key_id(id) {
            return Err("invalid primary key ID".into());
        }
        Ok(id)
    }
}

impl Default for CryptConfig {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn valid_key_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 32
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl Configuration for CryptConfig {
    fn validate(&self) -> Result<(), String> {
        self.primary_id().map(|_| ())
    }
}
#[cfg(test)]
#[path = "../tests/unit/config.rs"]
mod tests;
