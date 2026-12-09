extern crate nakara_database as nakara;

use nakara::Model;

#[derive(Model)]
#[model(table = "a")]
struct A {
    #[column(primary)]
    id: i64,
    #[column(primary)]
    other: i64,
}

fn main() {}
