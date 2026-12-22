use nakara::core::{Setting, env::EnvError};
use nakara::crypt::CryptConfig;

pub fn crypt() -> Result<CryptConfig, EnvError> {
    Ok(CryptConfig {
        primary: Setting::Unset,
    })
}
