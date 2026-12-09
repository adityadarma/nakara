extern crate nakara_database as nakara;

use nakara::Model;

#[derive(Model)]
#[model(table = "a", primary_key_type = "snowflake")]
struct A {
    id: i64,
}

fn main() {}
