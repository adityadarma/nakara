pub mod config;
pub mod kernel;
pub mod modules;
pub mod providers;
// nakara:modules:end

/// Builds the application and runs the console command in `std::env::args`.
/// `src/main.rs` only calls this, so the entry point has no project name in it.
pub async fn run() -> anyhow::Result<()> {
    let builder = nakara::core::Application::builder();
    let app = config::register(builder).build().await?;
    kernel::console(app)
        .run(std::env::args().skip(1))
        .await
        .map_err(|error| anyhow::anyhow!(error))
}
