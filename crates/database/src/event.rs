//! Database events for listeners registered by the application.
//!
//! Listeners attach to a connection's `EventBus` (`Database::events`) or to
//! every connection through `DatabaseProvider::listen`. They run
//! synchronously in the task that ran the query, so keep them short and
//! spawn a task for slow work. A panicking listener is logged and skipped.
//!
//! `QueryExecuted::sql` is the statement text with `?` or `$n` placeholders.
//! Bound values are never part of an event, and the `nakara.database.query`
//! log line still carries no SQL text.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use nakara_core::EventBus;

use crate::{DatabaseDriver, DatabaseError};

/// How a statement ran: `Execute` returns affected rows, `Fetch` returns rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryOperation {
    Execute,
    Fetch,
}

impl QueryOperation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Execute => "execute",
            Self::Fetch => "fetch",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MigrationDirection {
    Up,
    Down,
}

/// One finished statement, successful or not.
#[derive(Clone, Debug, PartialEq)]
pub struct QueryExecuted {
    /// Connection name from `DatabaseConfig`; `default` for a pool opened
    /// with `connect_pool`.
    pub connection: String,
    pub driver: DatabaseDriver,
    pub operation: QueryOperation,
    /// Statement text with placeholders, never bound values.
    pub sql: String,
    pub binds: usize,
    pub duration: Duration,
    /// Rows affected (`Execute`) or returned (`Fetch`). `None` on failure.
    pub rows: Option<u64>,
    /// `DatabaseError`'s display text, which carries no driver detail.
    pub error: Option<String>,
    /// Whether the statement ran inside an explicit transaction.
    pub transaction: bool,
}

impl QueryExecuted {
    pub fn failed(&self) -> bool {
        self.error.is_some()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DatabaseEvent {
    QueryExecuted(QueryExecuted),
    TransactionBegan {
        connection: String,
    },
    /// `commit` succeeded. `duration` runs from `begin`.
    TransactionCommitted {
        connection: String,
        duration: Duration,
    },
    /// `rollback` was called, or `Database::transaction` rolled back after
    /// an `Err`. A transaction dropped without either is rolled back by the
    /// driver and not reported.
    TransactionRolledBack {
        connection: String,
        duration: Duration,
    },
    MigrationStarted {
        connection: String,
        migration: &'static str,
        direction: MigrationDirection,
    },
    MigrationFinished {
        connection: String,
        migration: &'static str,
        direction: MigrationDirection,
        /// Batch the migration was recorded in (`Up`) or removed from (`Down`).
        batch: i64,
        duration: Duration,
    },
    MigrationFailed {
        connection: String,
        migration: &'static str,
        direction: MigrationDirection,
        duration: Duration,
        error: String,
    },
}

impl DatabaseEvent {
    pub fn connection(&self) -> &str {
        match self {
            Self::QueryExecuted(query) => &query.connection,
            Self::TransactionBegan { connection }
            | Self::TransactionCommitted { connection, .. }
            | Self::TransactionRolledBack { connection, .. }
            | Self::MigrationStarted { connection, .. }
            | Self::MigrationFinished { connection, .. }
            | Self::MigrationFailed { connection, .. } => connection,
        }
    }
}

/// Emits events for one connection. Cloned into each transaction.
#[derive(Clone, Debug)]
pub(crate) struct Reporter {
    connection: Arc<str>,
    driver: DatabaseDriver,
    events: EventBus<DatabaseEvent>,
}

impl Reporter {
    pub(crate) fn new(connection: &str, driver: DatabaseDriver) -> Self {
        Self {
            connection: connection.into(),
            driver,
            events: EventBus::new(),
        }
    }

    pub(crate) fn connection(&self) -> &str {
        &self.connection
    }

    pub(crate) fn events(&self) -> &EventBus<DatabaseEvent> {
        &self.events
    }

    pub(crate) fn emit(&self, build: impl FnOnce(String) -> DatabaseEvent) {
        self.events.emit_with(|| build(self.connection.to_string()));
    }

    /// Logs a finished statement at `debug` (no SQL text) and emits
    /// `QueryExecuted`. `count` reads the affected or returned row count.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn finish<T>(
        &self,
        operation: QueryOperation,
        sql: &str,
        binds: usize,
        started: Instant,
        transaction: bool,
        result: &std::result::Result<T, DatabaseError>,
        count: impl FnOnce(&T) -> u64,
    ) {
        let duration = started.elapsed();
        let rows = result.as_ref().ok().map(count);
        if let Some(rows) = rows {
            tracing::debug!(
                target: "nakara.database.query",
                operation = operation.as_str(),
                duration_ms = duration.as_millis() as u64,
                rows,
                binds,
                transaction,
                "database query completed"
            );
        }
        self.events.emit_with(|| {
            DatabaseEvent::QueryExecuted(QueryExecuted {
                connection: self.connection.to_string(),
                driver: self.driver,
                operation,
                sql: sql.to_owned(),
                binds,
                duration,
                rows,
                error: result.as_ref().err().map(ToString::to_string),
                transaction,
            })
        });
    }
}
