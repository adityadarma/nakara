// Tests are compiled as a child module so they retain crate-private access.
use super::*;

#[test]
fn a_bool_converts_to_a_decision() {
    assert_eq!(Decision::from(true), Decision::Allow);
    assert_eq!(Decision::from(false), Decision::deny());
}

#[test]
fn denials_carry_a_message_or_the_default() {
    assert_eq!(Decision::allow().message(), None);
    assert_eq!(Decision::deny().message(), Some(DEFAULT_DENIAL));
    assert_eq!(
        Decision::deny_with("not yours").message(),
        Some("not yours")
    );
    assert!(Decision::deny().is_denied() && Decision::allow().is_allowed());
}

#[test]
fn into_result_maps_a_denial_to_denied() {
    assert_eq!(Decision::allow().into_result(), Ok(()));
    assert_eq!(
        Decision::deny_with("not yours").into_result(),
        Err(Denied::new("not yours"))
    );
    assert_eq!(
        Decision::deny().into_result().unwrap_err().message(),
        DEFAULT_DENIAL
    );
}
