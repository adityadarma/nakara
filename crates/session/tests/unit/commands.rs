// Compiled as a child module to retain access to crate-private details.
use std::sync::Arc;

use nakara_core::{Application, Container};

use super::*;
use crate::{
    FileDriverConfig, SessionDriverConfig, SessionFuture, SessionStore, StoredSession, now,
};

struct Basic;
impl SessionStore for Basic {
    fn read<'a>(&'a self, _: &'a str) -> SessionFuture<'a, Option<StoredSession>> {
        Box::pin(async { Ok(None) })
    }
    fn write<'a>(&'a self, _: &'a str, _: &'a str, _: i64) -> SessionFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn destroy<'a>(&'a self, _: &'a str) -> SessionFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

async fn prune(config: SessionConfig, args: &[&str]) -> Result<(), BoxError> {
    let app = Application::builder()
        .config(move || Ok::<_, String>(config.clone()))
        .build()
        .await
        .unwrap();
    let factory: StoreFactory = Arc::new(|_| Ok(Arc::new(Basic) as Arc<dyn SessionStore>));
    let commands = session_commands(vec![("basic".into(), factory)]);
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let mut container = Container::new();
    container.bind(app.clone());
    commands[0]
        .run(CommandContext::new(&app, &container, None, &args))
        .await
}

#[tokio::test]
async fn prunes_the_driver_in_use() {
    let directory = std::env::temp_dir().join(format!(
        "nakara-session-command-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let store = crate::FileStore::new(&directory);
    let (expired, live) = ("a".repeat(64), "b".repeat(64));
    store.write(&expired, "{}", now() - 5).await.unwrap();
    store.write(&live, "{}", now() + 60).await.unwrap();
    let file = SessionConfig::new("file").driver(
        "file",
        FileDriverConfig::new().path(directory.to_string_lossy().into_owned()),
    );
    prune(file.clone(), &[]).await.unwrap();
    assert!(!directory.join(&expired).exists());
    assert!(directory.join(&live).exists());
    assert_eq!(
        prune(file, &["extra"]).await.unwrap_err().to_string(),
        "usage: session:prune"
    );

    let array = SessionConfig::new("array").driver("array", SessionDriverConfig::Memory);
    prune(array, &[]).await.unwrap();

    let custom =
        SessionConfig::new("mine").driver("mine", SessionDriverConfig::Custom("basic".into()));
    let error = prune(custom, &[]).await.unwrap_err().to_string();
    assert_eq!(
        error,
        "driver `mine`: session: prune is not supported: this store does not implement it"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

#[tokio::test]
async fn explains_missing_dependencies() {
    let config =
        SessionConfig::new("database").driver("database", crate::DatabaseDriverConfig::new());
    let error = prune(config, &[]).await.unwrap_err().to_string();
    assert!(error.contains("SessionDatabaseService"), "{error}");
    assert!(error.contains("depends_on"), "{error}");
}

#[test]
fn starts_only_the_session_subgraph_in_console_mode() {
    let command = &session_commands(Vec::new())[0];
    assert!(matches!(
        command.providers(),
        ProviderSelection::Only(&["session"])
    ));
    assert_eq!(command.mode(), Some(ExecutionMode::Console));
}
