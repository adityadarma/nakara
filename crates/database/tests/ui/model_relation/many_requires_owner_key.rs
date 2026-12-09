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
    key: i64,
    #[has_many(Post, local_key = "id")]
    posts: Loaded<Vec<Post>>,
}

fn main() {}
