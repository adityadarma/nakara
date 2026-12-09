use sea_query::QueryStatementWriter;

use crate::DatabaseDriver;

/// Renders a statement for a driver's SQL dialect. This is the only place
/// that maps `DatabaseDriver` to a SeaQuery builder.
pub(crate) fn render<T: QueryStatementWriter>(driver: DatabaseDriver, statement: &T) -> String {
    let sql = render_statement(driver, statement);
    if sql.contains(RAW_PLACEHOLDER) {
        finish_raw_placeholders(driver, &sql)
    } else {
        sql
    }
}

/// Stands in for a `?` in a raw SQL fragment until the dialect is known.
/// SeaQuery's own placeholder is `$n` on PostgreSQL and `?` elsewhere, and a
/// fragment cannot know which, so the final text is fixed up here.
pub(crate) const RAW_PLACEHOLDER: char = '\u{1}';

/// Replaces each `?` outside quotes with the placeholder marker.
pub(crate) fn mark_raw_placeholders(sql: &str) -> String {
    let mut marked = String::with_capacity(sql.len());
    let mut quote = None;
    for character in sql.chars() {
        match (quote, character) {
            (Some(open), character) if character == open => quote = None,
            (None, '\'' | '"' | '`') => quote = Some(character),
            (None, '?') => {
                marked.push(RAW_PLACEHOLDER);
                continue;
            }
            _ => {}
        }
        marked.push(character);
    }
    marked
}

/// PostgreSQL numbers its placeholders, so every `$n` and every marker is
/// renumbered in text order, which is the order values are bound. Other
/// dialects use `?` for the markers.
fn finish_raw_placeholders(driver: DatabaseDriver, sql: &str) -> String {
    if driver != DatabaseDriver::Postgres {
        return sql.replace(RAW_PLACEHOLDER, "?");
    }
    let mut finished = String::with_capacity(sql.len() + 8);
    let mut quote = None;
    let mut number = 0;
    let mut characters = sql.chars().peekable();
    while let Some(character) = characters.next() {
        match (quote, character) {
            (Some(open), character) if character == open => quote = None,
            (None, '\'' | '"' | '`') => quote = Some(character),
            (None, RAW_PLACEHOLDER) => {
                number += 1;
                finished.push_str(&format!("${number}"));
                continue;
            }
            (None, '$') if characters.peek().is_some_and(char::is_ascii_digit) => {
                while characters.peek().is_some_and(char::is_ascii_digit) {
                    characters.next();
                }
                number += 1;
                finished.push_str(&format!("${number}"));
                continue;
            }
            _ => {}
        }
        finished.push(character);
    }
    finished
}

fn render_statement<T: QueryStatementWriter>(driver: DatabaseDriver, statement: &T) -> String {
    match driver {
        DatabaseDriver::Postgres => statement.build(sea_query::PostgresQueryBuilder).0,
        DatabaseDriver::Mysql | DatabaseDriver::Mariadb => {
            statement.build(sea_query::MysqlQueryBuilder).0
        }
        DatabaseDriver::Sqlite => statement.build(sea_query::SqliteQueryBuilder).0,
    }
}
