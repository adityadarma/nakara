use super::*;

#[test]
fn sqlite_unique_messages_list_columns_without_table_prefix() {
    let parsed = parse_unique("UNIQUE constraint failed: users.email", None);
    assert_eq!(parsed.columns, ["email"]);
    let parsed = parse_unique("UNIQUE constraint failed: t.a, t.b", None);
    assert_eq!(parsed.columns, ["a", "b"]);
}

#[test]
fn postgres_unique_detail_lists_columns() {
    let message = "duplicate key value violates unique constraint \"pt_a_b_key\"";
    let parsed = parse_unique(message, Some("Key (a, b)=(x, y) already exists."));
    assert_eq!(parsed.columns, ["a", "b"]);
}

#[test]
fn mysql_unique_message_names_the_key_only() {
    let parsed = parse_unique("Duplicate entry 'x-y' for key 'uq_ab'", None);
    assert_eq!(parsed.constraint.as_deref(), Some("uq_ab"));
    assert!(parsed.columns.is_empty());
    let parsed = parse_unique("Duplicate entry '1' for key 'users.PRIMARY'", None);
    assert_eq!(parsed.constraint.as_deref(), Some("PRIMARY"));
}

#[test]
fn values_inside_messages_are_never_returned() {
    let parsed = parse_unique("Duplicate entry 'secret@x' for key 'email'", None);
    assert!(!format!("{parsed:?}").contains("secret"));
    assert_eq!(
        parse_unique("something else", None),
        ParsedUnique::default()
    );
}

#[test]
fn not_null_messages_name_the_column() {
    assert_eq!(
        parse_not_null("NOT NULL constraint failed: t.a").as_deref(),
        Some("a")
    );
    assert_eq!(
        parse_not_null("Column 'a' cannot be null").as_deref(),
        Some("a")
    );
    assert_eq!(
        parse_not_null("Field 'a' doesn't have a default value").as_deref(),
        Some("a")
    );
    assert_eq!(parse_not_null("unrelated"), None);
}

#[cfg(feature = "http")]
#[test]
fn converts_to_the_http_error_of_its_kind() {
    use nakara_http::HttpError;

    let missing = HttpError::from(DatabaseError::NotFound("users".into()));
    assert!(matches!(&missing, HttpError::NotFound(message) if message == "not found"));

    let duplicate = HttpError::from(DatabaseError::UniqueViolation {
        constraint: Some("users_email_key".into()),
        columns: vec!["email".into()],
    });
    assert!(matches!(&duplicate, HttpError::Conflict(message) if message == "already exists"));

    let referenced = HttpError::from(DatabaseError::ForeignKeyViolation {
        constraint: Some("posts_user_id_fkey".into()),
    });
    assert!(matches!(referenced, HttpError::Conflict(_)));

    assert!(matches!(
        HttpError::from(DatabaseError::NotNullViolation { column: None }),
        HttpError::Internal(_)
    ));
    assert!(matches!(
        HttpError::from(DatabaseError::configuration("bad url")),
        HttpError::Internal(_)
    ));
}
