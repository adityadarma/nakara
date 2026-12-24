// Tests are compiled as a child module so they retain crate-private access.
use super::*;
use crate::DEFAULT_DENIAL;

struct User {
    id: u32,
    admin: bool,
}

struct Post {
    owner: u32,
}

struct Comment {
    owner: u32,
}

struct CommentPolicy;

impl Policy<User, Comment> for CommentPolicy {
    fn check<'a>(
        &'a self,
        user: &'a User,
        action: &'a str,
        comment: &'a Comment,
    ) -> PolicyFuture<'a> {
        Box::pin(async move {
            match action {
                "view" => Decision::allow(),
                "update" | "delete" => (comment.owner == user.id).into(),
                "pin" => Decision::deny_with("Only moderators can pin"),
                _ => Decision::deny(),
            }
        })
    }
}

fn member() -> User {
    User {
        id: 1,
        admin: false,
    }
}

fn admin() -> User {
    User { id: 9, admin: true }
}

fn gate() -> Gate<User> {
    Gate::new()
        .define("view-dashboard", |user: &User| user.admin)
        .define("edit-post", |user: &User, post: &Post| {
            post.owner == user.id
        })
        .policy(CommentPolicy)
}

#[tokio::test]
async fn abilities_without_a_resource_use_the_user() {
    let gate = gate();
    assert!(gate.allows(&admin(), "view-dashboard").await);
    assert!(gate.denies(&member(), "view-dashboard").await);
    assert!(!gate.allows(&member(), "view-dashboard").await);
}

#[tokio::test]
async fn abilities_on_a_resource_see_the_resource() {
    let gate = gate();
    let mine = Post { owner: 1 };
    let theirs = Post { owner: 2 };
    assert!(gate.allows_for(&member(), "edit-post", &mine).await);
    assert!(gate.denies_for(&member(), "edit-post", &theirs).await);
}

#[tokio::test]
async fn an_ability_matches_the_resource_type_it_was_defined_for() {
    let gate = gate();
    let comment = Comment { owner: 1 };
    assert!(
        gate.denies_for(&member(), "edit-post", &comment).await,
        "edit-post is defined for Post, not Comment"
    );
    assert!(
        gate.denies(&member(), "edit-post").await,
        "the resource form is not reachable without a resource"
    );
}

#[tokio::test]
async fn one_name_can_exist_without_and_with_a_resource() {
    let gate = Gate::new()
        .define("view", |_: &User| true)
        .define("view", |_: &User, post: &Post| post.owner == 1);
    assert!(gate.allows(&member(), "view").await);
    assert!(gate.allows_for(&member(), "view", &Post { owner: 1 }).await);
    assert!(gate.denies_for(&member(), "view", &Post { owner: 2 }).await);
}

#[tokio::test]
async fn a_later_definition_replaces_an_earlier_one() {
    let gate = Gate::new()
        .define("ping", |_: &User| false)
        .define("ping", |_: &User| true);
    assert!(gate.allows(&member(), "ping").await);
}

#[tokio::test]
async fn before_hooks_decide_first_in_the_order_added() {
    let gate = gate()
        .before(|user, _| user.admin.then(Decision::allow))
        .before(|_, ability| (ability == "banned").then(Decision::deny));
    let theirs = Post { owner: 2 };
    assert!(gate.allows_for(&admin(), "edit-post", &theirs).await);
    assert!(gate.allows(&admin(), "anything-at-all").await);
    assert!(gate.denies(&member(), "banned").await);
    assert!(gate.denies_for(&member(), "edit-post", &theirs).await);
    assert!(!gate.allows(&member(), "banned").await);

    let first_wins = Gate::<User>::new()
        .before(|_, _| Some(Decision::deny_with("first")))
        .before(|_, _| Some(Decision::allow()));
    assert_eq!(
        first_wins.inspect(&member(), "x").await,
        Decision::deny_with("first")
    );
}

#[tokio::test]
async fn policies_answer_by_action() {
    let gate = gate();
    let mine = Comment { owner: 1 };
    let theirs = Comment { owner: 2 };
    assert!(gate.allows_for(&member(), "view", &theirs).await);
    assert!(gate.allows_for(&member(), "update", &mine).await);
    assert!(gate.denies_for(&member(), "update", &theirs).await);
    assert!(gate.denies_for(&member(), "unknown-action", &mine).await);
}

#[tokio::test]
async fn a_defined_ability_wins_over_the_policy_of_the_same_name() {
    let gate = gate().define("update", |_: &User, _: &Comment| true);
    let theirs = Comment { owner: 2 };
    assert!(gate.allows_for(&member(), "update", &theirs).await);
    assert!(gate.denies_for(&member(), "delete", &theirs).await);
}

#[tokio::test]
async fn authorize_returns_the_denial_message() {
    let gate = gate();
    assert_eq!(gate.authorize(&admin(), "view-dashboard").await, Ok(()));
    assert_eq!(
        gate.authorize(&member(), "view-dashboard").await,
        Err(Denied::new(DEFAULT_DENIAL))
    );
    let comment = Comment { owner: 1 };
    assert_eq!(
        gate.authorize_for(&member(), "pin", &comment).await,
        Err(Denied::new("Only moderators can pin"))
    );
    assert_eq!(
        gate.authorize_for(&member(), "view", &comment).await,
        Ok(())
    );
}

#[tokio::test]
async fn an_unknown_ability_is_denied() {
    let gate = gate();
    assert!(gate.denies(&admin(), "misspelled").await);
    assert!(
        gate.denies_for(&admin(), "misspelled", &Post { owner: 9 })
            .await
    );
}
