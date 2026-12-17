use nakara::core::env::{self, EnvError};
use nakara::http::ServerConfig;

/// `HTTP_HOST` (default `127.0.0.1`) and `HTTP_PORT` (default `3000`). Read by `serve`.
pub fn server() -> Result<ServerConfig, EnvError> {
    Ok(ServerConfig::new()
        .host(env::string("HTTP_HOST"))
        .port(env::parse("HTTP_PORT")))
}
