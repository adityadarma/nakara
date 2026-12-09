// Compiled as a child module to retain access to crate-private details.
use super::*;
use nakara_core::{Application, Container, ExecutionMode, Lifecycle};

const KEY: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY";

#[tokio::test]
async fn binds_crypt_in_worker_mode() {
    let app = Application::builder()
        .config(|| Ok::<_, String>(CryptConfig::new()))
        .config(|| Ok::<_, String>(ApplicationKey::new(KEY)))
        .build()
        .await
        .unwrap();
    let lifecycle = Lifecycle::start(
        ExecutionMode::Worker,
        app.configs().clone(),
        Container::new(),
        vec![Box::new(CryptModule::new()) as Box<dyn Module>],
    )
    .await
    .unwrap();
    let crypt = lifecycle.container().resolve::<Crypt>().unwrap();
    assert_eq!(
        crypt
            .decrypt_string(&crypt.encrypt_string("value").unwrap())
            .unwrap(),
        "value"
    );
}
