// Tests are compiled as a child module so they retain crate-private access.
use super::*;
#[test]
fn unknown_role_cannot_access_and_users_only_own_resources() {
    let guest = Principal {
        user_id: 1,
        role: Role("guest".into()),
    };
    let user = Principal {
        user_id: 1,
        role: Role("user".into()),
    };
    assert!(!require(&guest, "todos:read"));
    assert!(!require(&user, "users:manage"));
    assert!(owns(&user, 1));
    assert!(!owns(&user, 2));
}

#[test]
fn ownership_accepts_uuid_and_ulid_identity() {
    let uuid = uuid::Uuid::now_v7();
    let uuid_principal = Principal {
        user_id: uuid,
        role: Role("user".into()),
    };
    assert!(owns(&uuid_principal, uuid));
    assert!(!owns(&uuid_principal, uuid::Uuid::now_v7()));

    let ulid = ulid::Ulid::new();
    let ulid_principal = Principal {
        user_id: ulid,
        role: Role("user".into()),
    };
    assert!(owns(&ulid_principal, ulid));
    assert!(!owns(&ulid_principal, ulid::Ulid::new()));
}
