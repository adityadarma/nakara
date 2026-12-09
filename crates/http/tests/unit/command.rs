// Compiled as a child module to retain access to crate-private details.
use nakara_core::Container;

use super::*;

#[tokio::test]
async fn serve_bootstraps_without_lifecycle_and_rejects_arguments() {
    let command = ServeCommand::new(HttpKernel::new);
    assert_eq!(command.name(), "serve");
    assert!(command.mode().is_none());
    assert!(command.bootstrap());
    let app = Application::builder()
        .config(|| Ok::<_, String>(ServerConfig::new()))
        .build()
        .await
        .unwrap();
    let container = Container::new();
    let extra = vec!["x".to_owned()];
    let result = command
        .run(CommandContext::new(&app, &container, None, &extra))
        .await;
    assert!(result.is_err_and(|error| error.to_string().contains("does not accept arguments")));
}
