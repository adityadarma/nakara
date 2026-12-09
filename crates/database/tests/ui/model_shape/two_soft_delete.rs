extern crate nakara_database as nakara;

use nakara::Model;

#[derive(Model)]
#[model(table = "a")]
struct A {
    id: i64,
    #[column(soft_delete)]
    a: Option<i64>,
    #[column(soft_delete)]
    b: Option<i64>,
}

fn main() {}
