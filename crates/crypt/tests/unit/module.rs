// Compiled as a child module to retain access to crate-private details.
use super::*;
use nakara_core::{Application, Container, ExecutionMode, Lifecycle};

const KEY: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY";

#[tokio::test]
async fn binds_crypt_in_worker_mode() {
    let app = Application::builder()
        .config(|| Ok::<_, String>(CryptConfig::new()))
        .config(|| Ok::<_, String>(ApplicationConfig::new().key(KEY)))
        .build()
        .await
        .unwrap();
    let lifecycle = Lifecycle::start(
        ExecutionMode::Worker,
        app.configs().clone(),
        Container::new(),
        vec![Box::new(CryptProvider::new()) as Box<dyn Provider>],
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

#[tokio::test]
async fn refuses_to_start_without_an_application_key() {
    let app = Application::builder()
        .config(|| Ok::<_, String>(CryptConfig::new()))
        .build()
        .await
        .unwrap();
    let error = Lifecycle::start(
        ExecutionMode::Worker,
        app.configs().clone(),
        Container::new(),
        vec![Box::new(CryptProvider::new()) as Box<dyn Provider>],
    )
    .await
    .err()
    .unwrap();
    assert!(
        error.to_string().contains("crypt: invalid configuration"),
        "{error}"
    );
}
