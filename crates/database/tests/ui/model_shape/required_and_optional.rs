extern crate nakara_database as nakara;

use nakara::Model;

#[derive(Model)]
#[model(table = "a")]
struct A {
    id: i64,
    #[column(required, optional)]
    name: Option<String>,
}

fn main() {}
