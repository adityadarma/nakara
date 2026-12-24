use nakara::authentication::AuthConfig;
use nakara::core::env::{self, EnvError};

pub fn auth() -> Result<AuthConfig, EnvError> {
    Ok(AuthConfig {
        guard: env::string("AUTH_GUARD").default("{default}").into(),
        guards: [
{guards}
        ]
        .into(),
        drivers: [
{drivers}
        ]
        .into(),
        events: env::parse("AUTH_EVENTS").into(),
        ..Default::default()
    })
}
