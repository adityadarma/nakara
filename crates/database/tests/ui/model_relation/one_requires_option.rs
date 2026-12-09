extern crate nakara_database as nakara;

use nakara::{Loaded, Model};

#[derive(Model)]
#[model(table = "posts")]
struct Post {
    id: i64,
    user_id: i64,
}

#[derive(Model)]
#[model(table = "users")]
struct User {
    id: i64,
    #[has_one(Post)]
    post: Loaded<Vec<Post>>,
}

fn main() {}
