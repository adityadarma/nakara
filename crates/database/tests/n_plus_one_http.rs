//! The opt-in HTTP middleware warns about repeated queries per request.

use std::sync::{Arc, Mutex};

use nakara_core::Application;
use nakara_database::{Conditions, ConnectionConfig, Database, DatabaseDriver, connect_pool};
use nakara_http::{AppRouter, Controller, HttpKernel, HttpMiddleware, contract};
use tracing_subscriber::fmt::MakeWriter;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Captured;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

struct Routes(Database);

impl Controller for Routes {
    fn routes(&self, router: &mut AppRouter) {
        let repeated = self.0.clone();
        router.get("/repeated", move || {
            let database = repeated.clone();
            async move {
                for id in 1..=3_i64 {
                    database
                        .table("things")
                        .unwrap()
                        .where_eq("id", id)
                        .unwrap()
                        .get()
                        .await
                        .unwrap();
                }
                "done"
            }
        });
        let distinct = self.0.clone();
        router.get("/distinct", move || {
            let database = distinct.clone();
            async move {
                database.table("things").unwrap().get().await.unwrap();
                database
                    .table("things")
                    .unwrap()
                    .where_eq("id", 1_i64)
                    .unwrap()
                    .get()
                    .await
                    .unwrap();
                "done"
            }
        });
    }
}

async fn call(path: &str, log: &Captured) -> (u16, String) {
    let database = Database::new(
        connect_pool(
            &ConnectionConfig::new(DatabaseDriver::Sqlite)
                .url("sqlite::memory:")
                .max_connections(1),
        )
        .await
        .unwrap(),
    );
    database
        .execute_trusted("CREATE TABLE things (id INTEGER PRIMARY KEY)")
        .await
        .unwrap();
    let app = Application::builder().build().await.unwrap();
    let application = HttpKernel::new(app)
        .middleware(HttpMiddleware::new(nakara_database::observe_queries_http))
        .controller(Routes(database))
        .into_application()
        .await
        .unwrap();
    let (parts, ()) = nakara_http::http::Request::builder()
        .uri(path)
        .body(())
        .unwrap()
        .into_parts();
    let response = application
        .service()
        .call(contract::Request::new(parts, bytes::Bytes::new()))
        .await;
    application.shutdown();
    let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    (response.parts.status.as_u16(), text)
}

#[tokio::test]
async fn warns_when_a_request_repeats_one_query_shape() {
    let log = Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(log.clone())
        .with_ansi(false)
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let (status, text) = call("/repeated", &log).await;
    assert_eq!(status, 200);
    assert!(text.contains("nakara.database.n_plus_one"), "{text}");
    assert!(
        !text.contains("SELECT"),
        "SQL text must not be logged: {text}"
    );
}

#[tokio::test]
async fn stays_quiet_for_different_query_shapes() {
    let log = Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(log.clone())
        .with_ansi(false)
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);
    let (status, text) = call("/distinct", &log).await;
    assert_eq!(status, 200);
    assert!(!text.contains("n_plus_one"), "{text}");
}
