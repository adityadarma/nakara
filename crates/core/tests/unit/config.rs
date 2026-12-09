// Compiled as a child module to retain access to crate-private details.
use std::sync::atomic::{AtomicUsize, Ordering};

use super::Configuration;
use crate::Application;

#[derive(Debug, PartialEq)]
struct Server(u16);
impl Configuration for Server {
    fn validate(&self) -> Result<(), String> {
        (self.0 != 0)
            .then_some(())
            .ok_or_else(|| "port must not be zero".into())
    }
}
#[derive(Debug)]
struct Secret;
impl Configuration for Secret {}
#[derive(Debug, PartialEq)]
struct Unregistered;
impl Configuration for Unregistered {}
#[derive(Debug, PartialEq)]
struct WithFallback(u16);
impl Configuration for WithFallback {
    fn fallback() -> Option<Self> {
        Some(Self(1))
    }
}

#[tokio::test]
async fn loads_lazily_once_and_reports_missing_or_failed_config() {
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let app = Application::builder()
        .config(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok::<_, String>(Server(8080))
        })
        .config(|| Err::<Secret, _>("JWT_SECRET is required"))
        .build()
        .await
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 0);
    assert_eq!(*app.config::<Server>().unwrap(), Server(8080));
    assert_eq!(*app.config::<Server>().unwrap(), Server(8080));
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let failed = app.config::<Secret>().unwrap_err().to_string();
    assert!(
        failed.ends_with("Secret: JWT_SECRET is required"),
        "{failed}"
    );
    let missing = app.config::<Unregistered>().unwrap_err().to_string();
    assert!(
        missing.contains("Unregistered` is not registered"),
        "{missing}"
    );
}

#[tokio::test]
async fn validates_loaded_values_and_prefers_registered_over_fallback() {
    let app = Application::builder()
        .config(|| Ok::<_, String>(Server(0)))
        .build()
        .await
        .unwrap();
    let invalid = app.config::<Server>().unwrap_err().to_string();
    assert!(
        invalid.ends_with("Server: port must not be zero"),
        "{invalid}"
    );
    assert_eq!(*app.config::<WithFallback>().unwrap(), WithFallback(1));

    let app = Application::builder()
        .config(|| Ok::<_, String>(WithFallback(2)))
        .build()
        .await
        .unwrap();
    assert_eq!(*app.config::<WithFallback>().unwrap(), WithFallback(2));
}

#[tokio::test]
async fn rejects_duplicate_config() {
    let result = Application::builder()
        .config(|| Ok::<_, String>(Server(1)))
        .config(|| Ok::<_, String>(Server(2)))
        .build()
        .await;
    assert!(result.is_err_and(|error| error.to_string().contains("registered twice")));
}
