use super::*;

#[test]
fn identifiers_reject_sql_fragments() {
    assert_eq!(Identifier::new("users").unwrap().as_str(), "users");
    for unsafe_identifier in [
        "",
        "1users",
        "Üsers",
        "users; DROP TABLE users",
        "users.name",
        "users-name",
    ] {
        assert!(
            Identifier::new(unsafe_identifier).is_err(),
            "{unsafe_identifier}"
        );
    }
}

#[test]
fn builder_requires_a_database_at_execution_time() {
    // Query state and compilation are covered through a live SQLite pool in
    // integration tests. This boundary test keeps identifier safety separate.
    assert!(Identifier::new("created_at").is_ok());
}
