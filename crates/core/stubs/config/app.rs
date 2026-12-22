use nakara::core::{ApplicationConfig, ApplicationKey, env};

pub fn app() -> Result<ApplicationConfig, env::EnvError> {
    Ok(ApplicationConfig {
        key: ApplicationKey::new(env::string("APP_KEY")),
        timezone: env::string("APP_TIMEZONE").into(),
    })
}
