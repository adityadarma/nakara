use nakara::core::env::EnvError;
use nakara::crypt::CryptConfig;

/// Crypt settings. The secret itself is `APP_KEY`, loaded by `nakara::core::ApplicationKey`.
pub fn crypt() -> Result<CryptConfig, EnvError> {
    Ok(CryptConfig::new())
}
