use crate::{DatabaseError, DatabaseResult, builder::QueryValue};

/// Converts a `QueryValue` back into a field type. `#[derive(Model)]` uses it
/// for `Model::merge`, the inverse of `From<T> for QueryValue`.
pub trait FromQueryValue: Sized {
    fn from_query_value(value: QueryValue) -> DatabaseResult<Self>;
}

fn mismatch(expected: &str, value: &QueryValue) -> DatabaseError {
    DatabaseError::Configuration(format!("expected {expected}, got {value:?}"))
}

macro_rules! integer {
    ($($type:ty),*) => {$(
        impl FromQueryValue for $type {
            fn from_query_value(value: QueryValue) -> DatabaseResult<Self> {
                match value {
                    QueryValue::Integer(number) => <$type>::try_from(number)
                        .map_err(|_| mismatch(stringify!($type), &QueryValue::Integer(number))),
                    other => Err(mismatch(stringify!($type), &other)),
                }
            }
        }
    )*};
}

integer!(i64, i32, u32);

impl FromQueryValue for f64 {
    fn from_query_value(value: QueryValue) -> DatabaseResult<Self> {
        match value {
            QueryValue::Float(number) => Ok(number),
            QueryValue::Integer(number) => Ok(number as f64),
            other => Err(mismatch("f64", &other)),
        }
    }
}

impl FromQueryValue for bool {
    fn from_query_value(value: QueryValue) -> DatabaseResult<Self> {
        match value {
            QueryValue::Bool(flag) => Ok(flag),
            other => Err(mismatch("bool", &other)),
        }
    }
}

impl FromQueryValue for String {
    fn from_query_value(value: QueryValue) -> DatabaseResult<Self> {
        match value {
            QueryValue::Text(text) => Ok(text),
            other => Err(mismatch("String", &other)),
        }
    }
}

impl FromQueryValue for Vec<u8> {
    fn from_query_value(value: QueryValue) -> DatabaseResult<Self> {
        match value {
            QueryValue::Bytes(bytes) => Ok(bytes),
            other => Err(mismatch("bytes", &other)),
        }
    }
}

impl FromQueryValue for serde_json::Value {
    fn from_query_value(value: QueryValue) -> DatabaseResult<Self> {
        match value {
            QueryValue::Json(json) => Ok(json),
            other => Err(mismatch("JSON", &other)),
        }
    }
}

impl FromQueryValue for uuid::Uuid {
    fn from_query_value(value: QueryValue) -> DatabaseResult<Self> {
        match value {
            QueryValue::Uuid(uuid) => Ok(uuid),
            QueryValue::Text(text) => {
                uuid::Uuid::parse_str(&text).map_err(|_| mismatch("UUID", &QueryValue::Text(text)))
            }
            other => Err(mismatch("UUID", &other)),
        }
    }
}

impl FromQueryValue for ulid::Ulid {
    fn from_query_value(value: QueryValue) -> DatabaseResult<Self> {
        match value {
            QueryValue::Ulid(ulid) => Ok(ulid),
            QueryValue::Text(text) => text
                .parse()
                .map_err(|_| mismatch("ULID", &QueryValue::Text(text))),
            other => Err(mismatch("ULID", &other)),
        }
    }
}

impl FromQueryValue for chrono::DateTime<chrono::Utc> {
    fn from_query_value(value: QueryValue) -> DatabaseResult<Self> {
        match value {
            QueryValue::DateTime(time) => Ok(time),
            other => Err(mismatch("DateTime", &other)),
        }
    }
}

impl FromQueryValue for chrono::NaiveDateTime {
    fn from_query_value(value: QueryValue) -> DatabaseResult<Self> {
        match value {
            QueryValue::NaiveDateTime(time) => Ok(time),
            other => Err(mismatch("NaiveDateTime", &other)),
        }
    }
}

impl<T: FromQueryValue> FromQueryValue for Option<T> {
    fn from_query_value(value: QueryValue) -> DatabaseResult<Self> {
        match value {
            QueryValue::Null => Ok(None),
            value => T::from_query_value(value).map(Some),
        }
    }
}
