use nakara::authentication::{AuthConfig, TokenDriverConfig};
use nakara::core::env::{self, EnvError};

/// Default guard, guards, and drivers.
/// The application provides its credential store in its own module.
pub fn auth() -> Result<AuthConfig, EnvError> {
    Ok(AuthConfig::new(env::string("AUTH_GUARD").default("api"))
        .driver(
            "token",
            TokenDriverConfig::new()
                .prefix(env::string("AUTH_TOKEN_PREFIX"))
                .expiry(env::parse("AUTH_TOKEN_EXPIRY")),
        )
        .guard("api", "token", "users"))
}
