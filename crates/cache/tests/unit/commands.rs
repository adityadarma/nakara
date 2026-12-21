// Tests are compiled as a child module so they retain crate-private access.
use std::time::Duration;

use nakara_core::{Application, Container};

use std::sync::Arc;

use super::*;
use crate::{CacheConfig, CacheFuture, CacheStoreConfig, FileStoreConfig};

/// A custom store that implements neither optional operation.
struct Basic;
impl Cache for Basic {
    fn get<'a>(&'a self, _: &'a str) -> CacheFuture<'a, Option<Vec<u8>>> {
        Box::pin(async { Ok(None) })
    }
    fn set<'a>(&'a self, _: &'a str, _: Vec<u8>, _: Duration) -> CacheFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
    fn delete<'a>(&'a self, _: &'a str) -> CacheFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

async fn run_command(container: &Container, name: &str, args: &[&str]) -> Result<(), BoxError> {
    let app = Application::builder().build().await.unwrap();
    let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
    let command = cache_commands()
        .into_iter()
        .find(|command| command.name() == name)
        .unwrap();
    command
        .run(CommandContext::new(&app, container, None, &args))
        .await
}

#[tokio::test]
async fn commands_clear_and_prune_named_stores() {
    let directory = std::env::temp_dir().join(format!(
        "nakara-cache-commands-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let config = CacheConfig::new("file")
        .store(
            "file",
            FileStoreConfig::new().path(directory.join("file").to_string_lossy().into_owned()),
        )
        .store(
            "reports",
            FileStoreConfig::new().path(directory.join("reports").to_string_lossy().into_owned()),
        )
        .store("array", CacheStoreConfig::Memory)
        .store("basic", CacheStoreConfig::Custom("basic".into()));
    let manager = CacheManager::builder(config)
        .extend("basic", |_| Ok(Arc::new(Basic) as Arc<dyn Cache>))
        .build(&Container::new())
        .unwrap();
    let file = manager.store("file").unwrap();
    let reports = manager.store("reports").unwrap();
    file.set("a", vec![1], Duration::from_secs(60))
        .await
        .unwrap();
    file.set("old", vec![1], Duration::ZERO).await.unwrap();
    reports
        .set("a", vec![2], Duration::from_secs(60))
        .await
        .unwrap();
    let mut container = Container::new();
    container.bind(manager);

    run_command(&container, "cache:prune", &[]).await.unwrap();
    assert_eq!(file.get("a").await.unwrap(), Some(vec![1]));
    run_command(&container, "cache:clear", &[]).await.unwrap();
    assert_eq!(file.get("a").await.unwrap(), None);
    assert_eq!(reports.get("a").await.unwrap(), Some(vec![2]));
    run_command(&container, "cache:clear", &["reports"])
        .await
        .unwrap();
    assert_eq!(reports.get("a").await.unwrap(), None);
    run_command(&container, "cache:clear", &["array"])
        .await
        .unwrap();

    let error = run_command(&container, "cache:prune", &["basic"])
        .await
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "store `basic`: prune is not supported: this store does not implement it"
    );
    let error = run_command(&container, "cache:clear", &["missing"])
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("cache store `missing`"),
        "{error}"
    );
    let error = run_command(&container, "cache:clear", &["a", "b"])
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "usage: cache:clear [store]");
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn commands_start_only_the_cache_module() {
    for command in cache_commands() {
        assert!(matches!(
            command.providers(),
            ProviderSelection::Only(&["cache"])
        ));
        assert_eq!(command.mode(), Some(ExecutionMode::Console));
    }
}
