extern crate nakara_database as nakara;

use nakara::{Loaded, Model};

#[derive(Model)]
#[model(table = "roles")]
struct Role {
    id: i64,
}

#[derive(Model)]
#[model(table = "users")]
struct User {
    id: i64,
    #[many_to_many(Role)]
    roles: Loaded<Vec<Role>>,
}

fn main() {}
