use std::fmt;

/// Database error exposed by the SQLx-backed database and query APIs.
///
/// The display text is safe for callers: it never includes a connection URL,
/// bind value, or query text. The driver error remains available as `source`.
#[derive(Debug)]
pub enum DatabaseError {
    Configuration(String),
    InvalidIdentifier(String),
    NotFound(String),
    Unsupported(String),
    UniqueViolation {
        constraint: Option<String>,
        columns: Vec<String>,
    },
    ForeignKeyViolation {
        constraint: Option<String>,
    },
    NotNullViolation {
        column: Option<String>,
    },
    Driver(sqlx::Error),
}

impl DatabaseError {
    pub(crate) fn configuration(message: impl Into<String>) -> Self {
        Self::Configuration(message.into())
    }

    /// Whether the driver reported a duplicate unique or primary-key value.
    pub fn is_unique_violation(&self) -> bool {
        matches!(self, Self::UniqueViolation { .. })
    }

    /// Whether the driver rejected a missing required value.
    pub fn is_not_null_violation(&self) -> bool {
        matches!(self, Self::NotNullViolation { .. })
    }

    /// Whether the driver rejected a missing or referenced foreign key.
    pub fn is_foreign_key_violation(&self) -> bool {
        matches!(self, Self::ForeignKeyViolation { .. })
    }
}

impl fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(message) => write!(f, "database configuration: {message}"),
            Self::InvalidIdentifier(message) => write!(f, "invalid database identifier: {message}"),
            Self::NotFound(message) => write!(f, "database record not found: {message}"),
            Self::Unsupported(message) => write!(f, "unsupported database operation: {message}"),
            Self::UniqueViolation { constraint, .. } => match constraint {
                Some(constraint) => write!(f, "database unique constraint violated: {constraint}"),
                None => f.write_str("database unique constraint violated"),
            },
            Self::ForeignKeyViolation { constraint } => match constraint {
                Some(constraint) => {
                    write!(f, "database foreign-key constraint violated: {constraint}")
                }
                None => f.write_str("database foreign-key constraint violated"),
            },
            Self::NotNullViolation { column } => match column {
                Some(column) => write!(f, "database required column is missing: {column}"),
                None => f.write_str("database required column is missing"),
            },
            Self::Driver(_) => f.write_str("database operation failed"),
        }
    }
}

impl std::error::Error for DatabaseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Driver(error) => Some(error),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for DatabaseError {
    fn from(error: sqlx::Error) -> Self {
        let Some(database) = error.as_database_error() else {
            return Self::Driver(error);
        };
        let code = driver_code(database);
        let message = database.message().to_owned();
        let constraint = database.constraint().map(str::to_owned);
        let (detail, column) = driver_fields(database);
        match code.as_deref() {
            Some("23505" | "1062" | "1555" | "2067") => {
                let parsed = parse_unique(&message, detail.as_deref());
                Self::UniqueViolation {
                    constraint: constraint.or(parsed.constraint),
                    columns: parsed.columns,
                }
            }
            Some("23503" | "1451" | "1452" | "787") => Self::ForeignKeyViolation { constraint },
            Some("23502" | "1048" | "1364" | "1299") => Self::NotNullViolation {
                column: column.or_else(|| parse_not_null(&message)),
            },
            _ => Self::Driver(error),
        }
    }
}

/// The error code to classify by. MySQL and MariaDB report the broad SQLSTATE
/// (`23000`) through `code()`, so their own error number is used instead.
fn driver_code(error: &dyn sqlx::error::DatabaseError) -> Option<String> {
    #[cfg(feature = "mysql")]
    if let Some(error) = error.try_downcast_ref::<sqlx::mysql::MySqlDatabaseError>() {
        return Some(error.number().to_string());
    }
    error.code().map(|code| code.into_owned())
}

/// Driver-specific fields that the generic `sqlx` error does not expose: the
/// PostgreSQL `DETAIL` line and offending column.
#[cfg(feature = "postgres")]
fn driver_fields(error: &dyn sqlx::error::DatabaseError) -> (Option<String>, Option<String>) {
    match error.try_downcast_ref::<sqlx::postgres::PgDatabaseError>() {
        Some(error) => (
            error.detail().map(str::to_owned),
            error.column().map(str::to_owned),
        ),
        None => (None, None),
    }
}

#[cfg(not(feature = "postgres"))]
fn driver_fields(_: &dyn sqlx::error::DatabaseError) -> (Option<String>, Option<String>) {
    (None, None)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct ParsedUnique {
    pub constraint: Option<String>,
    pub columns: Vec<String>,
}

/// Extracts the violated columns (SQLite, PostgreSQL) or key name (MySQL and
/// MariaDB, which name only the index) from a driver message.
pub(crate) fn parse_unique(message: &str, detail: Option<&str>) -> ParsedUnique {
    if let Some(list) = message.strip_prefix("UNIQUE constraint failed: ") {
        return ParsedUnique {
            constraint: None,
            columns: list.split(", ").map(bare_column).collect(),
        };
    }
    if let Some(detail) = detail
        && let Some(rest) = detail.strip_prefix("Key (")
        && let Some((list, _)) = rest.split_once(")=(")
    {
        return ParsedUnique {
            constraint: None,
            columns: list.split(", ").map(str::to_owned).collect(),
        };
    }
    if let Some((_, rest)) = message.rsplit_once("for key '")
        && let Some((key, _)) = rest.split_once('\'')
    {
        return ParsedUnique {
            constraint: Some(key.rsplit('.').next().unwrap_or(key).to_owned()),
            columns: Vec::new(),
        };
    }
    ParsedUnique::default()
}

/// Extracts the column from a SQLite or MySQL/MariaDB not-null message.
pub(crate) fn parse_not_null(message: &str) -> Option<String> {
    if let Some(column) = message.strip_prefix("NOT NULL constraint failed: ") {
        return Some(bare_column(column));
    }
    let quoted = message
        .strip_prefix("Column '")
        .or_else(|| message.strip_prefix("Field '"))?;
    quoted.split_once('\'').map(|(column, _)| column.to_owned())
}

fn bare_column(qualified: &str) -> String {
    qualified.rsplit('.').next().unwrap_or(qualified).to_owned()
}

/// Lets handlers use `?` on database calls. A missing record (`find_or_fail`,
/// `first_or_fail`, `one_or_fail`) becomes 404, and a unique or foreign-key
/// violation becomes 409. Both carry a fixed public message, never the table,
/// constraint, or query. Every other failure is a generic 500: the cause is
/// redacted before logging and never returned to the client.
#[cfg(feature = "http")]
impl From<DatabaseError> for nakara_http::HttpError {
    fn from(error: DatabaseError) -> Self {
        match error {
            DatabaseError::NotFound(_) => Self::NotFound("not found".into()),
            DatabaseError::UniqueViolation { .. } => Self::Conflict("already exists".into()),
            DatabaseError::ForeignKeyViolation { .. } => {
                Self::Conflict("conflicts with related records".into())
            }
            error => Self::internal(error),
        }
    }
}

pub type Result<T> = std::result::Result<T, DatabaseError>;

#[cfg(test)]
#[path = "../tests/unit/error.rs"]
mod tests;
