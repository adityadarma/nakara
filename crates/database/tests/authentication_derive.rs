#![cfg(feature = "authentication")]

extern crate nakara_database as nakara;

use nakara_authentication::Authenticatable;
use nakara_database::Model;

#[derive(Clone, Debug, PartialEq, Model, Authenticatable)]
#[model(table = "users", inputs = "prefixed")]
struct DefaultKey {
    id: i64,
    email: String,
}

#[derive(Clone, Debug, PartialEq, Model, Authenticatable)]
#[model(table = "accounts", inputs = "prefixed")]
struct MarkedKey {
    #[column(primary, type = "numeric")]
    account_id: i64,
    email: String,
}

#[derive(Clone, Debug, PartialEq, Model, Authenticatable)]
#[model(table = "members", primary_key = "member_id", inputs = "prefixed")]
struct NamedKey {
    id: i64,
    member_id: i64,
}

#[derive(Clone, Debug, PartialEq, Authenticatable)]
struct WithoutModel {
    #[auth(id)]
    uuid: uuid::Uuid,
    name: String,
}

#[test]
fn id_follows_the_model_primary_key() {
    let user = DefaultKey {
        id: 3,
        email: "a@example.com".into(),
    };
    assert_eq!(user.auth_id(), 3);
    assert_eq!(user.primary_value(), 3.into());

    let account = MarkedKey {
        account_id: 9,
        email: "b@example.com".into(),
    };
    assert_eq!(account.auth_id(), 9);
    assert_eq!(
        <MarkedKey as nakara_database::Model>::PRIMARY_KEY,
        "account_id"
    );

    let member = NamedKey {
        id: 1,
        member_id: 5,
    };
    assert_eq!(member.auth_id(), 5);
}

#[test]
fn works_without_a_model() {
    let uuid = uuid::Uuid::from_u128(7);
    let user = WithoutModel {
        uuid,
        name: "x".into(),
    };
    assert_eq!(user.auth_id(), uuid);
}
