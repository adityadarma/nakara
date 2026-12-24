use nakara::core::env::{self, EnvError};
use nakara::http::ServerConfig;

pub fn server() -> Result<ServerConfig, EnvError> {
    Ok(ServerConfig {
        host: env::string("HTTP_HOST").into(),
        port: env::parse("HTTP_PORT").into(),
        events: env::parse("HTTP_EVENTS").into(),
    })
}
