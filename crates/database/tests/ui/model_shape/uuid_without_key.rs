extern crate nakara_database as nakara;

use nakara::Model;

#[derive(Model)]
#[model(table = "a", primary_key_type = "uuid")]
struct A {
    name: String,
}

fn main() {}
