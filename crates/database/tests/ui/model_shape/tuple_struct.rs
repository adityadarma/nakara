extern crate nakara_database as nakara;

use nakara::Model;

#[derive(Model)]
#[model(table = "a")]
struct A(i64);

fn main() {}
