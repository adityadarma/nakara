// Compiled as a child module to retain access to crate-private details.
use super::*;

fn var<T>(raw: Option<&str>) -> Var<T>
where
    T: FromStr,
    T::Err: Display,
{
    Var {
        name: "TEST_VAR".into(),
        value: parse_value("TEST_VAR", raw.map(str::to_owned)),
    }
}

#[test]
fn parses_defaults_and_optional_values() {
    assert_eq!(var::<u64>(Some("15")).default(900), Ok(15));
    assert_eq!(var::<u64>(None).default(900), Ok(900));
    assert_eq!(var::<u16>(None).optional(), Ok(None));
    assert_eq!(var::<bool>(Some("false")).required(), Ok(false));
    assert_eq!(
        var::<u16>(None).required().unwrap_err().to_string(),
        "TEST_VAR is required"
    );
    let missing = "NAKARA_ENV_TEST_SURELY_UNSET_VARIABLE";
    assert_eq!(string(missing).default("app"), Ok("app".into()));
    assert!(required(missing).is_err_and(|e| e.name() == missing));
}

#[test]
fn invalid_values_are_rejected_without_echoing_them() {
    let error = var::<u64>(Some("s3cr3t-value")).default(1).unwrap_err();
    assert!(error.to_string().starts_with("TEST_VAR is invalid"));
    assert!(!error.to_string().contains("s3cr3t"));
    // `yes` used to count as false; now only true/false are accepted.
    let error = var::<bool>(Some("yes")).default(true).unwrap_err();
    assert!(!error.to_string().contains("yes"));
}
