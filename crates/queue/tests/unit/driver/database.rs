// Compiled as a child module to retain access to crate-private details.
use super::*;
use crate::{DatabaseQueueConfig, QueueConfig, QueueManager};
use nakara_core::{Configuration, Container};

fn config(table: &str) -> QueueConfig {
    QueueConfig::new("db").connection("db", DatabaseQueueConfig::new().table(table.to_owned()))
}

#[test]
fn config_defaults_and_validation() {
    assert_eq!(DatabaseQueueConfig::new().table_name().unwrap(), "jobs");
    assert!(config("jobs_a").validate().is_ok());
    for bad in ["", "1jobs", "Jobs", "a b", "a;drop"] {
        assert!(config(bad).validate().is_err(), "{bad:?}");
    }
    assert!(
        QueueConfig::new("x")
            .connection("x", DatabaseQueueConfig::new().connection("Bad"))
            .validate()
            .is_err()
    );
    assert!(
        QueueConfig::new("x")
            .connection("x", QueueConnectionConfig::Custom("database".into()))
            .validate()
            .is_err(),
        "database is a built-in kind"
    );
}

#[test]
fn building_without_a_database_service_names_the_fix() {
    let error = QueueManager::builder(config("jobs"))
        .build(&Container::new())
        .err()
        .unwrap();
    assert!(error.contains("QueueDatabaseService"), "{error}");
}

#[test]
fn building_with_a_service_succeeds_without_connecting() {
    struct Unused;
    impl QueueDatabase for Unused {
        fn insert<'a>(&'a self, _: QueueTarget<'a>, _: NewJob) -> QueueFuture<'a, ()> {
            unreachable!()
        }
        fn claim<'a>(
            &'a self,
            _: QueueTarget<'a>,
            _: i64,
            _: i64,
            _: &'a str,
        ) -> QueueFuture<'a, Option<String>> {
            unreachable!()
        }
        fn finish<'a>(
            &'a self,
            _: QueueTarget<'a>,
            _: &'a str,
            _: JobUpdate,
        ) -> QueueFuture<'a, bool> {
            unreachable!()
        }
        fn failed<'a>(&'a self, _: QueueTarget<'a>) -> QueueFuture<'a, Vec<FailedRow>> {
            unreachable!()
        }
        fn revive<'a>(
            &'a self,
            _: QueueTarget<'a>,
            _: &'a str,
            _: String,
            _: i64,
        ) -> QueueFuture<'a, bool> {
            unreachable!()
        }
        fn stats<'a>(&'a self, _: QueueTarget<'a>, _: i64) -> QueueFuture<'a, QueueStats> {
            unreachable!()
        }
    }
    let mut container = Container::new();
    container.bind(QueueDatabaseService(Arc::new(Unused)));
    let manager = QueueManager::builder(config("jobs"))
        .build(&container)
        .unwrap();
    assert_eq!(manager.kind("db"), Some("database"));
}
